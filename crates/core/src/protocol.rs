//! Сообщения named pipe: строки JSON (SPEC, «Интерфейсы волны 3»).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Config, ControllerCapabilities, InputView, MouseMap, Profile, SettingField, Settings};

/// Имя общее на весь компьютер: daemon одновременно работает только в одном сеансе
/// Windows (SPEC, «Интерфейсы волны 3»).
pub const PIPE_NAME: &str = r"\\.\pipe\padlite";
pub const PROTOCOL_VERSION: u32 = 1;
/// Предел длины строки запроса в байтах, без '\n'.
pub const MAX_LINE: usize = 65536;
/// Предел для строк, несущих все профили сразу: запроса `import_profiles` и
/// состояния. Самый большой допустимый набор профилей меньше 300 КБ.
pub const MAX_PROFILES_LINE: usize = MAX_LINE * 8;

/// Предел длины запроса по его началу, поэтому годится и для недочитанной строки.
/// Длинным может быть только `import_profiles`, записанный как [`Request::to_line`].
pub fn request_line_limit(line: &[u8]) -> usize {
    let import = line.strip_prefix(br#"{"v":1,"id":"#).is_some_and(|rest| {
        // в u64 не больше 20 цифр
        let digits = rest.iter().take(20).take_while(|b| b.is_ascii_digit());
        rest[digits.count()..].starts_with(br#","type":"import_profiles","#)
    });
    if import {
        MAX_PROFILES_LINE
    } else {
        MAX_LINE
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub v: u32,
    pub id: u64,
    #[serde(flatten)]
    pub body: RequestBody,
}

#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RequestBody {
    GetState,
    Subscribe {
        #[serde(default)]
        input: bool,
    },
    Apply {
        settings: Settings,
    },
    ClearSettings {
        fields: Vec<SettingField>,
    },
    Rumble {
        left: u8,
        right: u8,
        ms: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pad: Option<u32>,
    },
    Configure {
        full_bluetooth: Option<bool>,
        low_battery_percent: Option<u8>,
        mic_button: Option<bool>,
        autostart: Option<bool>,
        #[serde(default)]
        auto_switch: Option<bool>,
        #[serde(default)]
        mouse: Option<MouseMap>,
        #[serde(default)]
        minimize_to_tray: Option<bool>,
        #[serde(default)]
        udp_enabled: Option<bool>,
        #[serde(default)]
        udp_port: Option<u16>,
        #[serde(default)]
        dsu_enabled: Option<bool>,
        #[serde(default)]
        dsu_port: Option<u16>,
        #[serde(default)]
        virtual_pad: Option<bool>,
        #[serde(default)]
        hide_pad: Option<bool>,
    },
    PowerOff {
        pad: u32,
    },
    Shutdown,
    SaveProfile {
        profile: Profile,
    },
    DeleteProfile {
        name: String,
    },
    RenameProfile {
        old_name: String,
        new_name: String,
    },
    DuplicateProfile {
        name: String,
    },
    LoadStarterProfiles,
    ActivateProfile {
        name: Option<String>,
    },
    ImportProfiles {
        profiles: Vec<Profile>,
    },
    /// Полный сброс всех настроек и пресетов к заводским значениям по умолчанию.
    ResetAll,
}

impl Request {
    /// JSON в одну строку без '\n'.
    pub fn to_line(&self) -> String {
        // в этих типах нет ничего, что не записывается в JSON
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ProtocolError {
    TooLong,
    BadJson,
    BadVersion { id: u64 },
}

pub fn parse_request(line: &str) -> Result<Request, ProtocolError> {
    if line.len() > request_line_limit(line.as_bytes()) {
        return Err(ProtocolError::TooLong);
    }
    // глубину вложенности ограничивает serde_json
    let value: Value = serde_json::from_str(line).map_err(|_| ProtocolError::BadJson)?;
    // версия проверяется до разбора запроса: в другой версии он может выглядеть иначе
    let number = |name| value.get(name).and_then(Value::as_u64);
    if let (Some(v), Some(id)) = (number("v"), number("id")) {
        if v != u64::from(PROTOCOL_VERSION) {
            return Err(ProtocolError::BadVersion { id });
        }
    }
    // serde допускает числовой индекс варианта для #[serde(tag = "type")]
    if !value.get("type").is_some_and(Value::is_string) {
        return Err(ProtocolError::BadJson);
    }
    serde_json::from_value(value).map_err(|_| ProtocolError::BadJson)
}

#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    State {
        v: u32,
        id: Option<u64>,
        pads: Vec<PadState>,
        config: Config,
        autostart: bool,
        mic_muted: Option<bool>,
        #[serde(default)]
        auto_profile: Option<String>,
        #[serde(default)]
        problems: Vec<String>,
        #[serde(default)]
        mouse_paused: bool,
        /// Статус движка USB Audio Haptics ("off", "active", "usb_required", "feedback_loop_guard", …).
        #[serde(default)]
        haptics_status: String,
        /// Xbox-геймпад для всех игр: "off", "no_pad", "paused", "starting", "active",
        /// "no_driver", "error".
        #[serde(default)]
        virtual_status: String,
        /// Скрытие настоящего геймпада: "off", "waiting", "active", "no_driver", "busy",
        /// "inverse", "foreign", "denied", "error".
        #[serde(default)]
        hide_status: String,
    },
    Input {
        v: u32,
        pad: u32,
        input: InputView,
        /// Измеренная частота входящих HID-отчётов в Гц (если уже известна).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hz: Option<u16>,
    },
    Ok {
        v: u32,
        id: u64,
    },
    Error {
        v: u32,
        id: Option<u64>,
        code: String,
        message: String,
    },
}

impl ServerMessage {
    /// Разбирает строку сервера; `None`: не сообщение этой версии протокола.
    pub fn from_line(line: &[u8]) -> Option<ServerMessage> {
        // serde принял бы и массив значений по порядку полей
        if !line.starts_with(b"{") {
            return None;
        }
        serde_json::from_slice(line).ok()
    }

    /// JSON в одну строку без '\n'.
    pub fn to_line(&self) -> String {
        // в этих типах нет ничего, что не записывается в JSON
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PadState {
    pub id: u32,
    /// "dualsense", "dualsense-edge", "dualshock4", "switch-pro" или "generic-hid".
    pub model: String,
    /// "usb" или "bt".
    pub bus: String,
    /// Доступны все функции: USB или идут отчёты `0x31`.
    pub full: bool,
    pub battery_percent: Option<u8>,
    /// "discharging", "charging", "full", "not_charging", "error", "unknown".
    pub charging: String,
    /// `true` только для аппаратно проверенных моделей (DualSense).
    #[serde(default)]
    pub verified: bool,
    /// Карта поддерживаемых аппаратных функций для адаптации интерфейса.
    #[serde(default)]
    pub capabilities: ControllerCapabilities,
}
