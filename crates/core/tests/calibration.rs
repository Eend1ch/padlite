//! synthetic: калибровка по docs/SPEC.md, feature 0x05.
//! Числа придуманы; порядок пар в настоящем отчёте не подтверждён.
mod common;

use common::*;
use padlite_core::*;

#[derive(Clone)]
struct Cal {
    bias: [i16; 3],
    gyro: [(i16, i16); 3], // (plus, minus)
    speed: (i16, i16),
    accel: [(i16, i16); 3],
}

impl Cal {
    /// Номинал: ровно запасные коэффициенты.
    fn nominal() -> Cal {
        Cal {
            bias: [0; 3],
            gyro: [(8640, -8640); 3],
            speed: (540, 540),
            accel: [(8192, -8192); 3],
        }
    }

    fn report(&self) -> Vec<u8> {
        let mut r = vec![0u8; 41];
        r[0] = 0x05;
        let mut put = |at: usize, v: i16| r[at..at + 2].copy_from_slice(&v.to_le_bytes());
        for i in 0..3 {
            put(1 + 2 * i, self.bias[i]);
            put(7 + 4 * i, self.gyro[i].0);
            put(9 + 4 * i, self.gyro[i].1);
            put(23 + 4 * i, self.accel[i].0);
            put(25 + 4 * i, self.accel[i].1);
        }
        put(19, self.speed.0);
        put(21, self.speed.1);
        r
    }

    fn usb(&self) -> Calibration {
        Calibration::from_feature(&self.report(), Bus::Usb).unwrap()
    }
}

fn raw(gyro: [i16; 3], accel: [i16; 3]) -> RawSensors {
    RawSensors {
        gyro,
        accel,
        timestamp: 0,
    }
}

fn close(actual: [f32; 3], expected: [f32; 3]) {
    for i in 0..3 {
        let tol = 1e-4 * expected[i].abs().max(1.0);
        assert!(
            (actual[i] - expected[i]).abs() <= tol,
            "ось {i}: {actual:?} != {expected:?}"
        );
    }
}

const G: [i16; 3] = [1600, -3200, 160];
const A: [i16; 3] = [8192, -4096, 2048];
const G_DEF: [f32; 3] = [100.0, -200.0, 10.0];
const A_DEF: [f32; 3] = [1.0, -0.5, 0.25];

#[test]
fn default_is_fallback() {
    let m = Calibration::default().apply(&raw(G, A));
    close(m.gyro_dps, G_DEF);
    close(m.accel_g, A_DEF);
}

#[test]
fn nominal_report_equals_fallback() {
    let m = Cal::nominal().usb().apply(&raw(G, A));
    close(m.gyro_dps, G_DEF);
    close(m.accel_g, A_DEF);
}

#[test]
fn per_axis_formula_and_offsets() {
    let c = Cal {
        bias: [10, -20, 30],
        gyro: [(9010, -8990), (7980, -8020), (10030, -9970)],
        speed: (500, 600),
        accel: [(8300, -8100), (7900, -8100), (9000, -9400)],
    };
    let m = c.usb().apply(&raw(G, A));
    let mut gyro = [0f32; 3];
    let mut accel = [0f32; 3];
    for i in 0..3 {
        let (p, n) = (f32::from(c.gyro[i].0), f32::from(c.gyro[i].1));
        let b = f32::from(c.bias[i]);
        // bias из raw не вычитается
        gyro[i] = f32::from(G[i]) * 1100.0 / ((p - b).abs() + (n - b).abs());
        let (p, n) = (f32::from(c.accel[i].0), f32::from(c.accel[i].1));
        let range = p - n;
        accel[i] = (f32::from(A[i]) - (p - range / 2.0)) * 2.0 / range;
    }
    close(m.gyro_dps, gyro);
    close(m.accel_g, accel);
}

#[test]
fn gyro_zero_stays_zero_with_bias() {
    let mut c = Cal::nominal();
    c.bias = [100, -100, 50];
    close(c.usb().apply(&raw([0; 3], [0; 3])).gyro_dps, [0.0; 3]);
}

/// Не номинальная калибровка, чтобы отличать её от запасной.
fn skewed() -> Cal {
    Cal {
        speed: (600, 600),
        accel: [(10000, -10000); 3],
        ..Cal::nominal()
    }
}

const G_SKEW: f32 = 1200.0 / 17280.0;
const A_SKEW: f32 = 2.0 / 20000.0;

fn expect_axes(c: &Cal, bad_gyro: Option<usize>, bad_accel: Option<usize>) {
    let m = c.usb().apply(&raw(G, A));
    let mut gyro = G.map(|v| f32::from(v) * G_SKEW);
    let mut accel = A.map(|v| f32::from(v) * A_SKEW);
    if let Some(i) = bad_gyro {
        gyro[i] = G_DEF[i];
    }
    if let Some(i) = bad_accel {
        accel[i] = A_DEF[i];
    }
    close(m.gyro_dps, gyro);
    close(m.accel_g, accel);
}

#[test]
fn skewed_is_applied() {
    expect_axes(&skewed(), None, None);
}

#[test]
fn zero_divisor_falls_back_per_axis() {
    for i in 0..3 {
        let mut c = skewed();
        c.bias[i] = 7;
        c.gyro[i] = (7, 7);
        expect_axes(&c, Some(i), None);

        let mut c = skewed();
        c.accel[i] = (0, 0);
        expect_axes(&c, None, Some(i));
    }
}

#[test]
fn wild_scale_falls_back_per_axis() {
    for i in 0..3 {
        // гироскоп при speed 600: в 3,3 раза и в 0,3 раза от запасного
        for pair in [(2880, -2880), (32000, -32000)] {
            let mut c = skewed();
            c.gyro[i] = pair;
            expect_axes(&c, Some(i), None);
        }
        // акселерометр: в 1,64 раза и в 0,41 раза
        for pair in [(5000, -5000), (20000, -20000)] {
            let mut c = skewed();
            c.accel[i] = pair;
            expect_axes(&c, None, Some(i));
        }
    }
}

#[test]
fn scale_within_50_percent_is_kept() {
    // гироскоп x1,45 и x0,55
    for (speed, factor) in [(783, 1.45f32), (297, 0.55)] {
        let mut c = Cal::nominal();
        c.speed = (speed, speed);
        close(
            c.usb().apply(&raw(G, A)).gyro_dps,
            G_DEF.map(|v| v * factor),
        );
    }
    // акселерометр x1,45 и x0,55
    for half in [5650i16, 14894] {
        let mut c = Cal::nominal();
        c.accel = [(half, -half); 3];
        let expected = A.map(|v| f32::from(v) / f32::from(half));
        close(c.usb().apply(&raw(G, A)).accel_g, expected);
    }
}

#[test]
fn negative_scale_falls_back() {
    let mut c = skewed();
    c.speed = (-600, -600);
    close(c.usb().apply(&raw(G, A)).gyro_dps, G_DEF);

    let mut c = skewed();
    c.accel[1] = (-10000, 10000);
    expect_axes(&c, None, Some(1));
}

#[test]
fn gyro_bias_limit() {
    for i in 0..3 {
        for sign in [1i16, -1] {
            // |plus - bias| + |minus - bias| остаётся 17280
            let mut c = skewed();
            c.bias[i] = sign * 1024;
            c.gyro[i] = (c.bias[i] + 8640, c.bias[i] - 8640);
            expect_axes(&c, None, None);

            c.bias[i] = sign * 1025;
            c.gyro[i] = (c.bias[i] + 8640, c.bias[i] - 8640);
            expect_axes(&c, Some(i), None);
        }
    }
}

#[test]
fn accel_center_limit() {
    for i in 0..3 {
        for center in [1024i16, -1024] {
            let mut c = skewed();
            c.accel[i] = (center + 10000, center - 10000);
            let m = c.usb().apply(&raw(G, A));
            let expected = (f32::from(A[i]) - f32::from(center)) * A_SKEW;
            assert!((m.accel_g[i] - expected).abs() < 1e-4, "ось {i}");
        }
        for center in [1025i16, -1025] {
            let mut c = skewed();
            c.accel[i] = (center + 10000, center - 10000);
            expect_axes(&c, None, Some(i));
        }
    }
}

#[test]
fn all_zero_report_is_fallback() {
    let mut r = vec![0u8; 41];
    r[0] = 0x05;
    let m = Calibration::from_feature(&r, Bus::Usb)
        .unwrap()
        .apply(&raw(G, A));
    close(m.gyro_dps, G_DEF);
    close(m.accel_g, A_DEF);
}

#[test]
fn errors() {
    for bus in [Bus::Usb, Bus::Bluetooth] {
        let err = |r: &[u8]| Calibration::from_feature(r, bus).err();
        assert_eq!(err(&[]), Some(ParseError::Empty));
        let good = Cal::nominal().report();
        for got in 1..41 {
            assert_eq!(
                err(&good[..got]),
                Some(ParseError::TooShort { expected: 41, got })
            );
        }
        let mut wrong = good.clone();
        wrong[0] = 0x09;
        assert_eq!(err(&wrong), Some(ParseError::UnknownReportId(0x09)));
    }
}

#[test]
fn usb_ignores_crc_and_trailing_bytes() {
    let mut r = skewed().report();
    r[37..41].copy_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);
    r.extend_from_slice(&[0xFF; 30]);
    let m = Calibration::from_feature(&r, Bus::Usb)
        .unwrap()
        .apply(&raw(G, A));
    close(m.gyro_dps, G.map(|v| f32::from(v) * G_SKEW));
}

#[test]
fn bluetooth_requires_crc() {
    let bt = |r: &[u8]| Calibration::from_feature(r, Bus::Bluetooth);
    let mut r = skewed().report();
    assert_eq!(bt(&r).err(), Some(ParseError::BadCrc));
    seal(&mut r, PREFIX_FEATURE, 37);
    let m = bt(&r).unwrap().apply(&raw(G, A));
    close(m.gyro_dps, G.map(|v| f32::from(v) * G_SKEW));
    close(m.accel_g, A.map(|v| f32::from(v) * A_SKEW));

    // лишние байты после CRC
    let mut long = r.clone();
    long.push(0x55);
    assert!(bt(&long).is_ok());

    for i in 1..41 {
        let mut bad = r.clone();
        bad[i] ^= 0x01;
        assert_eq!(bt(&bad).err(), Some(ParseError::BadCrc), "байт {i}");
    }
    for prefix in [PREFIX_INPUT, PREFIX_OUTPUT] {
        let mut bad = r.clone();
        seal(&mut bad, prefix, 37);
        assert_eq!(bt(&bad).err(), Some(ParseError::BadCrc));
    }
}

#[test]
fn extreme_values_do_not_panic_and_stay_finite() {
    let values = [i16::MIN, -1, 0, 1, i16::MAX];
    let mut rng = Rng(0x5EED_CA11);
    for _ in 0..20_000 {
        let mut r = vec![0u8; 41];
        r[0] = 0x05;
        for at in (1..35).step_by(2) {
            let v = values[(rng.next() % 5) as usize];
            r[at..at + 2].copy_from_slice(&v.to_le_bytes());
        }
        let c = Calibration::from_feature(&r, Bus::Usb).unwrap();
        for v in [i16::MIN, 0, i16::MAX] {
            let m = c.apply(&raw([v; 3], [v; 3]));
            assert!(m.gyro_dps.iter().chain(&m.accel_g).all(|x| x.is_finite()));
        }
    }
}
