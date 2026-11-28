//! synthetic: формат дампа и вычистка MAC. Адреса выдуманы.
mod common;

use common::*;
use padlite_core::*;
use std::time::Duration;

const M: [u8; 6] = [0xA1, 0xB2, 0xC3, 0xD4, 0xE5, 0xF6];
const REV: [u8; 6] = [0xF6, 0xE5, 0xD4, 0xC3, 0xB2, 0xA1];

fn secret() -> Mac {
    Mac::new(M).unwrap()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Разбирает строку и проверяет формат; возвращает (микросекунды, байты).
fn decode(line: &str) -> (u128, Vec<u8>) {
    assert!(
        !line.contains('\n') && !line.contains('\r'),
        "перевод строки"
    );
    let f: Vec<&str> = line.split(' ').collect();
    assert_eq!(f.len(), 4, "четыре поля через один пробел: {line}");
    let data = f[3];
    assert!(
        data.len().is_multiple_of(2)
            && data.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')),
        "hex строчный: {data}"
    );
    let bytes: Vec<u8> = (0..data.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&data[i..i + 2], 16).unwrap())
        .collect();
    assert_eq!(f[1], hex(&bytes[..1]), "поле ID");
    assert_eq!(f[2], bytes.len().to_string(), "поле длины");
    (f[0].parse().unwrap(), bytes)
}

fn dumped(report: &[u8], bus: Bus, secrets: &[Mac]) -> Vec<u8> {
    let line = dump_line(Duration::ZERO, report, bus, secrets).expect("строка дампа");
    decode(&line).1
}

/// Все виды записи MAC, которые не должны остаться.
fn forms(m: [u8; 6]) -> Vec<Vec<u8>> {
    let mut rev = m;
    rev.reverse();
    let mut out = vec![m.to_vec(), rev.to_vec()];
    for order in [m, rev] {
        for sep in ["", ":", "-"] {
            let s = order.map(|b| format!("{b:02x}")).join(sep);
            out.push(s.clone().into_bytes());
            out.push(s.to_uppercase().into_bytes());
        }
    }
    out
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn header() {
    for (bus, model, expected) in [
        (
            Bus::Usb,
            Model::DualSense,
            "# padlite-dump v1 bus=usb model=dualsense",
        ),
        (
            Bus::Bluetooth,
            Model::DualSense,
            "# padlite-dump v1 bus=bt model=dualsense",
        ),
        (
            Bus::Usb,
            Model::DualSenseEdge,
            "# padlite-dump v1 bus=usb model=dualsense-edge",
        ),
        (
            Bus::Bluetooth,
            Model::DualSenseEdge,
            "# padlite-dump v1 bus=bt model=dualsense-edge",
        ),
    ] {
        assert_eq!(dump_header(bus, model), expected);
    }
}

#[test]
fn exact_line_format() {
    assert_eq!(
        dump_line(
            Duration::new(2, 345_678_999),
            &bt_simple(),
            Bus::Bluetooth,
            &[]
        )
        .as_deref(),
        Some("2345678 01 10 01808080800800000000")
    );
    assert_eq!(
        dump_line(Duration::ZERO, &[0x31, 0xAB, 0x0F], Bus::Bluetooth, &[]).as_deref(),
        Some("0 31 3 31ab0f")
    );
}

#[test]
fn only_allowed_report_ids() {
    for id in 0u8..=255 {
        let mut r = vec![0u8; 78];
        r[0] = id;
        for bus in [Bus::Usb, Bus::Bluetooth] {
            // 0x31 по USB спецификацией отдельно не оговорён
            if id == 0x31 && bus == Bus::Usb {
                continue;
            }
            let line = dump_line(Duration::ZERO, &r, bus, &[secret()]);
            let allowed = matches!(id, 0x01 | 0x31 | 0x05);
            assert_eq!(line.is_some(), allowed, "ID {id:#04x} {bus:?}");
        }
    }
}

#[test]
fn sensitive_feature_reports_never_dumped() {
    for id in [0x09u8, 0x80, 0x81, 0x20] {
        let mut r = vec![0u8; 64];
        r[0] = id;
        r[1..7].copy_from_slice(&REV);
        for bus in [Bus::Usb, Bus::Bluetooth] {
            assert_eq!(dump_line(Duration::ZERO, &r, bus, &[]), None);
            assert_eq!(dump_line(Duration::ZERO, &r[..1], bus, &[secret()]), None);
        }
    }
    assert_eq!(dump_line(Duration::ZERO, &[], Bus::Usb, &[]), None);
}

#[test]
fn bytes_unchanged_without_replacements() {
    let mut rng = Rng(0xD00D);
    for (id, len) in [(0x01u8, 64), (0x01, 10), (0x01, 78), (0x31, 78), (0x05, 41)] {
        // CRC намеренно неверный: без замен его трогать нельзя
        let mut r = rng.bytes(len);
        r[0] = id;
        for bus in [Bus::Usb, Bus::Bluetooth] {
            if id == 0x31 && bus == Bus::Usb {
                continue;
            }
            assert_eq!(dumped(&r, bus, &[]), r);
            assert_eq!(dumped(&r, bus, &[secret()]), r);
        }
    }
}

#[test]
fn every_form_is_zeroed_and_rest_kept() {
    for form in forms(M) {
        for offset in [1, 20, 64 - form.len()] {
            let mut r = vec![0x77u8; 64];
            r[0] = 0x01;
            r[offset..offset + form.len()].copy_from_slice(&form);
            let mut expected = r.clone();
            expected[offset..offset + form.len()].fill(0x00);
            assert_eq!(
                dumped(&r, Bus::Usb, &[secret()]),
                expected,
                "форма {:?}, смещение {offset}",
                String::from_utf8_lossy(&form)
            );
        }
    }
}

#[test]
fn mixed_case_ascii_is_zeroed() {
    for text in ["a1B2c3D4e5F6", "f6:E5:d4:C3:b2:A1", "A1-b2-C3-d4-E5-f6"] {
        let mut r = vec![0x77u8; 64];
        r[0] = 0x01;
        r[10..10 + text.len()].copy_from_slice(text.as_bytes());
        let mut expected = r.clone();
        expected[10..10 + text.len()].fill(0);
        assert_eq!(dumped(&r, Bus::Usb, &[secret()]), expected, "{text}");
    }
}

#[test]
fn all_occurrences_of_all_secrets() {
    let other = [0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC];
    let mut r = vec![0x77u8; 200];
    r[0] = 0x01;
    r[1..7].copy_from_slice(&M);
    r[7..13].copy_from_slice(&M);
    r[20..26].copy_from_slice(&REV);
    r[30..36].copy_from_slice(&other);
    r[40..52].copy_from_slice(b"123456789ABC");
    r[60..77].copy_from_slice(b"a1:b2:c3:d4:e5:f6");
    r[194..200].copy_from_slice(&M);
    let out = dumped(&r, Bus::Usb, &[secret(), Mac::new(other).unwrap()]);
    assert_eq!(out.len(), r.len());
    for m in [M, other] {
        for form in forms(m) {
            assert!(!contains(&out, &form));
        }
    }
    let mut expected = r.clone();
    for range in [1..13, 20..26, 30..36, 40..52, 60..77, 194..200] {
        expected[range].fill(0);
    }
    assert_eq!(out, expected);
}

#[test]
fn overlapping_occurrences() {
    let a = Mac::new([1, 2, 3, 4, 5, 6]).unwrap();
    let b = Mac::new([4, 5, 6, 7, 8, 9]).unwrap();
    let mut r = vec![0x77u8; 64];
    r[0] = 0x01;
    r[5..14].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8, 9]);
    let mut expected = r.clone();
    expected[5..14].fill(0);
    for secrets in [[a, b], [b, a]] {
        assert_eq!(dumped(&r, Bus::Usb, &secrets), expected);
    }

    let periodic = Mac::new([0xAA, 0xBB, 0xAA, 0xBB, 0xAA, 0xBB]).unwrap();
    let mut r = vec![0x77u8; 64];
    r[0] = 0x01;
    r[5..13].copy_from_slice(&[0xAA, 0xBB, 0xAA, 0xBB, 0xAA, 0xBB, 0xAA, 0xBB]);
    let mut expected = r.clone();
    expected[5..13].fill(0);
    assert_eq!(dumped(&r, Bus::Usb, &[periodic]), expected);
}

#[test]
fn bt_input_crc_recomputed() {
    for offset in [2, 40, 68] {
        let mut r = bt_full_unsealed();
        r[offset..offset + 6].copy_from_slice(&REV);
        seal_bt(&mut r);
        r.extend_from_slice(&[0x77; 4]); // лишний хвост сохраняется
        let out = dumped(&r, Bus::Bluetooth, &[secret()]);

        let mut expected = r.clone();
        expected[offset..offset + 6].fill(0);
        seal_bt(&mut expected);
        assert_eq!(out, expected, "смещение {offset}");
        assert!(parse_input(&out, Bus::Bluetooth).is_ok());
    }
}

#[test]
fn bt_calibration_crc_recomputed() {
    let mut r = vec![0x11u8; 41];
    r[0] = 0x05;
    r[10..16].copy_from_slice(&M);
    seal(&mut r, PREFIX_FEATURE, 37);
    let out = dumped(&r, Bus::Bluetooth, &[secret()]);
    let mut expected = r.clone();
    expected[10..16].fill(0);
    seal(&mut expected, PREFIX_FEATURE, 37);
    assert_eq!(out, expected);
    assert!(Calibration::from_feature(&out, Bus::Bluetooth).is_ok());
}

#[test]
fn no_crc_written_for_usb_simple_or_short_reports() {
    for (id, len, bus) in [
        (0x01u8, 64, Bus::Usb),
        (0x05, 41, Bus::Usb),
        (0x01, 10, Bus::Bluetooth),
        (0x01, 78, Bus::Bluetooth),
        (0x31, 77, Bus::Bluetooth),
        (0x05, 40, Bus::Bluetooth),
        (0x31, 7, Bus::Bluetooth),
    ] {
        let mut r = vec![0x77u8; len];
        r[0] = id;
        r[1..7].copy_from_slice(&M);
        let mut expected = r.clone();
        expected[1..7].fill(0);
        assert_eq!(
            dumped(&r, bus, &[secret()]),
            expected,
            "{id:#04x} {len} {bus:?}"
        );
    }
}

#[test]
fn partial_mac_is_not_touched() {
    let mut r = vec![0x77u8; 64];
    r[0] = 0x01;
    r[10..15].copy_from_slice(&M[..5]);
    r[59..64].copy_from_slice(&M[..5]);
    assert_eq!(dumped(&r, Bus::Usb, &[secret()]), r);
}

#[test]
fn garbage_with_secrets_never_leaks() {
    let all = forms(M);
    let mut rng = Rng(0xBADC_0FFE);
    for _ in 0..3000 {
        let len = 1 + (rng.next() % 120) as usize;
        let mut r = rng.bytes(len);
        r[0] = [0x01u8, 0x31, 0x05][(rng.next() % 3) as usize];
        let form = &all[(rng.next() as usize) % all.len()];
        if len > form.len() {
            let at = 1 + (rng.next() as usize) % (len - form.len());
            r[at..at + form.len()].copy_from_slice(form);
        }
        for bus in [Bus::Usb, Bus::Bluetooth] {
            if r[0] == 0x31 && bus == Bus::Usb {
                continue;
            }
            let line = dump_line(Duration::MAX, &r, bus, &[secret()]).expect("строка дампа");
            let (us, out) = decode(&line);
            assert_eq!(us, Duration::MAX.as_micros());
            assert_eq!(out.len(), r.len());
            for f in &all {
                assert!(!contains(&out, f));
            }
        }
    }
}
