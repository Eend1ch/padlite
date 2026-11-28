//! Системная XInput из System32 (в 32-битной игре Windows сама подставляет SysWOW64).

use std::ffi::c_void;
use std::sync::atomic::Ordering;
use std::sync::OnceLock;

use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

use crate::ffi::{Battery, Capabilities, Keystroke, State, Vibration};
use crate::OWN_MODULE;

pub type GetState = unsafe extern "system" fn(u32, *mut State) -> u32;
pub type SetState = unsafe extern "system" fn(u32, *mut Vibration) -> u32;
pub type GetCapabilities = unsafe extern "system" fn(u32, u32, *mut Capabilities) -> u32;
pub type Enable = unsafe extern "system" fn(i32);
pub type GetDSoundGuids = unsafe extern "system" fn(u32, *mut [u8; 16], *mut [u8; 16]) -> u32;
pub type GetBattery = unsafe extern "system" fn(u32, u8, *mut Battery) -> u32;
pub type GetKeystroke = unsafe extern "system" fn(u32, u32, *mut Keystroke) -> u32;
pub type GetAudioIds =
    unsafe extern "system" fn(u32, *mut u16, *mut u32, *mut u16, *mut u32) -> u32;

/// Чего в найденной DLL нет, то `None`.
pub struct System {
    pub get_state: Option<GetState>,
    /// Без имени, ординал 100: состояние вместе с Guide.
    pub get_state_ex: Option<GetState>,
    pub set_state: Option<SetState>,
    pub get_capabilities: Option<GetCapabilities>,
    pub enable: Option<Enable>,
    pub get_dsound_guids: Option<GetDSoundGuids>,
    pub get_battery: Option<GetBattery>,
    pub get_keystroke: Option<GetKeystroke>,
    pub get_audio_ids: Option<GetAudioIds>,
}

/// `None`, если системной XInput нет.
pub fn get() -> Option<&'static System> {
    static SYSTEM: OnceLock<Option<System>> = OnceLock::new();
    SYSTEM.get_or_init(load).as_ref()
}

fn load() -> Option<System> {
    let mut buf = [0u16; 260];
    // SAFETY: передан буфер и его длина.
    let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    let dir = buf.get(..len).filter(|d| !d.is_empty())?;
    ["xinput1_4.dll", "xinput9_1_0.dll"]
        .into_iter()
        .find_map(|name| {
            // только по полному пути: по имени загрузилась бы эта же DLL из папки игры
            let path: Vec<u16> = dir
                .iter()
                .copied()
                .chain(format!("\\{name}\0").encode_utf16())
                .collect();
            // SAFETY: строка заканчивается нулём.
            let module = unsafe { LoadLibraryW(path.as_ptr()) };
            // себя не вызываем: получилась бы бесконечная рекурсия
            if module.is_null() || module as usize == OWN_MODULE.load(Ordering::Relaxed) {
                return None;
            }
            // SAFETY: модуль загружен и не выгружается; имя с нулём или ординал.
            let find = |symbol: *const u8| unsafe { GetProcAddress(module, symbol) };
            // SAFETY: типы соответствуют объявлениям XInput из Windows SDK.
            macro_rules! function {
                ($symbol:expr) => {
                    find($symbol).map(|f| unsafe {
                        std::mem::transmute::<*const c_void, _>(f as *const c_void)
                    })
                };
            }
            Some(System {
                get_state: function!(c"XInputGetState".as_ptr().cast()),
                get_state_ex: function!(std::ptr::without_provenance(100)),
                set_state: function!(c"XInputSetState".as_ptr().cast()),
                get_capabilities: function!(c"XInputGetCapabilities".as_ptr().cast()),
                enable: function!(c"XInputEnable".as_ptr().cast()),
                get_dsound_guids: function!(c"XInputGetDSoundAudioDeviceGuids".as_ptr().cast()),
                get_battery: function!(c"XInputGetBatteryInformation".as_ptr().cast()),
                get_keystroke: function!(c"XInputGetKeystroke".as_ptr().cast()),
                get_audio_ids: function!(c"XInputGetAudioDeviceIds".as_ptr().cast()),
            })
        })
}
