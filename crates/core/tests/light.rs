//! synthetic: расчёт цвета по docs/SPEC.md «Подсветка». Как цвет выглядит на
//! геймпаде, эти тесты не проверяют.
mod common;

use common::Rng;
use padlite_core::{parse_color, LightEffect};
use std::time::Duration;

fn ms(v: u64) -> Duration {
    Duration::from_millis(v)
}

#[track_caller]
fn near(got: [u8; 3], expected: [u8; 3]) {
    assert!(
        got.iter().zip(expected).all(|(g, e)| g.abs_diff(e) <= 2),
        "получено {got:?}, ожидалось {expected:?} ±2"
    );
}

#[test]
fn only_static_is_not_animated() {
    assert!(!LightEffect::Static([1, 2, 3]).is_animated());
    assert!(LightEffect::Breathe {
        color: [1, 2, 3],
        period: ms(2000)
    }
    .is_animated());
    assert!(LightEffect::Breathe {
        color: [0; 3],
        period: Duration::ZERO
    }
    .is_animated());
    assert!(LightEffect::Rainbow { period: ms(2000) }.is_animated());
}

#[test]
fn static_color_never_changes() {
    let e = LightEffect::Static([12, 200, 255]);
    for t in [Duration::ZERO, ms(1), ms(12_345), Duration::MAX] {
        assert_eq!(e.color_at(t), [12, 200, 255]);
    }
}

#[test]
fn breathe_curve() {
    let e = LightEffect::Breathe {
        color: [200, 100, 0],
        period: ms(6000),
    };
    for cycle in [0u64, 1, 1000] {
        let at = |t| e.color_at(ms(cycle * 6000 + t));
        near(at(0), [0, 0, 0]);
        // (1 - cos 60°) / 2 = 0.25
        near(at(1000), [50, 25, 0]);
        near(at(1500), [100, 50, 0]);
        near(at(3000), [200, 100, 0]);
        near(at(4500), [100, 50, 0]);
    }
}

#[test]
fn rainbow_hues() {
    let e = LightEffect::Rainbow { period: ms(6000) };
    for cycle in [0u64, 1, 1000] {
        let at = |t| e.color_at(ms(cycle * 6000 + t));
        near(at(0), [255, 0, 0]);
        near(at(500), [255, 128, 0]);
        near(at(1000), [255, 255, 0]);
        near(at(2000), [0, 255, 0]);
        near(at(3000), [0, 255, 255]);
        near(at(4000), [0, 0, 255]);
        near(at(5000), [255, 0, 255]);
    }
}

#[test]
fn rainbow_is_always_saturated() {
    let e = LightEffect::Rainbow { period: ms(3600) };
    for t in 0..3600 {
        let c = e.color_at(ms(t));
        assert!(*c.iter().max().unwrap() >= 253, "{t}: {c:?}");
        assert!(*c.iter().min().unwrap() <= 2, "{t}: {c:?}");
    }
}

#[test]
fn short_period_is_clamped_to_500ms() {
    for period in [Duration::ZERO, Duration::from_nanos(1), ms(100), ms(499)] {
        let b = LightEffect::Breathe {
            color: [200, 100, 50],
            period,
        };
        near(b.color_at(ms(0)), [0, 0, 0]);
        near(b.color_at(ms(250)), [200, 100, 50]);
        near(b.color_at(ms(500)), [0, 0, 0]);
        let r = LightEffect::Rainbow { period };
        near(r.color_at(Duration::from_micros(166_667)), [0, 255, 0]);
        near(r.color_at(Duration::from_micros(333_333)), [0, 0, 255]);
    }
    // Период больше минимума не подменяется.
    let b = LightEffect::Breathe {
        color: [200; 3],
        period: ms(600),
    };
    near(b.color_at(ms(300)), [200; 3]);
}

#[test]
fn extreme_times_do_not_panic() {
    for period in [Duration::ZERO, ms(500), Duration::MAX] {
        for t in [Duration::ZERO, ms(u64::MAX), Duration::MAX] {
            let _ = LightEffect::Breathe {
                color: [255; 3],
                period,
            }
            .color_at(t);
            let _ = LightEffect::Rainbow { period }.color_at(t);
        }
    }
}

#[test]
fn parse_color_accepts_both_forms_and_any_case() {
    for s in ["ff8000", "FF8000", "Ff8000", "#ff8000", "#FF8000"] {
        assert_eq!(parse_color(s), Some([0xFF, 0x80, 0x00]), "{s}");
    }
    assert_eq!(parse_color("000000"), Some([0; 3]));
    assert_eq!(parse_color("#012abC"), Some([0x01, 0x2A, 0xBC]));
}

#[test]
fn parse_color_rejects_truncated_and_garbage() {
    for s in [
        "",
        "#",
        "f",
        "fff",
        "#fff",
        "ff800",
        "#ff800",
        "ff80000",
        "#ff80000",
        "ff8000ff",
        "##ff8000",
        "##f800",
        "ff8000#",
        "0xff8000",
        " ff8000",
        "ff8000 ",
        "ff8000\n",
        "ff 800",
        "gg0000",
        "00000g",
        "+f+f+f",
        "-1-1-1",
        "+12345",
        "red",
        "ff,80,00",
        // не ASCII: 6 байт или 6 символов, без паники на границе символа
        "яяя",
        "#яяя",
        "aяbbb",
        "ａａａａａａ",
        "ff80é",
    ] {
        assert_eq!(parse_color(s), None, "{s:?}");
    }
}

#[test]
fn parse_color_random_input_does_not_panic() {
    let mut rng = Rng(0xC010_85ED);
    for _ in 0..20_000 {
        let len = (rng.next() % 12) as usize;
        let s = String::from_utf8_lossy(&rng.bytes(len)).into_owned();
        let digits = s.strip_prefix('#').unwrap_or(&s);
        let valid = digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit());
        assert_eq!(parse_color(&s).is_some(), valid, "{s:?}");
    }
}
