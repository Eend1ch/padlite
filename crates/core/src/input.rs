//! Входные отчёты (protocol.md §3).

use crate::{parse_battery, Battery, Bus, ParseError, BT_INPUT_CRC_AT, BT_INPUT_PREFIX};

const USB_LEN: usize = 64;
const BT_SIMPLE_LEN: usize = 10;
const BT_FULL_LEN: usize = 78;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportKind {
    Usb,
    BtSimple,
    BtFull,
}

#[derive(Debug, Clone, PartialEq)]
pub struct InputState {
    pub kind: ReportKind,
    pub left_stick: Stick,
    pub right_stick: Stick,
    pub l2: u8,
    pub r2: u8,
    pub buttons: Buttons,
    pub sensors: Option<RawSensors>,
    pub touch: Option<[Touch; 2]>,
    pub battery: Option<Battery>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stick {
    pub x: u8,
    pub y: u8,
}

/// Порядок осей: pitch, yaw, roll и X, Y, Z.
#[derive(Debug, Clone, PartialEq)]
pub struct RawSensors {
    pub gyro: [i16; 3],
    pub accel: [i16; 3],
    pub timestamp: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Touch {
    pub active: bool,
    pub id: u8,
    pub x: u16,
    pub y: u16,
}

/// Значения крестовины 8..15 дают `None`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dpad {
    None,
    Up,
    UpRight,
    Right,
    DownRight,
    Down,
    DownLeft,
    Left,
    UpLeft,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Buttons {
    pub dpad: Dpad,
    pub square: bool,
    pub cross: bool,
    pub circle: bool,
    pub triangle: bool,
    pub l1: bool,
    pub r1: bool,
    pub l2: bool,
    pub r2: bool,
    pub create: bool,
    pub options: bool,
    pub l3: bool,
    pub r3: bool,
    pub ps: bool,
    pub touchpad: bool,
    pub mic: bool,
    pub fn1: bool,
    pub fn2: bool,
    pub back_left: bool,
    pub back_right: bool,
}

pub fn parse_input(report: &[u8], bus: Bus) -> Result<InputState, ParseError> {
    let &id = report.first().ok_or(ParseError::Empty)?;
    let (kind, expected) = match (bus, id) {
        (Bus::Usb, 0x01) => (ReportKind::Usb, USB_LEN),
        (Bus::Bluetooth, 0x01) => (ReportKind::BtSimple, BT_SIMPLE_LEN),
        (Bus::Bluetooth, 0x31) => (ReportKind::BtFull, BT_FULL_LEN),
        _ => return Err(ParseError::UnknownReportId(id)),
    };
    if report.len() < expected {
        return Err(ParseError::TooShort {
            expected,
            got: report.len(),
        });
    }
    Ok(match kind {
        ReportKind::Usb => full(kind, &report[1..]),
        ReportKind::BtSimple => simple(report),
        ReportKind::BtFull => {
            if !crate::bt_crc_ok(BT_INPUT_PREFIX, report, BT_INPUT_CRC_AT) {
                return Err(ParseError::BadCrc);
            }
            full(kind, &report[2..])
        }
    })
}

/// Простой отчёт BT: порядок полей отличается от полного.
fn simple(r: &[u8]) -> InputState {
    InputState {
        kind: ReportKind::BtSimple,
        left_stick: Stick { x: r[1], y: r[2] },
        right_stick: Stick { x: r[3], y: r[4] },
        l2: r[8],
        r2: r[9],
        // в третьем байте кнопок только PS и тачпад, остальное служебное
        buttons: buttons(r[5], r[6], r[7] & 0x03),
        sensors: None,
        touch: None,
        battery: None,
    }
}

/// Полный блок, начинается с LX; вызывающий гарантирует не меньше 53 байт.
fn full(kind: ReportKind, b: &[u8]) -> InputState {
    let word = |at: usize| i16::from_le_bytes([b[at], b[at + 1]]);
    InputState {
        kind,
        left_stick: Stick { x: b[0], y: b[1] },
        right_stick: Stick { x: b[2], y: b[3] },
        l2: b[4],
        r2: b[5],
        buttons: buttons(b[7], b[8], b[9]),
        sensors: Some(RawSensors {
            gyro: [word(15), word(17), word(19)],
            accel: [word(21), word(23), word(25)],
            timestamp: u32::from_le_bytes([b[27], b[28], b[29], b[30]]),
        }),
        touch: Some([touch(&b[32..36]), touch(&b[36..40])]),
        battery: Some(parse_battery(b[52])),
    }
}

fn touch(t: &[u8]) -> Touch {
    Touch {
        active: t[0] & 0x80 == 0,
        id: t[0] & 0x7F,
        x: u16::from(t[1]) | u16::from(t[2] & 0x0F) << 8,
        y: u16::from(t[2] >> 4) | u16::from(t[3]) << 4,
    }
}

fn buttons(b0: u8, b1: u8, b2: u8) -> Buttons {
    let bit = |byte: u8, n: u8| byte & (1 << n) != 0;
    Buttons {
        dpad: match b0 & 0x0F {
            0 => Dpad::Up,
            1 => Dpad::UpRight,
            2 => Dpad::Right,
            3 => Dpad::DownRight,
            4 => Dpad::Down,
            5 => Dpad::DownLeft,
            6 => Dpad::Left,
            7 => Dpad::UpLeft,
            _ => Dpad::None,
        },
        square: bit(b0, 4),
        cross: bit(b0, 5),
        circle: bit(b0, 6),
        triangle: bit(b0, 7),
        l1: bit(b1, 0),
        r1: bit(b1, 1),
        l2: bit(b1, 2),
        r2: bit(b1, 3),
        create: bit(b1, 4),
        options: bit(b1, 5),
        l3: bit(b1, 6),
        r3: bit(b1, 7),
        ps: bit(b2, 0),
        touchpad: bit(b2, 1),
        mic: bit(b2, 2),
        fn1: bit(b2, 4),
        fn2: bit(b2, 5),
        back_left: bit(b2, 6),
        back_right: bit(b2, 7),
    }
}
