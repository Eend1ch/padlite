//! Аргументы команд управления: `light`, `players`, `rumble`, `trigger`, `reset`.

use std::time::Duration;

use padlite_core::{
    parse_color, player_pattern, LightEffect, LightbarReset, RumbleMode, TriggerEffect,
    TRIGGER_PRESETS,
};

pub const COMMANDS: [&str; 5] = ["light", "players", "rumble", "trigger", "reset"];

const BREATHE_PERIOD: Duration = Duration::from_secs(3);
const RAINBOW_PERIOD: Duration = Duration::from_secs(5);
const RUMBLE_STRENGTH: u8 = 128;
const RUMBLE_TIME: Duration = Duration::from_secs(1);

pub const TRIGGER_HELP: &str = "\
Режимы и числа (зоны хода 0..9, сила 0..8; сила или частота 0 выключает эффект):
  feedback ЗОНА СИЛА                            зона 0..9
  weapon НАЧАЛО КОНЕЦ СИЛА                      начало 2..7, конец до 8
  vibration ЗОНА СИЛА ЧАСТОТА                   частота 0..255
  multi-feedback СИЛА x10                       своя сила на каждую зону
  multi-vibration СИЛА x10 ЧАСТОТА
  bow НАЧАЛО КОНЕЦ СИЛА ЩЕЛЧОК                  начало 0..7, конец до 8 (неофиц.)
  gallop НАЧАЛО КОНЕЦ ПЕРВЫЙ ВТОРОЙ ЧАСТОТА     0..8, до 9, 0..6, до 7 (неофиц.)
  machine НАЧАЛО КОНЕЦ СИЛА1 СИЛА2 ЧАСТОТА ПЕРИОД
                                                0..8, до 9, силы 0..7 (неофиц.)
Конец всегда больше начала, второй шаг больше первого.";

#[derive(Debug, PartialEq)]
pub enum Action {
    Color([u8; 3]),
    Animate {
        effect: LightEffect,
        /// `None`: до Ctrl+C.
        time: Option<Duration>,
    },
    /// Узор индикаторов.
    Players(u8),
    Rumble {
        left: u8,
        right: u8,
        time: Duration,
        /// `None`: по прошивке геймпада.
        mode: Option<RumbleMode>,
    },
    Trigger {
        right: Option<TriggerEffect>,
        left: Option<TriggerEffect>,
        /// `None`: до Ctrl+C.
        time: Option<Duration>,
    },
    Reset,
}

#[derive(Debug, PartialEq)]
pub struct Control {
    pub action: Action,
    pub full: bool,
    /// Сброс подсветки по Bluetooth перед первым цветом.
    pub lightbar_reset: LightbarReset,
}

#[derive(Default)]
struct Flags {
    full: bool,
    lightbar_reset: Option<LightbarReset>,
    seconds: Option<Duration>,
    period: Option<Duration>,
    left: Option<u8>,
    right: Option<u8>,
    rumble: Option<RumbleMode>,
}

/// `name` из [`COMMANDS`].
pub fn parse(name: &str, args: &[String]) -> Result<Control, String> {
    let mut flags = Flags::default();
    let mut words = Vec::new();
    let mut args = args.iter().map(String::as_str);
    let timed = matches!(name, "light" | "rumble" | "trigger");
    while let Some(arg) = args.next() {
        match arg {
            "--full" => flags.full = true,
            "--lightbar-reset" => {
                flags.lightbar_reset = Some(match args.next() {
                    Some("setup") => LightbarReset::Setup,
                    Some("leds") => LightbarReset::ReleaseLeds,
                    _ => return Err("после --lightbar-reset нужно setup или leds".into()),
                })
            }
            "--seconds" if timed => flags.seconds = Some(seconds(arg, args.next())?),
            "--period" if name == "light" => flags.period = Some(seconds(arg, args.next())?),
            "--left" if name == "rumble" => flags.left = Some(strength(arg, args.next())?),
            "--right" if name == "rumble" => flags.right = Some(strength(arg, args.next())?),
            "--rumble" if name == "rumble" => {
                flags.rumble = Some(match args.next() {
                    Some("v1") => RumbleMode::Legacy,
                    Some("v2") => RumbleMode::V2,
                    _ => return Err("после --rumble нужно v1 или v2".into()),
                })
            }
            other if other.starts_with("--") => return Err(format!("лишний аргумент: {other}")),
            other => words.push(other),
        }
    }
    let action = match (name, words.as_slice()) {
        ("light", ["breathe", color]) => Action::Animate {
            effect: LightEffect::Breathe {
                color: rgb(color)?,
                period: flags.period.unwrap_or(BREATHE_PERIOD),
            },
            time: flags.seconds,
        },
        ("light", ["rainbow"]) => Action::Animate {
            effect: LightEffect::Rainbow {
                period: flags.period.unwrap_or(RAINBOW_PERIOD),
            },
            time: flags.seconds,
        },
        ("light", [color]) => {
            if flags.seconds.is_some() || flags.period.is_some() {
                return Err("--seconds и --period нужны только для breathe и rainbow".into());
            }
            Action::Color(rgb(color)?)
        }
        ("players", [n]) => Action::Players(
            n.parse()
                .ok()
                .and_then(player_pattern)
                .ok_or("номер игрока: от 0 (выключить) до 5")?,
        ),
        ("rumble", []) => Action::Rumble {
            left: flags.left.unwrap_or(RUMBLE_STRENGTH),
            right: flags.right.unwrap_or(RUMBLE_STRENGTH),
            time: flags.seconds.unwrap_or(RUMBLE_TIME),
            mode: flags.rumble,
        },
        ("trigger", [side, effect @ ..]) if !effect.is_empty() => {
            let (right, left) = match *side {
                "right" => (true, false),
                "left" => (false, true),
                "both" => (true, true),
                _ => return Err("триггер: left, right или both".into()),
            };
            let effect = trigger(effect)?;
            Action::Trigger {
                right: right.then(|| effect.clone()),
                left: left.then_some(effect),
                time: flags.seconds,
            }
        }
        ("reset", []) => Action::Reset,
        _ => {
            return Err(format!(
                "неверные аргументы команды {name}, см. padlite --help"
            ))
        }
    };
    Ok(Control {
        action,
        full: flags.full,
        lightbar_reset: flags.lightbar_reset.unwrap_or(LightbarReset::Setup),
    })
}

fn seconds(flag: &str, value: Option<&str>) -> Result<Duration, String> {
    value
        .and_then(|v| v.parse::<f64>().ok())
        .and_then(|v| Duration::try_from_secs_f64(v).ok())
        .filter(|d| !d.is_zero())
        .ok_or_else(|| format!("после {flag} нужно число секунд больше 0"))
}

fn strength(flag: &str, value: Option<&str>) -> Result<u8, String> {
    value
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| format!("после {flag} нужно число от 0 до 255"))
}

fn rgb(text: &str) -> Result<[u8; 3], String> {
    parse_color(text).ok_or_else(|| format!("цвет задаётся как rrggbb, например ff8000: {text}"))
}

/// Имя пресета или режим с числами. Диапазоны проверяет `padlite_core`.
fn trigger(words: &[&str]) -> Result<TriggerEffect, String> {
    let unknown = || {
        format!(
            "неизвестный эффект. Пресеты: {}.\n{TRIGGER_HELP}",
            TRIGGER_PRESETS.join(", ")
        )
    };
    let Some((&name, numbers)) = words.split_first() else {
        return Err(unknown());
    };
    if numbers.is_empty() {
        return TriggerEffect::preset(name).ok_or_else(unknown);
    }
    let numbers: Vec<u8> = numbers
        .iter()
        .map(|n| n.parse())
        .collect::<Result<_, _>>()
        .map_err(|_| format!("параметры эффекта это целые числа.\n{TRIGGER_HELP}"))?;
    let effect = match (name, numbers.as_slice()) {
        ("feedback", &[position, strength]) => TriggerEffect::Feedback { position, strength },
        ("weapon", &[start, end, strength]) => TriggerEffect::Weapon {
            start,
            end,
            strength,
        },
        ("vibration", &[position, amplitude, frequency]) => TriggerEffect::Vibration {
            position,
            amplitude,
            frequency,
        },
        ("multi-feedback", zones) => TriggerEffect::MultiFeedback {
            zones: zones.try_into().map_err(|_| unknown())?,
        },
        ("multi-vibration", [zones @ .., frequency]) => TriggerEffect::MultiVibration {
            zones: zones.try_into().map_err(|_| unknown())?,
            frequency: *frequency,
        },
        ("bow", &[start, end, strength, snap]) => TriggerEffect::Bow {
            start,
            end,
            strength,
            snap,
        },
        ("gallop", &[start, end, first, second, frequency]) => TriggerEffect::Galloping {
            start,
            end,
            first,
            second,
            frequency,
        },
        ("machine", &[start, end, amp_a, amp_b, frequency, period]) => TriggerEffect::Machine {
            start,
            end,
            amp_a,
            amp_b,
            frequency,
            period,
        },
        _ => return Err(unknown()),
    };
    effect
        .encode()
        .map_err(|_| format!("значение вне диапазона.\n{TRIGGER_HELP}"))?;
    Ok(effect)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(line: &str) -> Result<Control, String> {
        let args: Vec<String> = line.split_whitespace().map(String::from).collect();
        parse(&args[0], &args[1..])
    }

    #[test]
    fn defaults() {
        let control = command("rumble").unwrap();
        assert!(!control.full);
        assert_eq!(control.lightbar_reset, LightbarReset::Setup);
        assert_eq!(
            control.action,
            Action::Rumble {
                left: 128,
                right: 128,
                time: Duration::from_secs(1),
                mode: None
            }
        );
    }

    #[test]
    fn preset_and_mode_with_same_name() {
        for (line, effect) in [
            ("trigger left weapon", TriggerEffect::preset("weapon")),
            (
                "trigger left weapon 2 5 8",
                Some(TriggerEffect::Weapon {
                    start: 2,
                    end: 5,
                    strength: 8,
                }),
            ),
        ] {
            let expected = Action::Trigger {
                right: None,
                left: effect,
                time: None,
            };
            assert_eq!(command(line).unwrap().action, expected);
        }
    }

    #[test]
    fn accepted() {
        for line in [
            "light #FF8000 --full --lightbar-reset leds",
            "light breathe ff0000 --period 0.5 --seconds 2",
            "light rainbow",
            "players 0",
            "rumble --left 0 --right 255 --seconds 60 --rumble v2",
            "trigger both multi-feedback 0 1 2 3 4 5 6 7 8 0 --seconds 1.5",
            "trigger right multi-vibration 0 1 2 3 4 5 6 7 8 0 20",
            "reset",
        ] {
            assert!(command(line).is_ok(), "{line}");
        }
    }

    #[test]
    fn rejected() {
        for line in [
            "light",
            "light red",
            "light ff0000 --seconds 1",
            "light breathe",
            "light rainbow --period 0",
            "light rainbow --period nan",
            "light rainbow --seconds -1",
            "light rainbow --seconds 1e300",
            "players",
            "players 6",
            "rumble --left 256",
            "rumble 5",
            "rumble --period 1",
            "trigger",
            "trigger left",
            "trigger up off",
            "trigger left nope",
            "trigger left weapon 1 5 8",
            "trigger left feedback 1",
            "trigger left feedback 1 256",
            "trigger left multi-feedback 1 2",
            "reset now",
            "reset --seconds 1",
        ] {
            assert!(command(line).is_err(), "{line}");
        }
    }
}
