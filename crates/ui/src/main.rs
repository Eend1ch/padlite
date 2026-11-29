//! Окно PadLite (SPEC, «Интерфейсы волны 4»). Устройства не открывает: всё через
//! pipe daemon. Закрытие окна завершает процесс и его WebView2.

// В release без окна консоли.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod dialog;
mod games;
mod instance;
mod tools;

use std::io;
use std::os::windows::process::CommandExt;
use std::process::{Command, ExitCode, Stdio};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use padlite_client::{Client, ClientEvent};
use padlite_core::{RequestBody, ServerMessage, TriggerEffect, PIPE_NAME, TRIGGER_PRESETS};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State, Window, WindowEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

const DAEMON_EXE: &str = "padlite-daemon.exe";
const SUPPORT_URL: &str = "https://ko-fi.com/V0K22BGZ58";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Имя события для окна.
const EVENT: &str = "daemon";
/// Событие: окно свернули или развернули.
const MINIMIZED: &str = "minimized";

/// Номер, который соединению дало окно, и само соединение.
type Current = Option<(u64, Arc<Client>)>;

#[derive(Default)]
struct Link(Mutex<Current>);

impl Link {
    fn current(&self) -> MutexGuard<'_, Current> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Поведение окна при закрытии/сворачивании: `true` — выгрузить WebView2 и остаться в трее.
struct TrayPolicy(AtomicBool);

impl Default for TrayPolicy {
    fn default() -> Self {
        Self(AtomicBool::new(true))
    }
}

#[derive(Clone, Serialize)]
struct DaemonEvent {
    session: u64,
    /// `None`: соединение закрыто.
    message: Option<ServerMessage>,
}

#[derive(Serialize)]
struct ConnectError {
    /// `true`: фоновая программа не запущена.
    no_daemon: bool,
    message: String,
}

#[tauri::command(async)]
fn connect(app: AppHandle, link: State<'_, Link>, session: u64) -> Result<(), ConnectError> {
    // прежнее соединение закрывается вне замка: при этом ждётся его поток
    let old = link.current().take();
    drop(old);
    let client = Client::connect(PIPE_NAME, move |event| {
        let message = match event {
            ClientEvent::Message(message) => Some(message),
            ClientEvent::Closed => None,
        };
        // окно уже закрывается: получать некому
        let _ = app.emit(EVENT, DaemonEvent { session, message });
    })
    .map_err(|error| ConnectError {
        no_daemon: error.kind() == io::ErrorKind::NotFound,
        message: match error.kind() {
            io::ErrorKind::NotFound => "Фоновая программа не запущена.".into(),
            io::ErrorKind::PermissionDenied => "Нет доступа к фоновой программе: возможно, она \
                                                запущена в другом сеансе Windows."
                .into(),
            _ => format!("Не удалось подключиться к фоновой программе: {error}."),
        },
    })?;
    *link.current() = Some((session, Arc::new(client)));
    Ok(())
}

/// Отправляет запрос и возвращает его id; ответ придёт событием.
#[tauri::command(async)]
fn send(link: State<'_, Link>, session: u64, body: RequestBody) -> Result<u64, String> {
    // замок не держится во время отправки
    let client = match &*link.current() {
        Some((current, client)) if *current == session => client.clone(),
        _ => return Err("Нет связи с фоновой программой.".into()),
    };
    client
        .send(body)
        .map_err(|error| format!("Запрос не отправлен: {error}."))
}

/// Запускает daemon, лежащий рядом с окном.
#[tauri::command(async)]
fn start_daemon() -> Result<(), String> {
    let path = std::env::current_exe()
        .map_err(|error| format!("Не удалось найти свою папку: {error}."))?
        .with_file_name(DAEMON_EXE);
    if !path.is_file() {
        return Err(format!("Рядом с окном нет файла {DAEMON_EXE}."));
    }
    Command::new(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
        .map_err(|error| format!("Фоновая программа не запустилась: {error}."))
}

#[derive(Serialize)]
struct Preview {
    /// `false`: значения вне диапазона, daemon их отклонит.
    valid: bool,
    official: bool,
    /// Сила по зонам хода, 0..=8.
    zones: [u8; 10],
}

#[tauri::command]
fn trigger_preview(effect: TriggerEffect) -> Preview {
    Preview {
        valid: effect.encode().is_ok(),
        official: effect.is_official(),
        zones: effect.preview(),
    }
}

#[derive(Serialize)]
struct Preset {
    name: &'static str,
    effect: TriggerEffect,
}

#[tauri::command]
fn trigger_presets() -> Vec<Preset> {
    TRIGGER_PRESETS
        .iter()
        .filter_map(|&name| TriggerEffect::preset(name).map(|effect| Preset { name, effect }))
        .collect()
}

/// WebView2 сворачивания не замечает (`document.hidden` остаётся false), поэтому
/// окно узнаёт о нём отсюда.
#[tauri::command]
fn is_minimized(window: Window) -> bool {
    window.is_minimized().unwrap_or(false)
}

/// Версия для подписи внизу окна.
#[tauri::command]
fn app_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Открывает страницу поддержки автора (Ko-fi) в системном браузере.
#[tauri::command(async)]
fn open_support() -> Result<(), String> {
    Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", SUPPORT_URL])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
        .map_err(|error| format!("Не удалось открыть браузер: {error}."))
}

/// Обновляет политику закрытия/сворачивания в трей (синхронизируется из `config.minimize_to_tray`).
#[tauri::command]
fn set_close_to_tray(policy: State<'_, TrayPolicy>, enabled: bool) {
    policy.0.store(enabled, Ordering::Relaxed);
}

fn on_window_event(window: &Window, event: &WindowEvent, minimized: &AtomicBool) {
    match event {
        WindowEvent::Resized(_) => {
            let now = is_minimized(window.clone());
            if minimized.swap(now, Ordering::Relaxed) != now {
                if now && window.state::<TrayPolicy>().0.load(Ordering::Relaxed) {
                    // Сворачивание в трей: полностью закрываем WebView2 (~100 МБ -> 0 МБ),
                    // остаётся только лёгкий `padlite-daemon` (~9 МБ) в системном трее.
                    if let Ok(handle) = window.hwnd() {
                        instance::unmark(handle.0);
                    }
                    let _ = window.state::<Link>().current().take();
                    window.app_handle().exit(0);
                    return;
                }
                // окно уже закрывается: получать некому
                let _ = window.emit(MINIMIZED, now);
            }
        }
        WindowEvent::CloseRequested { .. } => {
            if let Ok(handle) = window.hwnd() {
                instance::unmark(handle.0);
            }
            let close_to_tray = window.state::<TrayPolicy>().0.load(Ordering::Relaxed);
            let old_link = window.state::<Link>().current().take();
            if !close_to_tray {
                // Если "Minimize to tray on close" выключено — чисто завершаем и daemon со сбросом железа.
                if let Some((_, client)) = &old_link {
                    let _ = client.send(RequestBody::Shutdown);
                }
            }
            drop(old_link);
            window.app_handle().exit(0);
        }
        _ => {}
    }
}

/// Без консоли причину иначе не увидеть.
fn show_error(text: &str) {
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain([0]).collect() };
    let (text, title) = (wide(text), wide("PadLite"));
    // SAFETY: строки завершены нулём, окно без владельца.
    unsafe {
        MessageBoxW(
            null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR,
        )
    };
}

fn main() -> ExitCode {
    // Tauri паникует, если окно не создалось при запуске (например, нет WebView2)
    if !cfg!(debug_assertions) {
        std::panic::set_hook(Box::new(|panic| {
            show_error(&format!(
                "Окно PadLite остановилось из-за ошибки. Проверьте, что установлен WebView2 \
                 Runtime.\n{panic}"
            ));
        }));
    }
    // мьютекс живёт до конца `main`
    let _mutex = match instance::acquire() {
        instance::Instance::First(mutex) => mutex,
        instance::Instance::Shown => return ExitCode::SUCCESS,
        instance::Instance::Stuck => {
            show_error("Окно PadLite уже запущено, но не отвечает. Завершите padlite-ui.exe.");
            return ExitCode::FAILURE;
        }
    };
    let minimized = AtomicBool::new(false);
    let result = tauri::Builder::default()
        .manage(Link::default())
        .manage(TrayPolicy::default())
        .manage(games::Games::default())
        .setup(|app| {
            if let Some(window) = app.get_webview_window("main") {
                instance::mark(window.hwnd()?.0);
            }
            Ok(())
        })
        .on_window_event(move |window, event| on_window_event(window, event, &minimized))
        .invoke_handler(tauri::generate_handler![
            connect,
            send,
            start_daemon,
            trigger_preview,
            trigger_presets,
            is_minimized,
            app_version,
            open_support,
            set_close_to_tray,
            games::games_list,
            games::game_add,
            games::game_enable,
            games::game_disable,
            games::game_remove,
            games::game_pick,
            tools::stick_rest,
            tools::stick_circle,
            tools::doctor,
            tools::profiles_export,
            tools::profile_export_one,
            tools::profiles_pick,
            tools::running_apps,
            tools::start_menu_status,
            tools::set_start_menu_shortcut,
            tools::key_names
        ])
        .run(tauri::generate_context!());
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            show_error(&format!(
                "Окно PadLite не открылось: {error}.\nПроверьте, что установлен WebView2 Runtime."
            ));
            ExitCode::FAILURE
        }
    }
}
