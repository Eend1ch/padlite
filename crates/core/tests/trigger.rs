//! synthetic: эталонные байты триггеров посчитаны вручную по docs/protocol.md §5 и
//! docs/SPEC.md. Они не доказывают, что эффекты работают на геймпаде.

use padlite_core::TriggerEffect as T;
use padlite_core::{TriggerError, TRIGGER_PRESETS};

const OFF: [u8; 11] = [0x05, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

/// p0 и параметры p1.., остальное нули.
fn bytes(head: &[u8]) -> [u8; 11] {
    let mut r = [0u8; 11];
    r[..head.len()].copy_from_slice(head);
    r
}

#[track_caller]
fn enc(effect: T, head: &[u8]) {
    assert_eq!(effect.encode(), Ok(bytes(head)), "{effect:?}");
}

fn fb(position: u8, strength: u8) -> T {
    T::Feedback { position, strength }
}

fn weapon(start: u8, end: u8, strength: u8) -> T {
    T::Weapon {
        start,
        end,
        strength,
    }
}

fn vib(position: u8, amplitude: u8, frequency: u8) -> T {
    T::Vibration {
        position,
        amplitude,
        frequency,
    }
}

fn mfb(zones: [u8; 10]) -> T {
    T::MultiFeedback { zones }
}

fn mvib(zones: [u8; 10], frequency: u8) -> T {
    T::MultiVibration { zones, frequency }
}

fn bow(start: u8, end: u8, strength: u8, snap: u8) -> T {
    T::Bow {
        start,
        end,
        strength,
        snap,
    }
}

fn gallop(start: u8, end: u8, first: u8, second: u8, frequency: u8) -> T {
    T::Galloping {
        start,
        end,
        first,
        second,
        frequency,
    }
}

fn machine(start: u8, end: u8, amp_a: u8, amp_b: u8, frequency: u8, period: u8) -> T {
    T::Machine {
        start,
        end,
        amp_a,
        amp_b,
        frequency,
        period,
    }
}

#[test]
fn off() {
    assert_eq!(T::Off.encode(), Ok(OFF));
}

#[test]
fn feedback_bytes() {
    // сила 8 это 0b111 в каждой из 10 зон: 30 единиц
    enc(fb(0, 8), &[0x21, 0xFF, 0x03, 0xFF, 0xFF, 0xFF, 0x3F]);
    enc(fb(0, 1), &[0x21, 0xFF, 0x03]);
    // значение 2 в битах 15, 18, 21, 24, 27
    enc(fb(5, 3), &[0x21, 0xE0, 0x03, 0x00, 0x00, 0x49, 0x12]);
    enc(fb(9, 1), &[0x21, 0x00, 0x02]);
    enc(fb(9, 8), &[0x21, 0x00, 0x02, 0x00, 0x00, 0x00, 0x38]);
}

#[test]
fn weapon_bytes() {
    enc(weapon(2, 3, 1), &[0x25, 0x0C, 0x00, 0x00]);
    enc(weapon(2, 8, 5), &[0x25, 0x04, 0x01, 0x04]);
    enc(weapon(7, 8, 8), &[0x25, 0x80, 0x01, 0x07]);
}

#[test]
fn vibration_bytes() {
    // 0b011 в каждой зоне = 0x1B6DB6DB
    enc(
        vib(0, 4, 30),
        &[0x26, 0xFF, 0x03, 0xDB, 0xB6, 0x6D, 0x1B, 0, 0, 30],
    );
    enc(
        vib(8, 8, 255),
        &[0x26, 0x00, 0x03, 0x00, 0x00, 0x00, 0x3F, 0, 0, 255],
    );
    enc(vib(9, 1, 1), &[0x26, 0x00, 0x02, 0, 0, 0, 0, 0, 0, 1]);
}

#[test]
fn multi_feedback_bytes() {
    enc(
        mfb([1, 0, 0, 0, 0, 0, 0, 0, 0, 8]),
        &[0x21, 0x01, 0x02, 0x00, 0x00, 0x00, 0x38],
    );
    // 1<<3 | 2<<6 | 4<<12 = 0x4088
    enc(
        mfb([0, 2, 3, 0, 5, 0, 0, 0, 0, 0]),
        &[0x21, 0x16, 0x00, 0x88, 0x40, 0x00, 0x00],
    );
    enc(mfb([1; 10]), &[0x21, 0xFF, 0x03]);
    enc(mfb([8; 10]), &[0x21, 0xFF, 0x03, 0xFF, 0xFF, 0xFF, 0x3F]);
}

#[test]
fn multi_vibration_bytes() {
    // значения 7,6,5,4,3,2,1,0 по 3 бита = 0x053977
    enc(
        mvib([8, 7, 6, 5, 4, 3, 2, 1, 0, 0], 10),
        &[0x26, 0xFF, 0x00, 0x77, 0x39, 0x05, 0x00, 0, 0, 10],
    );
    enc(
        mvib([0, 0, 0, 0, 0, 0, 0, 0, 0, 8], 200),
        &[0x26, 0x00, 0x02, 0, 0, 0, 0x38, 0, 0, 200],
    );
}

#[test]
fn bow_bytes() {
    enc(bow(0, 1, 1, 1), &[0x22, 0x03, 0x00, 0x00]);
    enc(bow(2, 5, 3, 6), &[0x22, 0x24, 0x00, 0x2A]);
    enc(bow(7, 8, 8, 8), &[0x22, 0x80, 0x01, 0x3F]);
}

#[test]
fn galloping_bytes() {
    enc(gallop(0, 1, 0, 1, 1), &[0x23, 0x03, 0x00, 0x01, 1]);
    enc(gallop(1, 6, 2, 5, 20), &[0x23, 0x42, 0x00, 0x15, 20]);
    enc(gallop(8, 9, 6, 7, 255), &[0x23, 0x00, 0x03, 0x37, 255]);
}

#[test]
fn machine_bytes() {
    enc(machine(0, 1, 7, 0, 1, 0), &[0x27, 0x03, 0x00, 0x07, 1, 0]);
    enc(machine(0, 9, 0, 7, 2, 3), &[0x27, 0x01, 0x02, 0x38, 2, 3]);
    enc(machine(2, 7, 3, 5, 40, 9), &[0x27, 0x84, 0x00, 0x2B, 40, 9]);
    enc(
        machine(8, 9, 7, 7, 255, 255),
        &[0x27, 0x00, 0x03, 0x3F, 255, 255],
    );
}

#[test]
fn zero_strength_amplitude_or_frequency_is_off() {
    for e in [
        fb(0, 0),
        fb(9, 0),
        weapon(2, 3, 0),
        weapon(7, 8, 0),
        vib(0, 0, 10),
        vib(0, 8, 0),
        vib(9, 0, 0),
        mfb([0; 10]),
        mvib([0; 10], 10),
        mvib([8; 10], 0),
        mvib([0; 10], 0),
        bow(0, 1, 0, 8),
        // SPEC не называет snap силой явно; принято: snap 0 это тоже выкл
        // (иначе (snap-1) в p3 не определено).
        bow(0, 1, 8, 0),
        bow(0, 1, 0, 0),
        gallop(0, 1, 0, 1, 0),
        machine(0, 1, 0, 0, 10, 10),
        machine(0, 1, 7, 7, 0, 10),
    ] {
        assert_eq!(e.encode(), Ok(OFF), "{e:?}");
        assert_eq!(e.preview(), [0; 10], "{e:?}");
    }
}

/// Диапазон проверяется раньше правила «ноль это выкл».
fn invalid_effects() -> Vec<T> {
    let mut v = vec![
        fb(10, 1),
        fb(10, 0),
        fb(0, 9),
        fb(255, 255),
        weapon(1, 3, 1),
        weapon(0, 1, 0),
        weapon(8, 9, 1),
        weapon(2, 2, 1),
        weapon(5, 4, 1),
        weapon(2, 9, 1),
        weapon(2, 3, 9),
        weapon(255, 0, 0),
        vib(10, 1, 1),
        vib(10, 0, 0),
        vib(0, 9, 1),
        vib(0, 9, 0),
        bow(8, 9, 1, 1),
        bow(3, 3, 1, 1),
        bow(3, 2, 1, 1),
        bow(0, 9, 1, 1),
        bow(0, 1, 9, 1),
        bow(0, 1, 1, 9),
        bow(0, 1, 9, 0),
        bow(255, 255, 0, 0),
        gallop(9, 10, 0, 1, 1),
        gallop(1, 1, 0, 1, 1),
        gallop(2, 1, 0, 1, 1),
        gallop(0, 10, 0, 1, 1),
        gallop(0, 1, 7, 7, 1),
        gallop(0, 1, 3, 3, 1),
        gallop(0, 1, 4, 3, 1),
        gallop(0, 1, 0, 8, 1),
        gallop(0, 1, 0, 8, 0),
        gallop(255, 255, 255, 255, 0),
        machine(9, 10, 1, 1, 1, 1),
        machine(1, 1, 1, 1, 1, 1),
        machine(2, 1, 1, 1, 1, 1),
        machine(0, 10, 1, 1, 1, 1),
        machine(0, 1, 8, 0, 1, 1),
        machine(0, 1, 0, 8, 1, 1),
        machine(0, 1, 8, 0, 0, 1),
        machine(255, 255, 0, 0, 0, 0),
    ];
    for i in 0..10 {
        for bad in [9u8, 255] {
            let mut zones = [0u8; 10];
            zones[i] = bad;
            v.push(mfb(zones));
            v.push(mvib(zones, 10));
            v.push(mvib(zones, 0));
        }
    }
    v
}

#[test]
fn out_of_range_is_rejected() {
    for e in invalid_effects() {
        assert_eq!(e.encode(), Err(TriggerError), "{e:?}");
        assert_eq!(e.preview(), [0; 10], "{e:?}");
    }
}

const GRID: [u8; 15] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 127, 128, 255];
const BYTES: [u8; 6] = [0, 1, 0xFC, 0xFD, 0xFE, 0xFF];

/// `valid`: значения в диапазоне по SPEC.
#[track_caller]
fn probe(e: T, valid: bool) {
    match e.encode() {
        Ok(r) => {
            assert!(valid, "должно быть отклонено: {e:?}");
            // 0xFC..0xFE портят состояние триггера; режимы вне таблицы §5 не шлём.
            assert!(
                matches!(r[0], 0x05 | 0x21 | 0x22 | 0x23 | 0x25 | 0x26 | 0x27),
                "p0 {:#04x}: {e:?}",
                r[0]
            );
            assert_eq!(r[10], 0, "{e:?}");
            if r[0] == 0x05 {
                assert_eq!(r, OFF, "{e:?}");
            }
        }
        Err(TriggerError) => assert!(!valid, "должно приниматься: {e:?}"),
    }
    assert!(e.preview().iter().all(|&s| s <= 8), "{e:?}");
}

#[test]
fn ranges_and_p0_over_grid() {
    probe(T::Off, true);
    for a in GRID {
        probe(mfb([a; 10]), a <= 8);
        for f in BYTES {
            probe(mvib([a; 10], f), a <= 8);
        }
        for b in GRID {
            probe(fb(a, b), a <= 9 && b <= 8);
            for c in GRID {
                let w = (2..=7).contains(&a) && b > a && b <= 8 && c <= 8;
                probe(weapon(a, b, c), w);
                probe(vib(a, b, c), a <= 9 && b <= 8);
                for f in BYTES {
                    probe(vib(a, b, f), a <= 9 && b <= 8);
                }
                for d in GRID {
                    let bo = a <= 7 && b > a && b <= 8 && c <= 8 && d <= 8;
                    probe(bow(a, b, c, d), bo);
                    let g = a <= 8 && b > a && b <= 9 && c <= 6 && d > c && d <= 7;
                    let m = a <= 8 && b > a && b <= 9 && c <= 7 && d <= 7;
                    for f in BYTES {
                        probe(gallop(a, b, c, d, f), g);
                        probe(machine(a, b, c, d, f, f), m);
                    }
                }
            }
        }
    }
}

#[test]
fn official_flag() {
    for e in [
        T::Off,
        fb(0, 1),
        weapon(2, 3, 1),
        vib(0, 1, 1),
        mfb([1; 10]),
        mvib([1; 10], 1),
    ] {
        assert!(e.is_official(), "{e:?}");
    }
    for e in [
        bow(0, 1, 1, 1),
        gallop(0, 1, 0, 1, 1),
        machine(0, 1, 1, 1, 1, 1),
    ] {
        assert!(!e.is_official(), "{e:?}");
    }
}

#[test]
fn preview_values() {
    for (e, expected) in [
        (T::Off, [0; 10]),
        (fb(0, 8), [8; 10]),
        (fb(6, 3), [0, 0, 0, 0, 0, 0, 3, 3, 3, 3]),
        (fb(9, 1), [0, 0, 0, 0, 0, 0, 0, 0, 0, 1]),
        (vib(7, 5, 1), [0, 0, 0, 0, 0, 0, 0, 5, 5, 5]),
        (
            mfb([0, 1, 2, 3, 4, 5, 6, 7, 8, 0]),
            [0, 1, 2, 3, 4, 5, 6, 7, 8, 0],
        ),
        (
            mvib([8, 0, 7, 0, 6, 0, 5, 0, 4, 1], 9),
            [8, 0, 7, 0, 6, 0, 5, 0, 4, 1],
        ),
        (weapon(2, 5, 6), [0, 0, 6, 6, 6, 6, 0, 0, 0, 0]),
        (weapon(7, 8, 8), [0, 0, 0, 0, 0, 0, 0, 8, 8, 0]),
        (bow(0, 2, 4, 7), [4, 4, 4, 0, 0, 0, 0, 0, 0, 0]),
        (gallop(1, 9, 0, 1, 5), [0, 8, 0, 0, 0, 0, 0, 0, 0, 8]),
        (machine(3, 6, 2, 5, 1, 0), [0, 0, 0, 5, 5, 5, 5, 0, 0, 0]),
        (machine(3, 4, 7, 0, 1, 0), [0, 0, 0, 7, 7, 0, 0, 0, 0, 0]),
    ] {
        assert_eq!(e.preview(), expected, "{e:?}");
    }
}

const NAMES: [&str; 10] = [
    "off",
    "rigid_wall",
    "soft",
    "hard",
    "weapon",
    "vibration",
    "slope",
    "bow",
    "gallop",
    "machine",
];

#[test]
fn preset_list() {
    assert_eq!(TRIGGER_PRESETS, NAMES);
}

fn preset(name: &str) -> T {
    T::preset(name).unwrap_or_else(|| panic!("нет пресета {name}"))
}

#[test]
fn presets_are_valid_and_not_off() {
    for name in NAMES {
        let e = preset(name);
        let r = e
            .encode()
            .unwrap_or_else(|_| panic!("пресет {name} вне диапазона"));
        if name == "off" {
            assert_eq!(e, T::Off);
        } else {
            assert_ne!(r, OFF, "{name}");
            assert_ne!(e.preview(), [0; 10], "{name}");
        }
    }
}

#[test]
fn presets_have_declared_kind() {
    assert!(matches!(preset("weapon"), T::Weapon { .. }));
    assert!(matches!(preset("vibration"), T::Vibration { .. }));
    assert!(matches!(preset("slope"), T::MultiFeedback { .. }));
    assert!(matches!(preset("bow"), T::Bow { .. }));
    assert!(matches!(preset("gallop"), T::Galloping { .. }));
    assert!(matches!(preset("machine"), T::Machine { .. }));
    match (preset("soft"), preset("hard")) {
        (T::Feedback { strength: soft, .. }, T::Feedback { strength: hard, .. }) => {
            assert!(soft < hard, "soft {soft}, hard {hard}")
        }
        other => panic!("soft и hard должны быть Feedback: {other:?}"),
    }
}

#[test]
fn unknown_preset_is_none() {
    for name in [
        "",
        " ",
        "unknown",
        " off",
        "off ",
        "soft\0",
        "weapon2",
        "multifeedback",
        "жёсткий",
    ] {
        assert_eq!(T::preset(name), None, "{name:?}");
    }
}
