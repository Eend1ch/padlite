//! Состояние ввода для визуализатора (SPEC, «Интерфейсы волны 3»).

use serde::{Deserialize, Serialize};

use crate::{Buttons, Calibration, Dpad, InputState};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InputView {
    pub lx: u8,
    pub ly: u8,
    pub rx: u8,
    pub ry: u8,
    pub l2: u8,
    pub r2: u8,
    /// Нажатые кнопки: крестовина первой, дальше в порядке полей [`Buttons`].
    pub buttons: Vec<String>,
    pub gyro: Option<[f32; 3]>,
    pub accel: Option<[f32; 3]>,
    /// Только активные касания.
    pub touch: Vec<[u16; 2]>,
}

impl InputView {
    pub fn new(state: &InputState, calibration: &Calibration) -> InputView {
        let motion = state.sensors.as_ref().map(|s| calibration.apply(s));
        InputView {
            lx: state.left_stick.x,
            ly: state.left_stick.y,
            rx: state.right_stick.x,
            ry: state.right_stick.y,
            l2: state.l2,
            r2: state.r2,
            buttons: pressed(&state.buttons),
            gyro: motion.as_ref().map(|m| m.gyro_dps),
            accel: motion.as_ref().map(|m| m.accel_g),
            touch: state
                .touch
                .iter()
                .flatten()
                .filter(|t| t.active)
                .map(|t| [t.x, t.y])
                .collect(),
        }
    }
}

fn pressed(b: &Buttons) -> Vec<String> {
    let dpad = match b.dpad {
        Dpad::None => None,
        Dpad::Up => Some("up"),
        Dpad::UpRight => Some("up_right"),
        Dpad::Right => Some("right"),
        Dpad::DownRight => Some("down_right"),
        Dpad::Down => Some("down"),
        Dpad::DownLeft => Some("down_left"),
        Dpad::Left => Some("left"),
        Dpad::UpLeft => Some("up_left"),
    };
    let flags = [
        (b.square, "square"),
        (b.cross, "cross"),
        (b.circle, "circle"),
        (b.triangle, "triangle"),
        (b.l1, "l1"),
        (b.r1, "r1"),
        (b.l2, "l2"),
        (b.r2, "r2"),
        (b.create, "create"),
        (b.options, "options"),
        (b.l3, "l3"),
        (b.r3, "r3"),
        (b.ps, "ps"),
        (b.touchpad, "touchpad"),
        (b.mic, "mic"),
        (b.fn1, "fn1"),
        (b.fn2, "fn2"),
        (b.back_left, "back_left"),
        (b.back_right, "back_right"),
    ];
    dpad.into_iter()
        .chain(flags.into_iter().filter(|f| f.0).map(|f| f.1))
        .map(String::from)
        .collect()
}
