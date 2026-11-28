//! Заряд (protocol.md §3) и подавление скачков между соседними ступенями.

use std::time::Duration;

#[derive(Debug, Clone, PartialEq)]
pub struct Battery {
    pub status: ChargeStatus,
    pub percent: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChargeStatus {
    Discharging,
    Charging,
    Full,
    NotCharging,
    Error,
    Unknown,
}

pub fn parse_battery(status0: u8) -> Battery {
    let level = status0 & 0x0F;
    let percent = (level <= 10).then(|| (level * 10 + 5).min(100));
    let (status, percent) = match status0 >> 4 {
        0x0 => (ChargeStatus::Discharging, percent),
        0x1 => (ChargeStatus::Charging, percent),
        0x2 => (ChargeStatus::Full, Some(100)),
        0xA | 0xB => (ChargeStatus::NotCharging, None),
        0xF => (ChargeStatus::Error, None),
        _ => (ChargeStatus::Unknown, None),
    };
    Battery { status, percent }
}

const STEP: u8 = 10;
const HOLD: Duration = Duration::from_secs(30);

/// Соседняя ступень принимается, только если держится без перерывов `HOLD`.
#[derive(Default)]
pub struct BatteryFilter {
    shown: Option<Battery>,
    /// Новое значение и время, с которого оно держится.
    pending: Option<(Battery, Duration)>,
}

impl BatteryFilter {
    /// `now` монотонное, отсчитывается вызывающим.
    pub fn update(&mut self, b: Battery, now: Duration) -> Battery {
        if let Some(old) = self.shown.as_ref().filter(|old| is_neighbour(old, &b)) {
            let since = match &self.pending {
                Some((value, since)) if *value == b => *since,
                _ => now,
            };
            if now.saturating_sub(since) < HOLD {
                let old = old.clone();
                self.pending = Some((b, since));
                return old;
            }
        }
        self.pending = None;
        self.shown = Some(b.clone());
        b
    }
}

fn is_neighbour(old: &Battery, new: &Battery) -> bool {
    match (old.percent, new.percent) {
        (Some(a), Some(b)) => old.status == new.status && a != b && a.abs_diff(b) <= STEP,
        _ => false,
    }
}
