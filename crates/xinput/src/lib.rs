//! Прокси-DLL XInput внутри игры: DualSense выглядит геймпадом Xbox с номерами с нуля,
//! остальные номера передаются системной XInput. Ставится в папку игры (`padlite-games`).
//! SPEC, «Волна 5А». На настоящих играх не проверено.
//!
//! Игровой поток читает готовое состояние и не ждёт ввода-вывода: устройства
//! открывает, читает и пишет отдельный поток (`device`).

// имена экспортов задаёт XInput
#![allow(non_snake_case)]

mod device;
mod ffi;
mod shared;
mod system;

use std::ffi::c_void;
use std::hint::black_box;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Once;
use std::thread;
use std::time::{Duration, Instant};

use padlite_core::{Bus, PadId, XGamepad};
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_PIN,
};

use ffi::{
    Battery, Capabilities, Keystroke, State, Vibration, BAD_ARGUMENTS, EMPTY, NOT_CONNECTED,
    SUCCESS,
};
use shared::{lock, Route, SCANNED, USERS};

/// Сколько первый вызов ждёт первый поиск геймпадов.
const FIRST_SCAN: Duration = Duration::from_millis(500);
/// `XUSER_INDEX_ANY`: этот номер принимает только `XInputGetKeystroke`.
const ANY_USER: u32 = 255;

/// По этой строке установщик узнаёт свою DLL (`padlite_games::MARKER`).
#[used]
static MARKER: [u8; 23] = *b"PadLite-XInput-Proxy-v1";

/// Свой модуль, чтобы не принять себя за системную XInput.
static OWN_MODULE: AtomicUsize = AtomicUsize::new(0);

/// Только запоминает модуль и при выгрузке процесса останавливает моторы: потоки
/// здесь не создаются и устройства не открываются.
#[no_mangle]
extern "system" fn DllMain(module: *mut c_void, reason: u32, _reserved: *mut c_void) -> i32 {
    const DETACH: u32 = 0;
    const ATTACH: u32 = 1;
    match reason {
        ATTACH => OWN_MODULE.store(module as usize, Ordering::Relaxed),
        // модуль закреплён, поэтому это завершение процесса
        DETACH => drop(catch_unwind(device::stop_motors)),
        _ => {}
    }
    1
}

/// Поток переживает вызвавший его код, поэтому модуль нельзя выгружать.
fn pin() -> bool {
    let mut module = null_mut();
    // SAFETY: с флагом FROM_ADDRESS вместо имени передаётся адрес внутри модуля.
    unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN,
            MARKER.as_ptr().cast(),
            &mut module,
        ) != 0
    }
}

/// Запускает поток устройства при первом вызове и ждёт первый поиск.
fn start() {
    static START: Once = Once::new();
    START.call_once(|| {
        // маркер должен остаться в файле при любой оптимизации
        black_box(&MARKER);
        let spawned = pin()
            && thread::Builder::new()
                .name("padlite".into())
                .spawn(device::run)
                .is_ok();
        // без потока все номера достаются системной XInput
        if spawned {
            drop(SCANNED.wait_timeout_while(lock(), FIRST_SCAN, |s| !s.scanned));
        }
    });
}

/// Общее начало вызова: паника не выходит за границу FFI.
fn call(body: impl FnOnce() -> u32) -> u32 {
    catch_unwind(AssertUnwindSafe(|| {
        start();
        lock().last_call = Some(Instant::now());
        body()
    }))
    .unwrap_or(NOT_CONNECTED)
}

/// Вызов с номером геймпада: неверный номер это ошибка.
fn for_user(user: u32, body: impl FnOnce(Route) -> u32) -> u32 {
    if user >= USERS {
        return BAD_ARGUMENTS;
    }
    call(|| {
        let route = lock().route(user);
        body(route)
    })
}

fn wake(waker: Option<padlite_device::Events>) {
    if let Some(events) = waker {
        // поток устройства мог уже завершиться
        events.wake();
    }
}

/// # Safety
/// `out` равен нулю или указывает на `XINPUT_STATE`.
unsafe fn get_state(user: u32, out: *mut State, guide: bool) -> u32 {
    if out.is_null() || user >= USERS {
        return BAD_ARGUMENTS;
    }
    catch_unwind(AssertUnwindSafe(|| {
        start();
        // Горячий путь: один захват замка вместо трёх (last_call + route + state).
        let system_index = {
            let mut shared = lock();
            shared.last_call = Some(Instant::now());
            match shared.route(user) {
                Route::Ours(_, source) => {
                    let (packet, gamepad) = shared.state(user, source, guide);
                    // SAFETY: указатель не нулевой, по условию это XINPUT_STATE.
                    unsafe { out.write(State { packet, gamepad }) };
                    return SUCCESS;
                }
                Route::System(index) => index,
            }
        };
        let function = system::get().and_then(|s| {
            // в старой системной DLL функции с Guide нет
            s.get_state_ex.filter(|_| guide).or(s.get_state)
        });
        match function {
            // SAFETY: те же аргументы, что получили мы.
            Some(f) => unsafe { f(system_index, out) },
            None => NOT_CONNECTED,
        }
    }))
    .unwrap_or(NOT_CONNECTED)
}

/// # Safety
/// Как у `XInputGetState` из Windows.
#[no_mangle]
unsafe extern "system" fn XInputGetState(user: u32, state: *mut State) -> u32 {
    // SAFETY: условие передаётся вызывающим.
    unsafe { get_state(user, state, false) }
}

/// # Safety
/// Как у `XInputGetState` из Windows.
#[no_mangle]
unsafe extern "system" fn XInputGetStateEx(user: u32, state: *mut State) -> u32 {
    // SAFETY: условие передаётся вызывающим.
    unsafe { get_state(user, state, true) }
}

/// # Safety
/// Как у функции Windows с тем же именем.
#[no_mangle]
unsafe extern "system" fn XInputSetState(user: u32, vibration: *mut Vibration) -> u32 {
    if vibration.is_null() {
        return BAD_ARGUMENTS;
    }
    for_user(user, |route| match route {
        Route::Ours(pad, _) => {
            // SAFETY: указатель не нулевой, по условию это XINPUT_VIBRATION.
            let wanted = unsafe { vibration.read() };
            set_rumble(user, pad, wanted);
            SUCCESS
        }
        Route::System(index) => match system::get().and_then(|s| s.set_state) {
            Some(f) => {
                // SAFETY: указатель не нулевой, по условию это XINPUT_VIBRATION.
                let wanted = unsafe { vibration.read() };
                // SAFETY: те же аргументы, что получили мы.
                let result = unsafe { f(index, vibration) };
                if result == SUCCESS {
                    lock().system_rumble[index as usize] = wanted.left != 0 || wanted.right != 0;
                }
                result
            }
            None => NOT_CONNECTED,
        },
    })
}

fn set_rumble(user: u32, pad: PadId, wanted: Vibration) {
    let waker = {
        let mut shared = lock();
        // пока замок был свободен, номера могли смениться: чужую просьбу не принимаем
        if !matches!(shared.route(user), Route::Ours(now, _) if now == pad) {
            return;
        }
        let changed = shared.set_rumble(pad, wanted.left, wanted.right);
        changed.then(|| shared.waker()).flatten()
    };
    wake(waker);
}

/// # Safety
/// Как у функции Windows с тем же именем.
#[no_mangle]
unsafe extern "system" fn XInputGetCapabilities(
    user: u32,
    flags: u32,
    out: *mut Capabilities,
) -> u32 {
    if out.is_null() {
        return BAD_ARGUMENTS;
    }
    for_user(user, |route| match route {
        Route::Ours(..) => {
            let capabilities = Capabilities {
                // XINPUT_DEVTYPE_GAMEPAD, XINPUT_DEVSUBTYPE_GAMEPAD
                kind: 1,
                sub_type: 1,
                flags: 0,
                // маски того, что геймпад умеет передавать
                gamepad: XGamepad {
                    buttons: 0xF3FF,
                    left_trigger: 0xFF,
                    right_trigger: 0xFF,
                    lx: -64,
                    ly: -64,
                    rx: -64,
                    ry: -64,
                },
                vibration: Vibration {
                    left: 0xFFFF,
                    right: 0xFFFF,
                },
            };
            // SAFETY: указатель не нулевой, по условию это XINPUT_CAPABILITIES.
            unsafe { out.write(capabilities) };
            SUCCESS
        }
        Route::System(index) => match system::get().and_then(|s| s.get_capabilities) {
            // SAFETY: те же аргументы, что получили мы.
            Some(f) => unsafe { f(index, flags, out) },
            None => NOT_CONNECTED,
        },
    })
}

#[no_mangle]
extern "system" fn XInputEnable(enable: i32) {
    call(|| {
        let waker = {
            let mut shared = lock();
            let disabled = enable == 0;
            let changed = shared.disabled != disabled;
            shared.disabled = disabled;
            changed.then(|| shared.waker()).flatten()
        };
        wake(waker);
        if let Some(f) = system::get().and_then(|s| s.enable) {
            // SAFETY: функция принимает только BOOL.
            unsafe { f(enable) };
        }
        SUCCESS
    });
}

/// У DualSense звуковых устройств XInput нет: идентификаторы нулевые.
///
/// # Safety
/// Как у функции Windows с тем же именем.
#[no_mangle]
unsafe extern "system" fn XInputGetDSoundAudioDeviceGuids(
    user: u32,
    render: *mut [u8; 16],
    capture: *mut [u8; 16],
) -> u32 {
    if render.is_null() || capture.is_null() {
        return BAD_ARGUMENTS;
    }
    for_user(user, |route| match route {
        Route::Ours(..) => {
            // SAFETY: указатели не нулевые, по условию это GUID.
            unsafe {
                render.write([0; 16]);
                capture.write([0; 16]);
            }
            SUCCESS
        }
        Route::System(index) => match system::get().and_then(|s| s.get_dsound_guids) {
            // SAFETY: те же аргументы, что получили мы.
            Some(f) => unsafe { f(index, render, capture) },
            None => NOT_CONNECTED,
        },
    })
}

/// # Safety
/// Как у функции Windows с тем же именем.
#[no_mangle]
unsafe extern "system" fn XInputGetBatteryInformation(
    user: u32,
    device_type: u8,
    out: *mut Battery,
) -> u32 {
    if out.is_null() {
        return BAD_ARGUMENTS;
    }
    for_user(user, |route| match route {
        Route::Ours(_, source) => {
            let battery = battery(source, device_type);
            // SAFETY: указатель не нулевой, по условию это XINPUT_BATTERY_INFORMATION.
            unsafe { out.write(battery) };
            SUCCESS
        }
        Route::System(index) => match system::get().and_then(|s| s.get_battery) {
            // SAFETY: те же аргументы, что получили мы.
            Some(f) => unsafe { f(index, device_type, out) },
            None => NOT_CONNECTED,
        },
    })
}

fn battery(source: u32, device_type: u8) -> Battery {
    const GAMEPAD: u8 = 0;
    // BATTERY_TYPE_*, BATTERY_LEVEL_*
    const DISCONNECTED: u8 = 0;
    const WIRED: u8 = 1;
    const NIMH: u8 = 3;
    const UNKNOWN: u8 = 0xFF;
    const FULL: u8 = 3;
    let shared = lock();
    let link = shared.links.get(&source).filter(|_| device_type == GAMEPAD);
    let (kind, level) = match link {
        None => (DISCONNECTED, 0),
        Some(link) if link.bus == Bus::Usb => (WIRED, FULL),
        Some(link) => match link.battery.as_ref().and_then(|b| b.percent) {
            // типа «литиевый» в XInput нет; важно, что это аккумулятор
            Some(percent) => (
                NIMH,
                match percent {
                    0..=10 => 0,
                    11..=40 => 1,
                    41..=70 => 2,
                    _ => FULL,
                },
            ),
            None => (UNKNOWN, 0),
        },
    };
    Battery { kind, level }
}

/// Нажатия как клавиши для DualSense не создаются.
///
/// # Safety
/// Как у функции Windows с тем же именем.
#[no_mangle]
unsafe extern "system" fn XInputGetKeystroke(user: u32, reserved: u32, out: *mut Keystroke) -> u32 {
    if out.is_null() {
        return BAD_ARGUMENTS;
    }
    if user == ANY_USER {
        // SAFETY: указатель не нулевой, условие передаётся вызывающим.
        return call(|| unsafe { any_keystroke(reserved, out) });
    }
    for_user(user, |route| match route {
        Route::Ours(..) => EMPTY,
        Route::System(index) => match system::get().and_then(|s| s.get_keystroke) {
            // SAFETY: те же аргументы, что получили мы.
            Some(f) => {
                let result = unsafe { f(index, reserved, out) };
                if result == SUCCESS {
                    // игра должна увидеть свой номер, а не номер в системной XInput
                    // SAFETY: функция заполнила структуру по этому указателю.
                    unsafe { (*out).user = user as u8 };
                }
                result
            }
            None => NOT_CONNECTED,
        },
    })
}

/// Нажатие с любого геймпада. У DualSense клавиш нет, поэтому спрашивается системная
/// XInput.
///
/// # Safety
/// `out` указывает на `XINPUT_KEYSTROKE`.
unsafe fn any_keystroke(reserved: u32, out: *mut Keystroke) -> u32 {
    let result = match system::get().and_then(|s| s.get_keystroke) {
        // SAFETY: те же аргументы, что получили мы.
        Some(f) => unsafe { f(ANY_USER, reserved, out) },
        None => NOT_CONNECTED,
    };
    let pads = lock().slots.len() as u32;
    if result != SUCCESS {
        return if pads > 0 { EMPTY } else { result };
    }
    // SAFETY: функция заполнила структуру по этому указателю.
    let user = pads + u32::from(unsafe { (*out).user });
    // геймпаду, которому не хватило номера, игра ответить не сможет
    if user >= USERS {
        return EMPTY;
    }
    // SAFETY: тот же указатель.
    unsafe { (*out).user = user as u8 };
    SUCCESS
}

/// Звуковых устройств у DualSense здесь нет: строки пустые, длины нулевые.
///
/// # Safety
/// Как у функции Windows с тем же именем: ненулевые буферы не короче своих длин.
#[no_mangle]
unsafe extern "system" fn XInputGetAudioDeviceIds(
    user: u32,
    render: *mut u16,
    render_len: *mut u32,
    capture: *mut u16,
    capture_len: *mut u32,
) -> u32 {
    if render_len.is_null() && capture_len.is_null() {
        return BAD_ARGUMENTS;
    }
    for_user(user, |route| match route {
        Route::Ours(..) => {
            for (id, len) in [(render, render_len), (capture, capture_len)] {
                if len.is_null() {
                    continue;
                }
                // SAFETY: `len` не нулевой; в буфер пишется, только если он есть и не пуст.
                unsafe {
                    if !id.is_null() && len.read() > 0 {
                        id.write(0);
                    }
                    len.write(0);
                }
            }
            SUCCESS
        }
        Route::System(index) => match system::get().and_then(|s| s.get_audio_ids) {
            // SAFETY: те же аргументы, что получили мы.
            Some(f) => unsafe { f(index, render, render_len, capture, capture_len) },
            None => NOT_CONNECTED,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_matches_installer() {
        assert_eq!(MARKER, padlite_games::MARKER);
    }

    /// Ошибки аргументов возвращаются до запуска потока и обращения к устройствам.
    #[test]
    fn bad_arguments() {
        // SAFETY: нулевые указатели функции обязаны отклонять; ненулевые настоящие.
        unsafe {
            assert_eq!(XInputGetState(0, null_mut()), BAD_ARGUMENTS);
            assert_eq!(XInputSetState(0, null_mut()), BAD_ARGUMENTS);
            assert_eq!(XInputGetCapabilities(0, 0, null_mut()), BAD_ARGUMENTS);
            assert_eq!(XInputGetBatteryInformation(0, 0, null_mut()), BAD_ARGUMENTS);
            assert_eq!(XInputGetKeystroke(0, 0, null_mut()), BAD_ARGUMENTS);
            let (a, b) = (null_mut(), null_mut());
            assert_eq!(XInputGetDSoundAudioDeviceGuids(0, a, b), BAD_ARGUMENTS);
            let none = null_mut();
            assert_eq!(
                XInputGetAudioDeviceIds(0, null_mut(), none, null_mut(), none),
                BAD_ARGUMENTS
            );
            let mut state = std::mem::zeroed();
            for user in [USERS, 255, u32::MAX] {
                assert_eq!(XInputGetState(user, &mut state), BAD_ARGUMENTS);
                assert_eq!(XInputGetStateEx(user, &mut state), BAD_ARGUMENTS);
            }
        }
    }
}
