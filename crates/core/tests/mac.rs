//! synthetic: выдуманные адреса.
use padlite_core::*;

const BYTES: [u8; 6] = [0xA1, 0xB2, 0xC3, 0xD4, 0xE5, 0xF6];

#[test]
fn new_rejects_only_all_zeros() {
    assert!(Mac::new([0; 6]).is_none());
    assert!(Mac::new(BYTES).is_some());
    assert!(Mac::new([0, 0, 0, 0, 0, 1]).is_some());
    assert!(Mac::new([0xFF; 6]).is_some());
}

#[test]
fn equality() {
    assert!(Mac::new(BYTES) == Mac::new(BYTES));
    let mut reversed = BYTES;
    reversed.reverse();
    assert!(Mac::new(BYTES) != Mac::new(reversed));
}

#[test]
fn from_serial_accepted_forms() {
    let expected = Mac::new(BYTES);
    for s in [
        "a1b2c3d4e5f6",
        "A1B2C3D4E5F6",
        "a1B2c3D4e5F6",
        "a1:b2:c3:d4:e5:f6",
        "A1-B2-C3-D4-E5-F6",
    ] {
        let got = Mac::from_serial(s);
        assert!(got.is_some() && got == expected, "форма {s}");
    }
}

#[test]
fn from_serial_rejects_garbage() {
    for s in [
        "",
        ":",
        "::::::::::::",
        "a1b2c3d4e5f",
        "a1b2c3d4e5f6a",
        "a1b2c3d4e5f6a7",
        "a1b2c3d4e5g6",
        "a1 b2 c3 d4 e5 f6",
        "a1.b2.c3.d4.e5.f6",
        "0x1b2c3d4e5f6",
        "+1b2c3d4e5f6",
        "000000000000",
        "00:00:00:00:00:00",
        "абвгде",
        "a1b2c3d4e5é",
        "ａ1b2c3d4e5f6",
        "a1b2c3d4e5f6\0",
    ] {
        assert!(Mac::from_serial(s).is_none(), "принято {s:?}");
    }
    assert!(Mac::from_serial(&"a".repeat(100_000)).is_none());
}

fn pairing(mac_reversed: [u8; 6]) -> Vec<u8> {
    let mut r = vec![0x77u8; 20];
    r[0] = 0x09;
    r[1..7].copy_from_slice(&mac_reversed);
    r
}

#[test]
fn from_pairing_report_reverses_bytes() {
    let got = Mac::from_pairing_report(&pairing([0xF6, 0xE5, 0xD4, 0xC3, 0xB2, 0xA1]));
    assert!(got.is_some() && got == Mac::new(BYTES));
}

#[test]
fn from_pairing_report_rejects_bad_input() {
    let good = pairing(BYTES);
    for len in 0..7 {
        assert!(
            Mac::from_pairing_report(&good[..len]).is_none(),
            "длина {len}"
        );
    }
    let mut wrong = good.clone();
    wrong[0] = 0x05;
    assert!(Mac::from_pairing_report(&wrong).is_none());
    assert!(Mac::from_pairing_report(&pairing([0; 6])).is_none());
}

#[test]
fn debug_does_not_depend_on_value() {
    let a = Mac::new(BYTES).unwrap();
    let b = Mac::new([0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC]).unwrap();
    assert_eq!(format!("{a:?}"), format!("{b:?}"));
    assert_eq!(format!("{a:#?}"), format!("{b:#?}"));
    assert_eq!(format!("{a:x?}"), format!("{b:x?}"));

    let conn = |mac| Connection {
        key: "k".into(),
        model: Model::DualSense,
        bus: Bus::Usb,
        mac: Some(mac),
    };
    assert_eq!(format!("{:?}", conn(a)), format!("{:?}", conn(b)));
    let pad = |mac| Pad {
        id: PadId(1),
        active: conn(mac),
        standby: vec![conn(mac)],
    };
    assert_eq!(format!("{:#?}", pad(a)), format!("{:#?}", pad(b)));
}
