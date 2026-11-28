//! synthetic: LowBattery, Throttle, автозапуск, выключение по BT (SPEC, «Интерфейсы волны 3»).
//! Не доказывает, что геймпад выключается или что уведомление приходит.
use padlite_core::*;
use std::time::Duration;
use ChargeStatus::*;

const P: PadId = PadId(1);

fn b(status: ChargeStatus, percent: impl Into<Option<u8>>) -> Battery {
    Battery {
        status,
        percent: percent.into(),
    }
}

#[test]
fn low_battery_once_per_discharge() {
    let mut low = LowBattery::default();
    assert!(!low.update(P, &b(Discharging, 35), 20));
    assert!(!low.update(P, &b(Discharging, 25), 20));
    assert!(low.update(P, &b(Discharging, 15), 20));
    // 30 = порог + 10: ещё не взводит
    for p in [15, 5, 15, 25, 30, 15] {
        assert!(!low.update(P, &b(Discharging, p), 20), "{p}");
    }
}

#[test]
fn low_battery_threshold_is_inclusive() {
    assert!(LowBattery::default().update(P, &b(Discharging, 20), 20));
    assert!(!LowBattery::default().update(P, &b(Discharging, 21), 20));
}

#[test]
fn low_battery_rearms() {
    for rearm in [b(Charging, 15), b(Full, 100), b(Discharging, 31)] {
        let mut low = LowBattery::default();
        assert!(low.update(P, &b(Discharging, 15), 20));
        assert!(!low.update(P, &rearm, 20), "{rearm:?}");
        assert!(low.update(P, &b(Discharging, 15), 20), "{rearm:?}");
        assert!(!low.update(P, &b(Discharging, 15), 20), "{rearm:?}");
    }
}

#[test]
fn low_battery_only_when_discharging() {
    let mut low = LowBattery::default();
    for status in [Charging, Full, NotCharging, Error, Unknown] {
        assert!(!low.update(P, &b(status, 5), 20), "{status:?}");
    }
    assert!(low.update(P, &b(Discharging, 5), 20));
}

#[test]
fn low_battery_unknown_percent_changes_nothing() {
    let mut low = LowBattery::default();
    assert!(!low.update(P, &b(Discharging, None), 20));
    assert!(low.update(P, &b(Discharging, 15), 20));
    for status in [Discharging, NotCharging, Error, Unknown] {
        assert!(!low.update(P, &b(status, None), 20), "{status:?}");
        assert!(!low.update(P, &b(Discharging, 15), 20), "{status:?}");
    }
}

#[test]
fn low_battery_zero_threshold_is_off() {
    let mut low = LowBattery::default();
    for p in [100, 15, 5, 0] {
        assert!(!low.update(P, &b(Discharging, p), 0), "{p}");
    }
}

#[test]
fn low_battery_pads_are_independent() {
    let mut low = LowBattery::default();
    assert!(low.update(PadId(1), &b(Discharging, 5), 20));
    assert!(low.update(PadId(2), &b(Discharging, 5), 20));
    assert!(!low.update(PadId(1), &b(Discharging, 5), 20));
    low.update(PadId(2), &b(Charging, 5), 20);
    assert!(!low.update(PadId(1), &b(Discharging, 5), 20));
    assert!(low.update(PadId(2), &b(Discharging, 5), 20));
}

#[test]
fn low_battery_extreme_values_do_not_panic() {
    for threshold in [1, 100, 246, 250, 255] {
        let mut low = LowBattery::default();
        for p in [0, 100, 255] {
            low.update(P, &b(Discharging, p), threshold);
        }
    }
}

#[test]
fn low_battery_from_report_bytes() {
    let mut low = LowBattery::default();
    let hits: Vec<bool> = [0x03u8, 0x02, 0x01, 0x0F, 0x01, 0x11, 0x01]
        .iter()
        .map(|&s| low.update(P, &parse_battery(s), 20))
        .collect();
    // 35, 25, 15, неизвестно, 15, зарядка, 15
    assert_eq!(hits, [false, false, true, false, false, false, true]);
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[test]
fn throttle_interval() {
    let mut t = Throttle::new(ms(100));
    assert!(t.ready(ms(5000)));
    assert!(!t.ready(ms(5000)));
    assert!(!t.ready(ms(5099)));
    // отказы не сдвигают отсчёт
    assert!(t.ready(ms(5100)));
    assert!(!t.ready(ms(5199)));
    assert!(t.ready(ms(9000)));
    // после паузы нет накопленных разрешений
    assert!(!t.ready(ms(9001)));
}

#[test]
fn throttle_first_at_zero_and_odd_inputs() {
    assert!(Throttle::new(ms(100)).ready(Duration::ZERO));
    let mut zero = Throttle::new(Duration::ZERO);
    assert!(zero.ready(ms(1)));
    assert!(zero.ready(ms(1)));
    assert!(zero.ready(ms(2)));
    let mut huge = Throttle::new(Duration::MAX);
    assert!(huge.ready(ms(1)));
    assert!(!huge.ready(ms(u64::MAX)));
    // время назад: без паники и без разрешения
    let mut t = Throttle::new(ms(10));
    assert!(t.ready(ms(100)));
    assert!(!t.ready(ms(50)));
}

#[test]
fn throttle_input_stream_at_most_60_per_second() {
    let interval = Duration::from_micros(16_667);
    let mut t = Throttle::new(interval);
    let mut last: Option<Duration> = None;
    let mut count = 0;
    for i in 0..1000u64 {
        let now = ms(i);
        if t.ready(now) {
            if let Some(l) = last {
                assert!(now - l >= interval);
            }
            last = Some(now);
            count += 1;
        }
    }
    assert!((50..=60).contains(&count), "{count}");
}

#[test]
fn autostart_quotes_path() {
    assert_eq!(
        autostart_command(r"C:\Program Files\PadLite\padlite-daemon.exe").as_deref(),
        Some(r#""C:\Program Files\PadLite\padlite-daemon.exe""#)
    );
}

#[test]
fn autostart_rejects() {
    for s in [
        "",
        "\"",
        r#""C:\a.exe""#,
        r#"C:\a".exe"#,
        r#"C:\a.exe" --x"#,
    ] {
        assert_eq!(autostart_command(s), None, "{s:?}");
    }
}

#[test]
fn autostart_length_limit_is_in_characters() {
    // 258 + две кавычки = 260
    let ok = "a".repeat(258);
    assert_eq!(autostart_command(&ok), Some(format!("\"{ok}\"")));
    assert_eq!(autostart_command(&"a".repeat(259)), None);
    assert_eq!(autostart_command(&"a".repeat(100_000)), None);
    let cyrillic = "я".repeat(258);
    assert_eq!(
        autostart_command(&cyrillic),
        Some(format!("\"{cyrillic}\""))
    );
    assert_eq!(autostart_command(&"я".repeat(259)), None);
}

/// CRC-32 (IEEE) по битам: независимо от crc32fast.
fn crc32(data: impl IntoIterator<Item = u8>) -> u32 {
    !data.into_iter().fold(!0u32, |crc, byte| {
        (0..8).fold(crc ^ u32::from(byte), |c, _| {
            (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg())
        })
    })
}

#[test]
fn bt_power_off_bytes_and_crc() {
    assert_eq!(crc32(*b"123456789"), 0xCBF4_3926);
    let r = bt_power_off_report();
    assert_eq!(r[..2], [0x08, 0x02]);
    assert!(r[2..43].iter().all(|&x| x == 0));
    let crc = crc32(std::iter::once(0x53).chain(r[..43].iter().copied()));
    assert_eq!(r[43..47], crc.to_le_bytes());
}
