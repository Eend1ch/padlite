//! Формат дампа и вычистка MAC.

use std::fmt::Write;
use std::time::Duration;

use crate::{
    bt_crc, Bus, Mac, Model, BT_FEATURE_PREFIX, BT_INPUT_CRC_AT, BT_INPUT_PREFIX,
    CALIBRATION_CRC_AT,
};

pub fn dump_header(bus: Bus, model: Model) -> String {
    let bus = match bus {
        Bus::Usb => "usb",
        Bus::Bluetooth => "bt",
    };
    let model = match model {
        Model::DualSense => "dualsense",
        Model::DualSenseEdge => "dualsense-edge",
    };
    format!("# padlite-dump v1 bus={bus} model={model}")
}

/// Строка дампа без `'\n'`. Только входные отчёты и калибровка: в остальных бывают идентификаторы.
pub fn dump_line(elapsed: Duration, report: &[u8], bus: Bus, secrets: &[Mac]) -> Option<String> {
    let &id = report.first()?;
    if !matches!(id, 0x01 | 0x31 | 0x05) {
        return None;
    }
    let mut data = report.to_vec();
    if scrub(report, &mut data, secrets) && bus == Bus::Bluetooth {
        match id {
            0x31 => reseal(&mut data, BT_INPUT_PREFIX, BT_INPUT_CRC_AT),
            0x05 => reseal(&mut data, BT_FEATURE_PREFIX, CALIBRATION_CRC_AT),
            _ => {}
        }
    }
    let mut line = format!("{} {id:02x} {} ", elapsed.as_micros(), data.len());
    for byte in data {
        // запись в String не завершается ошибкой
        let _ = write!(line, "{byte:02x}");
    }
    Some(line)
}

/// Обнуляет в `out` все вхождения MAC, найденные в `source`; байт ID не трогается.
/// Поиск идёт по неизменённым данным, поэтому пересекающиеся вхождения не теряются.
fn scrub(source: &[u8], out: &mut [u8], secrets: &[Mac]) -> bool {
    let mut found = false;
    for mac in secrets {
        let mut order = mac.bytes();
        for _ in 0..2 {
            let hex = order.map(|b| format!("{b:02x}"));
            // двоичная запись и текстовые: слитно, через ':' и через '-'
            let patterns = [
                (order.to_vec(), false),
                (hex.join("").into_bytes(), true),
                (hex.join(":").into_bytes(), true),
                (hex.join("-").into_bytes(), true),
            ];
            for (pattern, is_text) in &patterns {
                for at in 1..source.len() {
                    let Some(window) = source.get(at..at + pattern.len()) else {
                        break;
                    };
                    let hit = if *is_text {
                        window.eq_ignore_ascii_case(pattern)
                    } else {
                        window == pattern.as_slice()
                    };
                    if hit {
                        out[at..at + pattern.len()].fill(0);
                        found = true;
                    }
                }
            }
            order.reverse();
        }
    }
    found
}

/// Пересчитывает CRC, если отчёт достаточно длинный, чтобы его содержать.
fn reseal(report: &mut [u8], prefix: u8, at: usize) {
    if report.len() >= at + 4 {
        let crc = bt_crc(prefix, &report[..at]);
        report[at..at + 4].copy_from_slice(&crc);
    }
}
