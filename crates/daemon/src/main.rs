//! `padlite-daemon`: фон и трей. Один экземпляр, всё по событиям.
//!
//! Главный поток ведёт геймпады (`engine`), второй поток держит значок в трее.
//! Named pipe и микрофон работают в своих потоках и общаются с главным через каналы.

// В release без окна консоли.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::process::ExitCode;
use std::ptr::{null, null_mut};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use padlite_core::PIPE_NAME;
use padlite_daemon::wide;
use padlite_device::{channel, on_exit, Watcher};
use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, ERROR_PIPE_BUSY};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MESSAGEBOX_STYLE,
};

/// Сообщение в stderr. Без консоли (release) пропадает; паники при этом нет.
macro_rules! log {
    ($($arg:tt)*) => {{
        use std::io::Write;
        let _ = writeln!(std::io::stderr(), $($arg)*);
    }};
}

mod dsu;
mod engine;
mod foreground;
mod hidhide;
mod monitor;
mod mouse;
mod store;
mod tray;
mod udp;
mod vds5;

/// Сколько дать pipe на отправку ответа на `shutdown`, прежде чем отключить клиентов.
const REPLY_TIME: Duration = Duration::from_millis(200);

/// Имя канала общее на компьютер, а один экземпляр считается на сеанс.
const PIPE_TAKEN: &str = "PadLite уже работает в другом сеансе Windows (например, у другого \
пользователя) или его канал занят другой программой. Одновременно может работать только один: \
завершите тот экземпляр или выйдите из того сеанса.";

/// Окно с сообщением в release; в debug есть консоль.
fn message_box(text: &str, icon: MESSAGEBOX_STYLE) {
    if cfg!(debug_assertions) {
        return;
    }
    let text = wide(text);
    let title = wide("PadLite");
    // SAFETY: строки завершены нулём, окно без владельца.
    unsafe { MessageBoxW(null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | icon) };
}

/// Имя канала уже занято: отказ в доступе или нет свободного экземпляра.
fn pipe_taken(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::PermissionDenied
        || error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32)
}

/// Один экземпляр на сеанс. `None`: daemon уже запущен.
fn single_instance() -> io::Result<Option<OwnedHandle>> {
    let name = wide(r"Local\PadLite.daemon");
    // SAFETY: имя завершено нулём.
    let handle = unsafe { CreateMutexW(null(), 0, name.as_ptr()) };
    // SAFETY: читается ошибка предыдущего вызова.
    let error = unsafe { GetLastError() };
    if handle.is_null() {
        return Err(io::Error::from_raw_os_error(error as i32));
    }
    // SAFETY: новый дескриптор, владелец один.
    let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
    Ok((error != ERROR_ALREADY_EXISTS).then_some(handle))
}

fn run() -> Result<ExitCode, Box<dyn std::error::Error>> {
    let Some(_instance) = single_instance()? else {
        log!("PadLite уже запущен.");
        return Ok(ExitCode::from(2));
    };
    let (events, incoming) = channel();
    let (commands, requests) = mpsc::channel();
    // объявлен до `engine`: удаляется после того, как тот всё сбросит
    let _exit = on_exit(events.clone())?;
    // подписка до первого перечисления, чтобы не пропустить подключение
    let _watcher = Watcher::new(events.clone())?;
    let tray = tray::Tray::start(commands.clone(), events.clone())?;
    let mut engine = engine::Engine::new(events.clone(), tray.handle(), commands.clone())?;
    if let Err(error) = engine.serve(PIPE_NAME, commands, events) {
        if !pipe_taken(&error) {
            return Err(error.into());
        }
        log!("{PIPE_TAKEN}");
        drop(engine);
        tray.close();
        // при входе в Windows окно не показывается
        if !std::env::args_os().any(|a| a == store::AUTOSTART_FLAG) {
            message_box(PIPE_TAKEN, MB_ICONINFORMATION);
        }
        return Ok(ExitCode::from(2));
    }
    let quit = engine.run(&incoming, requests);
    engine.cleanup();
    // Windows ждёт только сброс эффектов
    if let Some(done) = quit.done {
        let _ = done.send(());
    }
    if quit.from_pipe {
        thread::sleep(REPLY_TIME);
    }
    drop(engine);
    tray.close();
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    run().unwrap_or_else(|error| {
        log!("PadLite не запустился: {error}");
        // в release без консоли иначе причину не увидеть
        message_box(&format!("PadLite не запустился: {error}"), MB_ICONERROR);
        ExitCode::FAILURE
    })
}
