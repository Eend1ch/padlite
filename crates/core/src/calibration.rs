//! Калибровка датчиков, feature `0x05` (protocol.md §3).

use crate::{bt_crc_ok, Bus, ParseError, RawSensors, BT_FEATURE_PREFIX, CALIBRATION_CRC_AT};

const LEN: usize = CALIBRATION_CRC_AT + 4;
/// Запасные коэффициенты: град/с и g на единицу сырого значения.
const GYRO_FALLBACK: f32 = 1.0 / 16.0;
const ACCEL_FALLBACK: f32 = 1.0 / 8192.0;
/// Предел смещения нуля, сырые единицы.
const MAX_OFFSET: f32 = 1024.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Calibration {
    gyro_scale: [f32; 3],
    accel_scale: [f32; 3],
    accel_center: [f32; 3],
}

impl Default for Calibration {
    /// Запасные коэффициенты.
    fn default() -> Self {
        Calibration {
            gyro_scale: [GYRO_FALLBACK; 3],
            accel_scale: [ACCEL_FALLBACK; 3],
            accel_center: [0.0; 3],
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Motion {
    pub gyro_dps: [f32; 3],
    pub accel_g: [f32; 3],
}

impl Calibration {
    pub fn from_feature(report: &[u8], bus: Bus) -> Result<Calibration, ParseError> {
        let &id = report.first().ok_or(ParseError::Empty)?;
        if id != 0x05 {
            return Err(ParseError::UnknownReportId(id));
        }
        if report.len() < LEN {
            return Err(ParseError::TooShort {
                expected: LEN,
                got: report.len(),
            });
        }
        if bus == Bus::Bluetooth && !bt_crc_ok(BT_FEATURE_PREFIX, report, CALIBRATION_CRC_AT) {
            return Err(ParseError::BadCrc);
        }
        // f32 точно представляет i16 и их суммы: переполнений нет
        let word = |at: usize| f32::from(i16::from_le_bytes([report[at], report[at + 1]]));

        let mut c = Calibration::default();
        let speed = word(19) + word(21);
        for axis in 0..3 {
            let bias = word(1 + 2 * axis);
            let (plus, minus) = (word(7 + 4 * axis), word(9 + 4 * axis));
            let scale = speed / ((plus - bias).abs() + (minus - bias).abs());
            if bias.abs() <= MAX_OFFSET && plausible(scale, GYRO_FALLBACK) {
                c.gyro_scale[axis] = scale;
            }

            let (plus, minus) = (word(23 + 4 * axis), word(25 + 4 * axis));
            let range = plus - minus;
            let center = plus - range / 2.0;
            let scale = 2.0 / range;
            if center.abs() <= MAX_OFFSET && plausible(scale, ACCEL_FALLBACK) {
                c.accel_scale[axis] = scale;
                c.accel_center[axis] = center;
            }
        }
        Ok(c)
    }

    pub fn apply(&self, raw: &RawSensors) -> Motion {
        Motion {
            gyro_dps: std::array::from_fn(|i| f32::from(raw.gyro[i]) * self.gyro_scale[i]),
            accel_g: std::array::from_fn(|i| {
                (f32::from(raw.accel[i]) - self.accel_center[i]) * self.accel_scale[i]
            }),
        }
    }
}

/// Не дальше 50% от запасного. Деление на 0 даёт бесконечность или NaN и тоже не проходит.
fn plausible(scale: f32, fallback: f32) -> bool {
    (scale - fallback).abs() <= fallback * 0.5
}
