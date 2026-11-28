//! Логика фоновой работы: уведомление о заряде, прореживание, автозапуск,
//! выключение по Bluetooth (SPEC, «Интерфейсы волны 3»).

use std::collections::HashSet;
use std::time::Duration;

use crate::{bt_crc, Battery, ChargeStatus, PadId};

/// Насколько выше порога должен подняться заряд, чтобы уведомить снова.
const REARM_MARGIN: u8 = 10;
/// Предел длины значения в ключе `Run`, символов.
const AUTOSTART_LIMIT: usize = 260;
const BT_SET_FEATURE_PREFIX: u8 = 0x53;

/// Одно уведомление о низком заряде на разряд.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LowBattery {
    /// Кого уже уведомили.
    notified: HashSet<PadId>,
}

impl LowBattery {
    /// `true`: пора уведомить. `threshold` 0 выключает.
    pub fn update(&mut self, pad: PadId, battery: &Battery, threshold: u8) -> bool {
        let charging = matches!(battery.status, ChargeStatus::Charging | ChargeStatus::Full);
        let recovered = battery
            .percent
            .is_some_and(|p| p > threshold.saturating_add(REARM_MARGIN));
        if charging || recovered {
            self.notified.remove(&pad);
            return false;
        }
        let low = threshold > 0
            && battery.status == ChargeStatus::Discharging
            && battery.percent.is_some_and(|p| p <= threshold);
        low && self.notified.insert(pad)
    }
}

/// Не чаще раза в `interval`. Время монотонное, от вызывающего.
#[derive(Debug, Clone, PartialEq)]
pub struct Throttle {
    interval: Duration,
    last: Option<Duration>,
}

impl Throttle {
    pub fn new(interval: Duration) -> Throttle {
        Throttle {
            interval,
            last: None,
        }
    }

    pub fn ready(&mut self, now: Duration) -> bool {
        let ready = match self.last {
            None => true,
            Some(last) => now.checked_sub(last).is_some_and(|d| d >= self.interval),
        };
        if ready {
            self.last = Some(now);
        }
        ready
    }
}

/// Значение для ключа `Run`: путь в кавычках.
pub fn autostart_command(exe: &str) -> Option<String> {
    let fits = exe.chars().count() <= AUTOSTART_LIMIT - 2;
    (!exe.is_empty() && !exe.contains('"') && fits).then(|| format!("\"{exe}\""))
}

/// Feature-отчёт `0x08`, выключающий геймпад по Bluetooth.
pub fn bt_power_off_report() -> [u8; 47] {
    let mut report = [0; 47];
    report[0] = 0x08;
    report[1] = 0x02;
    let crc = bt_crc(BT_SET_FEATURE_PREFIX, &report[..43]);
    report[43..].copy_from_slice(&crc);
    report
}
