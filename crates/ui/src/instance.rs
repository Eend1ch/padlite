//! Один экземпляр окна на сеанс Windows. Второй запуск показывает первое окно.

use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::ptr::null;
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{
    GetLastError, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, HWND, LPARAM,
};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetPropW, IsIconic, RemovePropW, SetForegroundWindow, SetPropW, ShowWindowAsync,
    SW_RESTORE,
};

const MUTEX: &str = r"Local\PadLiteUi";
/// Метка главного окна: по ней его находит второй экземпляр.
const MARK: &str = "PadLiteUiMain";
/// Сколько ждать окна первого экземпляра: он ещё запускается или закрывается.
const WAIT: Duration = Duration::from_secs(10);
const STEP: Duration = Duration::from_millis(100);

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub enum Instance {
    /// Первый экземпляр. Мьютекс держать до конца программы.
    First(Option<OwnedHandle>),
    /// Окно первого экземпляра показано: этому пора завершиться.
    Shown,
    /// Первый экземпляр есть, а окна у него нет.
    Stuck,
}

pub fn acquire() -> Instance {
    let name = wide(MUTEX);
    let started = Instant::now();
    loop {
        // SAFETY: имя завершено нулём, права по умолчанию.
        let (handle, error) = unsafe {
            let handle = CreateMutexW(null(), 0, name.as_ptr());
            (handle, GetLastError())
        };
        // SAFETY: новый дескриптор, владелец один.
        let mutex = (!handle.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(handle) });
        let taken = match mutex {
            Some(_) => error == ERROR_ALREADY_EXISTS,
            None => error == ERROR_ACCESS_DENIED,
        };
        if !taken {
            // прочие неудачи не повод оставить пользователя без окна
            return Instance::First(mutex);
        }
        // свой дескриптор не держит мьютекс закрывающегося экземпляра
        drop(mutex);
        if show_first() {
            return Instance::Shown;
        }
        if started.elapsed() >= WAIT {
            return Instance::Stuck;
        }
        thread::sleep(STEP);
    }
}

/// `true`: окно найдено, восстановлено и получило фокус.
fn show_first() -> bool {
    unsafe extern "system" fn find(window: HWND, found: LPARAM) -> BOOL {
        let mark = wide(MARK);
        // SAFETY: имя завершено нулём; `found` указывает на переменную `show_first`.
        unsafe {
            if GetPropW(window, mark.as_ptr()).is_null() {
                return 1;
            }
            *(found as *mut HWND) = window;
        }
        0
    }
    let mut window: HWND = std::ptr::null_mut();
    // SAFETY: перебор синхронный, `window` живёт дольше него.
    unsafe { EnumWindows(Some(find), &mut window as *mut HWND as LPARAM) };
    if window.is_null() {
        return false;
    }
    // SAFETY: чужое окно; исчезнувшее окно даёт только отказ вызовов.
    unsafe {
        if IsIconic(window) != 0 {
            // без ожидания: первый экземпляр может быть занят
            ShowWindowAsync(window, SW_RESTORE);
        }
        // право на передний план есть у только что запущенного процесса
        SetForegroundWindow(window);
    }
    true
}

/// Помечает главное окно первого экземпляра.
pub fn mark(window: HWND) {
    let name = wide(MARK);
    // SAFETY: имя завершено нулём; значение только признак, не указатель.
    unsafe { SetPropW(window, name.as_ptr(), 1 as _) };
}

/// Снимает метку: закрывающееся окно показывать не нужно.
pub fn unmark(window: HWND) {
    let name = wide(MARK);
    // SAFETY: имя завершено нулём.
    unsafe { RemovePropW(window, name.as_ptr()) };
}
