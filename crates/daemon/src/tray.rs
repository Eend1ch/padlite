//! Значок в трее, меню и уведомления. Свой поток с циклом сообщений Windows.

use std::cell::OnceCell;
use std::mem::{size_of, zeroed};
use std::process::Command as Process;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use padlite_daemon::wide;
use padlite_device::Events;
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP,
    NIIF_RESPECT_QUIET_TIME, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION,
    NOTIFYICONDATAW, NOTIFYICON_VERSION_4,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, EnumWindows, GetMessageW, GetPropW, IsIconic, LoadIconW, PostMessageW,
    PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, ShowWindowAsync,
    TrackPopupMenu, IDI_APPLICATION, MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, MSG,
    SW_RESTORE, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_CLOSE, WM_CONTEXTMENU,
    WM_DESTROY, WM_ENDSESSION, WM_LBUTTONDBLCLK, WM_NULL, WM_USER, WNDCLASSW,
};

use crate::engine::Command;
use crate::store;

/// Сообщения значка.
const WM_ICON: u32 = WM_APP + 1;
/// Изменилась подсказка или появилось уведомление.
const WM_UPDATE: u32 = WM_APP + 2;
/// Daemon завершается: убрать значок.
const WM_QUIT_TRAY: u32 = WM_APP + 3;
/// `NIN_SELECT | NINF_KEY`: значок выбран с клавиатуры.
const NIN_KEYSELECT: u32 = WM_USER + 1;
const ICON_ID: u32 = 1;
const MENU_OPEN: usize = 1;
const MENU_AUTOSTART: usize = 2;
const MENU_EXIT: usize = 3;
const MENU_PROFILE_NONE: usize = 10;
const MENU_PROFILE_BASE: usize = 100;
/// Сколько держать завершение сеанса, пока сбрасываются эффекты.
const SESSION_LIMIT: Duration = Duration::from_millis(4500);
const CLOSE_LIMIT: Duration = Duration::from_secs(1);
const UI_EXE: &str = "padlite-ui.exe";

#[derive(Default)]
struct Shared {
    tip: String,
    notices: Vec<String>,
    profiles: Vec<String>,
    active_profile: Option<String>,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// То, что главный поток говорит трею. Не ждёт его.
#[derive(Clone)]
pub struct TrayHandle {
    /// Дескриптор окна числом: указатели не передаются между потоками.
    window: usize,
    shared: Arc<Mutex<Shared>>,
}

impl TrayHandle {
    fn post(&self, message: u32) {
        // SAFETY: сообщение без указателей; пропавшее окно даёт только ошибку.
        unsafe { PostMessageW(self.window as HWND, message, 0, 0) };
    }

    pub fn set_tip(&self, tip: String) {
        lock(&self.shared).tip = tip;
        self.post(WM_UPDATE);
    }

    pub fn set_profiles(&self, profiles: Vec<String>, active: Option<String>) {
        let mut shared = lock(&self.shared);
        shared.profiles = profiles;
        shared.active_profile = active;
    }

    pub fn notify(&self, text: String) {
        lock(&self.shared).notices.push(text);
        self.post(WM_UPDATE);
    }
}

pub struct Tray {
    handle: TrayHandle,
    finished: Receiver<()>,
}

impl Tray {
    pub fn start(commands: Sender<Command>, events: Events) -> std::io::Result<Tray> {
        let shared = Arc::new(Mutex::new(Shared {
            tip: "PadLite".into(),
            notices: Vec::new(),
            profiles: Vec::new(),
            active_profile: None,
        }));
        let (ready, window) = mpsc::channel();
        let (done, finished) = mpsc::channel();
        let for_thread = shared.clone();
        thread::Builder::new().spawn(move || {
            run(
                Context {
                    shared: for_thread,
                    commands,
                    events,
                    taskbar_created: 0,
                },
                &ready,
            );
            // получатель мог уже не дождаться
            let _ = done.send(());
        })?;
        let window = window
            .recv()
            .map_err(|_| std::io::Error::other("поток значка не запустился"))??;
        Ok(Tray {
            handle: TrayHandle { window, shared },
            finished,
        })
    }

    pub fn handle(&self) -> TrayHandle {
        self.handle.clone()
    }

    /// Убирает значок и ждёт поток.
    pub fn close(self) {
        self.handle.post(WM_QUIT_TRAY);
        let _ = self.finished.recv_timeout(CLOSE_LIMIT);
    }
}

/// Доступен оконной процедуре; после создания окна не меняется.
struct Context {
    shared: Arc<Mutex<Shared>>,
    commands: Sender<Command>,
    events: Events,
    /// Сообщение о перезапуске Проводника.
    taskbar_created: u32,
}

impl Context {
    fn send(&self, command: Command) {
        if self.commands.send(command).is_ok() {
            self.events.wake();
        }
    }
}

thread_local! {
    static CONTEXT: OnceCell<Context> = const { OnceCell::new() };
}

/// Создаёт скрытое окно и крутит цикл сообщений. Окно обычное, а не «только для
/// сообщений»: иначе не придут завершение сеанса и перезапуск Проводника.
fn run(mut context: Context, ready: &Sender<std::io::Result<usize>>) {
    let class = wide("PadLite.tray");
    let taskbar = wide("TaskbarCreated");
    // SAFETY: строки завершены нулём и живут во время вызовов; процедура окна
    // имеет нужную сигнатуру.
    let window = unsafe {
        context.taskbar_created = RegisterWindowMessageW(taskbar.as_ptr());
        // до создания окна: процедура вызывается уже во время него
        CONTEXT.with(|cell| {
            let _ = cell.set(context);
        });
        let instance = GetModuleHandleW(null());
        let mut definition: WNDCLASSW = zeroed();
        definition.lpfnWndProc = Some(window_procedure);
        definition.hInstance = instance;
        definition.lpszClassName = class.as_ptr();
        if RegisterClassW(&definition) == 0 {
            null_mut()
        } else {
            CreateWindowExW(
                0,
                class.as_ptr(),
                class.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null(),
            )
        }
    };
    if window.is_null() {
        let _ = ready.send(Err(std::io::Error::last_os_error()));
        return;
    }
    // панели задач может ещё не быть: тогда значок добавится по `TaskbarCreated`
    CONTEXT.with(|cell| {
        if let Some(context) = cell.get() {
            add_icon(window, context);
        }
    });
    let _ = ready.send(Ok(window as usize));
    // SAFETY: обычный цикл сообщений своего потока.
    unsafe {
        let mut message: MSG = zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    }
}

fn icon_data(window: HWND) -> NOTIFYICONDATAW {
    // SAFETY: структура из чисел, массивов и указателей; нули допустимы.
    let mut data: NOTIFYICONDATAW = unsafe { zeroed() };
    data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = window;
    data.uID = ICON_ID;
    data
}

/// Копирует строку с обрезкой, оставляя завершающий ноль.
fn copy(to: &mut [u16], text: &str) {
    let room = to.len().saturating_sub(1);
    let mut length = 0;
    for symbol in text.chars() {
        let mut units = [0; 2];
        let units = symbol.encode_utf16(&mut units);
        if length + units.len() > room {
            break;
        }
        to[length..length + units.len()].copy_from_slice(units);
        length += units.len();
    }
    if let Some(end) = to.get_mut(length) {
        *end = 0;
    }
}

fn tip_data(window: HWND, context: &Context) -> NOTIFYICONDATAW {
    let mut data = icon_data(window);
    data.uFlags = NIF_TIP | NIF_SHOWTIP;
    copy(&mut data.szTip, &lock(&context.shared).tip);
    data
}

fn add_icon(window: HWND, context: &Context) {
    let mut data = tip_data(window, context);
    data.uFlags |= NIF_MESSAGE | NIF_ICON;
    data.uCallbackMessage = WM_ICON;
    data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    // SAFETY: структура заполнена; сначала пробуем вшитую иконку PadLite (ID 1 или IDI_APPLICATION),
    // при отсутствии ресурса откатываемся к системной.
    unsafe {
        let instance = GetModuleHandleW(null());
        let app_icon = LoadIconW(instance, std::ptr::without_provenance::<u16>(1));
        let app_icon = if app_icon.is_null() {
            LoadIconW(instance, IDI_APPLICATION)
        } else {
            app_icon
        };
        data.hIcon = if app_icon.is_null() {
            LoadIconW(null_mut(), IDI_APPLICATION)
        } else {
            app_icon
        };
        if Shell_NotifyIconW(NIM_ADD, &data) != 0 {
            Shell_NotifyIconW(NIM_SETVERSION, &data);
        }
    }
}

fn update_icon(window: HWND, context: &Context) {
    let data = tip_data(window, context);
    // SAFETY: структура заполнена.
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
    let notices = std::mem::take(&mut lock(&context.shared).notices);
    for text in notices {
        let mut data = icon_data(window);
        data.uFlags = NIF_INFO | NIF_SHOWTIP;
        data.dwInfoFlags = NIIF_WARNING | NIIF_RESPECT_QUIET_TIME;
        copy(&mut data.szInfoTitle, "PadLite");
        copy(&mut data.szInfo, &text);
        // SAFETY: структура заполнена.
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
    }
}

/// `padlite-ui.exe` рядом с daemon, если он есть.
fn ui_path() -> Option<std::path::PathBuf> {
    let path = std::env::current_exe().ok()?.with_file_name(UI_EXE);
    path.is_file().then_some(path)
}

/// Уведомление из самого потока значка.
fn complain(window: HWND, context: &Context, text: String) {
    lock(&context.shared).notices.push(text);
    update_icon(window, context);
}

/// Ищет уже открытое окно `padlite-ui` по метке `PadLiteUiMain` и выводит его на передний план,
/// не порождая лишний процесс `padlite-ui.exe`.
fn focus_existing_ui() -> bool {
    unsafe extern "system" fn find(window: HWND, found: LPARAM) -> BOOL {
        let mark = wide("PadLiteUiMain");
        // SAFETY: имя завершено нулём; `found` указывает на локальную переменную ниже.
        unsafe {
            if GetPropW(window, mark.as_ptr()).is_null() {
                return 1;
            }
            *(found as *mut HWND) = window;
        }
        0
    }
    let mut window: HWND = null_mut();
    // SAFETY: синхронный обход окон текущего рабочего стола.
    unsafe { EnumWindows(Some(find), &mut window as *mut HWND as LPARAM) };
    if window.is_null() {
        return false;
    }
    // SAFETY: чужое окно; при закрытии вызовы просто вернут 0.
    unsafe {
        if IsIconic(window) != 0 {
            ShowWindowAsync(window, SW_RESTORE);
        }
        SetForegroundWindow(window);
    }
    true
}

fn open_ui(window: HWND, context: &Context) {
    if focus_existing_ui() {
        return;
    }
    let Some(path) = ui_path() else {
        return;
    };
    if let Err(error) = Process::new(path).spawn() {
        complain(window, context, format!("Окно не открылось: {error}."));
    }
}

/// Показывает меню и выполняет выбранное. Пока меню открыто, процедура окна
/// вызывается повторно.
fn menu(window: HWND, context: &Context, x: i32, y: i32) {
    let flags = |extra| MF_STRING | extra;
    let open = if ui_path().is_some() { 0 } else { MF_GRAYED };
    let autostart = store::autostart_enabled();
    let checked = if autostart { MF_CHECKED } else { 0 };
    let (profiles, active_profile) = {
        let shared = lock(&context.shared);
        (shared.profiles.clone(), shared.active_profile.clone())
    };
    // SAFETY: меню и подменю создаются и удаляются здесь; строки живут во время вызова.
    let chosen = unsafe {
        let popup = CreatePopupMenu();
        if popup.is_null() {
            return;
        }
        AppendMenuW(popup, flags(open), MENU_OPEN, wide("Open PadLite").as_ptr());
        if !profiles.is_empty() {
            let sub = CreatePopupMenu();
            if !sub.is_null() {
                let none_flag = if active_profile.is_none() {
                    MF_CHECKED
                } else {
                    0
                };
                AppendMenuW(
                    sub,
                    flags(none_flag),
                    MENU_PROFILE_NONE,
                    wide("None (Base Settings)").as_ptr(),
                );
                AppendMenuW(sub, MF_SEPARATOR, 0, null());
                for (index, name) in profiles.iter().enumerate() {
                    let mark = if active_profile.as_deref() == Some(name.as_str()) {
                        MF_CHECKED
                    } else {
                        0
                    };
                    AppendMenuW(
                        sub,
                        flags(mark),
                        MENU_PROFILE_BASE + index,
                        wide(name).as_ptr(),
                    );
                }
                AppendMenuW(popup, MF_POPUP, sub as usize, wide("Profiles").as_ptr());
            }
        }
        AppendMenuW(popup, MF_SEPARATOR, 0, null());
        AppendMenuW(
            popup,
            flags(checked),
            MENU_AUTOSTART,
            wide("Start with Windows").as_ptr(),
        );
        AppendMenuW(popup, MF_SEPARATOR, 0, null());
        AppendMenuW(popup, flags(0), MENU_EXIT, wide("Exit").as_ptr());
        // без этого меню не закрывается щелчком мимо
        SetForegroundWindow(window);
        let chosen = TrackPopupMenu(
            popup,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            x,
            y,
            0,
            window,
            null(),
        );
        PostMessageW(window, WM_NULL, 0, 0);
        DestroyMenu(popup);
        chosen
    };
    match chosen as usize {
        MENU_OPEN => open_ui(window, context),
        MENU_PROFILE_NONE => context.send(Command::ActivateProfile(None)),
        MENU_AUTOSTART => {
            if let Err(error) = store::set_autostart(!autostart) {
                complain(window, context, format!("Автозапуск не изменён: {error}."));
            }
            // подписчики должны увидеть новое состояние
            context.send(Command::Refresh);
        }
        MENU_EXIT => context.send(Command::Quit(None)),
        id if id >= MENU_PROFILE_BASE => {
            if let Some(name) = profiles.get(id - MENU_PROFILE_BASE) {
                context.send(Command::ActivateProfile(Some(name.clone())));
            }
        }
        _ => {}
    }
}

unsafe extern "system" fn window_procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let handled = CONTEXT.with(|cell| {
        cell.get()
            .and_then(|context| handle(context, window, message, wparam, lparam))
    });
    match handled {
        Some(result) => result,
        // SAFETY: те же параметры, что получены от Windows.
        None => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

/// `None`: обработка по умолчанию.
fn handle(
    context: &Context,
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<LRESULT> {
    match message {
        WM_ICON => {
            // версия 4: событие в младшем слове lparam, координаты в wparam
            match lparam as u32 & 0xFFFF {
                WM_CONTEXTMENU | NIN_KEYSELECT => {
                    let x = i32::from(wparam as u16 as i16);
                    let y = i32::from((wparam >> 16) as u16 as i16);
                    menu(window, context, x, y);
                }
                WM_LBUTTONDBLCLK => open_ui(window, context),
                _ => {}
            }
        }
        WM_UPDATE => update_icon(window, context),
        WM_QUIT_TRAY => {
            // SAFETY: своё окно.
            unsafe { DestroyWindow(window) };
        }
        // например, `taskkill` без принуждения: завершиться со сбросом эффектов
        WM_CLOSE => context.send(Command::Quit(None)),
        // после возврата Windows может завершить процесс: ждём сброса
        WM_ENDSESSION if wparam != 0 => {
            let (done, wait) = mpsc::channel();
            context.send(Command::Quit(Some(done)));
            let _ = wait.recv_timeout(SESSION_LIMIT);
        }
        WM_DESTROY => {
            // SAFETY: структура заполнена; затем выход из цикла сообщений.
            unsafe {
                Shell_NotifyIconW(NIM_DELETE, &icon_data(window));
                PostQuitMessage(0);
            }
        }
        _ if message == context.taskbar_created && message != 0 => add_icon(window, context),
        _ => return None,
    }
    Some(0)
}

#[cfg(test)]
mod tests {
    use super::copy;

    #[test]
    fn text_is_cut_on_symbol_boundary() {
        let mut to = [7u16; 4];
        copy(&mut to, "ab\u{1F3AE}");
        assert_eq!(to, [97, 98, 0, 7]);
        copy(&mut to, "abcdef");
        assert_eq!(to, [97, 98, 99, 0]);
    }
}
