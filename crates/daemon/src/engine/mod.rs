//! Геймпады, настройки и запросы из pipe. Один поток, который спит до события.
//! Таймер появляется только при анимации подсветки, вибрации, повторе после ошибки,
//! непринятых отпусканиях клавиш и выключении геймпада. Мышь и клавиатура идут мимо
//! этого потока ([`Mouse`]), здесь только выбирается, чьи отчёты ими управляют, и
//! повторяются отпускания.

mod commands;
mod devices;
mod effects;
mod virtual_pad;

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use padlite_core::{
    Battery, Bus, Calibration, ChargeStatus, Config, EdgeRemap, HapticsStatus, LightbarReset,
    LowBattery, Mac, MicButton, MicLed, MouseMap, OutputCommand, PadId, PadState, Registry,
    Request, RequestBody, Rumble, RumbleMode, ServerMessage, Settings, SmartReload, Throttle,
    TriggerEffect, UdpPacket, PROTOCOL_VERSION,
};
use padlite_daemon::pipe::{Handler, PipeServer};
use padlite_device::{
    AudioHaptics, Device, DeviceError, DeviceKey, Event, Events, Hid, Incoming, Mic, Problem,
    Retries, Writer,
};

use crate::dsu::DsuHub;
use crate::foreground::Foreground;
use crate::hidhide::Hider;
use crate::monitor::{SharedBattery, SharedHz};
use crate::mouse::Mouse;
use crate::store::Store;
use crate::tray::TrayHandle;
use crate::udp::UdpListener;
use crate::vds5::VirtualDs5;
use virtual_pad::Hiding;

/// Кадры анимации подсветки: не чаще 30 в секунду.
const FRAME: Duration = Duration::from_millis(34);
/// Сколько pipe ждёт ответа: дольше, чем самая долгая цепочка запросов к геймпаду.
const REPLY_LIMIT: Duration = Duration::from_secs(15);
/// Сколько ждать отключения после каждого способа выключения.
const POWER_OFF_WAIT: Duration = Duration::from_secs(2);
/// Через сколько без подписчиков на ввод перестать их ждать.
const INPUT_GRACE: Duration = Duration::from_secs(1);
/// Как часто повторять отпускания клавиш и кнопок мыши, не принятые Windows.
const RELEASE_RETRY: Duration = Duration::from_millis(250);
/// Сколько строк об ошибках отдаётся в состоянии.
const PROBLEM_LIMIT: usize = 10;
const HOLD_PS: &str = "Выключите геймпад сами: удерживайте кнопку PS около 10 секунд.";

/// Что приходит главному потоку помимо событий устройств. После отправки нужен
/// [`Events::wake`].
#[allow(clippy::large_enum_variant)]
pub enum Command {
    Request(Request, Sender<ServerMessage>),
    /// Выйти; в канал пишется, когда эффекты сброшены.
    Quit(Option<Sender<()>>),
    /// Что-то изменилось вне главного потока: обновить подписчиков и значок.
    Refresh,
    /// Быстрая смена профиля из меню трея.
    ActivateProfile(Option<String>),
    /// Переключение на следующий профиль (DualSense Edge Fn/лепесток).
    NextProfile,
    /// Активным стало окно программы с этим именем exe; `None`: имя неизвестно.
    Foreground(Option<String>),
    /// Внешний пакет UDP Telemetry API (Tier 2).
    Udp(UdpPacket),
    /// Сработало правило Smart Reload (Tier 1): временно снять сопротивление R2.
    SmartReload,
    /// Виртуальный проводной DualSense изменил состояние.
    VirtualPad,
    /// Эмулятор просит вибрацию по протоколу DSU / Cemuhook.
    DsuRumble,
}

/// Живые переопределения из локального UDP Telemetry API (Tier 2).
#[derive(Debug, Clone, Default)]
pub(super) struct UdpOverride {
    pub(super) lightbar: Option<[u8; 3]>,
    pub(super) player_leds: Option<u8>,
    pub(super) left_trigger: Option<TriggerEffect>,
    pub(super) right_trigger: Option<TriggerEffect>,
}

/// Почему закончился [`Engine::run`].
#[derive(Default)]
pub struct Quit {
    pub done: Option<Sender<()>>,
    pub from_pipe: bool,
}

/// Открытое соединение.
pub(super) struct Source {
    pub(super) device: Device,
    pub(super) pad: PadId,
    pub(super) battery: SharedBattery,
    pub(super) hz: SharedHz,
    /// Заряд, с которым последний раз обновлялись подписчики.
    pub(super) seen_battery: Option<Battery>,
    pub(super) calibration: Option<Calibration>,
    /// Пришёл хотя бы один отчёт: до этого ничего не пишется.
    pub(super) reading: bool,
    pub(super) full_seen: bool,
    pub(super) mic_button: MicButton,
    pub(super) writer: Option<Writer>,
    /// Настройки надо записать заново.
    pub(super) dirty: bool,
    /// Запись не удалась: ждать повтора по расписанию.
    pub(super) failed: bool,
    /// Daemon что-то писал: при выходе сбросить.
    pub(super) wrote: bool,
    /// По Bluetooth подсветка уже освобождена для своего цвета.
    pub(super) lightbar_ready: bool,
    pub(super) color: Option<[u8; 3]>,
    pub(super) mic_sent: Option<MicLed>,
    /// Индикатор микрофона зажжён daemon: погасить при выходе.
    pub(super) lit: bool,
}

/// Моторы, которые ещё не остановлены.
pub(super) struct Motor {
    /// `Some(срок)`: работают до срока; `None`: надо отправить остановку.
    pub(super) until: Option<Instant>,
    /// Интерфейс, получивший команду: остановка нужна и без чтения с него.
    pub(super) device: Device,
    pub(super) mode: RumbleMode,
}

/// Что daemon включил в геймпаде и должен выключить, если это уберут из настроек.
#[derive(Clone, Copy, Default)]
pub(super) struct Applied {
    pub(super) light: bool,
    pub(super) leds: bool,
    pub(super) left: bool,
    pub(super) right: bool,
}

impl Applied {
    pub(super) fn or(self, other: Applied) -> Applied {
        Applied {
            light: self.light || other.light,
            leds: self.leds || other.leds,
            left: self.left || other.left,
            right: self.right || other.right,
        }
    }
}

/// Что не получилось с устройством и ещё не исправилось.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Operation {
    Open,
    Write,
}

pub(super) struct Failure {
    pub(super) key: DeviceKey,
    pub(super) operation: Operation,
    /// Для пользователя: без путей и серийных номеров.
    pub(super) text: String,
}

/// Поля запроса `configure`.
pub(super) struct Changes {
    pub(super) full_bluetooth: Option<bool>,
    pub(super) low_battery_percent: Option<u8>,
    pub(super) mic_button: Option<bool>,
    pub(super) autostart: Option<bool>,
    pub(super) auto_switch: Option<bool>,
    pub(super) mouse: Option<MouseMap>,
    pub(super) minimize_to_tray: Option<bool>,
    pub(super) udp_enabled: Option<bool>,
    pub(super) udp_port: Option<u16>,
    pub(super) dsu_enabled: Option<bool>,
    pub(super) dsu_port: Option<u16>,
    pub(super) virtual_pad: Option<bool>,
    pub(super) hide_pad: Option<bool>,
}

/// Выключение по Bluetooth в ожидании отключения.
pub(super) struct PowerOff {
    pub(super) key: DeviceKey,
    pub(super) mac: Option<Mac>,
    pub(super) id: u64,
    pub(super) reply: Sender<ServerMessage>,
    pub(super) deadline: Instant,
    /// Уже пробовали разорвать соединение средствами Windows.
    pub(super) disconnecting: bool,
}

pub struct Engine {
    pub(super) hid: Hid,
    pub(super) events: Events,
    pub(super) tray: TrayHandle,
    pub(super) pipe: Option<PipeServer>,
    pub(super) store: Store,
    pub(super) config: Config,
    /// Действующие настройки: базовые и профиль активного окна или выбранный.
    pub(super) effective: Settings,
    /// Для потока слежения за окнами.
    pub(super) commands: Sender<Command>,
    /// Есть, только пока `config.needs_foreground()`.
    pub(super) foreground: Option<Foreground>,
    /// Имя exe активного окна, пока за окнами следят.
    pub(super) foreground_app: Option<String>,
    /// Профиль, выбранный по активному окну. Не сохраняется.
    pub(super) auto_profile: Option<String>,
    pub(super) mouse: Arc<Mouse>,
    /// Последнее опубликованное состояние паузы мыши.
    pub(super) seen_mouse_paused: bool,
    /// Следующий повтор отпусканий; есть, только пока они не приняты.
    pub(super) release_at: Option<Instant>,
    pub(super) problems: Vec<Failure>,
    /// Включённое daemon, по геймпадам: переживает смену USB/Bluetooth.
    pub(super) applied: HashMap<PadId, Applied>,
    pub(super) retries: Retries,
    pub(super) registry: Registry,
    pub(super) sources: HashMap<u32, Source>,
    /// Активное соединение каждого геймпада.
    pub(super) active: HashMap<PadId, u32>,
    pub(super) last_source: u32,
    pub(super) mic: Option<Mic>,
    /// Последнее известное состояние; внутри `None`, если микрофона нет.
    pub(super) mic_state: Option<Option<bool>>,
    pub(super) low_battery: LowBattery,
    pub(super) rumble: HashMap<PadId, Motor>,
    pub(super) rumble_modes: HashMap<PadId, RumbleMode>,
    pub(super) power_off: Option<PowerOff>,
    pub(super) animation_start: Instant,
    pub(super) next_frame: Instant,
    pub(super) input_wanted: Arc<AtomicBool>,
    pub(super) input_requested: Instant,
    /// Ограничение ввода подписчикам по геймпадам; время отсчитывается от `started`.
    pub(super) input_throttle: HashMap<PadId, Throttle>,
    pub(super) started: Instant,
    /// Пора записать нужное в геймпады и обновить подписчиков и значок.
    pub(super) changed: bool,
    pub(super) published: Option<ServerMessage>,
    /// Локальный UDP-слушатель (Tier 2), активен только при `config.udp_enabled`.
    pub(super) udp: Option<UdpListener>,
    pub(super) udp_override: Option<UdpOverride>,
    /// Локальный DSU / Cemuhook сервер для эмуляторов (без драйверов).
    pub(super) dsu: Arc<DsuHub>,
    /// Актуальное правило Smart Reload (читается потоком HID).
    pub(super) smart_reload_cfg: Arc<Mutex<Option<SmartReload>>>,
    /// Актуальные назначения DualSense Edge для переключения профилей (читаются потоком HID).
    pub(super) edge_remap_cfg: Arc<Mutex<EdgeRemap>>,
    /// До какого момента R2 временно освобождён по Smart Reload.
    pub(super) smart_reload_until: Option<Instant>,
    /// Движок USB Audio Haptics (запускается лениво, когда опция включена).
    pub(super) haptics: Option<AudioHaptics>,
    /// Последний опубликованный статус аудио-тактики.
    pub(super) seen_haptics_status: HapticsStatus,
    /// Виртуальный проводной DualSense по Bluetooth (драйвер `usbip-win2`).
    pub(super) virtual_ds5: Arc<VirtualDs5>,
    pub(super) hider: Hider,
    pub(super) hiding: Hiding,
    /// Последние опубликованные состояния двойника и скрытия.
    pub(super) seen_virtual: (&'static str, &'static str),
}

pub(super) fn ok(id: u64) -> ServerMessage {
    ServerMessage::Ok {
        v: PROTOCOL_VERSION,
        id,
    }
}

pub(super) fn failure(id: u64, code: &str, message: impl Into<String>) -> ServerMessage {
    ServerMessage::Error {
        v: PROTOCOL_VERSION,
        id: Some(id),
        code: code.into(),
        message: message.into(),
    }
}

pub(super) fn name(device: &Device) -> String {
    let model = device.model.display_name();
    match device.bus {
        Bus::Usb => format!("{model} по USB"),
        Bus::Bluetooth => format!("{model} по Bluetooth"),
    }
}

pub(super) fn charging(status: ChargeStatus) -> &'static str {
    match status {
        ChargeStatus::Discharging => "discharging",
        ChargeStatus::Charging => "charging",
        ChargeStatus::Full => "full",
        ChargeStatus::NotCharging => "not_charging",
        ChargeStatus::Error => "error",
        ChargeStatus::Unknown => "unknown",
    }
}

/// Подсказка значка в системном трее: модель, статус подключения, батарея и активный профиль.
pub(super) fn tip(pads: &[PadState], active_profile: Option<&str>) -> String {
    let mut text = match active_profile {
        Some(name) => format!("PadLite · {name}"),
        None => String::from("PadLite"),
    };
    if pads.is_empty() {
        text += "\nNo controller connected";
        return text;
    }
    for pad in pads {
        let model = match pad.model.as_str() {
            "dualsense" => "DualSense",
            "dualsense-edge" => "DualSense Edge",
            "dualshock4" => "DualShock 4",
            "switch-pro" => "Switch Pro",
            _ => "HID Gamepad",
        };
        let bus = if pad.bus == "usb" { "USB" } else { "BT" };
        let charge = match pad.battery_percent {
            Some(percent) if pad.charging == "charging" => format!("{percent}% (charging)"),
            Some(percent) => format!("{percent}%"),
            None if !pad.full => "compat mode".into(),
            None => "battery N/A".into(),
        };
        text += &format!("\n#{} {model} ({bus}): {charge}", pad.id);
    }
    text
}

pub(super) fn battery_view(battery: Option<&Battery>) -> (Option<u8>, &'static str) {
    battery.map_or((None, "unknown"), |b| (b.percent, charging(b.status)))
}

pub(super) fn rumble_command(rumble: Rumble, mode: RumbleMode) -> OutputCommand {
    OutputCommand {
        rumble: Some(rumble),
        rumble_mode: mode,
        ..Default::default()
    }
}

impl Engine {
    pub fn new(
        events: Events,
        tray: TrayHandle,
        commands: Sender<Command>,
    ) -> Result<Engine, DeviceError> {
        let mut store = Store::from_env();
        let first_run = store.is_first_run();
        let (mut config, note) = store.load();
        if first_run {
            store.seed_starter_profiles(&mut config);
        }
        store.load_external_profiles(&mut config);
        if let Some(note) = note {
            log!("{note}");
            tray.notify(note);
        }
        let waker = events.clone();
        let mouse = Mouse::system(move || {
            // получатель закрыт только при выходе: всё отпустит `cleanup`
            let _ = waker.wake();
        });
        let hider = Hider::new(store.hidden_pads_file());
        let effective = config.effective_settings();
        let smart_reload_cfg = Arc::new(Mutex::new(effective.smart_reload.clone()));
        let edge_remap_cfg = Arc::new(Mutex::new(
            effective
                .tuning
                .as_ref()
                .map(|t| t.edge_remap.clone())
                .unwrap_or_default(),
        ));
        Ok(Engine {
            hid: Hid::new()?,
            events,
            tray,
            pipe: None,
            store,
            effective,
            commands,
            foreground: None,
            foreground_app: None,
            auto_profile: None,
            mouse: Arc::new(mouse),
            seen_mouse_paused: false,
            release_at: None,
            problems: Vec::new(),
            config,
            applied: HashMap::new(),
            retries: Retries::default(),
            registry: Registry::default(),
            sources: HashMap::new(),
            active: HashMap::new(),
            last_source: 0,
            mic: None,
            mic_state: None,
            low_battery: LowBattery::default(),
            rumble: HashMap::new(),
            rumble_modes: HashMap::new(),
            power_off: None,
            animation_start: Instant::now(),
            next_frame: Instant::now(),
            input_wanted: Arc::default(),
            input_requested: Instant::now(),
            input_throttle: HashMap::new(),
            started: Instant::now(),
            changed: true,
            published: None,
            udp: None,
            udp_override: None,
            dsu: Arc::default(),
            smart_reload_cfg,
            edge_remap_cfg,
            smart_reload_until: None,
            haptics: None,
            seen_haptics_status: HapticsStatus::Off,
            virtual_ds5: Arc::default(),
            hider,
            hiding: Hiding::default(),
            seen_virtual: ("off", "off"),
        })
    }

    /// Открывает pipe: запросы приходят в `commands`, ответы по каналу запроса.
    pub fn serve(
        &mut self,
        pipe: &str,
        commands: Sender<Command>,
        events: Events,
    ) -> std::io::Result<()> {
        let handler: Handler = Arc::new(move |request: Request| {
            let id = request.id;
            let (reply, response) = mpsc::channel();
            if commands.send(Command::Request(request, reply)).is_ok() {
                events.wake();
                if let Ok(message) = response.recv_timeout(REPLY_LIMIT) {
                    return message;
                }
            }
            failure(id, "unavailable", "daemon не отвечает или завершается")
        });
        self.pipe = Some(PipeServer::start(pipe, handler)?);
        Ok(())
    }

    /// Работает до просьбы выйти. Необработанные запросы при выходе отбрасываются.
    pub fn run(&mut self, incoming: &Incoming, commands: Receiver<Command>) -> Quit {
        // прошлый запуск мог закончиться сбоем и оставить геймпад скрытым
        self.show_pads();
        self.set_mic(self.config.mic_button);
        self.sync_foreground();
        self.sync_udp();
        self.sync_dsu();
        self.sync_tuning();
        self.rescan();
        self.sync_haptics();
        self.sync_virtual(false);
        loop {
            self.tick();
            if self.changed {
                self.changed = false;
                self.sync();
                self.update();
            }
            let wait = self
                .deadline()
                .map(|at| at.saturating_duration_since(Instant::now()));
            match incoming.recv(wait) {
                Ok(Event::Stop) | Err(RecvTimeoutError::Disconnected) => return Quit::default(),
                Ok(Event::Wake) => {
                    while let Ok(command) = commands.try_recv() {
                        match command {
                            Command::Quit(done) => {
                                return Quit {
                                    done,
                                    from_pipe: false,
                                }
                            }
                            Command::Refresh => self.changed = true,
                            Command::ActivateProfile(name) => {
                                let _ = self.activate_profile(0, name.as_deref());
                            }
                            Command::NextProfile => {
                                self.cycle_next_profile();
                            }
                            Command::Foreground(app) => self.foreground_changed(app),
                            Command::Udp(packet) => self.apply_udp(packet),
                            Command::SmartReload => self.trigger_smart_reload(),
                            Command::VirtualPad => self.sync_virtual(false),
                            Command::DsuRumble => self.dsu_rumble(),
                            Command::Request(request, reply) => {
                                if request.body == RequestBody::Shutdown {
                                    // клиент мог уже уйти
                                    let _ = reply.send(ok(request.id));
                                    return Quit {
                                        done: None,
                                        from_pipe: true,
                                    };
                                }
                                self.request(request, reply);
                            }
                        }
                    }
                }
                Ok(event) => self.event(event),
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }

    /// Ближайший таймер. `None`: ждать только событий.
    fn deadline(&self) -> Option<Instant> {
        let frame = self.animating().then_some(self.next_frame);
        let power_off = self.power_off.as_ref().map(|p| p.deadline);
        self.rumble
            .values()
            .map(|motor| motor.until)
            .chain([
                self.retries.next(),
                frame,
                power_off,
                self.release_at,
                self.smart_reload_until,
                self.mouse.stale_at(),
            ])
            .flatten()
            .min()
    }

    /// Выполняет всё, чей срок наступил.
    fn tick(&mut self) {
        let now = Instant::now();
        let paused = self.mouse.paused();
        if paused != self.seen_mouse_paused {
            self.seen_mouse_paused = paused;
            self.changed = true;
        }
        let haptics_status = self.current_haptics_status();
        if haptics_status != self.seen_haptics_status {
            self.seen_haptics_status = haptics_status;
            self.changed = true;
        }
        if self.smart_reload_until.is_some_and(|at| at <= now) {
            self.smart_reload_until = None;
            self.sources.values_mut().for_each(|s| s.dirty = true);
            self.changed = true;
        }
        let mut expired = false;
        for motor in self.rumble.values_mut() {
            if motor.until.is_some_and(|at| at <= now) {
                motor.until = None;
                expired = true;
            }
        }
        if expired {
            self.stop_now();
        }
        if self.retries.next().is_some_and(|at| at <= now) {
            for source in self.sources.values_mut() {
                source.failed = false;
            }
            self.rescan();
            self.changed = true;
        }
        if self.power_off.as_ref().is_some_and(|p| p.deadline <= now) {
            self.power_off_expired();
        }
        if self.animating() && self.next_frame <= now {
            self.next_frame = now + FRAME;
            self.frame(now);
        }
        self.mouse.release_if_stale(now);
        self.retry_release(now);
    }

    /// Пока есть непринятые отпускания, повторяет их по таймеру: отчётов геймпада и
    /// событий окон может уже не быть.
    fn retry_release(&mut self, now: Instant) {
        if self.release_at.is_some_and(|at| at <= now) {
            self.release_at = None;
            self.mouse.flush();
        }
        if !self.mouse.pending() {
            self.release_at = None;
        } else if self.release_at.is_none() {
            self.release_at = Some(now + RELEASE_RETRY);
        }
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::Arrived => self.rescan(),
            Event::Removed(key) => {
                self.confirm_power_off(&key);
                let gone: Vec<u32> = self
                    .sources
                    .iter()
                    .filter(|(_, s)| s.device.key() == key)
                    .map(|(&id, _)| id)
                    .collect();
                for id in gone {
                    self.close(id, None);
                }
                self.clear_problems(|failure| failure.key == key);
                self.retries.forget(&Problem::Write(key.clone()));
                self.retries.forget(&Problem::Device(key));
                // возможно, пропало как раз то, ради чего заведён таймер
                if self.retries.next().is_some() {
                    self.rescan();
                }
            }
            Event::Report { source, at, data } => self.report(source, at, &data),
            Event::Closed { source, error } => self.close(source, Some(error)),
            // уведомления остановленного слежения пропускаются
            Event::Mic(_) if self.mic.is_none() => {}
            Event::Mic(Ok(state)) => {
                self.mic_state = Some(state);
                self.changed = true;
            }
            Event::Mic(Err(error)) => log!("Микрофон: {error}."),
            // обрабатываются в `run`
            Event::Stop | Event::Wake => {}
        }
    }

    /// Отпускает клавиши и кнопки мыши. Выключает моторы и триггеры, освобождает
    /// подсветку и гасит индикатор там, где daemon что-то писал.
    pub fn cleanup(&mut self) {
        // первым: запись в геймпад может занять секунды
        self.mouse.release();
        self.foreground = None;
        self.udp = None;
        self.udp_override = None;
        self.dsu.stop();
        self.smart_reload_until = None;
        self.haptics = None;
        self.virtual_ds5.stop();
        self.show_pads();
        self.store.save_live_tuning(None);
        if let Some(pending) = self.power_off.take() {
            let message = "daemon завершается, результат выключения неизвестен";
            // клиент мог уже уйти
            let _ = pending
                .reply
                .send(failure(pending.id, "unavailable", message));
        }
        self.stop_rumble();
        self.rumble.clear();
        let written: Vec<u32> = self
            .sources
            .iter()
            .filter(|(_, s)| s.wrote)
            .map(|(&id, _)| id)
            .collect();
        for id in written {
            let Some(source) = self.sources.get(&id) else {
                continue;
            };
            let mode = self.rumble_modes.get(&source.pad).copied();
            let lit = source.lit;
            let command = OutputCommand {
                // моторы daemon включал только там, где определил способ вибрации
                rumble: mode.map(|_| Rumble::default()),
                rumble_mode: mode.unwrap_or_default(),
                player_leds: Some(0),
                left_trigger: Some(TriggerEffect::Off),
                right_trigger: Some(TriggerEffect::Off),
                mic_led: lit.then_some(MicLed::Off),
                lightbar_reset: Some(LightbarReset::ReleaseLeds),
                ..Default::default()
            };
            if let Err(error) = self.send(id, &command) {
                log!("Эффекты сбросить не удалось: {error}.");
            }
            if let Some(source) = self.sources.get_mut(&id) {
                source.wrote = false;
                source.writer = None;
            }
        }
    }
}

impl Drop for Engine {
    /// Сброс и после паники.
    fn drop(&mut self) {
        self.cleanup();
    }
}
