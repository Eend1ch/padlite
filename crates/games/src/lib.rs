//! Разбор exe, античиты, установка DLL в папку игры, список игр.
//! Интерфейсы: docs/SPEC.md, «Интерфейсы волны 5А». Только `std`.

mod anticheat;
mod install;
mod list;
mod pe;

use std::fmt;
use std::path::PathBuf;

pub use anticheat::anticheat;
pub use install::{check, disable, enable, installed};
pub use pe::inspect_exe;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arch {
    X86,
    X64,
}

/// Порядок объявления = порядок сортировки.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum XInputDll {
    V1_1,
    V1_2,
    V1_3,
    V1_4,
    V9_1_0,
}

impl XInputDll {
    pub const ALL: [XInputDll; 5] = [Self::V1_1, Self::V1_2, Self::V1_3, Self::V1_4, Self::V9_1_0];

    pub fn file_name(self) -> &'static str {
        match self {
            Self::V1_1 => "xinput1_1.dll",
            Self::V1_2 => "xinput1_2.dll",
            Self::V1_3 => "xinput1_3.dll",
            Self::V1_4 => "xinput1_4.dll",
            Self::V9_1_0 => "xinput9_1_0.dll",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExeInfo {
    pub arch: Arch,
    pub imports: Vec<XInputDll>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeError {
    NotPe,
    UnsupportedArch(u16),
    Truncated,
}

/// Имена, под которыми кладётся DLL: что импортирует игра. Если ничего (грузит
/// сама во время работы), то самые частые.
pub fn dll_names(info: &ExeInfo) -> Vec<XInputDll> {
    if info.imports.is_empty() {
        vec![XInputDll::V1_3, XInputDll::V1_4, XInputDll::V9_1_0]
    } else {
        info.imports.clone()
    }
}

/// По этой строке своя DLL отличается от чужой.
pub const MARKER: &[u8] = b"PadLite-XInput-Proxy-v1";

pub fn is_ours(bytes: &[u8]) -> bool {
    bytes.windows(MARKER.len()).any(|w| w == MARKER)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sources {
    pub x86: PathBuf,
    pub x64: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameCheck {
    pub arch: Arch,
    pub dlls: Vec<XInputDll>,
    pub enabled: bool,
    pub anticheat: Vec<String>,
    pub foreign: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameError {
    NotExe,
    Pe(PeError),
    SystemFolder,
    AntiCheat(Vec<String>),
    Foreign(Vec<String>),
    SourceMissing,
    /// Свои DLL или другие программы в папке игры другой разрядности.
    ArchConflict(Vec<String>),
    Io(String),
}

impl fmt::Display for GameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GameError::NotExe => f.write_str("это не программа: выберите файл игры .exe"),
            GameError::Pe(PeError::NotPe) => {
                f.write_str("файл не похож на программу Windows: выберите сам exe игры")
            }
            GameError::Pe(PeError::UnsupportedArch(machine)) => write!(
                f,
                "разрядность программы не поддерживается (код {machine:#06x}): \
                 нужна 32- или 64-битная игра"
            ),
            GameError::Pe(PeError::Truncated) => f.write_str(
                "файл программы повреждён или неполон: проверьте целостность файлов игры",
            ),
            GameError::SystemFolder => f.write_str(
                "это папка Windows, в неё ничего не записывается: выберите exe в папке игры",
            ),
            GameError::AntiCheat(names) => write!(
                f,
                "найден античит ({}): включить нельзя, иначе возможна блокировка в игре",
                names.join(", ")
            ),
            GameError::Foreign(names) => write!(
                f,
                "в папке игры уже есть чужие файлы ({}): они не изменены; \
                 уберите их сами, если они не нужны",
                names.join(", ")
            ),
            GameError::SourceMissing => f.write_str(
                "не найдена DLL PadLite нужной разрядности: \
                 скачайте программу заново или соберите её",
            ),
            GameError::ArchConflict(names) => write!(
                f,
                "в папке игры есть файлы другой разрядности ({}), а имя DLL у них общее: \
                 включить нельзя; если это DLL PadLite, сначала нажмите «Выключить»",
                names.join(", ")
            ),
            GameError::Io(text) => write!(
                f,
                "не удалось прочитать или записать файл: \
                 закройте игру и проверьте доступ к папке ({text})"
            ),
        }
    }
}

impl std::error::Error for GameError {}

pub const MAX_GAMES: usize = 100;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameList {
    pub games: Vec<PathBuf>,
}
