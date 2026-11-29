//! Перевод в формат XInput (SPEC, «Волна 5А»).

use crate::{ControllerTuning, Dpad, InputState, Rumble};

/// Раскладка полей как у `XINPUT_GAMEPAD`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct XGamepad {
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub lx: i16,
    pub ly: i16,
    pub rx: i16,
    pub ry: i16,
}

/// `guide`: передавать ли PS как кнопку Guide.
pub fn to_xinput(state: &InputState, guide: bool) -> XGamepad {
    to_xinput_tuned(state, guide, None, (0.0, 0.0))
}

/// Перевод в XInput с опциональным тюнингом стиков (мёртвые зоны, кривые) и добавкой от гироскопа.
pub fn to_xinput_tuned(
    state: &InputState,
    guide: bool,
    tuning: Option<&ControllerTuning>,
    gyro_right: (f32, f32),
) -> XGamepad {
    let b = &state.buttons;
    let dpad = match b.dpad {
        Dpad::None => 0x0000,
        Dpad::Up => 0x0001,
        Dpad::UpRight => 0x0009,
        Dpad::Right => 0x0008,
        Dpad::DownRight => 0x000A,
        Dpad::Down => 0x0002,
        Dpad::DownLeft => 0x0006,
        Dpad::Left => 0x0004,
        Dpad::UpLeft => 0x0005,
    };
    let mut buttons = [
        (b.options, 0x0010),
        (b.create, 0x0020),
        (b.l3, 0x0040),
        (b.r3, 0x0080),
        (b.l1, 0x0100),
        (b.r1, 0x0200),
        (b.ps && guide, 0x0400),
        (b.cross, 0x1000),
        (b.circle, 0x2000),
        (b.square, 0x4000),
        (b.triangle, 0x8000),
    ]
    .iter()
    .filter(|(pressed, _)| *pressed)
    .fold(dpad, |all, (_, bit)| all | bit);

    // DualSense Edge: переназначение лепестков и Fn1/Fn2 на стандартные кнопки XInput.
    if let Some(t) = tuning {
        for (pressed, action) in t.edge_remap.slots(state) {
            if pressed {
                buttons |= action.xinput_bit();
            }
        }
    }

    let (lx, ly, rx, ry) = if let Some(t) = tuning {
        let to_i16 = |v: f32| (v.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        let (lx_f, ly_f) = t.left_stick.apply(state.left_stick.x, state.left_stick.y);
        let (rx_f, ry_f) = t
            .right_stick
            .apply(state.right_stick.x, state.right_stick.y);
        // У DualSense Y направлен вниз, у XInput — вверх; `gyro_right.1` уже Y вверх.
        (
            to_i16(lx_f),
            to_i16(-ly_f),
            to_i16((rx_f + gyro_right.0).clamp(-1.0, 1.0)),
            to_i16((-ry_f + gyro_right.1).clamp(-1.0, 1.0)),
        )
    } else {
        // 0..=255 растягивается ровно на весь диапазон i16
        let scaled = |v: u8| i32::from(v) * 257;
        let x = |v: u8| (scaled(v) - 32768) as i16;
        // у XInput ось Y направлена вверх
        let y = |v: u8| (32767 - scaled(v)) as i16;
        (
            x(state.left_stick.x),
            y(state.left_stick.y),
            x(state.right_stick.x),
            y(state.right_stick.y),
        )
    };
    XGamepad {
        buttons,
        left_trigger: state.l2,
        right_trigger: state.r2,
        lx,
        ly,
        rx,
        ry,
    }
}

/// `low` и `high`: скорости левого и правого моторов XInput.
pub fn xinput_rumble(low: u16, high: u16) -> Rumble {
    Rumble {
        left: (low >> 8) as u8,
        right: (high >> 8) as u8,
    }
}
