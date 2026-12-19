//! Разбор отчётов DualSense и логика без Windows API.
//! Интерфейсы: docs/SPEC.md, «Интерфейсы волны 1», «волны 2» и «волны 3»; протокол: docs/protocol.md.

mod background;
mod battery;
mod calibration;
mod doctor;
mod drivers;
mod dsu;
mod dualsense_usb;
mod dump;
mod haptics;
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
mod tuning;
mod usbip;
mod view;
mod xinput;

pub use background::{autostart_command, bt_power_off_report, LowBattery, Throttle};
pub use battery::{parse_battery, Battery, BatteryFilter, ChargeStatus};
pub use calibration::{Calibration, Motion};
pub use doctor::{diagnose, DoctorFacts, Finding, Severity};
pub use drivers::{
    driver, from_multi_sz, hid_instance_id, install_outcome, install_outcome_for, plan_hide,
    plan_release, to_multi_sz, Driver, DriverPackage, ForeignDevices, HideLists, HideRecord,
    InstallOutcome, InstallerKind, DRIVERS,
};
pub use dsu::{
    encode_dsu_motor_count, encode_dsu_pad_data, encode_dsu_port_info, encode_dsu_version,
    parse_dsu_request, DsuRequest, DsuSlotMeta, DSU_DEFAULT_PORT, DSU_MAGIC_CLIENT,
    DSU_MAGIC_SERVER, DSU_MAX_SLOTS, DSU_MSG_MOTOR_COUNT, DSU_MSG_PAD_DATA, DSU_MSG_PORTS_INFO,
    DSU_MSG_RUMBLE, DSU_MSG_VERSION, DSU_VERSION,
};
pub use dualsense_usb::{
    bt_feature_to_usb, bt_report_to_usb_input, default_feature_map, is_blocked_bt_feature,
    neutral_usb_input, usb_feature_to_bt, usb_output_to_bt_31, ControlEffect, ControlOutcome,
    Ds5ControlState, DS5_CONFIG_DESC, DS5_DEVICE_DESC, DS5_DEVICE_QUALIFIER, DS5_HID_DESC,
    DS5_HID_REPORT_DESC, DS5_LIVE_FEATURES, VIRTUAL_DS5_BUSID, VIRTUAL_DS5_INFO,
};
pub use dump::{dump_header, dump_line};
pub use haptics::{
    bt_haptics_is_silent, build_bt_haptics_32, build_bt_haptics_33, build_bt_haptics_39,
    render_4ch_haptics, soft_clip, AudioHapticsConfig, BiquadLowPass, BtHapticsDecimator,
    HapticsStatus, LinearResampler, BT_HAPTICS_CHUNK_BYTES, BT_HAPTICS_DECIMATION,
    BT_HAPTICS_DOUBLE_CHUNK_BYTES, BT_HAPTICS_REPORT_32_LEN, BT_HAPTICS_REPORT_33_LEN,
    BT_HAPTICS_REPORT_39_LEN, BT_HAPTICS_SAMPLE_RATE, DEFAULT_CUTOFF_HZ, DEFAULT_INTENSITY_PCT,
    HAPTICS_SAMPLE_RATE, MAX_CUTOFF_HZ, MAX_INTENSITY_PCT, MIN_CUTOFF_HZ,
};
pub use input::{
    parse_input, parse_input_for, Buttons, Dpad, InputState, RawSensors, ReportKind, Stick, Touch,
};
pub use light::{parse_color, LightEffect};
pub use mac::Mac;
pub use mic::{mic_led, toggle_mic, MicButton, MicEndpoint, MicLed};
pub use mouse::{
    key_code, Action, Binding, GyroMode, Mapper, MouseButton, MouseMap, OutEvent, StickMouse,
    KEY_NAMES,
};
pub use output::{
    build_output, build_output_for, player_pattern, reset_command, rumble_duration, rumble_mode,
    write_allowed, LightbarReset, OutputCommand, Rumble, RumbleMode, MAX_RUMBLE,
};
pub use protocol::{
    parse_request, request_line_limit, PadState, ProtocolError, Request, RequestBody,
    ServerMessage, MAX_LINE, MAX_PROFILES_LINE, PIPE_NAME, PROTOCOL_VERSION,
};
pub use registry::{Change, Connection, Pad, PadId, Registry};
pub use settings::{
    file_name_of, starter_profiles, Config, LightSetting, Profile, SettingField, Settings,
    MAX_PROFILES,
};
pub use sticks::{circle_report, rest_report, CircleReport, Drift, RestReport};
pub use transfer::{
    export_profile, export_profiles, import_profiles, PROFILE_FILE_FORMAT, PROFILE_FILE_VERSION,
};
pub use trigger::{TriggerEffect, TriggerError, TRIGGER_PRESETS};
pub use tuning::{
    ControllerTuning, DeadzoneShape, EdgeButtonAction, EdgeRemap, GyroActivation, GyroFilter,
    GyroOutputMode, GyroTuning, ResponseCurve, SmartReload, StickTuning, UdpPacket,
    DEFAULT_UDP_PORT, EDGE_TARGET_BUTTONS, SMART_RELOAD_BUTTONS, UDP_MAX_PACKET,
};
pub use usbip::{
    encode_ret_submit, encode_ret_unlink, parse_op_header, parse_urb_header, parse_usbip_port,
    UsbIpDeviceInfo, UsbIpHeader, UsbIpIsoPacket, OP_REP_DEVLIST, OP_REP_IMPORT, OP_REQ_DEVLIST,
    OP_REQ_IMPORT, USBIP_CMD_SUBMIT, USBIP_CMD_UNLINK, USBIP_DIR_IN, USBIP_DIR_OUT,
    USBIP_ECONNRESET, USBIP_EPIPE, USBIP_ISO_NONE, USBIP_PORT, USBIP_RET_SUBMIT, USBIP_RET_UNLINK,
    USBIP_SPEED_HIGH, USBIP_VERSION,
};
pub use view::InputView;
pub use xinput::{to_xinput, to_xinput_tuned, xinput_rumble, XGamepad};

use serde::{Deserialize, Serialize};

pub const VENDOR_ID: u16 = 0x054C;
pub const NINTENDO_VENDOR_ID: u16 = 0x057E;
const MICROSOFT_VENDOR_ID: u16 = 0x045E;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationStatus {
    Verified,
    ExperimentalUnverified,
}

/// Аппаратные возможности контроллера: UI и daemon опираются на эту карту.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ControllerCapabilities {
    pub adaptive_triggers: bool,
    pub audio_haptics: bool,
    pub lightbar: bool,
    pub player_leds: bool,
    pub touchpad: bool,
    pub gyro: bool,
    pub rumble: bool,
    pub extra_buttons: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Model {
    DualSense,
    DualSenseEdge,
    DualShock4,
    SwitchPro,
    GenericHid,
}

impl Model {
    pub const fn slug(self) -> &'static str {
        match self {
            Self::DualSense => "dualsense",
            Self::DualSenseEdge => "dualsense-edge",
            Self::DualShock4 => "dualshock4",
            Self::SwitchPro => "switch-pro",
            Self::GenericHid => "generic-hid",
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::DualSense => "DualSense",
            Self::DualSenseEdge => "DualSense Edge",
            Self::DualShock4 => "DualShock 4",
            Self::SwitchPro => "Switch Pro Controller",
            Self::GenericHid => "Generic HID Gamepad",
        }
    }

    pub const fn is_dualsense_family(self) -> bool {
        matches!(self, Self::DualSense | Self::DualSenseEdge)
    }

    pub const fn verification(self) -> VerificationStatus {
        match self {
            Self::DualSense => VerificationStatus::Verified,
            Self::DualSenseEdge | Self::DualShock4 | Self::SwitchPro | Self::GenericHid => {
                VerificationStatus::ExperimentalUnverified
            }
        }
    }

    pub const fn is_verified(self) -> bool {
        matches!(self.verification(), VerificationStatus::Verified)
    }

    pub const fn capabilities(self) -> ControllerCapabilities {
        match self {
            Self::DualSense => ControllerCapabilities {
                adaptive_triggers: true,
                audio_haptics: true,
                lightbar: true,
                player_leds: true,
                touchpad: true,
                gyro: true,
                rumble: true,
                extra_buttons: false,
            },
            Self::DualSenseEdge => ControllerCapabilities {
                adaptive_triggers: true,
                audio_haptics: true,
                lightbar: true,
                player_leds: true,
                touchpad: true,
                gyro: true,
                rumble: true,
                extra_buttons: true,
            },
            Self::DualShock4 => ControllerCapabilities {
                adaptive_triggers: false,
                audio_haptics: false,
                lightbar: true,
                player_leds: false,
                touchpad: true,
                gyro: true,
                rumble: true,
                extra_buttons: false,
            },
            Self::SwitchPro => ControllerCapabilities {
                adaptive_triggers: false,
                audio_haptics: false,
                lightbar: false,
                player_leds: false,
                touchpad: false,
                gyro: true,
                rumble: true,
                extra_buttons: false,
            },
            Self::GenericHid => ControllerCapabilities {
                adaptive_triggers: false,
                audio_haptics: false,
                lightbar: false,
                player_leds: false,
                touchpad: false,
                gyro: false,
                rumble: false,
                extra_buttons: false,
            },
        }
    }
}

pub fn identify(vid: u16, pid: u16) -> Option<Model> {
    match (vid, pid) {
        (VENDOR_ID, 0x0CE6) => Some(Model::DualSense),
        (VENDOR_ID, 0x0DF2) => Some(Model::DualSenseEdge),
        (VENDOR_ID, 0x05C4 | 0x09CC) => Some(Model::DualShock4),
        (NINTENDO_VENDOR_ID, 0x2009) => Some(Model::SwitchPro),
        _ => None,
    }
}

/// Определяет модель по VID/PID и HID Usage Page/Usage (для сторонних HID-геймпадов).
pub fn identify_hid(vid: u16, pid: u16, usage_page: u16, usage: u16) -> Option<Model> {
    if let Some(known) = identify(vid, pid) {
        return Some(known);
    }
    // Не перехватываем родные Xbox-контроллеры Microsoft (они уже нативно работают в XInput).
    if vid == MICROSOFT_VENDOR_ID {
        return None;
    }
    // Generic Desktop Controls (0x01) -> Game Pad (0x05) или Joystick (0x04).
    if usage_page == 0x01 && (usage == 0x05 || usage == 0x04) {
        return Some(Model::GenericHid);
    }
    None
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
