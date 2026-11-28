//! synthetic: заряд и фильтр по docs/SPEC.md.
use padlite_core::ChargeStatus::*;
use padlite_core::{parse_battery, Battery, BatteryFilter, ChargeStatus};
use std::time::Duration;

fn b(status: ChargeStatus, percent: impl Into<Option<u8>>) -> Battery {
    Battery {
        status,
        percent: percent.into(),
    }
}

fn s(secs: u64) -> Duration {
    Duration::from_secs(secs)
}

fn ms(v: u64) -> Duration {
    Duration::from_millis(v)
}

#[test]
fn all_256_status_bytes() {
    for byte in 0u8..=255 {
        let low = byte & 0x0F;
        let level = (low <= 10).then(|| (low * 10 + 5).min(100));
        let expected = match byte >> 4 {
            0x0 => b(Discharging, level),
            0x1 => b(Charging, level),
            0x2 => b(Full, 100),
            0xA | 0xB => b(NotCharging, None),
            0xF => b(Error, None),
            _ => b(Unknown, None),
        };
        assert_eq!(parse_battery(byte), expected, "status0 = {byte:#04x}");
    }
}

#[test]
fn sample_values() {
    assert_eq!(parse_battery(0x00), b(Discharging, 5));
    assert_eq!(parse_battery(0x09), b(Discharging, 95));
    assert_eq!(parse_battery(0x0A), b(Discharging, 100));
    assert_eq!(parse_battery(0x0B), b(Discharging, None));
    assert_eq!(parse_battery(0x1F), b(Charging, None));
}

#[test]
fn first_value_accepted_immediately() {
    for first in [b(Discharging, 5), b(Unknown, None), b(Full, 100)] {
        let mut f = BatteryFilter::default();
        assert_eq!(f.update(first.clone(), s(1000)), first);
    }
}

fn started(value: Battery) -> BatteryFilter {
    let mut f = BatteryFilter::default();
    f.update(value, s(0));
    f
}

#[test]
fn neighbour_step_needs_30_seconds() {
    for next in [75u8, 95] {
        let old = b(Discharging, 85);
        let new = b(Discharging, next);
        let mut f = started(old.clone());
        assert_eq!(f.update(new.clone(), s(100)), old);
        assert_eq!(f.update(new.clone(), s(115)), old);
        assert_eq!(f.update(new.clone(), ms(129_999)), old);
        assert_eq!(f.update(new.clone(), s(130)), new);
        assert_eq!(f.update(new.clone(), s(131)), new);
    }
}

#[test]
fn half_step_near_full_is_a_neighbour() {
    let mut f = started(b(Charging, 95));
    assert_eq!(f.update(b(Charging, 100), s(1)), b(Charging, 95));
    assert_eq!(f.update(b(Charging, 100), s(31)), b(Charging, 100));
}

#[test]
fn flapping_never_changes_value() {
    let old = b(Discharging, 85);
    let mut f = started(old.clone());
    for i in 1..200u64 {
        let input = if i % 2 == 0 {
            old.clone()
        } else {
            b(Discharging, 75)
        };
        assert_eq!(f.update(input, s(i * 20)), old, "шаг {i}");
    }
}

#[test]
fn return_to_old_value_resets_countdown() {
    let old = b(Discharging, 85);
    let new = b(Discharging, 75);
    let mut f = started(old.clone());
    f.update(new.clone(), s(10));
    assert_eq!(f.update(old.clone(), s(35)), old);
    assert_eq!(f.update(new.clone(), s(41)), old);
    assert_eq!(f.update(new.clone(), s(70)), old);
    assert_eq!(f.update(new.clone(), s(71)), new);
}

#[test]
fn other_neighbour_resets_countdown() {
    let old = b(Discharging, 85);
    let mut f = started(old.clone());
    f.update(b(Discharging, 75), s(10));
    assert_eq!(f.update(b(Discharging, 95), s(30)), old);
    assert_eq!(f.update(b(Discharging, 95), s(45)), old);
    assert_eq!(f.update(b(Discharging, 95), s(60)), b(Discharging, 95));
}

#[test]
fn accepted_value_becomes_new_reference() {
    let mut f = started(b(Discharging, 85));
    f.update(b(Discharging, 75), s(10));
    f.update(b(Discharging, 75), s(40));
    assert_eq!(f.update(b(Discharging, 85), s(41)), b(Discharging, 75));
    assert_eq!(f.update(b(Discharging, 65), s(50)), b(Discharging, 75));
    assert_eq!(f.update(b(Discharging, 65), s(80)), b(Discharging, 65));
}

#[test]
fn big_jump_accepted_immediately() {
    // две ступени и больше
    for next in [55u8, 95, 5, 100] {
        let mut f = started(b(Discharging, 75));
        assert_eq!(f.update(b(Discharging, next), s(1)), b(Discharging, next));
    }
}

#[test]
fn status_change_accepted_immediately() {
    for next in [
        b(Charging, 85),
        b(Charging, 75),
        b(Full, 100),
        b(Error, None),
    ] {
        let mut f = started(b(Discharging, 85));
        assert_eq!(f.update(next.clone(), s(1)), next);
    }
}

#[test]
fn status_change_resets_countdown() {
    let mut f = started(b(Discharging, 85));
    f.update(b(Discharging, 75), s(10));
    assert_eq!(f.update(b(Charging, 85), s(20)), b(Charging, 85));
    assert_eq!(f.update(b(Charging, 75), s(45)), b(Charging, 85));
    assert_eq!(f.update(b(Charging, 75), s(75)), b(Charging, 75));
}

#[test]
fn percent_appearing_or_vanishing_accepted_immediately() {
    let mut f = started(b(Discharging, 5));
    assert_eq!(f.update(b(Discharging, None), s(1)), b(Discharging, None));
    assert_eq!(f.update(b(Discharging, 5), s(2)), b(Discharging, 5));
}

#[test]
fn extreme_times_do_not_panic() {
    let mut f = BatteryFilter::default();
    f.update(b(Discharging, 85), Duration::ZERO);
    f.update(b(Discharging, 75), Duration::ZERO);
    assert_eq!(
        f.update(b(Discharging, 75), Duration::MAX),
        b(Discharging, 75)
    );
}
