//! Команды разделов волны 5: диагностика стиков, «Доктор», файлы профилей,
//! список клавиш. Расчёты в `padlite_core`, здесь только Windows и файлы.

use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use padlite_core::{
    circle_report, diagnose, export_profile, export_profiles, file_name_of, import_profiles,
    rest_report, DoctorFacts, Drift, PadState, Profile, Severity, KEY_NAMES,
};
use serde::Serialize;
use tauri::Window;
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_SUCCESS, HWND, INVALID_HANDLE_VALUE, LPARAM,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible,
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
        name: "padlite-profiles.json".into(),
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

/// Экспорт одного профиля в отдельный читаемый `.json` файл.
#[tauri::command(async)]
pub fn profile_export_one(window: Window, profile: Profile) -> Result<bool, String> {
    let safe_name: String = profile
        .name
        .trim()
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let file_name = if safe_name.is_empty() {
        "profile.json".to_string()
    } else {
        format!("{safe_name}.json")
    };
    let kind = Kind::Save {
        name: file_name,
        extension: "json",
    };
    let Some(path) = dialog::choose(&window, kind, "Export profile", PROFILE_FILTER)? else {
        return Ok(false);
    };
    fs::write(&path, export_profile(&profile))
        .map_err(|error| format!("Файл не сохранён: {error}."))?;
    Ok(true)
}

/// Список уникальных `.exe` запущенных видимых приложений/игр (для «Select from running apps»).
#[tauri::command(async)]
pub fn running_apps() -> Vec<String> {
    const IGNORE: &[&str] = &[
        "padlite-ui.exe",
        "padlite-daemon.exe",
        "explorer.exe",
        "applicationframehost.exe",
        "textinputhost.exe",
        "shellexperiencehost.exe",
        "searchhost.exe",
        "startmenuexperiencehost.exe",
        "systemsettings.exe",
        "lockapp.exe",
        "nvidia overlay.exe",
    ];
    let mut pids = BTreeSet::<u32>::new();
    unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
        unsafe {
            if IsWindowVisible(hwnd) != 0 && GetWindowTextLengthW(hwnd) > 0 {
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, &mut pid);
                if pid != 0 {
                    (*(lparam as *mut BTreeSet<u32>)).insert(pid);
                }
            }
        }
        1
    }
    unsafe { EnumWindows(Some(collect), (&mut pids as *mut BTreeSet<u32>) as LPARAM) };
    let mut names = BTreeSet::<String>::new();
    let mut buf = vec![0u16; 512];
    for pid in pids {
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            continue;
        }
        let mut len = buf.len() as u32;
        let ok = unsafe {
            QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len)
        };
        unsafe { CloseHandle(handle) };
        if ok != 0 && len > 0 {
            let full = String::from_utf16_lossy(&buf[..len as usize]);
            let exe = file_name_of(&full);
            if !exe.is_empty() && !IGNORE.iter().any(|&i| exe.eq_ignore_ascii_case(i)) {
                names.insert(exe.to_string());
            }
        }
    }
    names.into_iter().collect()
}

fn start_menu_shortcut_path() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(
        PathBuf::from(appdata)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join("PadLite.lnk"),
    )
}

/// Проверяет, создан ли ярлык PadLite в пользовательском меню «Пуск» / Windows Search.
#[tauri::command]
pub fn start_menu_status() -> bool {
    start_menu_shortcut_path().is_some_and(|p| p.is_file())
}

/// Создаёт или удаляет ярлык `%APPDATA%\Microsoft\Windows\Start Menu\Programs\PadLite.lnk`
/// без прав администратора, чтобы PadLite находился через поиск Windows и меню «Пуск».
#[tauri::command(async)]
pub fn set_start_menu_shortcut(enabled: bool) -> Result<bool, String> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let Some(lnk) = start_menu_shortcut_path() else {
        return Err("Не удалось определить папку %APPDATA%.".into());
    };
    if !enabled {
        if lnk.is_file() {
            fs::remove_file(&lnk).map_err(|e| format!("Не удалось удалить ярлык: {e}."))?;
        }
        return Ok(false);
    }
    if let Some(parent) = lnk.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Не удалось создать папку меню «Пуск»: {e}."))?;
    }
    let exe = std::env::current_exe()
        .map_err(|e| format!("Не удалось определить путь программы: {e}."))?;
    let dir = exe
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let script = "\
        $s = (New-Object -ComObject WScript.Shell).CreateShortcut($env:PADLITE_LNK); \
        $s.TargetPath = $env:PADLITE_EXE; \
        $s.WorkingDirectory = $env:PADLITE_DIR; \
        $s.IconLocation = ($env:PADLITE_EXE + ',0'); \
        $s.Description = 'PadLite Controller Manager'; \
        $s.Save()";
    let status = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            script,
        ])
        .env("PADLITE_LNK", &lnk)
        .env("PADLITE_EXE", &exe)
        .env("PADLITE_DIR", &dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|e| format!("Не удалось создать ярлык: {e}."))?;
    if !status.success() || !lnk.is_file() {
        return Err("Windows не удалось создать ярлык в меню «Пуск».".into());
    }
    Ok(true)
}
