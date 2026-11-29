//! Адаптивные триггеры (protocol.md §5; SPEC, «Интерфейсы волны 2»).

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum TriggerEffect {
    Off,
    Feedback {
        position: u8,
        strength: u8,
    },
    Weapon {
        start: u8,
        end: u8,
        strength: u8,
    },
    Vibration {
        position: u8,
        amplitude: u8,
        frequency: u8,
    },
    MultiFeedback {
        zones: [u8; 10],
    },
    MultiVibration {
        zones: [u8; 10],
        frequency: u8,
    },
    Bow {
        start: u8,
        end: u8,
        strength: u8,
        snap: u8,
    },
    Galloping {
        start: u8,
        end: u8,
        first: u8,
        second: u8,
        frequency: u8,
    },
    Machine {
        start: u8,
        end: u8,
        amp_a: u8,
        amp_b: u8,
        frequency: u8,
        period: u8,
    },
}

/// Значение вне диапазона.
#[derive(Debug, Clone, PartialEq)]
pub struct TriggerError;

pub const TRIGGER_PRESETS: &[&str] = &[
    "off",
    "rigid_wall",
    "soft",
    "hard",
    "weapon",
    "vibration",
    "slope",
    "bow",
    "gallop",
    "machine",
];

const MODE_OFF: u8 = 0x05;
const MODE_FEEDBACK: u8 = 0x21;
const MODE_BOW: u8 = 0x22;
const MODE_GALLOPING: u8 = 0x23;
const MODE_WEAPON: u8 = 0x25;
const MODE_VIBRATION: u8 = 0x26;
const MODE_MACHINE: u8 = 0x27;
const ZONES: usize = 10;
const MAX_STRENGTH: u8 = 8;

impl TriggerEffect {
    /// 11 байт эффекта. Сначала проверяются диапазоны, затем нулевая сила,
    /// амплитуда или частота даёт «выкл».
    pub fn encode(&self) -> Result<[u8; 11], TriggerError> {
        Ok(match *self {
            Self::Off => off(),
            Self::Feedback { position, strength } => {
                zoned(MODE_FEEDBACK, from_position(position, strength)?, 0)
            }
            Self::Vibration {
                position,
                amplitude,
                frequency,
            } => vibration(from_position(position, amplitude)?, frequency),
            Self::MultiFeedback { zones } => {
                check(zones.iter().all(|&s| s <= MAX_STRENGTH))?;
                zoned(MODE_FEEDBACK, zones, 0)
            }
            Self::MultiVibration { zones, frequency } => {
                check(zones.iter().all(|&s| s <= MAX_STRENGTH))?;
                vibration(zones, frequency)
            }
            Self::Weapon {
                start,
                end,
                strength,
            } => {
                check((2..=7).contains(&start) && end > start && end <= 8)?;
                check(strength <= MAX_STRENGTH)?;
                if strength == 0 {
                    off()
                } else {
                    ranged(MODE_WEAPON, start, end, [strength - 1, 0, 0])
                }
            }
            Self::Bow {
                start,
                end,
                strength,
                snap,
            } => {
                check(start <= 7 && end > start && end <= 8)?;
                check(strength <= MAX_STRENGTH && snap <= MAX_STRENGTH)?;
                if strength == 0 || snap == 0 {
                    off()
                } else {
                    let force = (strength - 1) | (snap - 1) << 3;
                    ranged(MODE_BOW, start, end, [force, 0, 0])
                }
            }
            Self::Galloping {
                start,
                end,
                first,
                second,
                frequency,
            } => {
                check(start <= 8 && end > start && end <= 9)?;
                check(first <= 6 && second > first && second <= 7)?;
                if frequency == 0 {
                    off()
                } else {
                    let feet = second | first << 3;
                    ranged(MODE_GALLOPING, start, end, [feet, frequency, 0])
                }
            }
            Self::Machine {
                start,
                end,
                amp_a,
                amp_b,
                frequency,
                period,
            } => {
                check(start <= 8 && end > start && end <= 9)?;
                check(amp_a <= 7 && amp_b <= 7)?;
                if (amp_a == 0 && amp_b == 0) || frequency == 0 {
                    off()
                } else {
                    let amps = amp_a | amp_b << 3;
                    ranged(MODE_MACHINE, start, end, [amps, frequency, period])
                }
            }
        })
    }

    /// `false` для неофициальных режимов.
    pub fn is_official(&self) -> bool {
        !matches!(
            self,
            Self::Bow { .. } | Self::Galloping { .. } | Self::Machine { .. }
        )
    }

    /// Сила по зонам хода 0..=8 для графика.
    pub fn preview(&self) -> [u8; 10] {
        let mut zones = [0; ZONES];
        // после этой проверки все номера зон и силы в пределах
        if !matches!(self.encode(), Ok(bytes) if bytes[0] != MODE_OFF) {
            return zones;
        }
        let mut fill = |from: u8, to: u8, strength: u8| {
            zones[usize::from(from)..=usize::from(to)].fill(strength);
        };
        match *self {
            Self::Off => {}
            Self::Feedback { position, strength } => fill(position, 9, strength),
            Self::Vibration {
                position,
                amplitude,
                ..
            } => fill(position, 9, amplitude),
            Self::MultiFeedback { zones } | Self::MultiVibration { zones, .. } => return zones,
            Self::Weapon {
                start,
                end,
                strength,
            }
            | Self::Bow {
                start,
                end,
                strength,
                ..
            } => fill(start, end, strength),
            Self::Galloping { start, end, .. } => {
                fill(start, start, MAX_STRENGTH);
                fill(end, end, MAX_STRENGTH);
            }
            Self::Machine {
                start,
                end,
                amp_a,
                amp_b,
                ..
            } => fill(start, end, amp_a.max(amp_b)),
        }
        zones
    }

    /// Готовый эффект по имени из `TRIGGER_PRESETS`.
    pub fn preset(name: &str) -> Option<TriggerEffect> {
        Some(match name {
            "off" => Self::Off,
            "rigid_wall" => Self::Feedback {
                position: 1,
                strength: 8,
            },
            "soft" => Self::Feedback {
                position: 2,
                strength: 2,
            },
            "hard" => Self::Feedback {
                position: 2,
                strength: 8,
            },
            "weapon" => Self::Weapon {
                start: 2,
                end: 6,
                strength: 6,
            },
            "vibration" => Self::Vibration {
                position: 1,
                amplitude: 6,
                frequency: 30,
            },
            "slope" => Self::MultiFeedback {
                zones: [1, 2, 2, 3, 4, 5, 6, 6, 7, 8],
            },
            "bow" => Self::Bow {
                start: 1,
                end: 6,
                strength: 6,
                snap: 6,
            },
            "gallop" => Self::Galloping {
                start: 1,
                end: 8,
                first: 1,
                second: 5,
                frequency: 8,
            },
            "machine" => Self::Machine {
                start: 1,
                end: 8,
                amp_a: 3,
                amp_b: 6,
                frequency: 20,
                period: 5,
            },
            _ => return None,
        })
    }
}

fn check(in_range: bool) -> Result<(), TriggerError> {
    if in_range {
        Ok(())
    } else {
        Err(TriggerError)
    }
}

fn off() -> [u8; 11] {
    let mut r = [0; 11];
    r[0] = MODE_OFF;
    r
}

/// Одна сила во всех зонах от `position` до конца хода.
fn from_position(position: u8, strength: u8) -> Result<[u8; ZONES], TriggerError> {
    check(position <= 9 && strength <= MAX_STRENGTH)?;
    let mut zones = [0; ZONES];
    zones[usize::from(position)..].fill(strength);
    Ok(zones)
}

fn vibration(zones: [u8; ZONES], frequency: u8) -> [u8; 11] {
    if frequency == 0 {
        off()
    } else {
        zoned(MODE_VIBRATION, zones, frequency)
    }
}

/// Упаковка по зонам: маска активных (p1, p2) и по 3 бита силы на зону (p3..p6).
/// `zones` уже проверены; без активных зон это «выкл».
fn zoned(mode: u8, zones: [u8; ZONES], frequency: u8) -> [u8; 11] {
    let mut mask = 0u16;
    let mut forces = 0u32;
    for (i, &strength) in zones.iter().enumerate() {
        if strength > 0 {
            mask |= 1 << i;
            forces |= u32::from(strength - 1) << (3 * i);
        }
    }
    if mask == 0 {
        return off();
    }
    let mut r = [0; 11];
    r[0] = mode;
    r[1..3].copy_from_slice(&mask.to_le_bytes());
    r[3..7].copy_from_slice(&forces.to_le_bytes());
    r[9] = frequency;
    r
}

/// Режимы с зонами начала и конца (p1, p2) и параметрами p3..p5.
fn ranged(mode: u8, start: u8, end: u8, params: [u8; 3]) -> [u8; 11] {
    let mut r = [0; 11];
    r[0] = mode;
    r[1..3].copy_from_slice(&(1u16 << start | 1u16 << end).to_le_bytes());
    r[3..6].copy_from_slice(&params);
    r
}
