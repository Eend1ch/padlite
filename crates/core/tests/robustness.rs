//! synthetic: мусорные входы. Требование: паник нет, результат предсказуем.
mod common;

use common::*;
use padlite_core::*;
use std::time::Duration;

fn exercise(r: &[u8]) {
    let secrets = [Mac::new([1, 2, 3, 4, 5, 6]).unwrap()];
    for bus in [Bus::Usb, Bus::Bluetooth] {
        let parsed = parse_input(r, bus);
        if r.is_empty() {
            assert_eq!(parsed, Err(ParseError::Empty));
        }
        let _ = Calibration::from_feature(r, bus);
        let _ = dump_line(Duration::from_secs(1), r, bus, &secrets);
        let _ = dump_line(Duration::from_secs(1), r, bus, &[]);
    }
    let _ = Mac::from_pairing_report(r);
    let _ = Mac::from_serial(&String::from_utf8_lossy(r));
}

#[test]
fn every_length_with_every_known_id() {
    for len in 0..=130 {
        for fill in [0x00u8, 0x08, 0x80, 0xFF] {
            let mut r = vec![fill; len];
            exercise(&r);
            for id in [0x01u8, 0x05, 0x09, 0x31] {
                if len > 0 {
                    r[0] = id;
                    exercise(&r);
                }
            }
        }
    }
}

#[test]
fn random_bytes() {
    let mut rng = Rng(0x1234_5678_9ABC_DEF0);
    for _ in 0..20_000 {
        let len = (rng.next() % 150) as usize;
        let mut r = rng.bytes(len);
        if len > 0 && !rng.next().is_multiple_of(4) {
            r[0] = [0x01u8, 0x05, 0x09, 0x31][(rng.next() % 4) as usize];
        }
        exercise(&r);
    }
}

#[test]
fn random_content_with_valid_length_and_crc_parses() {
    let mut rng = Rng(0x0DDB_A115);
    for _ in 0..5000 {
        let mut r = rng.bytes(64);
        r[0] = 0x01;
        assert!(parse_input(&r, Bus::Usb).is_ok());
        assert!(parse_input(&r, Bus::Bluetooth).is_ok());

        let mut r = rng.bytes(78);
        r[0] = 0x31;
        seal_bt(&mut r);
        assert!(parse_input(&r, Bus::Bluetooth).is_ok());
    }
}

#[test]
fn huge_input() {
    for id in [0x01u8, 0x05, 0x31, 0xFF] {
        let mut r = vec![0xA5u8; 65_536];
        r[0] = id;
        exercise(&r);
    }
}
