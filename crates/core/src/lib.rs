//! Разбор отчётов DualSense и логика без Windows API.
//! Интерфейсы: docs/SPEC.md, «Интерфейсы волны 1», «волны 2» и «волны 3»; протокол: docs/protocol.md.

mod background;
mod battery;
mod calibration;
mod doctor;
mod dump;
mod input;
mod light;
mod mac;
mod mic;
mod mouse;
mod output;
mod protocol;
mod registry;
mod settings;
mod sticks;
mod transfer;
mod trigger;
mod view;
mod xinput;

pub use background::{autostart_command, bt_power_off_report, LowBattery, Throttle};
pub use battery::{parse_battery, Battery, BatteryFilter, ChargeStatus};
pub use calibration::{Calibration, Motion};
pub use doctor::{diagnose, DoctorFacts, Finding, Severity};
pub use dump::{dump_header, dump_line};
pub use input::{parse_input, Buttons, Dpad, InputState, RawSensors, ReportKind, Stick, Touch};
pub use light::{parse_color, LightEffect};
pub use mac::Mac;
pub use mic::{mic_led, toggle_mic, MicButton, MicEndpoint, MicLed};
pub use mouse::{
    key_code, Action, Binding, GyroMode, Mapper, MouseButton, MouseMap, OutEvent, StickMouse,
    KEY_NAMES,
};
pub use output::{
    build_output, player_pattern, reset_command, rumble_duration, rumble_mode, write_allowed,
    LightbarReset, OutputCommand, Rumble, RumbleMode, MAX_RUMBLE,
};
pub use protocol::{
    parse_request, request_line_limit, PadState, ProtocolError, Request, RequestBody,
    ServerMessage, MAX_LINE, MAX_PROFILES_LINE, PIPE_NAME, PROTOCOL_VERSION,
};
pub use registry::{Change, Connection, Pad, PadId, Registry};
pub use settings::file_name_of;
pub use settings::{Config, LightSetting, Profile, SettingField, Settings, MAX_PROFILES};
pub use sticks::{circle_report, rest_report, CircleReport, Drift, RestReport};
pub use transfer::{export_profiles, import_profiles, PROFILE_FILE_FORMAT, PROFILE_FILE_VERSION};
pub use trigger::{TriggerEffect, TriggerError, TRIGGER_PRESETS};
pub use view::InputView;
pub use xinput::{to_xinput, xinput_rumble, XGamepad};

pub const VENDOR_ID: u16 = 0x054C;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Model {
    DualSense,
    DualSenseEdge,
}

pub fn identify(vid: u16, pid: u16) -> Option<Model> {
    match (vid, pid) {
        (VENDOR_ID, 0x0CE6) => Some(Model::DualSense),
        (VENDOR_ID, 0x0DF2) => Some(Model::DualSenseEdge),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bus {
    Usb,
    Bluetooth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    Empty,
    UnknownReportId(u8),
    TooShort { expected: usize, got: usize },
    BadCrc,
}

// CRC32 по Bluetooth: байт-префикс, затем данные отчёта; в отчёте лежит LE (protocol.md §4).
const BT_INPUT_PREFIX: u8 = 0xA1;
const BT_FEATURE_PREFIX: u8 = 0xA3;
/// Смещения CRC во входном отчёте `0x31` и в feature `0x05`.
const BT_INPUT_CRC_AT: usize = 74;
const CALIBRATION_CRC_AT: usize = 37;

fn bt_crc(prefix: u8, data: &[u8]) -> [u8; 4] {
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(&[prefix]);
    hasher.update(data);
    hasher.finalize().to_le_bytes()
}

/// Вызывающий гарантирует `report.len() >= at + 4`.
fn bt_crc_ok(prefix: u8, report: &[u8], at: usize) -> bool {
    report[at..at + 4] == bt_crc(prefix, &report[..at])
}
