//! InputView (SPEC, «Интерфейсы волны 3»): synthetic и настоящие дампы из fixtures/real/.
//! Synthetic-тесты не доказывают, что работает на геймпаде.
mod common;

use common::*;
use padlite_core::*;
use std::path::PathBuf;

/// Ожидаемые имена: крестовина первой, дальше поля Buttons в порядке объявления.
fn expected_names(b: &Buttons) -> Vec<String> {
    let dpad = match b.dpad {
        Dpad::None => None,
        Dpad::Up => Some("up"),
        Dpad::UpRight => Some("up_right"),
        Dpad::Right => Some("right"),
        Dpad::DownRight => Some("down_right"),
        Dpad::Down => Some("down"),
        Dpad::DownLeft => Some("down_left"),
        Dpad::Left => Some("left"),
        Dpad::UpLeft => Some("up_left"),
    };
    let flags = [
        (b.square, "square"),
        (b.cross, "cross"),
        (b.circle, "circle"),
        (b.triangle, "triangle"),
        (b.l1, "l1"),
        (b.r1, "r1"),
        (b.l2, "l2"),
        (b.r2, "r2"),
        (b.create, "create"),
        (b.options, "options"),
        (b.l3, "l3"),
        (b.r3, "r3"),
        (b.ps, "ps"),
        (b.touchpad, "touchpad"),
        (b.mic, "mic"),
        (b.fn1, "fn1"),
        (b.fn2, "fn2"),
        (b.back_left, "back_left"),
        (b.back_right, "back_right"),
    ];
    dpad.into_iter()
        .chain(flags.into_iter().filter(|f| f.0).map(|f| f.1))
        .map(String::from)
        .collect()
}

fn view(report: &[u8], bus: Bus) -> InputView {
    InputView::new(&parse_input(report, bus).unwrap(), &Calibration::default())
}

#[test]
fn synthetic_usb_idle() {
    let v = view(&usb_report(), Bus::Usb);
    assert_eq!(
        (v.lx, v.ly, v.rx, v.ry, v.l2, v.r2),
        (128, 128, 128, 128, 0, 0)
    );
    assert!(v.buttons.is_empty());
    assert!(v.touch.is_empty());
    assert_eq!(v.gyro, Some([0.0; 3]));
    assert_eq!(v.accel, Some([0.0; 3]));
}

#[test]
fn synthetic_usb_sticks_sensors_touch() {
    let mut r = usb_report();
    r[1..7].copy_from_slice(&[10, 20, 30, 40, 50, 60]);
    // гироскоп 160, -320, 16; акселерометр 8192, -4096, 0
    for (i, w) in [160i16, -320, 16, 8192, -4096, 0].iter().enumerate() {
        r[16 + 2 * i..18 + 2 * i].copy_from_slice(&w.to_le_bytes());
    }
    // первое касание неактивно, второе активно: x=0x234, y=0x156
    r[33..37].copy_from_slice(&[0x80, 0xFF, 0xFF, 0xFF]);
    r[37..41].copy_from_slice(&[0x05, 0x34, 0x62, 0x15]);
    let v = view(&r, Bus::Usb);
    assert_eq!(
        (v.lx, v.ly, v.rx, v.ry, v.l2, v.r2),
        (10, 20, 30, 40, 50, 60)
    );
    assert_eq!(v.gyro, Some([10.0, -20.0, 1.0]));
    assert_eq!(v.accel, Some([1.0, -0.5, 0.0]));
    assert_eq!(v.touch, vec![[0x234, 0x156]]);
    r[33] = 0x01;
    assert_eq!(
        view(&r, Bus::Usb).touch,
        vec![[0xFFF, 0xFFF], [0x234, 0x156]]
    );
}

#[test]
fn synthetic_all_buttons_in_order() {
    let mut r = usb_report();
    r[8] = 0xF1; // крестовина up_right и четыре кнопки
    r[9] = 0xFF;
    r[10] = 0xF7;
    let v = view(&r, Bus::Usb);
    assert_eq!(
        v.buttons,
        [
            "up_right",
            "square",
            "cross",
            "circle",
            "triangle",
            "l1",
            "r1",
            "l2",
            "r2",
            "create",
            "options",
            "l3",
            "r3",
            "ps",
            "touchpad",
            "mic",
            "fn1",
            "fn2",
            "back_left",
            "back_right",
        ]
    );
}

#[test]
fn synthetic_every_dpad_value() {
    let names = [
        "up",
        "up_right",
        "right",
        "down_right",
        "down",
        "down_left",
        "left",
        "up_left",
    ];
    for raw in 0..16u8 {
        let mut r = usb_report();
        r[8] = raw | 0x20; // плюс cross
        let mut expected: Vec<&str> = names.get(usize::from(raw)).copied().into_iter().collect();
        expected.push("cross");
        assert_eq!(view(&r, Bus::Usb).buttons, expected, "{raw}");
    }
}

#[test]
fn synthetic_bt_simple_has_no_sensors() {
    let mut r = bt_simple();
    r[5] = 0x28;
    r[8] = 200;
    let v = view(&r, Bus::Bluetooth);
    assert_eq!(v.l2, 200);
    assert_eq!(v.buttons, ["cross"]);
    assert_eq!((v.gyro, v.accel), (None, None));
    assert!(v.touch.is_empty());
}

#[test]
fn synthetic_bt_full() {
    let mut r = bt_full_unsealed();
    r[2] = 7;
    r[9] = 0x04; // крестовина down
    seal_bt(&mut r);
    let v = view(&r, Bus::Bluetooth);
    assert_eq!(v.lx, 7);
    assert_eq!(v.buttons, ["down"]);
    assert!(v.gyro.is_some() && v.accel.is_some());
}

#[test]
fn synthetic_garbage_states_never_panic() {
    let mut rng = Rng(0xABCD);
    for _ in 0..3000 {
        let mut r = rng.bytes(64);
        r[0] = 0x01;
        let state = parse_input(&r, Bus::Usb).unwrap();
        let v = InputView::new(&state, &Calibration::default());
        assert_eq!(v.buttons, expected_names(&state.buttons));
        let active = state.touch.unwrap().iter().filter(|t| t.active).count();
        assert_eq!(v.touch.len(), active);
        let m = Calibration::default().apply(state.sensors.as_ref().unwrap());
        assert_eq!((v.gyro, v.accel), (Some(m.gyro_dps), Some(m.accel_g)));
    }
}

/// Настоящие дампы неподвижного геймпада. Калибровка берётся из строки `05`.
#[test]
fn real_idle_dumps() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/real");
    for (file, bus) in [("usb-idle.txt", Bus::Usb), ("bt-idle.txt", Bus::Bluetooth)] {
        let text = std::fs::read_to_string(dir.join(file)).expect(file);
        let lines: Vec<(&str, Vec<u8>)> = text
            .lines()
            .filter(|l| !l.starts_with('#') && !l.is_empty())
            .map(|l| {
                let f: Vec<&str> = l.split(' ').collect();
                let bytes = (0..f[3].len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&f[3][i..i + 2], 16).unwrap())
                    .collect();
                (f[1], bytes)
            })
            .collect();
        let calibration = lines
            .iter()
            .find(|l| l.0 == "05")
            .map(|l| Calibration::from_feature(&l.1, bus).unwrap())
            .unwrap_or_default();
        let mut checked = 0;
        for (_, bytes) in lines.iter().filter(|l| l.0 != "05") {
            let state = parse_input(bytes, bus).unwrap();
            let v = InputView::new(&state, &calibration);
            assert_eq!(v.buttons, expected_names(&state.buttons));
            assert_eq!(
                (v.lx, v.ly, v.rx, v.ry),
                (
                    state.left_stick.x,
                    state.left_stick.y,
                    state.right_stick.x,
                    state.right_stick.y
                )
            );
            let motion = state.sensors.as_ref().map(|s| calibration.apply(s));
            assert_eq!(v.gyro, motion.as_ref().map(|m| m.gyro_dps));
            assert_eq!(v.accel, motion.as_ref().map(|m| m.accel_g));
            let line = ServerMessage::Input {
                v: 1,
                pad: 1,
                input: v,
                hz: None,
            }
            .to_line();
            assert!(line.len() <= MAX_LINE && !line.contains('\n'));
            checked += 1;
        }
        assert!(checked > 0, "{file}");
    }
}
