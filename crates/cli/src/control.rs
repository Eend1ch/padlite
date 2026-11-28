//! Команды управления: действуют на все геймпады по активному соединению.

use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use padlite_core::{
    parse_input, reset_command, rumble_duration, write_allowed, Bus, Connection, LightEffect,
    LightbarReset, Mac, OutputCommand, Registry, ReportKind, Rumble, RumbleMode, TriggerEffect,
};
use padlite_device::{
    channel, on_exit, Device, DeviceError, DeviceKey, Event, Hid, Incoming, Watcher, Writer,
};

use crate::options::{Action, Control};
use crate::printer::Printer;
use crate::{show, CliResult, FULL_WARNING};

/// Кадры анимации подсветки: не чаще 30 в секунду.
const FRAME: Duration = Duration::from_millis(34);
/// Сколько ждать отчёт `0x31`, прежде чем отказаться писать по Bluetooth.
const LISTEN: Duration = Duration::from_secs(1);
/// Время на сброс вернувшегося геймпада, даже если срок эффекта уже истекает.
const MIN_RECOVERY: Duration = Duration::from_millis(200);
const BT_REFUSED: &str = "по Bluetooth в режиме «совместимость» ничего не записано: запись \
переводит геймпад в полный режим. Если это нужно, добавьте --full (DirectInput в других \
программах может перестать работать до выключения геймпада) или подключите кабель.";

/// Что нужно знать о геймпаде, чтобы найти его снова и сбросить эффект.
struct Gamepad {
    name: String,
    device: Device,
    mac: Option<Mac>,
    rumble_mode: RumbleMode,
}

/// Геймпад, в который можно писать.
struct Target {
    pad: Gamepad,
    writer: Writer,
}

pub fn run(control: Control) -> CliResult {
    describe(&control.action);
    match control.action {
        Action::Animate { ref effect, time } => hold(&control, Some(effect), time),
        Action::Rumble { time, .. } => hold(&control, None, Some(rumble_duration(time))),
        Action::Trigger { time, .. } => hold(&control, None, time),
        Action::Color(_) | Action::Players(_) | Action::Reset => once(&control),
    }
}

fn describe(action: &Action) {
    match action {
        Action::Trigger { right, left, .. } => {
            if let Some(effect) = right.as_ref().or(left.as_ref()) {
                describe_trigger(effect);
            }
        }
        Action::Rumble { time, .. } if rumble_duration(*time) < *time => {
            say!(
                "Вибрация ограничена {} с.",
                rumble_duration(*time).as_secs()
            );
        }
        _ => {}
    }
}

fn describe_trigger(effect: &TriggerEffect) {
    say!("{}", show::trigger_graph(effect.preview()));
    if !effect.is_official() {
        say!("Неофициальный режим: на части прошивок может работать иначе или не работать.");
    }
    if *effect != TriggerEffect::Off && effect.preview() == TriggerEffect::Off.preview() {
        say!("С нулевой силой или частотой эффект равен «выкл».");
    }
}

/// Записать и выйти: состояние остаётся.
fn once(control: &Control) -> CliResult {
    let mut hid = Hid::new()?;
    let mut failed = false;
    for mut target in targets(&mut hid, control)? {
        let commands = start_commands(control, &target.pad);
        match send_all(&mut target.writer, &commands) {
            Ok(()) => say!("{}: записано.", target.pad.name),
            Err(error) => {
                say!("{}: не записано: {error}.", target.pad.name);
                failed = true;
            }
        }
    }
    if failed {
        return Err("команда выполнена не для всех геймпадов".into());
    }
    Ok(())
}

/// Эффекты, действующие сейчас. При удалении, в том числе после ошибки или паники,
/// сбрасываются.
///
/// Пока эффект включён, печатать только через `printer`: блокирующий вывод не
/// должен откладывать остановку.
struct Session<'a> {
    control: &'a Control,
    printer: &'a Printer,
    hid: Hid,
    /// Конец срока эффекта; `None`: до Ctrl+C.
    deadline: Option<Instant>,
    active: Vec<Target>,
    /// Выбывшие из-за отключения или ошибки записи, сброс которым ещё не отправлен.
    lost: Vec<Gamepad>,
}

impl Session<'_> {
    /// Пишет в каждый геймпад. Тот, где запись не удалась, выбывает: его дескриптор
    /// закрывается (это отменяет незавершённую запись), сброс идёт через новый.
    fn send(&mut self, commands: impl Fn(&Gamepad) -> Vec<OutputCommand>) {
        let mut failed = false;
        let mut index = 0;
        while let Some(target) = self.active.get_mut(index) {
            let commands = commands(&target.pad);
            match send_all(&mut target.writer, &commands) {
                Ok(()) => index += 1,
                Err(error) => {
                    self.printer
                        .print(format!("{}: запись не удалась: {error}.", target.pad.name));
                    self.lost.push(self.active.remove(index).pad);
                    failed = true;
                }
            }
        }
        if failed {
            self.recover();
        }
    }

    /// Убирает отключённые: писать в них пока нечего.
    fn remove(&mut self, key: &DeviceKey) {
        let mut index = 0;
        while let Some(target) = self.active.get(index) {
            if target.pad.device.key() == *key {
                self.printer
                    .print(format!("{}: отключён.", target.pad.name));
                self.lost.push(self.active.remove(index).pad);
            } else {
                index += 1;
            }
        }
    }

    /// Отправляет сброс выбывшим, если они снова доступны, в том числе по другому
    /// типу подключения. Эффект заново не включается.
    fn recover(&mut self) {
        if self.lost.is_empty() {
            return;
        }
        let limit = self
            .deadline
            .map(|deadline| deadline.max(Instant::now() + MIN_RECOVERY));
        let mut devices = match self.hid.scan() {
            Ok(scan) => scan.devices,
            Err(error) => {
                self.printer
                    .print(format!("Не удалось получить список устройств: {error}."));
                return;
            }
        };
        // занятые эффектом не трогаются
        devices.retain(|device| {
            let key = device.key();
            !self.active.iter().any(|t| t.pad.device.key() == key)
        });
        // сначала USB, как активное соединение
        devices.sort_by_key(|device| device.bus != Bus::Usb);
        let (hid, control, printer) = (&self.hid, self.control, self.printer);
        self.lost.retain(|pad| {
            for device in &devices {
                if !is_same(hid, pad, device, limit) {
                    continue;
                }
                match reset_returned(hid, control, printer, pad, device, limit) {
                    Ok(true) => {
                        printer.print(format!("{}: эффект сброшен.", pad.name));
                        return false;
                    }
                    Ok(false) => printer.print(format!(
                        "{}: сброс по Bluetooth не отправлен: геймпад в режиме «совместимость».",
                        pad.name
                    )),
                    Err(error) => printer.print(format!(
                        "{}: эффект сбросить не удалось: {error}.",
                        pad.name
                    )),
                }
            }
            true
        });
    }

    /// Итог по окончании срока или по Ctrl+C.
    fn finish(&self) -> CliResult {
        if !self.lost.is_empty() {
            return Err("эффект прерван: не всем геймпадам удалось отправить сброс".into());
        }
        if self.active.is_empty() {
            return Err("не осталось доступных геймпадов, эффект прерван".into());
        }
        Ok(())
    }
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        let action = &self.control.action;
        self.send(|pad| vec![stop_command(action, pad.rumble_mode)]);
    }
}

/// Тот же геймпад: по MAC, а если он неизвестен, то по тому же интерфейсу.
fn is_same(hid: &Hid, pad: &Gamepad, device: &Device, limit: Option<Instant>) -> bool {
    // без прежнего MAC сравнивать не с чем, и читать его незачем
    let found = pad
        .mac
        .and_then(|_| hid.mac_until(device, limit).ok().flatten());
    match (pad.mac, found) {
        (Some(expected), Some(found)) => expected == found,
        _ => pad.device.key() == device.key(),
    }
}

/// `false`: писать нельзя. Feature-запросов по Bluetooth здесь нет.
fn reset_returned(
    hid: &Hid,
    control: &Control,
    printer: &Printer,
    pad: &Gamepad,
    device: &Device,
    limit: Option<Instant>,
) -> Result<bool, DeviceError> {
    let bus = device.bus;
    let listen = Instant::now() + LISTEN;
    let listen = limit.map_or(listen, |limit| limit.min(listen));
    let full_seen =
        bus == Bus::Bluetooth && !control.full && full_reports_seen(hid, device, listen)?;
    if !write_allowed(bus, control.full, full_seen) {
        return Ok(false);
    }
    if bus == Bus::Bluetooth && control.full {
        printer.print(FULL_WARNING.to_string());
    }
    let command = stop_command(&control.action, pad.rumble_mode);
    hid.writer(device)?.send(&command)?;
    Ok(true)
}

/// Держит эффект до конца срока или Ctrl+C.
fn hold(control: &Control, light: Option<&LightEffect>, time: Option<Duration>) -> CliResult {
    // объявлен первым: ждёт вывода уже после сброса и разрешения завершить процесс
    let printer = Printer::start()?;
    let (events, incoming) = channel();
    // объявлен раньше `session`: удаляется после того, как эффекты сброшены
    let _exit = on_exit(events.clone())?;
    // до поиска геймпадов, чтобы не пропустить отключение
    let _watcher = Watcher::new(events)?;
    let mut hid = Hid::new()?;
    let active = targets(&mut hid, control)?;
    // срок отсчитывается с отправки; слишком большой равен бесконечному
    let started = Instant::now();
    let mut session = Session {
        control,
        printer: &printer,
        hid,
        deadline: time.and_then(|time| started.checked_add(time)),
        active,
        lost: Vec::new(),
    };
    session.send(|pad| start_commands(control, pad));
    if !session.active.is_empty() {
        printer.print(match time {
            Some(time) => format!(
                "Эффект включён на {} с. Ctrl+C: остановить раньше.",
                time.as_secs_f64()
            ),
            None => "Эффект включён. Ctrl+C: остановить.".to_string(),
        });
    }
    wait(&mut session, &incoming, light, started)
}

/// Ждёт событие или срок. Таймер кадров есть только при анимированном эффекте.
fn wait(
    session: &mut Session,
    incoming: &Incoming,
    light: Option<&LightEffect>,
    started: Instant,
) -> CliResult {
    let light = light.filter(|effect| effect.is_animated());
    let mut next_frame = light.map(|_| started);
    let mut shown = None;
    loop {
        let now = Instant::now();
        if session.deadline.is_some_and(|deadline| deadline <= now) {
            return session.finish();
        }
        if let Some(effect) = light {
            if next_frame.is_some_and(|at| at <= now) {
                next_frame = Some(now + FRAME);
                let color = effect.color_at(now - started);
                if shown != Some(color) {
                    shown = Some(color);
                    session.send(|_| {
                        vec![OutputCommand {
                            lightbar: Some(color),
                            ..Default::default()
                        }]
                    });
                }
            }
        }
        if session.active.is_empty() && session.lost.is_empty() {
            return session.finish();
        }
        // без геймпадов кадры не нужны
        let frame = next_frame.filter(|_| !session.active.is_empty());
        let wake = [session.deadline, frame].into_iter().flatten().min();
        match incoming.recv(wake.map(|at| at.saturating_duration_since(Instant::now()))) {
            Ok(Event::Stop) | Err(RecvTimeoutError::Disconnected) => return session.finish(),
            Ok(Event::Removed(key)) => {
                session.remove(&key);
                // другое подключение того же геймпада могло уже быть
                session.recover();
            }
            Ok(Event::Arrived) => session.recover(),
            Ok(_) | Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

fn send_all(writer: &mut Writer, commands: &[OutputCommand]) -> Result<(), DeviceError> {
    commands.iter().try_for_each(|command| writer.send(command))
}

/// Что записать при запуске. Кадры анимации отправляет `wait`.
fn start_commands(control: &Control, pad: &Gamepad) -> Vec<OutputCommand> {
    let empty = OutputCommand::default;
    // по Bluetooth подсветку перед первым цветом нужно освободить
    let release = (pad.device.bus == Bus::Bluetooth).then(|| OutputCommand {
        lightbar_reset: Some(control.lightbar_reset),
        ..empty()
    });
    match &control.action {
        Action::Color(color) => release
            .into_iter()
            .chain([OutputCommand {
                lightbar: Some(*color),
                ..empty()
            }])
            .collect(),
        Action::Animate { .. } => release.into_iter().collect(),
        Action::Players(pattern) => vec![OutputCommand {
            player_leds: Some(*pattern),
            ..empty()
        }],
        Action::Rumble { left, right, .. } => vec![OutputCommand {
            rumble: Some(Rumble {
                left: *left,
                right: *right,
            }),
            rumble_mode: pad.rumble_mode,
            ..empty()
        }],
        Action::Trigger { right, left, .. } => vec![OutputCommand {
            right_trigger: right.clone(),
            left_trigger: left.clone(),
            ..empty()
        }],
        Action::Reset => vec![reset_command(pad.rumble_mode)],
    }
}

/// Сбрасывает только то, что включала команда: цвет и индикаторы, заданные
/// раньше другими командами, не трогаются.
fn stop_command(action: &Action, mode: RumbleMode) -> OutputCommand {
    let mut command = OutputCommand::default();
    match action {
        Action::Animate { .. } => command.lightbar_reset = Some(LightbarReset::ReleaseLeds),
        Action::Rumble { .. } => {
            command.rumble = Some(Rumble::default());
            command.rumble_mode = mode;
        }
        Action::Trigger { right, left, .. } => {
            command.right_trigger = right.as_ref().map(|_| TriggerEffect::Off);
            command.left_trigger = left.as_ref().map(|_| TriggerEffect::Off);
        }
        Action::Color(_) | Action::Players(_) | Action::Reset => {}
    }
    command
}

/// Открывает на запись все геймпады, в которые писать можно. Пустым список не бывает.
fn targets(hid: &mut Hid, control: &Control) -> Result<Vec<Target>, Box<dyn std::error::Error>> {
    let scan = hid.scan()?;
    if scan.unknown_bus > 0 {
        say!(
            "Пропущено устройств с неизвестным типом подключения: {}.",
            scan.unknown_bus
        );
    }
    if scan.devices.is_empty() {
        return Err("геймпад DualSense не найден".into());
    }
    let mut registry = Registry::default();
    for (index, device) in scan.devices.iter().enumerate() {
        let mac = hid.mac(device).unwrap_or_else(|error| {
            say!("{}: идентификатор не прочитан: {error}.", name(device));
            None
        });
        registry.add(Connection {
            key: index.to_string(),
            model: device.model,
            bus: device.bus,
            mac,
        });
    }
    let mut targets = Vec::new();
    for pad in registry.pads() {
        let Some(device) = pad
            .active
            .key
            .parse::<usize>()
            .ok()
            .and_then(|index| scan.devices.get(index))
        else {
            continue;
        };
        let name = format!("#{} {}", pad.id.0, name(device));
        match target(hid, control, device, pad.active.mac, name.clone()) {
            Ok(Some(target)) => targets.push(target),
            Ok(None) => say!("{name}: {BT_REFUSED}"),
            Err(error) => say!("{name}: не удалось открыть: {error}."),
        }
    }
    if targets.is_empty() {
        return Err("ни в один геймпад записать нельзя".into());
    }
    Ok(targets)
}

/// `None`: писать нельзя, чтобы не переключить режим Bluetooth.
fn target(
    hid: &Hid,
    control: &Control,
    device: &Device,
    mac: Option<Mac>,
    name: String,
) -> Result<Option<Target>, DeviceError> {
    let bus = device.bus;
    let full_seen = bus == Bus::Bluetooth
        && !control.full
        && full_reports_seen(hid, device, Instant::now() + LISTEN)?;
    if !write_allowed(bus, control.full, full_seen) {
        return Ok(None);
    }
    if bus == Bus::Bluetooth && control.full {
        say!("{FULL_WARNING}");
    }
    let rumble_mode = match control.action {
        Action::Rumble {
            mode: Some(mode), ..
        } => mode,
        Action::Rumble { .. } | Action::Reset => detect_rumble_mode(hid, device, &name),
        _ => RumbleMode::default(),
    };
    Ok(Some(Target {
        writer: hid.writer(device)?,
        pad: Gamepad {
            name,
            device: device.clone(),
            mac,
            rumble_mode,
        },
    }))
}

/// Только когда писать уже разрешено: по Bluetooth feature-запрос переключает режим.
fn detect_rumble_mode(hid: &Hid, device: &Device, name: &str) -> RumbleMode {
    let (mode, error) = hid.rumble_mode(device);
    if let Some(error) = error {
        say!(
            "{name}: версия прошивки не прочитана: {error}. Вибрация в режиме v2 \
             (старый режим: --rumble v1)."
        );
    }
    mode
}

/// Слушает геймпад, ничего не записывая: идут ли уже отчёты `0x31`.
fn full_reports_seen(hid: &Hid, device: &Device, deadline: Instant) -> Result<bool, DeviceError> {
    let (events, incoming) = channel();
    hid.open(device)?.spawn(0, events)?;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(false);
        }
        match incoming.recv(Some(left)) {
            Ok(Event::Report { data, .. }) => {
                if parse_input(&data, device.bus).is_ok_and(|s| s.kind == ReportKind::BtFull) {
                    return Ok(true);
                }
            }
            Ok(Event::Closed { error, .. }) => return Err(error),
            Ok(_) => {}
            Err(_) => return Ok(false),
        }
    }
}

fn name(device: &Device) -> String {
    format!("{}, {}", show::model(device.model), show::bus(device.bus))
}
