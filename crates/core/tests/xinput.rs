//! Волна 5А: `to_xinput` и `xinput_rumble` (SPEC, «Интерфейсы волны 5А»).
//! Отчёты synthetic (кроме `real_*`): они не доказывают, что это работает на геймпаде.

mod common;

use common::*;
use padlite_core::*;

fn idle() -> InputState {
    parse_input(&usb_report(), Bus::Usb).unwrap()
}

fn buttons_of(set: impl FnOnce(&mut Buttons), guide: bool) -> u16 {
    let mut s = idle();
    set(&mut s.buttons);
    to_xinput(&s, guide).buttons
}

#[test]
fn nothing_pressed() {
    for guide in [false, true] {
        let g = to_xinput(&idle(), guide);
        assert_eq!((g.buttons, g.left_trigger, g.right_trigger), (0, 0, 0));
    }
}

#[test]
fn dpad_bits() {
    let cases = [
        (Dpad::None, 0x0000),
        (Dpad::Up, 0x0001),
        (Dpad::UpRight, 0x0009),
        (Dpad::Right, 0x0008),
        (Dpad::DownRight, 0x000A),
        (Dpad::Down, 0x0002),
        (Dpad::DownLeft, 0x0006),
        (Dpad::Left, 0x0004),
        (Dpad::UpLeft, 0x0005),
    ];
    for (dpad, bits) in cases {
        assert_eq!(buttons_of(|b| b.dpad = dpad, false), bits, "{dpad:?}");
    }
}

type Press = fn(&mut Buttons);

const MAPPED: [(&str, Press, u16); 10] = [
    ("options", |b| b.options = true, 0x0010),
    ("create", |b| b.create = true, 0x0020),
    ("l3", |b| b.l3 = true, 0x0040),
    ("r3", |b| b.r3 = true, 0x0080),
    ("l1", |b| b.l1 = true, 0x0100),
    ("r1", |b| b.r1 = true, 0x0200),
    ("cross", |b| b.cross = true, 0x1000),
    ("circle", |b| b.circle = true, 0x2000),
    ("square", |b| b.square = true, 0x4000),
    ("triangle", |b| b.triangle = true, 0x8000),
];

#[test]
fn each_button_has_its_own_bit() {
    for (name, press, bit) in MAPPED {
        for guide in [false, true] {
            assert_eq!(buttons_of(press, guide), bit, "{name} guide={guide}");
        }
    }
}

#[test]
fn guide_only_when_asked() {
    assert_eq!(buttons_of(|b| b.ps = true, true), 0x0400);
    assert_eq!(buttons_of(|b| b.ps = true, false), 0);
}

#[test]
fn other_buttons_are_not_passed() {
    let others: [(&str, Press); 7] = [
        ("l2", |b| b.l2 = true),
        ("r2", |b| b.r2 = true),
        ("touchpad", |b| b.touchpad = true),
        ("mic", |b| b.mic = true),
        ("fn", |b| {
            b.fn1 = true;
            b.fn2 = true;
        }),
        ("back_left", |b| b.back_left = true),
        ("back_right", |b| b.back_right = true),
    ];
    for (name, press) in others {
        assert_eq!(buttons_of(press, true), 0, "{name}");
    }
}

#[test]
fn everything_pressed() {
    let mut s = idle();
    for (_, press, _) in MAPPED {
        press(&mut s.buttons);
    }
    s.buttons.dpad = Dpad::DownLeft;
    s.buttons.ps = true;
    s.buttons.touchpad = true;
    s.buttons.mic = true;
    assert_eq!(to_xinput(&s, true).buttons, 0xF7F6);
    assert_eq!(to_xinput(&s, false).buttons, 0xF3F6);
}

#[test]
fn triggers_pass_through() {
    let mut s = idle();
    for v in 0..=255u8 {
        s.l2 = v;
        s.r2 = 255 - v;
        let g = to_xinput(&s, false);
        assert_eq!((g.left_trigger, g.right_trigger), (v, 255 - v));
        assert_eq!(g.buttons, 0);
    }
}

#[test]
fn stick_edges_and_center() {
    let cases: [(u8, i16, i16); 5] = [
        (0, -32768, 32767),
        (1, -32511, 32510),
        (127, -129, 128),
        (128, 128, -129),
        (255, 32767, -32768),
    ];
    let mut s = idle();
    for (v, x, y) in cases {
        s.left_stick = Stick { x: v, y: v };
        s.right_stick = Stick { x: v, y: v };
        let g = to_xinput(&s, false);
        assert_eq!((g.lx, g.ly, g.rx, g.ry), (x, y, x, y), "v={v}");
    }
}

#[test]
fn stick_all_values_and_axes_not_swapped() {
    let x = |v: u8| (i32::from(v) * 257 - 32768) as i16;
    let y = |v: u8| (32767 - i32::from(v) * 257) as i16;
    let mut s = idle();
    for v in 0..=255u8 {
        let w = v.wrapping_add(64);
        let z = v.wrapping_add(128);
        let q = v.wrapping_add(192);
        s.left_stick = Stick { x: v, y: w };
        s.right_stick = Stick { x: z, y: q };
        let g = to_xinput(&s, false);
        assert_eq!((g.lx, g.ly, g.rx, g.ry), (x(v), y(w), x(z), y(q)), "v={v}");
    }
}

#[test]
fn from_usb_and_both_bluetooth_reports() {
    // synthetic: левый стик вверх-влево, L2, крест
    let mut usb = usb_report();
    usb[1] = 0;
    usb[2] = 0;
    usb[5] = 200;
    usb[8] = 0x28;
    let mut full = bt_full_unsealed();
    full[2] = 0;
    full[3] = 0;
    full[6] = 200;
    full[9] = 0x28;
    seal_bt(&mut full);
    let mut simple = bt_simple();
    simple[1] = 0;
    simple[2] = 0;
    simple[5] = 0x28;
    simple[8] = 200;
    for (r, bus) in [
        (usb, Bus::Usb),
        (full, Bus::Bluetooth),
        (simple, Bus::Bluetooth),
    ] {
        let g = to_xinput(&parse_input(&r, bus).unwrap(), false);
        assert_eq!(g.buttons, 0x1000);
        assert_eq!((g.left_trigger, g.lx, g.ly), (200, -32768, 32767));
    }
}

#[test]
fn garbage_reports_never_panic() {
    // synthetic мусор и обрезки: всё, что разобралось, переводится без паники
    let mut rng = Rng(0x5A5A_1234);
    let mut converted = 0;
    for i in 0..5000 {
        let len = (rng.next() % 100) as usize;
        let mut r = rng.bytes(len);
        if let Some(first) = r.first_mut() {
            *first = if i % 2 == 0 { 0x01 } else { 0x31 };
        }
        if r.len() >= 78 && r[0] == 0x31 {
            seal_bt(&mut r);
        }
        for bus in [Bus::Usb, Bus::Bluetooth] {
            if let Ok(s) = parse_input(&r, bus) {
                let g = to_xinput(&s, true);
                assert_eq!((g.left_trigger, g.right_trigger), (s.l2, s.r2));
                assert_eq!(g.buttons & 0x0800, 0);
                converted += 1;
            }
        }
    }
    assert!(converted > 0);
}

/// Настоящие дампы покоя из fixtures/real: кнопки отпущены, триггеры 0, стики около центра.
#[test]
fn real_idle_dumps_are_neutral() {
    for (file, bus) in [("usb-idle.txt", Bus::Usb), ("bt-idle.txt", Bus::Bluetooth)] {
        let path = format!("{}/../../fixtures/real/{file}", env!("CARGO_MANIFEST_DIR"));
        let text = std::fs::read_to_string(&path).expect(&path);
        let mut count = 0;
        for line in text.lines() {
            let f: Vec<&str> = line.split(' ').collect();
            if f.len() != 4 || !matches!(f[1], "01" | "31") {
                continue;
            }
            let bytes: Vec<u8> = (0..f[3].len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&f[3][i..i + 2], 16).unwrap())
                .collect();
            let g = to_xinput(&parse_input(&bytes, bus).unwrap(), true);
            assert_eq!(
                (g.buttons, g.left_trigger, g.right_trigger),
                (0, 0, 0),
                "{file}: {line}"
            );
            for v in [g.lx, g.ly, g.rx, g.ry] {
                assert!(v.unsigned_abs() < 5000, "{file}: стик {v}");
            }
            count += 1;
        }
        assert!(count > 100, "{file}: мало отчётов");
    }
}

#[test]
fn rumble_takes_high_byte() {
    let cases: [(u16, u8); 6] = [
        (0, 0),
        (0x00FF, 0),
        (0x0100, 1),
        (0x7FFF, 127),
        (0x8000, 128),
        (0xFFFF, 255),
    ];
    for (low, left) in cases {
        for (high, right) in cases {
            assert_eq!(xinput_rumble(low, high), Rumble { left, right });
        }
    }
}
