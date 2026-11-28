//! Отбор отчётов в потоке чтения. Геймпад шлёт сотни отчётов в секунду, а главному
//! потоку нужны только изменения. Здесь нет выделений памяти на каждый отчёт.

use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use padlite_core::{parse_input, Battery, BatteryFilter, Bus, InputState, ReportKind, Throttle};

/// Ввод для подписчиков не чаще 60 раз в секунду.
pub const INPUT_INTERVAL: Duration = Duration::from_micros(16_667);
/// Окно измерения реальной частоты опроса геймпада (Гц).
const HZ_WINDOW: Duration = Duration::from_millis(500);

/// Сглаженный заряд соединения: пишет поток чтения, читает главный.
pub type SharedBattery = Arc<Mutex<Option<Battery>>>;
/// Измеренная частота входящих отчётов (Гц; `0` = ещё не измерена).
pub type SharedHz = Arc<AtomicU16>;

pub fn read_battery(battery: &SharedBattery) -> Option<Battery> {
    battery
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

pub struct Monitor {
    bus: Bus,
    started: Instant,
    kind: Option<ReportKind>,
    mic_down: bool,
    filter: BatteryFilter,
    shown: Option<Battery>,
    shared: SharedBattery,
    shared_hz: SharedHz,
    hz_window_start: Option<Instant>,
    hz_count: u32,
    input_wanted: Arc<AtomicBool>,
    throttle: Throttle,
}

impl Monitor {
    pub fn new(
        bus: Bus,
        shared: SharedBattery,
        shared_hz: SharedHz,
        input_wanted: Arc<AtomicBool>,
    ) -> Monitor {
        Monitor {
            bus,
            started: Instant::now(),
            kind: None,
            mic_down: false,
            filter: BatteryFilter::default(),
            shown: None,
            shared,
            shared_hz,
            hz_window_start: None,
            hz_count: 0,
            input_wanted,
            throttle: Throttle::new(INPUT_INTERVAL),
        }
    }

    /// `true`: отчёт передать дальше. Первый разобранный, смена режима, кнопка
    /// микрофона, смена заряда, а при подписчиках на ввод ещё и по расписанию.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn keep(&mut self, at: Instant, data: &[u8]) -> bool {
        let Ok(state) = parse_input(data, self.bus) else {
            return false;
        };
        self.keep_state(at, &state)
    }

    /// То же, но принимает уже разобранный [`InputState`] без повторного парсинга.
    pub fn keep_state(&mut self, at: Instant, state: &InputState) -> bool {
        let now = at.saturating_duration_since(self.started);
        let mut keep = self.kind.replace(state.kind) != Some(state.kind);
        // снова простые отчёты (геймпад включён заново): прежний заряд неверен
        if keep && state.kind == ReportKind::BtSimple {
            self.filter = BatteryFilter::default();
            self.shown = None;
            *self.shared.lock().unwrap_or_else(PoisonError::into_inner) = None;
        }
        keep |= std::mem::replace(&mut self.mic_down, state.buttons.mic) != state.buttons.mic;
        if let Some(battery) = state.battery.clone() {
            let battery = Some(self.filter.update(battery, now));
            if battery != self.shown {
                self.shown = battery.clone();
                *self.shared.lock().unwrap_or_else(PoisonError::into_inner) = battery;
                keep = true;
            }
        }
        if self.input_wanted.load(Ordering::Relaxed) {
            match self.hz_window_start {
                None => {
                    self.hz_window_start = Some(at);
                    self.hz_count = 0;
                }
                Some(window_start) => {
                    self.hz_count = self.hz_count.saturating_add(1);
                    let elapsed = at.saturating_duration_since(window_start);
                    if elapsed >= HZ_WINDOW {
                        let hz = ((f64::from(self.hz_count) / elapsed.as_secs_f64()).round() as u32)
                            .min(u32::from(u16::MAX)) as u16;
                        self.shared_hz.store(hz, Ordering::Relaxed);
                        self.hz_window_start = Some(at);
                        self.hz_count = 0;
                    }
                }
            }
            keep |= self.throttle.ready(now);
        } else if self.hz_window_start.is_some() {
            self.hz_window_start = None;
            self.hz_count = 0;
            self.shared_hz.store(0, Ordering::Relaxed);
        }
        keep
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usb(mic: bool, status: u8) -> [u8; 64] {
        let mut report = [0; 64];
        report[0] = 0x01;
        report[8] = 0x08; // крестовина не нажата
        report[10] = if mic { 0x04 } else { 0 };
        report[53] = status;
        report
    }

    /// Отчёт `0x31` с верной CRC32 (префикс `0xA1`).
    fn bt_full(status: u8) -> [u8; 78] {
        let mut report = [0; 78];
        report[0] = 0x31;
        report[54] = status;
        let mut crc = u32::MAX;
        for &byte in [0xA1].iter().chain(&report[..74]) {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
            }
        }
        report[74..].copy_from_slice(&(!crc).to_le_bytes());
        report
    }

    #[test]
    fn simple_reports_forget_battery() {
        let shared = SharedBattery::default();
        let mut monitor = Monitor::new(
            Bus::Bluetooth,
            shared.clone(),
            SharedHz::default(),
            Arc::default(),
        );
        let start = monitor.started;
        let simple = [0x01, 128, 128, 128, 128, 0x08, 0, 0, 0, 0];
        assert!(monitor.keep(start, &bt_full(0x05)));
        assert!(read_battery(&shared).is_some());
        assert!(monitor.keep(start, &simple));
        assert_eq!(read_battery(&shared), None);
        // соседняя ступень после новой сессии принимается без выдержки
        assert!(monitor.keep(start, &bt_full(0x04)));
        assert_eq!(read_battery(&shared).and_then(|b| b.percent), Some(45));
    }

    #[test]
    fn only_changes_pass() {
        let shared = SharedBattery::default();
        let shared_hz = SharedHz::default();
        let wanted = Arc::new(AtomicBool::new(false));
        let mut monitor = Monitor::new(Bus::Usb, shared.clone(), shared_hz.clone(), wanted.clone());
        let start = monitor.started;
        let at = |ms| start + Duration::from_millis(ms);
        assert!(monitor.keep(at(0), &usb(false, 0x05)));
        assert!(!monitor.keep(at(4), &usb(false, 0x05)));
        assert!(monitor.keep(at(8), &usb(true, 0x05)));
        assert!(!monitor.keep(at(12), &usb(true, 0x05)));
        assert!(monitor.keep(at(16), &usb(false, 0x05)));
        assert!(!monitor.keep(at(20), &[0x01, 0]));
        // соседняя ступень заряда проходит только после выдержки
        assert!(!monitor.keep(at(24), &usb(false, 0x04)));
        assert!(monitor.keep(at(31_000), &usb(false, 0x04)));
        assert_eq!(read_battery(&shared).and_then(|b| b.percent), Some(45));
        assert_eq!(shared_hz.load(Ordering::Relaxed), 0);
        wanted.store(true, Ordering::Relaxed);
        let passed = (0..250u64)
            .filter(|i| monitor.keep(at(40_000 + i * 4), &usb(false, 0x04)))
            .count();
        assert!(passed > 30 && passed <= 60, "{passed}");
        // 250 Гц (интервал 4 мс) за секунду должны измериться точно.
        assert_eq!(shared_hz.load(Ordering::Relaxed), 250);
    }
}
