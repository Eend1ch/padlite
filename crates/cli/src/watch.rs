//! `padlite watch`: состояние всех геймпадов, подключения и отключения по событиям.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use padlite_core::{
    mic_led, parse_input, write_allowed, BatteryFilter, Bus, Buttons, Calibration, Change,
    Connection, MicButton, MicLed, OutputCommand, PadId, Registry, ReportKind,
};
use padlite_device::{
    channel, on_exit, Device, DeviceError, Event, Events, Hid, Mic, Problem, Retries, Watcher,
    Writer,
};

use crate::{daemon, show, CliResult, FULL_WARNING, OUTPUT_CLOSED};

/// Как часто печатать изменения стиков и датчиков. Кнопки печатаются сразу.
const PRINT_INTERVAL: Duration = Duration::from_millis(250);

const MIC_BY_DAEMON: &str = "Запущен padlite-daemon: микрофоном и индикатором управляет он \
(если кнопка микрофона включена в его настройках), watch их не трогает.";

/// Индикатор микрофона одного соединения.
#[derive(Default)]
struct Led {
    /// Открывается при первой записи.
    writer: Option<Writer>,
    /// Что уже отправлено (или не получилось): повтор только при изменении.
    sent: Option<MicLed>,
    /// Зажжён нами: при выходе погасить.
    lit: bool,
}

/// Открытое соединение.
struct Source {
    device: Device,
    /// `None`, пока не прочитана.
    calibration: Option<Calibration>,
    full_seen: bool,
    /// Уже пришёл хотя бы один отчёт: прошлые неудачи можно забыть.
    reading: bool,
    battery: BatteryFilter,
    kind: Option<ReportKind>,
    printed: Option<(Instant, Buttons, String)>,
    bad_report_shown: bool,
    mic_button: MicButton,
    led: Led,
}

struct App {
    hid: Hid,
    events: Events,
    retries: Retries,
    full: bool,
    started: Instant,
    registry: Registry,
    sources: HashMap<u32, Source>,
    /// Показываются только активные соединения геймпадов.
    active: HashMap<u32, PadId>,
    last_source: u32,
    /// `None` с `--no-mic`, при работающем daemon или если слежение не запустилось.
    mic: Option<Mic>,
    /// Последнее известное состояние; внутри `None`, если микрофона нет.
    mic_state: Option<Option<bool>>,
}

pub fn run(full: bool, use_mic: bool) -> CliResult {
    let (events, incoming) = channel();
    // объявлен первым: удаляется после того, как `app` погасит индикаторы
    let _exit = on_exit(events.clone())?;
    // подписка до первого перечисления, чтобы не пропустить подключение
    let _watcher = Watcher::new(events.clone())?;
    let mut app = App {
        hid: Hid::new()?,
        events,
        retries: Retries::default(),
        full,
        started: Instant::now(),
        registry: Registry::default(),
        sources: HashMap::new(),
        active: HashMap::new(),
        last_source: 0,
        mic: None,
        mic_state: None,
    };
    if use_mic && daemon::running() {
        say!("{MIC_BY_DAEMON}");
    } else if use_mic {
        match Mic::start(app.events.clone()) {
            Ok(mic) => app.mic = Some(mic),
            Err(error) => say!("Слежение за микрофоном не запущено: {error}."),
        }
    }
    app.rescan();
    if app.sources.is_empty() {
        say!("Открытых геймпадов нет, жду подключения. Ctrl+C для выхода.");
    }
    while !OUTPUT_CLOSED.load(Ordering::Relaxed) {
        // таймер есть, только пока есть что повторять
        let wait = app
            .retries
            .next()
            .map(|at| at.saturating_duration_since(Instant::now()));
        match incoming.recv(wait) {
            Ok(Event::Stop) => return Ok(()),
            Ok(event) => app.event(event),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
        // проверка и после событий: поток отчётов не должен откладывать повтор
        if app.retries.next().is_some_and(|at| at <= Instant::now()) {
            app.rescan();
        }
    }
    Ok(())
}

impl Drop for App {
    /// Гасит индикаторы, которые зажёг этот запуск, в том числе после паники.
    fn drop(&mut self) {
        // индикатором уже может управлять daemon, запущенный позже
        if daemon::running() {
            return;
        }
        for source in self.sources.values_mut() {
            if let (true, Some(writer)) = (source.led.lit, source.led.writer.as_mut()) {
                if let Err(error) = writer.send(&led_command(MicLed::Off)) {
                    say!("Индикатор микрофона погасить не удалось: {error}.");
                }
            }
        }
    }
}

fn led_command(led: MicLed) -> OutputCommand {
    OutputCommand {
        mic_led: Some(led),
        ..Default::default()
    }
}

impl App {
    fn event(&mut self, event: Event) {
        match event {
            Event::Arrived => self.rescan(),
            Event::Removed(key) => {
                let gone: Vec<u32> = self
                    .sources
                    .iter()
                    .filter(|(_, s)| s.device.key() == key)
                    .map(|(&id, _)| id)
                    .collect();
                for id in gone {
                    self.close(id, None);
                }
                self.retries.forget(&Problem::Device(key));
                // возможно, пропало как раз то, ради чего заведён таймер
                if self.retries.next().is_some() {
                    self.rescan();
                }
            }
            Event::Report { source, at, data } => self.report(source, at, &data),
            Event::Closed { source, error } => self.close(source, Some(error)),
            Event::Mic(Ok(state)) => self.mic_changed(state),
            Event::Mic(Err(error)) => say!("Микрофон: {error}."),
            // обрабатывается в `run`
            Event::Stop => {}
            // `watch` себя не будит
            Event::Wake => {}
        }
    }

    /// Открывает всё новое. Уже открытые соединения не трогает.
    fn rescan(&mut self) {
        self.retries.consume(Instant::now());
        let scan = match self.hid.scan() {
            Ok(scan) => scan,
            Err(error) => {
                if self.retries.fail(Problem::Scan, Instant::now()) {
                    say!("Не удалось получить список устройств: {error}. Буду повторять.");
                }
                return;
            }
        };
        self.retries.forget(&Problem::Scan);
        if scan.unknown_bus == 0 {
            self.retries.forget(&Problem::UnknownBus);
        } else if self.retries.fail(Problem::UnknownBus, Instant::now()) {
            say!(
                "Пропущено устройств с неизвестным типом подключения: {}. Буду проверять снова.",
                scan.unknown_bus
            );
        }
        let keys: Vec<_> = scan.devices.iter().map(Device::key).collect();
        self.retries.keep_devices(&keys);
        for (device, key) in scan.devices.into_iter().zip(keys) {
            if !self.sources.values().any(|s| s.device.key() == key) {
                self.open(device);
            }
        }
    }

    fn open(&mut self, device: Device) {
        let name = format!("{}, {}", show::model(device.model), show::bus(device.bus));
        let id = self.last_source + 1;
        let opened = self.hid.open(&device).and_then(|reader| {
            let mac = self.hid.mac(&device).unwrap_or_else(|error| {
                say!("{name}: идентификатор не прочитан: {error}.");
                None
            });
            reader.spawn(id, self.events.clone())?;
            Ok(mac)
        });
        let problem = Problem::Device(device.key());
        let mac = match opened {
            Ok(mac) => mac,
            Err(error) => {
                if self.retries.fail(problem, Instant::now()) {
                    say!("{name}: не удалось открыть: {error}. Буду повторять.");
                }
                return;
            }
        };
        // счётчик неудач сохраняется до первого отчёта
        self.retries.pause(&problem);
        self.last_source = id;
        let change = self.registry.add(Connection {
            key: id.to_string(),
            model: device.model,
            bus: device.bus,
            mac,
        });
        let bus = device.bus;
        self.sources.insert(
            id,
            Source {
                device,
                calibration: None,
                full_seen: false,
                reading: false,
                battery: BatteryFilter::default(),
                kind: None,
                printed: None,
                bad_report_shown: false,
                mic_button: MicButton::default(),
                led: Led::default(),
            },
        );
        say!("Открыто: {name}.");
        self.apply(change);
        if bus == Bus::Usb {
            self.calibrate(id);
        } else if self.full {
            // запрос калибровки и переводит геймпад в полный режим
            say!("{FULL_WARNING}");
            self.calibrate(id);
        }
    }

    fn close(&mut self, id: u32, error: Option<DeviceError>) {
        // повторные и устаревшие события об уже закрытом соединении игнорируются
        let Some(source) = self.sources.remove(&id) else {
            return;
        };
        // после ошибки чтения события Windows может не быть: открываем снова по расписанию
        if error.is_some() {
            self.retries
                .fail(Problem::Device(source.device.key()), Instant::now());
        }
        match error {
            None | Some(DeviceError::Disconnected) => say!(
                "Закрыто: {}, {}.",
                show::model(source.device.model),
                show::bus(source.device.bus)
            ),
            Some(error) => say!(
                "{}, {}: чтение прекращено: {error}.",
                show::model(source.device.model),
                show::bus(source.device.bus)
            ),
        }
        let change = self.registry.remove(&id.to_string());
        self.apply(change);
    }

    fn apply(&mut self, change: Option<Change>) {
        self.active = self
            .registry
            .pads()
            .iter()
            .filter_map(|pad| Some((pad.active.key.parse().ok()?, pad.id)))
            .collect();
        // после переключения USB/Bluetooth индикатор нужно записать заново
        if change.is_some() {
            for source in self.sources.values_mut() {
                source.led.sent = None;
            }
        }
        match change {
            Some(Change::Connected(id)) => say!("#{}: подключён.", id.0),
            Some(Change::Switched { id, bus }) => {
                say!("#{}: теперь читается по {}.", id.0, show::bus(bus))
            }
            Some(Change::Disconnected(id)) => say!("#{}: отключён.", id.0),
            None => {}
        }
    }

    /// Daemon мог запуститься позже: тогда второй раз переключать нельзя.
    fn mic_pressed(&mut self) {
        if self.mic.is_none() {
            return;
        }
        if daemon::running() {
            self.mic = None;
            self.mic_state = None;
            for source in self.sources.values_mut() {
                source.led = Led::default();
            }
            say!("{MIC_BY_DAEMON}");
        } else if let Some(mic) = &self.mic {
            mic.toggle();
        }
    }

    fn mic_changed(&mut self, muted: Option<bool>) {
        // уведомления остановленного слежения пропускаются
        if self.mic.is_none() || self.mic_state == Some(muted) {
            return;
        }
        self.mic_state = Some(muted);
        say!(
            "{}",
            match muted {
                Some(true) => "Микрофон выключен.",
                Some(false) => "Микрофон включён.",
                None => "Микрофона в системе нет: кнопка микрофона ничего не переключает.",
            }
        );
        let ids: Vec<u32> = self.active.keys().copied().collect();
        for id in ids {
            self.sync_led(id);
        }
    }

    /// Приводит индикатор активного соединения к состоянию микрофона. Пишет только
    /// при изменении и только там, где запись не переключит режим Bluetooth.
    fn sync_led(&mut self, id: u32) {
        let Some(muted) = self.mic_state else {
            return;
        };
        if !self.active.contains_key(&id) {
            return;
        }
        let Some(source) = self.sources.get_mut(&id) else {
            return;
        };
        let led = mic_led(muted);
        if !source.reading
            || !write_allowed(source.device.bus, self.full, source.full_seen)
            || source.led.sent == Some(led)
        {
            return;
        }
        source.led.sent = Some(led);
        let writer = match source.led.writer.take() {
            Some(writer) => Ok(writer),
            None => self.hid.writer(&source.device),
        };
        let result = writer.and_then(|mut writer| {
            writer.send(&led_command(led))?;
            Ok(writer)
        });
        match result {
            Ok(writer) => {
                source.led.writer = Some(writer);
                source.led.lit = led != MicLed::Off;
            }
            Err(error) => say!(
                "{}, {}: индикатор микрофона не записан: {error}.",
                show::model(source.device.model),
                show::bus(source.device.bus)
            ),
        }
    }

    fn calibrate(&mut self, id: u32) {
        let Some(source) = self.sources.get_mut(&id) else {
            return;
        };
        let bus = source.device.bus;
        let result = self.hid.calibration_report(&source.device);
        match result.map(|report| Calibration::from_feature(&report, bus)) {
            Ok(Ok(calibration)) => source.calibration = Some(calibration),
            Ok(Err(_)) => say!("Калибровка неверна, датчики по запасным коэффициентам."),
            Err(error) => {
                say!("Калибровка не прочитана: {error}. Датчики по запасным коэффициентам.")
            }
        }
    }

    fn report(&mut self, id: u32, at: Instant, data: &[u8]) {
        let Some(source) = self.sources.get_mut(&id) else {
            return;
        };
        let state = match parse_input(data, source.device.bus) {
            Ok(state) => state,
            Err(error) => {
                if !source.bad_report_shown {
                    source.bad_report_shown = true;
                    say!("Отчёт отклонён: {error:?} (дальше такие не показываются).");
                }
                return;
            }
        };
        let first = !source.reading;
        if first {
            source.reading = true;
            self.retries.forget(&Problem::Device(source.device.key()));
        }
        // режим следует ID приходящих отчётов
        let calibrate = match state.kind {
            // отчёты 0x31 уже идут: чтение калибровки режим не меняет.
            // Это первое чтение или повтор после неудачного.
            ReportKind::BtFull if !source.full_seen => {
                source.full_seen = true;
                source.led.sent = None;
                source.calibration.is_none()
            }
            // Снова 0x01: геймпад включён заново, заряд и индикатор прежней сессии
            // неверны. С --full запрос калибровки снова включает полный режим.
            ReportKind::BtSimple if source.full_seen => {
                source.full_seen = false;
                source.led = Led::default();
                source.battery = BatteryFilter::default();
                self.full
            }
            ReportKind::BtSimple => first && self.full && source.calibration.is_none(),
            _ => false,
        };
        if calibrate {
            self.calibrate(id);
        }
        self.sync_led(id);
        let Some(source) = self.sources.get_mut(&id) else {
            return;
        };
        // состояние кнопки запоминается и у запасного соединения, чтобы переключение
        // на него не выглядело нажатием; действует только активное
        if source.mic_button.update(state.buttons.mic) && self.active.contains_key(&id) {
            self.mic_pressed();
        }
        let Some(source) = self.sources.get_mut(&id) else {
            return;
        };
        let now = at.saturating_duration_since(self.started);
        let battery = state.battery.clone().map(|b| source.battery.update(b, now));
        let Some(pad) = self.active.get(&id) else {
            return;
        };
        if source.kind != Some(state.kind) {
            source.kind = Some(state.kind);
            if let Some(text) = show::mode(state.kind, self.full) {
                say!("#{}: {text}.", pad.0);
            }
        }
        if let Some((when, buttons, _)) = &source.printed {
            if *buttons == state.buttons && at.saturating_duration_since(*when) < PRINT_INTERVAL {
                return;
            }
        }
        let line = show::state(
            &state,
            source.device.model,
            battery.as_ref(),
            source
                .calibration
                .as_ref()
                .unwrap_or(&Calibration::default()),
        );
        if source.printed.as_ref().is_some_and(|p| p.2 == line) {
            return;
        }
        say!("#{} {line}", pad.0);
        source.printed = Some((at, state.buttons, line));
    }
}
