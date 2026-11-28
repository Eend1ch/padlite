//! Эффекты подсветки (SPEC, «Интерфейсы волны 2»).

use std::f64::consts::TAU;
use std::time::Duration;

const MIN_PERIOD: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, PartialEq)]
pub enum LightEffect {
    Static([u8; 3]),
    Breathe { color: [u8; 3], period: Duration },
    Rainbow { period: Duration },
}

impl LightEffect {
    pub fn is_animated(&self) -> bool {
        !matches!(self, Self::Static(_))
    }

    pub fn color_at(&self, elapsed: Duration) -> [u8; 3] {
        match *self {
            Self::Static(color) => color,
            Self::Breathe { color, period } => {
                let level = (1.0 - (TAU * phase(elapsed, period)).cos()) / 2.0;
                color.map(|c| channel(f64::from(c) * level))
            }
            Self::Rainbow { period } => rainbow(phase(elapsed, period)),
        }
    }
}

/// Доля текущего периода, от 0 до 1. Остаток считается в целых наносекундах:
/// долгая работа не накапливает погрешность.
fn phase(elapsed: Duration, period: Duration) -> f64 {
    let period = period.max(MIN_PERIOD).as_nanos();
    (elapsed.as_nanos() % period) as f64 / period as f64
}

/// Насыщенный цвет: красный, зелёный на трети круга, синий на двух третях.
fn rainbow(phase: f64) -> [u8; 3] {
    let hue = phase * 6.0;
    let sector = hue.floor();
    let rise = channel((hue - sector) * 255.0);
    let fall = 255 - rise;
    match sector as u8 {
        0 => [255, rise, 0],
        1 => [fall, 255, 0],
        2 => [0, 255, rise],
        3 => [0, fall, 255],
        4 => [rise, 0, 255],
        5 => [255, 0, fall],
        // фаза округлилась до 1
        _ => [255, 0, 0],
    }
}

/// `as` из числа с плавающей точкой насыщает, а не переполняется.
fn channel(value: f64) -> u8 {
    value.round() as u8
}

/// `rrggbb` или `#rrggbb`.
pub fn parse_color(s: &str) -> Option<[u8; 3]> {
    let hex = s.strip_prefix('#').unwrap_or(s);
    // проверка цифр заодно отсекает знак «+» и не-ASCII
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let [_, r, g, b] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
    Some([r, g, b])
}
