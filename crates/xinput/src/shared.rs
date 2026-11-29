//! Состояние между потоком игры и потоком устройства. Замок берётся ненадолго,
//! ввода-вывода под ним нет.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use padlite_core::{
    to_xinput_tuned, xinput_rumble, Battery, Bus, Calibration, ControllerTuning, GyroFilter,
    InputState, PadId, ReportKind, Rumble, RumbleMode, XGamepad,
};
use padlite_device::Events;

/// Номеров геймпадов в XInput.
pub const USERS: u32 = 4;
/// Без вызовов XInput дольше этого вибрация выключается.
pub const IDLE: Duration = Duration::from_secs(5);
const GUIDE: u16 = 0x0400;

/// Открытое соединение: то, что нужно игре и записи вибрации.
pub struct Link {
    pub bus: Bus,
    /// Последнее состояние, вместе с Guide. До первого отчёта нейтральное.
    pub gamepad: XGamepad,
    pub battery: Option<Battery>,
    pub reading: bool,
    pub full_seen: bool,
    /// Снова пошли простые отчёты: записанного прежде в геймпаде нет.
    pub restarted: bool,
    /// Способ вибрации; `None`, пока не выяснен.
    pub mode: Option<RumbleMode>,
}

impl Link {
    pub fn new(bus: Bus) -> Link {
        Link {
            bus,
            gamepad: XGamepad::default(),
            battery: None,
            reading: false,
            full_seen: false,
            restarted: false,
            mode: None,
        }
    }
}

/// Кому принадлежит номер.
#[derive(Debug, PartialEq, Eq)]
pub enum Route {
    /// DualSense и его активное соединение.
    Ours(PadId, u32),
    /// Системная XInput с этим номером.
    System(u32),
}

#[derive(Default)]
pub struct Shared {
    /// DualSense по порядку номеров: геймпад и его активное соединение.
    pub slots: Vec<(PadId, u32)>,
    pub links: BTreeMap<u32, Link>,
    /// Что просит игра, по номеру геймпада (`PadId`).
    pub rumble: BTreeMap<u32, Rumble>,
    /// Номера системной XInput, на которых игра оставила вибрацию.
    pub system_rumble: [bool; USERS as usize],
    /// `XInputEnable(false)`.
    pub disabled: bool,
    pub last_call: Option<Instant>,
    /// Состояние, отданное по номеру в прошлый раз, и номер пакета.
    packets: [(XGamepad, u32); USERS as usize],
    /// Первый поиск закончен.
    pub scanned: bool,
    pub events: Option<Events>,
    /// Поток устройства уже разбужен и ещё не посмотрел на изменения.
    pub woken: bool,
    /// Живой тюнинг стиков и гироскопа из `%APPDATA%\PadLite\live_tuning.json`.
    tuning: Option<ControllerTuning>,
    tuning_checked: Option<Instant>,
    tuning_mtime: Option<SystemTime>,
    gyro_filter: GyroFilter,
}

pub static SHARED: Mutex<Shared> = Mutex::new(Shared::new());
pub static SCANNED: Condvar = Condvar::new();

pub fn lock() -> MutexGuard<'static, Shared> {
    SHARED.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    const fn new() -> Shared {
        Shared {
            slots: Vec::new(),
            links: BTreeMap::new(),
            rumble: BTreeMap::new(),
            system_rumble: [false; USERS as usize],
            disabled: false,
            last_call: None,
            packets: [(
                XGamepad {
                    buttons: 0,
                    left_trigger: 0,
                    right_trigger: 0,
                    lx: 0,
                    ly: 0,
                    rx: 0,
                    ry: 0,
                },
                0,
            ); USERS as usize],
            scanned: false,
            events: None,
            woken: false,
            tuning: None,
            tuning_checked: None,
            tuning_mtime: None,
            gyro_filter: GyroFilter::new(),
        }
    }

    fn refresh_tuning(&mut self) {
        let now = Instant::now();
        if self
            .tuning_checked
            .is_some_and(|at| now.saturating_duration_since(at) < Duration::from_millis(500))
        {
            return;
        }
        self.tuning_checked = Some(now);
        let Some(dir) = std::env::var_os("APPDATA").filter(|d| !d.is_empty()) else {
            return;
        };
        let path = PathBuf::from(dir).join("PadLite").join("live_tuning.json");
        let Ok(meta) = std::fs::metadata(&path) else {
            if self.tuning.is_some() {
                self.tuning = None;
                self.tuning_mtime = None;
                self.gyro_filter.reset();
            }
            return;
        };
        let mtime = meta.modified().ok();
        if mtime.is_some() && mtime == self.tuning_mtime {
            return;
        }
        self.tuning_mtime = mtime;
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Ok(parsed) = ControllerTuning::from_json(&text) {
                self.tuning = Some(parsed);
                self.gyro_filter.reset();
            }
        }
    }

    /// DualSense занимают номера с нуля, остальные достаются системной XInput.
    /// `user` меньше [`USERS`].
    pub fn route(&self, user: u32) -> Route {
        match self.slots.get(user as usize) {
            Some(&(pad, source)) => Route::Ours(pad, source),
            None => Route::System(user - self.slots.len() as u32),
        }
    }

    /// Номер пакета и состояние для номера `user`, занятого соединением `source`.
    pub fn state(&mut self, user: u32, source: u32, guide: bool) -> (u32, XGamepad) {
        let now = match self.links.get(&source) {
            Some(link) if !self.disabled => link.gamepad,
            _ => XGamepad::default(),
        };
        let (last, number) = &mut self.packets[user as usize];
        if *last != now {
            *last = now;
            *number = number.wrapping_add(1);
        }
        let mut out = now;
        if !guide {
            out.buttons &= !GUIDE;
        }
        (*number, out)
    }

    /// Новый порядок номеров. Вибрация выключается у всех, чей номер изменился:
    /// игра обращается по номеру и до прежнего геймпада может уже не дотянуться.
    /// Возвращает номера системной XInput, на которых вибрацию надо выключить.
    pub fn renumber(&mut self, slots: Vec<(PadId, u32)>) -> Vec<u32> {
        let number = |slots: &[(PadId, u32)], id: u32| slots.iter().position(|s| s.0 .0 == id);
        let old = &self.slots;
        self.rumble
            .retain(|&id, _| number(old, id) == number(&slots, id));
        // номера системных геймпадов сдвигаются вместе с числом DualSense
        let shifted = old.len().min(USERS as usize) != slots.len().min(USERS as usize);
        self.slots = slots;
        if !shifted {
            return Vec::new();
        }
        let system = std::mem::take(&mut self.system_rumble);
        (0..USERS).filter(|&i| system[i as usize]).collect()
    }

    /// `true`: что-то изменилось и поток устройства надо разбудить.
    pub fn set_rumble(&mut self, pad: PadId, low: u16, high: u16) -> bool {
        let wanted = xinput_rumble(low, high);
        let old = self.rumble.insert(pad.0, wanted.clone());
        old.unwrap_or_default() != wanted
    }

    /// Принимает отчёт. `true`: изменился режим соединения, поток устройства надо
    /// разбудить.
    pub fn report(&mut self, source: u32, state: &InputState) -> bool {
        self.refresh_tuning();
        let gyro_right = match self.tuning.as_ref() {
            Some(t) => self
                .gyro_filter
                .update_stick(&t.gyro, state, &Calibration::default()),
            None => (0.0, 0.0),
        };
        let gamepad = to_xinput_tuned(state, true, self.tuning.as_ref(), gyro_right);
        let Some(link) = self.links.get_mut(&source) else {
            return false;
        };
        let full = state.kind == ReportKind::BtFull;
        let changed = !link.reading || link.full_seen != full;
        if link.full_seen && !full {
            link.restarted = true;
        }
        link.reading = true;
        link.full_seen = full;
        link.gamepad = gamepad;
        link.battery.clone_from(&state.battery);
        changed
    }

    /// Что должно крутиться на соединении `source` геймпада `pad`.
    pub fn motors(&self, pad: PadId, source: u32) -> Rumble {
        let active = self.slots.contains(&(pad, source));
        match self.rumble.get(&pad.0) {
            Some(rumble) if active && !self.disabled => rumble.clone(),
            _ => Rumble::default(),
        }
    }

    /// Когда выключать вибрацию, если вызовов больше не будет.
    pub fn idle_at(&self) -> Option<Instant> {
        let wanted = self.rumble.values().any(|r| *r != Rumble::default());
        self.last_call.filter(|_| wanted).map(|at| at + IDLE)
    }

    /// Получатель, если его нужно разбудить; повторные просьбы склеиваются.
    pub fn waker(&mut self) -> Option<Events> {
        if self.woken {
            return None;
        }
        let events = self.events.clone();
        self.woken = events.is_some();
        events
    }
}

#[cfg(test)]
mod tests {
    use padlite_core::parse_input;

    use super::*;

    /// synthetic отчёт USB: стики в центре, кнопки заданы байтами.
    fn usb(buttons: [u8; 3]) -> InputState {
        let mut r = [0u8; 64];
        r[0] = 0x01;
        r[1..5].fill(128);
        r[8..11].copy_from_slice(&buttons);
        parse_input(&r, Bus::Usb).unwrap()
    }

    fn with_pads(count: u32) -> Shared {
        let mut shared = Shared::new();
        for id in 1..=count {
            shared.slots.push((PadId(id), id));
            shared.links.insert(id, Link::new(Bus::Usb));
        }
        shared
    }

    #[test]
    fn numbers_after_dualsense_go_to_system() {
        let none = with_pads(0);
        assert_eq!(none.route(3), Route::System(3));
        let two = with_pads(2);
        assert_eq!(two.route(1), Route::Ours(PadId(2), 2));
        assert_eq!(two.route(2), Route::System(0));
        assert_eq!(two.route(3), Route::System(1));
        assert_eq!(with_pads(5).route(3), Route::Ours(PadId(4), 4));
    }

    #[test]
    fn packet_number_follows_changes() {
        let mut shared = with_pads(1);
        let first = shared.state(0, 1, false).0;
        assert_eq!(shared.state(0, 1, false).0, first);
        // крест и PS
        assert!(shared.report(1, &usb([0x28, 0, 0x01])));
        assert!(!shared.report(1, &usb([0x28, 0, 0x01])));
        let (pressed, gamepad) = shared.state(0, 1, false);
        assert_ne!(pressed, first);
        assert_eq!(gamepad.buttons, 0x1000);
        assert_eq!(shared.state(0, 1, true).1.buttons, 0x1400);
        shared.disabled = true;
        let (off, gamepad) = shared.state(0, 1, true);
        assert_ne!(off, pressed);
        assert_eq!(gamepad, XGamepad::default());
    }

    #[test]
    fn renumbering_stops_shifted_pads() {
        let mut shared = with_pads(3);
        for id in 1..=3 {
            shared.set_rumble(PadId(id), 0xFFFF, 0);
        }
        shared.system_rumble[0] = true;
        // другое соединение того же геймпада: номера не изменились
        let same = vec![(PadId(1), 7), (PadId(2), 2), (PadId(3), 3)];
        assert!(shared.renumber(same).is_empty());
        assert_eq!(shared.rumble.len(), 3);
        // пропал второй: третий сдвинулся, первый остался
        assert_eq!(shared.renumber(vec![(PadId(1), 7), (PadId(3), 3)]), [0]);
        assert_eq!(shared.rumble.keys().copied().collect::<Vec<_>>(), [1]);
        assert_eq!(shared.system_rumble, [false; 4]);
    }

    #[test]
    fn motors_only_on_active_enabled_connection() {
        let mut shared = with_pads(1);
        assert!(!shared.set_rumble(PadId(1), 0, 0));
        assert_eq!(shared.idle_at(), None);
        assert!(shared.set_rumble(PadId(1), 0xFFFF, 0));
        assert!(!shared.set_rumble(PadId(1), 0xFF00, 0));
        shared.last_call = Some(Instant::now());
        assert!(shared.idle_at().is_some());
        assert_eq!(shared.motors(PadId(1), 1).left, 255);
        assert_eq!(shared.motors(PadId(1), 2), Rumble::default());
        shared.disabled = true;
        assert_eq!(shared.motors(PadId(1), 1), Rumble::default());
    }
}
