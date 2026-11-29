//! Входные отчёты (protocol.md §3).

use crate::{
    parse_battery, Battery, Bus, ChargeStatus, Model, ParseError, BT_INPUT_CRC_AT, BT_INPUT_PREFIX,
};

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

/// Разбирает входной отчёт с учётом модели контроллера (DualSense, Edge, DS4, Switch Pro, Generic HID).
pub fn parse_input_for(model: Model, report: &[u8], bus: Bus) -> Result<InputState, ParseError> {
    match model {
        Model::DualSense | Model::DualSenseEdge => parse_input(report, bus),
        Model::DualShock4 => parse_ds4(report, bus),
        Model::SwitchPro => parse_switch_pro(report, bus),
        Model::GenericHid => parse_generic_hid(report, bus),
    }
}

fn parse_ds4(report: &[u8], bus: Bus) -> Result<InputState, ParseError> {
    let &id = report.first().ok_or(ParseError::Empty)?;
    let (kind, b) = match (bus, id) {
        (Bus::Usb, 0x01) => {
            if report.len() < 10 {
                return Err(ParseError::TooShort {
                    expected: 10,
                    got: report.len(),
                });
            }
            (ReportKind::Usb, &report[1..])
        }
        (Bus::Bluetooth, 0x01) => {
            if report.len() < 10 {
                return Err(ParseError::TooShort {
                    expected: 10,
                    got: report.len(),
                });
            }
            return Ok(InputState {
                kind: ReportKind::BtSimple,
                left_stick: Stick {
                    x: report[1],
                    y: report[2],
                },
                right_stick: Stick {
                    x: report[3],
                    y: report[4],
                },
                l2: report[8],
                r2: report[9],
                buttons: buttons(report[5], report[6], report[7] & 0x03),
                sensors: None,
                touch: None,
                battery: None,
            });
        }
        (Bus::Bluetooth, 0x11) => {
            if report.len() < 36 {
                return Err(ParseError::TooShort {
                    expected: 36,
                    got: report.len(),
                });
            }
            (ReportKind::BtFull, &report[3..])
        }
        _ => return Err(ParseError::UnknownReportId(id)),
    };

    let sensors = if b.len() >= 24 {
        let word = |at: usize| i16::from_le_bytes([b[at], b[at + 1]]);
        Some(RawSensors {
            gyro: [word(12), word(14), word(16)],
            accel: [word(18), word(20), word(22)],
            timestamp: u16::from_le_bytes([b[9], b[10]]) as u32,
        })
    } else {
        None
    };

    let battery = b.get(29).map(|&raw| {
        let cable = raw & 0x10 != 0;
        let level = raw & 0x0F;
        let status = if cable {
            if level >= 10 {
                ChargeStatus::Full
            } else {
                ChargeStatus::Charging
            }
        } else {
            ChargeStatus::Discharging
        };
        let percent = if cable {
            Some((level.min(10)) * 10)
        } else {
            Some(((level.min(9)) * 10 + 5).min(100))
        };
        Battery { percent, status }
    });

    let touch = if b.len() >= 42 {
        Some([touch(&b[34..38]), touch(&b[38..42])])
    } else {
        None
    };

    Ok(InputState {
        kind,
        left_stick: Stick { x: b[0], y: b[1] },
        right_stick: Stick { x: b[2], y: b[3] },
        l2: b[7],
        r2: b[8],
        buttons: buttons(b[4], b[5], b[6] & 0x03),
        sensors,
        touch,
        battery,
    })
}

fn parse_switch_pro(report: &[u8], bus: Bus) -> Result<InputState, ParseError> {
    let &id = report.first().ok_or(ParseError::Empty)?;
    let kind = match bus {
        Bus::Usb => ReportKind::Usb,
        Bus::Bluetooth => ReportKind::BtFull,
    };
    match id {
        // Стандартный полный входной отчёт Switch Pro (USB/BT).
        0x30 => {
            if report.len() < 12 {
                return Err(ParseError::TooShort {
                    expected: 12,
                    got: report.len(),
                });
            }
            let b_r = report[3];
            let b_shared = report[4];
            let b_l = report[5];

            let bit = |byte: u8, n: u8| byte & (1 << n) != 0;
            let dpad = dpad_from_dirs(bit(b_l, 1), bit(b_l, 0), bit(b_l, 3), bit(b_l, 2));

            // 12-битные упакованные стики (Y у Nintendo направлен вверх -> инвертируем под DualSense).
            let decode_stick = |s: &[u8]| -> Stick {
                let raw_x = u16::from(s[0]) | (u16::from(s[1] & 0x0F) << 8);
                let raw_y = (u16::from(s[1]) >> 4) | (u16::from(s[2]) << 4);
                let x = (raw_x >> 4) as u8;
                let y = 255u8.saturating_sub((raw_y >> 4) as u8);
                Stick { x, y }
            };

            let zl = bit(b_l, 7);
            let zr = bit(b_r, 7);

            // Уровень заряда: старший ниббл байта 2 (0..8, шаг ~25%, бит 4 = зарядка).
            let raw_bat = report[2] >> 4;
            let charging = raw_bat & 0x01 != 0;
            let level = (raw_bat >> 1) & 0x07;
            let percent = match level {
                0 => 5,
                1 => 25,
                2 => 50,
                3 => 75,
                _ => 100,
            };
            let status = if charging {
                if percent >= 100 {
                    ChargeStatus::Full
                } else {
                    ChargeStatus::Charging
                }
            } else {
                ChargeStatus::Discharging
            };

            let sensors = if report.len() >= 25 {
                let word = |at: usize| i16::from_le_bytes([report[at], report[at + 1]]);
                Some(RawSensors {
                    accel: [word(13), word(15), word(17)],
                    gyro: [word(19), word(21), word(23)],
                    timestamp: u32::from(report[1]),
                })
            } else {
                None
            };

            Ok(InputState {
                kind,
                left_stick: decode_stick(&report[6..9]),
                right_stick: decode_stick(&report[9..12]),
                l2: if zl { 255 } else { 0 },
                r2: if zr { 255 } else { 0 },
                buttons: Buttons {
                    dpad,
                    // Nintendo A/B/X/Y раскладываем по физическим позициям DualSense (B->Cross, A->Circle, Y->Square, X->Triangle)
                    square: bit(b_r, 0),
                    triangle: bit(b_r, 1),
                    cross: bit(b_r, 2),
                    circle: bit(b_r, 3),
                    l1: bit(b_l, 6),
                    r1: bit(b_r, 6),
                    l2: zl,
                    r2: zr,
                    create: bit(b_shared, 0),
                    options: bit(b_shared, 1),
                    r3: bit(b_shared, 2),
                    l3: bit(b_shared, 3),
                    ps: bit(b_shared, 4),
                    touchpad: bit(b_shared, 5),
                    mic: false,
                    fn1: false,
                    fn2: false,
                    back_left: false,
                    back_right: false,
                },
                sensors,
                touch: None,
                battery: Some(Battery {
                    percent: Some(percent),
                    status,
                }),
            })
        }
        // Простой HID-отчёт Switch Pro 0x3F (когда контроллер не переключён в 0x30).
        0x3F => {
            if report.len() < 12 {
                return Err(ParseError::TooShort {
                    expected: 12,
                    got: report.len(),
                });
            }
            let b1 = report[1];
            let b2 = report[2];
            let bit = |byte: u8, n: u8| byte & (1 << n) != 0;
            let dpad = match report[3] & 0x0F {
                0 => Dpad::Up,
                1 => Dpad::UpRight,
                2 => Dpad::Right,
                3 => Dpad::DownRight,
                4 => Dpad::Down,
                5 => Dpad::DownLeft,
                6 => Dpad::Left,
                7 => Dpad::UpLeft,
                _ => Dpad::None,
            };
            let zl = bit(b1, 6);
            let zr = bit(b1, 7);
            Ok(InputState {
                kind: ReportKind::BtSimple,
                left_stick: Stick {
                    x: report[5],
                    y: report[7],
                },
                right_stick: Stick {
                    x: report[9],
                    y: report[11],
                },
                l2: if zl { 255 } else { 0 },
                r2: if zr { 255 } else { 0 },
                buttons: Buttons {
                    dpad,
                    cross: bit(b1, 0),
                    circle: bit(b1, 1),
                    square: bit(b1, 2),
                    triangle: bit(b1, 3),
                    l1: bit(b1, 4),
                    r1: bit(b1, 5),
                    l2: zl,
                    r2: zr,
                    create: bit(b2, 0),
                    options: bit(b2, 1),
                    l3: bit(b2, 2),
                    r3: bit(b2, 3),
                    ps: bit(b2, 4),
                    touchpad: bit(b2, 5),
                    mic: false,
                    fn1: false,
                    fn2: false,
                    back_left: false,
                    back_right: false,
                },
                sensors: None,
                touch: None,
                battery: None,
            })
        }
        _ => Err(ParseError::UnknownReportId(id)),
    }
}

/// Лучшая попытка разбора стандартного HID-геймпада (8BitDo / DirectInput / Generic USB).
fn parse_generic_hid(report: &[u8], bus: Bus) -> Result<InputState, ParseError> {
    if report.len() < 7 {
        return Err(ParseError::TooShort {
            expected: 7,
            got: report.len(),
        });
    }
    // Если первый байт — типичный Report ID (0x01..0x04), пропускаем его при достаточной длине.
    let b = if report.len() >= 8 && matches!(report[0], 0x01..=0x04) {
        &report[1..]
    } else {
        report
    };
    let kind = match bus {
        Bus::Usb => ReportKind::Usb,
        Bus::Bluetooth => ReportKind::BtSimple,
    };
    let lx = b[0];
    let ly = b[1];
    let rx = b.get(2).copied().unwrap_or(128);
    let ry = b.get(3).copied().unwrap_or(128);
    let b0 = b.get(4).copied().unwrap_or(0);
    let b1 = b.get(5).copied().unwrap_or(0);
    let b2 = b.get(6).copied().unwrap_or(0);
    let parsed_buttons = buttons(b0, b1, b2 & 0x03);
    let l2 = b
        .get(7)
        .copied()
        .unwrap_or(if parsed_buttons.l2 { 255 } else { 0 });
    let r2 = b
        .get(8)
        .copied()
        .unwrap_or(if parsed_buttons.r2 { 255 } else { 0 });
    Ok(InputState {
        kind,
        left_stick: Stick { x: lx, y: ly },
        right_stick: Stick { x: rx, y: ry },
        l2,
        r2,
        buttons: parsed_buttons,
        sensors: None,
        touch: None,
        battery: None,
    })
}

fn dpad_from_dirs(up: bool, down: bool, left: bool, right: bool) -> Dpad {
    match (up, down, left, right) {
        (true, false, false, false) => Dpad::Up,
        (true, false, false, true) => Dpad::UpRight,
        (false, false, false, true) => Dpad::Right,
        (false, true, false, true) => Dpad::DownRight,
        (false, true, false, false) => Dpad::Down,
        (false, true, true, false) => Dpad::DownLeft,
        (false, false, true, false) => Dpad::Left,
        (true, false, true, false) => Dpad::UpLeft,
        _ => Dpad::None,
    }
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
