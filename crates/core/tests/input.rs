//! synthetic: разбор входных отчётов на придуманных данных (protocol.md §3).
mod common;

use common::*;
use padlite_core::*;

fn usb(r: &[u8]) -> InputState {
    parse_input(r, Bus::Usb).expect("USB отчёт должен разбираться")
}

fn bt(r: &[u8]) -> InputState {
    parse_input(r, Bus::Bluetooth).expect("BT отчёт должен разбираться")
}

/// Заполняет полный блок (с LX) различимыми значениями.
fn fill_block(b: &mut [u8]) {
    b[0..6].copy_from_slice(&[0x11, 0x22, 0x33, 0x44, 0x55, 0x66]);
    b[6] = 0xFF; // счётчик не должен влиять
    for (i, v) in [0x0102i16, -2, i16::MIN].iter().enumerate() {
        b[15 + 2 * i..17 + 2 * i].copy_from_slice(&v.to_le_bytes());
    }
    for (i, v) in [i16::MAX, -8192, 0x1234].iter().enumerate() {
        b[21 + 2 * i..23 + 2 * i].copy_from_slice(&v.to_le_bytes());
    }
    b[27..31].copy_from_slice(&0xA1B2_C3D4u32.to_le_bytes());
    // касание 1: активно, номер 5, X=0x77F (1919), Y=0x437 (1079)
    b[32..36].copy_from_slice(&[0x05, 0x7F, 0x77, 0x43]);
    // касание 2: нет касания, номер 0x7F
    b[36..40].copy_from_slice(&[0xFF, 0x00, 0x00, 0x00]);
    b[52] = 0x17; // зарядка, 75%
    b[53] = 0xFF;
    b[54] = 0xFF;
}

fn check_full(s: &InputState) {
    assert_eq!(s.left_stick, Stick { x: 0x11, y: 0x22 });
    assert_eq!(s.right_stick, Stick { x: 0x33, y: 0x44 });
    assert_eq!((s.l2, s.r2), (0x55, 0x66));
    assert_eq!(
        s.sensors,
        Some(RawSensors {
            gyro: [0x0102, -2, i16::MIN],
            accel: [i16::MAX, -8192, 0x1234],
            timestamp: 0xA1B2_C3D4,
        })
    );
    let touch = s.touch.as_ref().expect("касания есть в полном отчёте");
    assert_eq!(
        touch[0],
        Touch {
            active: true,
            id: 5,
            x: 1919,
            y: 1079
        }
    );
    assert!(!touch[1].active);
    assert_eq!(touch[1].id, 0x7F);
    assert_eq!(
        s.battery,
        Some(Battery {
            status: ChargeStatus::Charging,
            percent: Some(75)
        })
    );
}

#[test]
fn usb_all_fields() {
    let mut r = usb_report();
    fill_block(&mut r[1..]);
    r[8..12].copy_from_slice(&[0x08, 0, 0, 0]);
    let s = usb(&r);
    assert_eq!(s.kind, ReportKind::Usb);
    assert_eq!(s.buttons, no_buttons());
    check_full(&s);
}

#[test]
fn bt_full_all_fields() {
    let mut r = bt_full_unsealed();
    r[1] = 0xFF; // назначение не подтверждено, на разбор не влияет
    fill_block(&mut r[2..]);
    r[9..13].copy_from_slice(&[0x08, 0, 0, 0]);
    seal_bt(&mut r);
    let s = bt(&r);
    assert_eq!(s.kind, ReportKind::BtFull);
    assert_eq!(s.buttons, no_buttons());
    check_full(&s);
}

#[test]
fn idle_reports() {
    let mut full = bt_full_unsealed();
    seal_bt(&mut full);
    for s in [usb(&usb_report()), bt(&bt_simple()), bt(&full)] {
        assert_eq!(s.left_stick, Stick { x: 0x80, y: 0x80 });
        assert_eq!(s.right_stick, Stick { x: 0x80, y: 0x80 });
        assert_eq!((s.l2, s.r2), (0, 0));
        assert_eq!(s.buttons, no_buttons());
        if let Some(t) = s.touch {
            assert!(!t[0].active && !t[1].active);
        }
    }
}

#[test]
fn bt_simple_all_fields() {
    // порядок отличается от USB: кнопки 5..7, триггеры 8, 9
    let r = [0x01, 0x11, 0x22, 0x33, 0x44, 0x08, 0x00, 0x00, 0x55, 0x66];
    let s = bt(&r);
    assert_eq!(s.kind, ReportKind::BtSimple);
    assert_eq!(s.left_stick, Stick { x: 0x11, y: 0x22 });
    assert_eq!(s.right_stick, Stick { x: 0x33, y: 0x44 });
    assert_eq!((s.l2, s.r2), (0x55, 0x66));
    assert_eq!(s.buttons, no_buttons());
    assert_eq!(s.sensors, None);
    assert_eq!(s.touch, None);
    assert_eq!(s.battery, None);
}

#[test]
fn bt_simple_padded_to_78_stays_simple() {
    let mut r = vec![0xFFu8; 78];
    r[..10].copy_from_slice(&bt_simple());
    let s = bt(&r);
    assert_eq!(s, bt(&bt_simple()));
    assert_eq!(s.kind, ReportKind::BtSimple);
    assert_eq!((s.sensors, s.touch, s.battery), (None, None, None));
}

#[test]
fn bt_simple_has_no_mic_or_edge_buttons() {
    let mut r = bt_simple();
    r[7] = 0xFC; // всё выше бита тачпада: служебное
    assert_eq!(bt(&r).buttons, no_buttons());
}

type Set = fn(&mut Buttons);

/// (байт кнопок 0..2, бит, ожидаемое поле)
const BITS: [(usize, u8, Set); 19] = [
    (0, 4, |b| b.square = true),
    (0, 5, |b| b.cross = true),
    (0, 6, |b| b.circle = true),
    (0, 7, |b| b.triangle = true),
    (1, 0, |b| b.l1 = true),
    (1, 1, |b| b.r1 = true),
    (1, 2, |b| b.l2 = true),
    (1, 3, |b| b.r2 = true),
    (1, 4, |b| b.create = true),
    (1, 5, |b| b.options = true),
    (1, 6, |b| b.l3 = true),
    (1, 7, |b| b.r3 = true),
    (2, 0, |b| b.ps = true),
    (2, 1, |b| b.touchpad = true),
    (2, 2, |b| b.mic = true),
    (2, 4, |b| b.fn1 = true),
    (2, 5, |b| b.fn2 = true),
    (2, 6, |b| b.back_left = true),
    (2, 7, |b| b.back_right = true),
];

#[test]
fn every_button_usb_and_bt_full() {
    for (byte, bit, set) in BITS {
        let mut expected = no_buttons();
        set(&mut expected);

        let mut r = usb_report();
        r[8 + byte] |= 1 << bit;
        let s = usb(&r);
        assert_eq!(s.buttons, expected, "USB байт {byte} бит {bit}");
        assert_eq!((s.l2, s.r2), (0, 0));

        let mut r = bt_full_unsealed();
        r[9 + byte] |= 1 << bit;
        seal_bt(&mut r);
        assert_eq!(bt(&r).buttons, expected, "BT 0x31 байт {byte} бит {bit}");
    }
}

#[test]
fn every_button_bt_simple() {
    for (byte, bit, set) in BITS {
        // в простом отчёте из третьего байта есть только PS и тачпад
        if byte == 2 && bit > 1 {
            continue;
        }
        let mut expected = no_buttons();
        set(&mut expected);
        let mut r = bt_simple();
        r[5 + byte] |= 1 << bit;
        assert_eq!(bt(&r).buttons, expected, "BT простой байт {byte} бит {bit}");
    }
}

#[test]
fn fourth_button_byte_is_ignored() {
    let mut r = usb_report();
    r[11] = 0xFF;
    assert_eq!(usb(&r).buttons, no_buttons());
}

#[test]
fn dpad_all_values() {
    let table = [
        Dpad::Up,
        Dpad::UpRight,
        Dpad::Right,
        Dpad::DownRight,
        Dpad::Down,
        Dpad::DownLeft,
        Dpad::Left,
        Dpad::UpLeft,
    ];
    for v in 0u8..16 {
        let expected = table.get(usize::from(v)).copied().unwrap_or(Dpad::None);
        // старшие биты (кнопки) на крестовину не влияют
        for high in [0x00u8, 0xF0] {
            let mut r = usb_report();
            r[8] = v | high;
            assert_eq!(usb(&r).buttons.dpad, expected, "USB {v}");

            let mut r = bt_simple();
            r[5] = v | high;
            assert_eq!(bt(&r).buttons.dpad, expected, "BT простой {v}");

            let mut r = bt_full_unsealed();
            r[9] = v | high;
            seal_bt(&mut r);
            assert_eq!(bt(&r).buttons.dpad, expected, "BT 0x31 {v}");
        }
    }
}

#[test]
fn both_touches_decoded_independently() {
    let mut r = usb_report();
    // X = 0x123, Y = 0x456; X = 0xABC, Y = 0xDEF
    r[33..37].copy_from_slice(&[0x01, 0x23, 0x61, 0x45]);
    r[37..41].copy_from_slice(&[0x7E, 0xBC, 0xFA, 0xDE]);
    let t = usb(&r).touch.unwrap();
    assert_eq!(
        t[0],
        Touch {
            active: true,
            id: 1,
            x: 0x123,
            y: 0x456
        }
    );
    assert_eq!(
        t[1],
        Touch {
            active: true,
            id: 0x7E,
            x: 0xABC,
            y: 0xDEF
        }
    );
}

#[test]
fn touch_limits() {
    let mut r = usb_report();
    r[33..37].copy_from_slice(&[0x00, 0x00, 0x00, 0x00]);
    r[37..41].copy_from_slice(&[0x00, 0xFF, 0xFF, 0xFF]);
    let t = usb(&r).touch.unwrap();
    assert_eq!(
        t[0],
        Touch {
            active: true,
            id: 0,
            x: 0,
            y: 0
        }
    );
    assert_eq!(
        t[1],
        Touch {
            active: true,
            id: 0,
            x: 4095,
            y: 4095
        }
    );
}

#[test]
fn battery_taken_from_status0_only() {
    for status0 in [0x00u8, 0x0A, 0x15, 0x20, 0xA3, 0xF0, 0x77] {
        let mut r = usb_report();
        r[53] = status0;
        r[54] = !status0;
        assert_eq!(usb(&r).battery, Some(parse_battery(status0)));

        let mut r = bt_full_unsealed();
        r[54] = status0;
        r[55] = !status0;
        seal_bt(&mut r);
        assert_eq!(bt(&r).battery, Some(parse_battery(status0)));
    }
}

#[test]
fn trailing_bytes_ignored() {
    let mut r = usb_report();
    fill_block(&mut r[1..]);
    let base = usb(&r);
    r.extend_from_slice(&[0xEE; 100]);
    assert_eq!(usb(&r), base);

    let mut r = bt_full_unsealed();
    fill_block(&mut r[2..]);
    seal_bt(&mut r);
    let base = bt(&r);
    r.extend_from_slice(&[0xEE; 100]);
    assert_eq!(bt(&r), base);
}

#[test]
fn empty_input() {
    for bus in [Bus::Usb, Bus::Bluetooth] {
        assert_eq!(parse_input(&[], bus), Err(ParseError::Empty));
    }
}

#[test]
fn truncated_reports() {
    let mut full = bt_full_unsealed();
    seal_bt(&mut full);
    for (report, bus, expected) in [
        (usb_report(), Bus::Usb, 64),
        (bt_simple(), Bus::Bluetooth, 10),
        (full, Bus::Bluetooth, 78),
    ] {
        for got in 1..expected {
            assert_eq!(
                parse_input(&report[..got], bus),
                Err(ParseError::TooShort { expected, got }),
                "{bus:?}, длина {got} из {expected}"
            );
        }
        assert!(parse_input(&report[..expected], bus).is_ok());
    }
}

#[test]
fn unknown_report_ids() {
    for id in 0u8..=255 {
        let mut r = vec![0u8; 100];
        r[0] = id;
        if id != 0x01 {
            assert_eq!(
                parse_input(&r, Bus::Usb),
                Err(ParseError::UnknownReportId(id))
            );
        }
        if id != 0x01 && id != 0x31 {
            assert_eq!(
                parse_input(&r, Bus::Bluetooth),
                Err(ParseError::UnknownReportId(id))
            );
            assert_eq!(
                parse_input(&r[..1], Bus::Bluetooth),
                Err(ParseError::UnknownReportId(id))
            );
        }
    }
}

#[test]
fn bt_report_on_usb_is_rejected() {
    let mut r = bt_full_unsealed();
    seal_bt(&mut r);
    assert_eq!(
        parse_input(&r, Bus::Usb),
        Err(ParseError::UnknownReportId(0x31))
    );
    assert_eq!(
        parse_input(&bt_simple(), Bus::Usb),
        Err(ParseError::TooShort {
            expected: 64,
            got: 10
        })
    );
}

#[test]
fn bt_crc_every_corrupted_bit_rejected() {
    let mut good = bt_full_unsealed();
    fill_block(&mut good[2..]);
    seal_bt(&mut good);
    assert!(parse_input(&good, Bus::Bluetooth).is_ok());
    for i in 1..78 {
        for bit in 0..8 {
            let mut r = good.clone();
            r[i] ^= 1 << bit;
            assert_eq!(
                parse_input(&r, Bus::Bluetooth),
                Err(ParseError::BadCrc),
                "байт {i} бит {bit}"
            );
        }
    }
}

#[test]
fn bt_crc_wrong_prefix_order_or_missing() {
    let base = bt_full_unsealed();
    assert_eq!(parse_input(&base, Bus::Bluetooth), Err(ParseError::BadCrc));

    for prefix in [PREFIX_OUTPUT, PREFIX_FEATURE] {
        let mut r = base.clone();
        seal(&mut r, prefix, 74);
        assert_eq!(parse_input(&r, Bus::Bluetooth), Err(ParseError::BadCrc));
    }

    let mut r = base.clone();
    seal_bt(&mut r);
    r[74..78].reverse(); // big-endian
    assert_eq!(parse_input(&r, Bus::Bluetooth), Err(ParseError::BadCrc));
}

#[test]
fn crc_helper_matches_ieee_check_value() {
    // стандартное контрольное значение CRC-32/IEEE для "123456789"
    assert_eq!(crc(b'1', b"23456789"), 0xCBF4_3926);
}
