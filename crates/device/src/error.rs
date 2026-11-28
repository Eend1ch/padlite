use std::fmt;

use hidapi::HidError;

/// Ошибка устройства понятным текстом. Путь и серийная строка в неё не попадают.
#[derive(Debug)]
pub enum DeviceError {
    Busy,
    Disconnected,
    Timeout,
    BadReply,
    /// HRESULT от Core Audio.
    Audio(i32),
    Other(String),
}

impl fmt::Display for DeviceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DeviceError::Busy => f.write_str(
                "нет доступа: возможно, геймпад занят другой программой (Steam, DS4Windows, DSX)",
            ),
            DeviceError::Disconnected => f.write_str("геймпад отключён"),
            DeviceError::Timeout => f.write_str("геймпад не ответил вовремя"),
            DeviceError::BadReply => f.write_str("геймпад прислал неверный ответ"),
            DeviceError::Audio(code) => write!(f, "ошибка звука Windows (код {code:#010x})"),
            DeviceError::Other(text) => write!(f, "ошибка устройства: {text}"),
        }
    }
}

impl std::error::Error for DeviceError {}

impl From<std::io::Error> for DeviceError {
    fn from(error: std::io::Error) -> Self {
        // коды Windows
        match error.raw_os_error() {
            // ACCESS_DENIED, SHARING_VIOLATION
            Some(5 | 32) => DeviceError::Busy,
            // FILE_NOT_FOUND, GEN_FAILURE, NO_SUCH_DEVICE, OPERATION_ABORTED, DEVICE_NOT_CONNECTED
            Some(2 | 31 | 433 | 995 | 1167) => DeviceError::Disconnected,
            _ => DeviceError::Other(error.to_string()),
        }
    }
}

impl From<HidError> for DeviceError {
    fn from(error: HidError) -> Self {
        match error {
            HidError::IoError { error } => error.into(),
            HidError::HidApiError { message } => DeviceError::Other(message),
            // остальные варианты могут содержать сведения об устройстве
            _ => DeviceError::Other("сбой hidapi".into()),
        }
    }
}
