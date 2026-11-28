//! Команды разделов волны 5: диагностика стиков, «Доктор», файлы профилей,
//! список клавиш. Расчёты в `padlite_core`, здесь только Windows и файлы.

use std::fs;
use std::io::Read;
use std::path::Path;

use padlite_core::{
    circle_report, diagnose, export_profiles, import_profiles, rest_report, DoctorFacts, Drift,
    PadState, Profile, Severity, KEY_NAMES,
};
use serde::Serialize;
use tauri::Window;
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE,
};

use crate::dialog::{self, Kind};

/// Больше файл профилей быть не может.
const MAX_FILE: u64 = 1024 * 1024;

#[derive(Serialize)]
pub struct Rest {
    offset: [f32; 2],
    drift: f32,
    noise: f32,
    /// "good" | "slight" | "bad".
    verdict: &'static str,
}

#[tauri::command]
pub fn stick_rest(samples: Vec<[u8; 2]>) -> Option<Rest> {
    rest_report(&samples).map(|report| Rest {
        offset: report.offset,
        drift: report.drift,
        noise: report.noise,
        verdict: match report.verdict {
            Drift::Good => "good",
            Drift::Slight => "slight",
            Drift::Bad => "bad",
        },
    })
}

#[derive(Serialize)]
pub struct Circle {
    coverage: f32,
    average_radius: f32,
    error_percent: f32,
    sectors: Vec<f32>,
}

#[tauri::command]
pub fn stick_circle(samples: Vec<[u8; 2]>) -> Option<Circle> {
    circle_report(&samples).map(|report| Circle {
        coverage: report.coverage,
        average_radius: report.average_radius,
        error_percent: report.error_percent,
        sectors: report.sectors,
    })
}

#[derive(Serialize)]
pub struct Advice {
    code: String,
    /// "ok" | "info" | "warning" | "problem".
    severity: &'static str,
    title: String,
    advice: String,
}

/// Собирает факты о системе (только чтение) и разбирает их.
#[tauri::command(async)]
pub fn doctor(
    daemon: bool,
    pads: Vec<PadState>,
    full_bluetooth: bool,
    problems: Vec<String>,
) -> Vec<Advice> {
    let facts = DoctorFacts {
        daemon,
        pads,
        full_bluetooth,
        problems,
        processes: processes(),
        hidhide: hidhide_installed(),
    };
    diagnose(&facts)
        .into_iter()
        .map(|finding| Advice {
            code: finding.code,
            severity: match finding.severity {
                Severity::Ok => "ok",
                Severity::Info => "info",
                Severity::Warning => "warning",
                Severity::Problem => "problem",
            },
            title: finding.title,
            advice: finding.advice,
        })
        .collect()
}

/// Имена запущенных программ; при отказе Windows список пуст.
fn processes() -> Vec<String> {
    let mut names = Vec::new();
    // SAFETY: структура нужного размера живёт до конца обхода, дескриптор закрывается.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return names;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry) != 0;
        while more {
            let name = &entry.szExeFile;
            let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
            names.push(String::from_utf16_lossy(&name[..end]));
            more = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
    }
    names
}

fn hidhide_installed() -> bool {
    let key: Vec<u16> = r"SYSTEM\CurrentControlSet\Services\HidHide"
        .encode_utf16()
        .chain([0])
        .collect();
    let mut handle: HKEY = std::ptr::null_mut();
    // SAFETY: строка завершена нулём; открытый ключ закрывается.
    unsafe {
        let status = RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut handle,
        );
        if status != ERROR_SUCCESS {
            return false;
        }
        RegCloseKey(handle);
    }
    true
}

const PROFILE_FILTER: &str = "Профили PadLite (*.json)\0*.json\0";

/// `false`: пользователь отменил сохранение.
#[tauri::command(async)]
pub fn profiles_export(window: Window, profiles: Vec<Profile>) -> Result<bool, String> {
    let kind = Kind::Save {
        name: "padlite-profiles.json",
        extension: "json",
    };
    let Some(path) = dialog::choose(&window, kind, "Сохранить профили", PROFILE_FILTER)?
    else {
        return Ok(false);
    };
    fs::write(&path, export_profiles(&profiles))
        .map_err(|error| format!("Файл не сохранён: {error}."))?;
    Ok(true)
}

/// Выбранный и проверенный файл; `None`: пользователь отменил.
#[tauri::command(async)]
pub fn profiles_pick(window: Window) -> Result<Option<Vec<Profile>>, String> {
    let title = "Выберите файл профилей";
    let Some(path) = dialog::choose(&window, Kind::Open, title, PROFILE_FILTER)? else {
        return Ok(None);
    };
    read_profiles(Path::new(&path)).map(Some)
}

fn read_profiles(path: &Path) -> Result<Vec<Profile>, String> {
    let failed = |error: std::io::Error| format!("Файл не прочитан: {error}.");
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(failed)?
        .take(MAX_FILE + 1)
        .read_to_end(&mut bytes)
        .map_err(failed)?;
    if bytes.len() as u64 > MAX_FILE {
        return Err("Файл больше 1 МБ: это не файл профилей.".into());
    }
    let text = String::from_utf8(bytes)
        .map_err(|_| "Файл не в кодировке UTF-8: это не файл профилей.".to_string())?;
    import_profiles(&text)
}

#[tauri::command]
pub fn key_names() -> &'static [&'static str] {
    KEY_NAMES
}
