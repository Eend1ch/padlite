//! Автозапуск: строковые значения реестра, только в `HKEY_CURRENT_USER`.

use std::io;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_NOEXPAND,
    RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
};

use crate::wide;

pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// `None`: нет ключа или значения.
pub fn read(subkey: &str, name: &str) -> io::Result<Option<String>> {
    let (subkey, name) = (wide(subkey), wide(name));
    let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
    let mut bytes = 0u32;
    // SAFETY: строки завершены нулём; запрашивается только размер.
    let mut status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            name.as_ptr(),
            flags,
            null_mut(),
            null_mut(),
            &mut bytes,
        )
    };
    // значение могло вырасти между запросами
    while status == ERROR_SUCCESS || status == ERROR_MORE_DATA {
        let mut text = vec![0u16; (bytes as usize).div_ceil(2)];
        bytes = (text.len() * 2) as u32;
        // SAFETY: размер буфера в байтах передан в `bytes`.
        status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                name.as_ptr(),
                flags,
                null_mut(),
                text.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        if status == ERROR_SUCCESS {
            let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
            return Ok(Some(String::from_utf16_lossy(&text[..end])));
        }
    }
    match status {
        ERROR_FILE_NOT_FOUND => Ok(None),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

/// `None` удаляет значение; удаление отсутствующего не ошибка.
pub fn write(subkey: &str, name: &str, command: Option<&str>) -> io::Result<()> {
    let (subkey, name) = (wide(subkey), wide(name));
    let status = match command {
        Some(command) => {
            let data = wide(command);
            let bytes = u32::try_from(data.len() * 2)
                .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
            // SAFETY: строки завершены нулём, размер данных в байтах верен.
            unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    subkey.as_ptr(),
                    name.as_ptr(),
                    REG_SZ,
                    data.as_ptr().cast(),
                    bytes,
                )
            }
        }
        // SAFETY: строки завершены нулём.
        None => {
            match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, subkey.as_ptr(), name.as_ptr()) } {
                ERROR_FILE_NOT_FOUND => ERROR_SUCCESS,
                status => status,
            }
        }
    };
    match status {
        ERROR_SUCCESS => Ok(()),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}
