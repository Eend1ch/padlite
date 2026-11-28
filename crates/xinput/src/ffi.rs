//! Структуры и коды из `Xinput.h`.

use padlite_core::XGamepad;

pub const SUCCESS: u32 = 0;
pub const BAD_ARGUMENTS: u32 = 160;
pub const NOT_CONNECTED: u32 = 1167;
pub const EMPTY: u32 = 4306;

#[repr(C)]
pub struct State {
    pub packet: u32,
    pub gamepad: XGamepad,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Vibration {
    pub left: u16,
    pub right: u16,
}

#[repr(C)]
pub struct Capabilities {
    pub kind: u8,
    pub sub_type: u8,
    pub flags: u16,
    pub gamepad: XGamepad,
    pub vibration: Vibration,
}

#[repr(C)]
pub struct Battery {
    pub kind: u8,
    pub level: u8,
}

#[repr(C)]
pub struct Keystroke {
    pub virtual_key: u16,
    pub unicode: u16,
    pub flags: u16,
    pub user: u8,
    pub hid_code: u8,
}

// размеры из SDK
const _: () = assert!(size_of::<State>() == 16);
const _: () = assert!(size_of::<Capabilities>() == 20);
const _: () = assert!(size_of::<Keystroke>() == 8);
