//! Выход по Ctrl+C и закрытию консоли с возможностью сначала сбросить эффекты.

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use windows_sys::core::BOOL;
use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;

use crate::{DeviceError, Event, Events};

/// При закрытии консоли Windows даёт около 5 с, потом завершает процесс сама.
const CLEANUP_LIMIT: Duration = Duration::from_millis(4500);

/// Получатель сигнала. `None`, когда убирать нечего.
static TARGET: Mutex<Option<Events>> = Mutex::new(None);
static DONE: Condvar = Condvar::new();

fn target() -> MutexGuard<'static, Option<Events>> {
    TARGET.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Пока значение живо, Ctrl+C, Ctrl+Break, закрытие консоли и выход из системы
/// присылают [`Event::Stop`] вместо немедленного завершения. Удалять после того,
/// как всё сброшено. Одновременно нужен только один такой объект.
pub struct ExitGuard(());

pub fn on_exit(events: Events) -> Result<ExitGuard, DeviceError> {
    *target() = Some(events);
    // SAFETY: `handler` статическая функция нужной сигнатуры.
    if unsafe { SetConsoleCtrlHandler(Some(handler), 1) } == 0 {
        *target() = None;
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(ExitGuard(()))
}

impl Drop for ExitGuard {
    fn drop(&mut self) {
        // обработчик не снимается: без получателя он не мешает обычному завершению,
        // а менять список во время его вызова незачем
        *target() = None;
        DONE.notify_all();
    }
}

/// Windows вызывает в отдельном потоке. После возврата при закрытии консоли процесс
/// сразу завершается, поэтому ждём, пока основной поток всё сбросит.
unsafe extern "system" fn handler(_kind: u32) -> BOOL {
    let guard = target();
    if !guard
        .as_ref()
        .is_some_and(|events| events.send(Event::Stop))
    {
        // получателя нет: обычное завершение
        return 0;
    }
    drop(DONE.wait_timeout_while(guard, CLEANUP_LIMIT, |t| t.is_some()));
    1
}
