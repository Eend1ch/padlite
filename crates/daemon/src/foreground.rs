//! Слежение за активным окном по событию Windows (включая UWP-приложения внутри
//! `ApplicationFrameHost.exe`). Свой поток с циклом сообщений; существует, только
//! пока в профилях есть программы и включено автопереключение.

use std::cell::{OnceCell, RefCell};
use std::io;
use std::mem::zeroed;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null_mut;
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};

use padlite_core::file_name_of;
use padlite_device::Events;
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{GetLastError, ERROR_INSUFFICIENT_BUFFER, HWND, LPARAM};
use windows_sys::Win32::System::Threading::{
    GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EnumChildWindows, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId,
    PeekMessageW, PostThreadMessageW, EVENT_SYSTEM_FOREGROUND, MSG, PM_NOREMOVE,
    WINEVENT_OUTOFCONTEXT, WM_QUIT,
};

use crate::engine::Command;

/// Начальный размер переиспользуемого буфера пути; растёт только при длинных путях.
const PATH_INITIAL: usize = 512;
const PATH_LIMIT: usize = 32768;
const UWP_HOST: &str = "ApplicationFrameHost.exe";

thread_local! {
    /// Куда процедура события отправляет имя программы.
    static TARGET: OnceCell<(Sender<Command>, Events)> = const { OnceCell::new() };
    /// Переиспользуемый буфер пути: без аллокаций 64 КБ на каждый Alt+Tab.
    static PATH_BUF: RefCell<Vec<u16>> = RefCell::new(vec![0u16; PATH_INITIAL]);
}

/// Пока значение живо, на каждую смену активного окна приходит
/// [`Command::Foreground`]; первая сразу, об уже активном окне.
pub struct Foreground {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl Foreground {
    pub fn start(commands: Sender<Command>, events: Events) -> io::Result<Foreground> {
        let (ready, started) = mpsc::channel();
        let thread = thread::Builder::new().spawn(move || run((commands, events), &ready))?;
        let thread_id = started
            .recv()
            .map_err(|_| io::Error::other("поток слежения за окнами не запустился"))??;
        Ok(Foreground {
            thread_id,
            thread: Some(thread),
        })
    }
}

impl Drop for Foreground {
    fn drop(&mut self) {
        // SAFETY: сообщение без указателей; очередь потока создана до готовности.
        let posted = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) } != 0;
        // без сообщения поток не выйдет: ждать его нельзя
        if let Some(thread) = self.thread.take().filter(|_| posted) {
            // паника потока уже напечатана
            let _ = thread.join();
        }
    }
}

fn run(target: (Sender<Command>, Events), ready: &Sender<io::Result<u32>>) {
    TARGET.with(|cell| {
        let _ = cell.set(target);
    });
    // SAFETY: структура из чисел и указателей; процедура имеет нужную сигнатуру,
    // события приходят в цикл сообщений этого же потока.
    unsafe {
        let mut message: MSG = zeroed();
        // создаёт очередь сообщений потока
        PeekMessageW(&mut message, null_mut(), 0, 0, PM_NOREMOVE);
        let hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            null_mut(),
            Some(changed),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        if hook.is_null() {
            let _ = ready.send(Err(io::Error::other("Windows не дала следить за окнами")));
            return;
        }
        let _ = ready.send(Ok(GetCurrentThreadId()));
        report(GetForegroundWindow());
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&message);
        }
        UnhookWinEvent(hook);
    }
}

unsafe extern "system" fn changed(
    _hook: HWINEVENTHOOK,
    _event: u32,
    window: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    report(window);
}

fn report(window: HWND) {
    let app = exe_name(window);
    TARGET.with(|cell| {
        if let Some((commands, events)) = cell.get() {
            if commands.send(Command::Foreground(app)).is_ok() {
                events.wake();
            }
        }
    });
}

/// Имя exe процесса окна. Для UWP-контейнера `ApplicationFrameHost.exe` ищет
/// дочернее окно реального процесса игры.
fn exe_name(window: HWND) -> Option<String> {
    let pid = window_pid(window)?;
    let name = process_exe(pid)?;
    if name.eq_ignore_ascii_case(UWP_HOST) {
        if let Some(child_pid) = find_uwp_child_pid(window, pid) {
            if let Some(child_name) = process_exe(child_pid) {
                return Some(child_name);
            }
        }
    }
    Some(name)
}

fn window_pid(window: HWND) -> Option<u32> {
    if window.is_null() {
        return None;
    }
    let mut process = 0;
    // SAFETY: исчезнувшее окно даёт только ноль.
    unsafe { GetWindowThreadProcessId(window, &mut process) };
    (process != 0).then_some(process)
}

struct UwpSearch {
    host_pid: u32,
    found_pid: Option<u32>,
}

unsafe extern "system" fn uwp_child_cb(child: HWND, lparam: LPARAM) -> BOOL {
    let search = unsafe { &mut *(lparam as *mut UwpSearch) };
    if let Some(pid) = window_pid(child) {
        if pid != search.host_pid {
            search.found_pid = Some(pid);
            return 0; // нашли дочерний процесс UWP, останавливаем обход
        }
    }
    1
}

fn find_uwp_child_pid(window: HWND, host_pid: u32) -> Option<u32> {
    let mut search = UwpSearch {
        host_pid,
        found_pid: None,
    };
    // SAFETY: `search` живёт до возврата из `EnumChildWindows`.
    unsafe {
        EnumChildWindows(
            window,
            Some(uwp_child_cb),
            (&mut search as *mut UwpSearch) as LPARAM,
        );
    }
    search.found_pid
}

fn process_exe(process: u32) -> Option<String> {
    // SAFETY: вызов без указателей.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process) };
    if handle.is_null() {
        return None;
    }
    // SAFETY: новый дескриптор, владелец один.
    let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
    PATH_BUF.with(|cell| {
        let mut buf = cell.borrow_mut();
        loop {
            let mut length = buf.len() as u32;
            // SAFETY: буфер указанной длины, дескриптор открыт.
            let ok = unsafe {
                QueryFullProcessImageNameW(
                    handle.as_raw_handle(),
                    PROCESS_NAME_WIN32,
                    buf.as_mut_ptr(),
                    &mut length,
                )
            };
            if ok != 0 {
                let path = String::from_utf16_lossy(buf.get(..length as usize)?);
                return Some(file_name_of(&path).to_string()).filter(|name| !name.is_empty());
            }
            // SAFETY: чтение кода последней ошибки потока.
            let err = unsafe { GetLastError() };
            if err == ERROR_INSUFFICIENT_BUFFER && buf.len() < PATH_LIMIT {
                let next = (buf.len() * 2).min(PATH_LIMIT);
                buf.resize(next, 0);
                continue;
            }
            return None;
        }
    })
}
