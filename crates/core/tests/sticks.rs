//! Диагностика стиков (SPEC, «Интерфейсы волны 5», 5.2). Тест `real_idle_dumps` читает
//! fixtures/real/, остальные synthetic.
mod common;

use common::Rng;
use padlite_core::*;
use std::path::PathBuf;

fn n(v: u8) -> f32 {
    (f32::from(v) - 127.5) / 127.5
}

fn close(a: f32, b: f32, eps: f32) {
    assert!((a - b).abs() <= eps, "{a} != {b}");
}

#[test]
fn rest_needs_30_samples() {
    for len in [0, 1, 29] {
        assert_eq!(rest_report(&vec![[128, 128]; len]), None, "{len}");
    }
    assert_eq!(rest_report(&[[128, 128]; 30]).map(|r| r.samples), Some(30));
}

#[test]
fn rest_offset_and_drift() {
    let r = rest_report(&[[140, 100]; 50]).unwrap();
    assert_eq!(r.samples, 50);
    close(r.offset[0], n(140), 1e-4);
    close(r.offset[1], n(100), 1e-4);
    close(r.drift, n(140).hypot(n(100)), 1e-4);
    close(r.noise, 0.0, 1e-4);
    assert_eq!(r.verdict, Drift::Bad);
}

#[test]
fn rest_noise_is_farthest_from_offset() {
    let mut s = vec![[128, 128]; 39];
    s.push([255, 128]);
    let r = rest_report(&s).unwrap();
    let mean = (39.0 * n(128) + n(255)) / 40.0;
    close(r.offset[0], mean, 1e-4);
    close(r.noise, n(255) - mean, 1e-4);
}

#[test]
fn rest_noise_does_not_change_drift() {
    let s: Vec<[u8; 2]> = (0..40)
        .map(|i| if i % 2 == 0 { [0, 0] } else { [255, 255] })
        .collect();
    let r = rest_report(&s).unwrap();
    close(r.drift, 0.0, 1e-4);
    close(r.noise, 2.0f32.sqrt(), 1e-4);
    assert_eq!(r.verdict, Drift::Good);
}

#[test]
fn rest_verdict_thresholds() {
    for (sample, verdict) in [
        ([128, 128], Drift::Good),
        ([133, 128], Drift::Good),   // 0.043
        ([134, 128], Drift::Slight), // 0.051
        ([128, 142], Drift::Slight), // 0.114
        ([113, 128], Drift::Slight),
        ([143, 128], Drift::Bad), // 0.122
        ([128, 112], Drift::Bad),
        ([0, 0], Drift::Bad),
    ] {
        assert_eq!(
            rest_report(&[sample; 30]).map(|r| r.verdict),
            Some(verdict),
            "{sample:?}"
        );
    }
}

#[test]
fn circle_needs_a_far_sample() {
    assert_eq!(circle_report(&[]), None);
    assert_eq!(circle_report(&[[128, 128]; 100]), None);
    assert_eq!(circle_report(&[[216, 128]]), None); // 0.694
    assert!(circle_report(&[[217, 128]]).is_some()); // 0.702
}

#[test]
fn circle_full_ring() {
    let s: Vec<[u8; 2]> = (0..36)
        .map(|i| {
            let a = (i as f32 * 10.0 + 5.0).to_radians();
            [
                (127.5 + 127.5 * a.cos()).round() as u8,
                (127.5 + 127.5 * a.sin()).round() as u8,
            ]
        })
        .collect();
    let r = circle_report(&s).unwrap();
    assert_eq!(r.sectors.len(), 36);
    close(r.coverage, 1.0, 1e-4);
    close(r.average_radius, 1.0, 0.01);
    assert!((0.0..1.0).contains(&r.error_percent), "{}", r.error_percent);
}

#[test]
fn circle_sector_numbering() {
    for (sample, sector) in [
        ([255, 128], 0),
        ([255, 127], 35),
        ([128, 255], 8),
        ([127, 255], 9),
        ([0, 128], 17),
        ([0, 127], 18),
        ([128, 0], 27),
    ] {
        let r = circle_report(&[sample]).unwrap();
        assert_eq!(r.sectors.len(), 36);
        for (i, &v) in r.sectors.iter().enumerate() {
            assert_eq!(v > 0.0, i == sector, "{sample:?} сектор {i}");
        }
        close(r.coverage, 1.0 / 36.0, 1e-4);
    }
}

#[test]
fn circle_takes_maximum_and_ignores_near() {
    let r = circle_report(&[[217, 128], [250, 128], [230, 128], [128, 128], [128, 200]]).unwrap();
    let top = n(250).hypot(n(128));
    close(r.sectors[0], top, 1e-4);
    close(r.coverage, 1.0 / 36.0, 1e-4);
    close(r.average_radius, top, 1e-4);
    close(r.error_percent, (top - 1.0).abs() * 100.0, 0.01);
}

#[test]
fn circle_error_is_mean_over_filled() {
    // угол квадрата (радиус > 1) и неполное отклонение
    let r = circle_report(&[[255, 255], [37, 128]]).unwrap();
    let (a, b) = (n(255).hypot(n(255)), n(37).hypot(n(128)));
    close(r.coverage, 2.0 / 36.0, 1e-4);
    close(r.average_radius, (a + b) / 2.0, 1e-4);
    close(
        r.error_percent,
        ((a - 1.0).abs() + (b - 1.0).abs()) * 50.0,
        0.01,
    );
}

#[test]
fn garbage_never_panics_and_stays_in_range() {
    let mut rng = Rng(5);
    for len in 0..200 {
        let b = rng.bytes(len * 2);
        let s: Vec<[u8; 2]> = b.as_chunks::<2>().0.to_vec();
        if let Some(r) = rest_report(&s) {
            assert!(r.drift.is_finite() && r.noise >= 0.0);
        }
        if let Some(r) = circle_report(&s) {
            assert_eq!(r.sectors.len(), 36);
            assert!(r.coverage > 0.0 && r.coverage <= 1.0);
            assert!(r.error_percent >= 0.0);
        }
    }
}

/// Стики на настоящих дампах покоя: смещение равно среднему по записи, круга нет.
#[test]
fn real_idle_dumps() {
    for (file, bus) in [("usb-idle.txt", Bus::Usb), ("bt-idle.txt", Bus::Bluetooth)] {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/real")
            .join(file);
        let text = std::fs::read_to_string(path).expect(file);
        let mut sticks = [Vec::new(), Vec::new()];
        for line in text.lines().filter(|l| !l.starts_with('#')) {
            let f: Vec<&str> = line.split(' ').collect();
            if f.len() != 4 || f[1] == "05" {
                continue;
            }
            let bytes: Vec<u8> = (0..f[3].len() / 2)
                .map(|i| u8::from_str_radix(&f[3][i * 2..i * 2 + 2], 16).unwrap())
                .collect();
            let s = parse_input(&bytes, bus).unwrap();
            sticks[0].push([s.left_stick.x, s.left_stick.y]);
            sticks[1].push([s.right_stick.x, s.right_stick.y]);
        }
        for s in &sticks {
            assert!(s.len() >= 30, "{file}: мало отсчётов");
            let r = rest_report(s).expect(file);
            assert_eq!(r.samples, s.len());
            for axis in 0..2 {
                let mean = s.iter().map(|p| n(p[axis])).sum::<f32>() / s.len() as f32;
                close(r.offset[axis], mean, 1e-3);
            }
            assert_eq!(circle_report(s), None, "{file}");
        }
    }
}
