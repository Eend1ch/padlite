//! События подключения и отключения HID: `CM_Register_Notification`, без опроса.

use std::ffi::c_void;
use std::mem::{offset_of, size_of};
use std::ptr::null_mut;

use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Register_Notification, CM_Unregister_Notification, CM_NOTIFY_ACTION,
    CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL, CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL,
    CM_NOTIFY_EVENT_DATA, CM_NOTIFY_EVENT_DATA_0_0, CM_NOTIFY_FILTER,
    CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE, CR_SUCCESS, HCMNOTIFICATION,
};
use windows_sys::Win32::Devices::HumanInterfaceDevice::HidD_GetHidGuid;

use crate::{DeviceError, DeviceKey, Event, Events};

/// Подписка на события. Отменяется при удалении.
pub struct Watcher {
    handle: HCMNOTIFICATION,
    /// Живёт, пока действует подписка: его читает `callback`.
    context: *mut Events,
}

impl Watcher {
    pub fn new(events: Events) -> Result<Watcher, DeviceError> {
        let mut filter = CM_NOTIFY_FILTER {
            cbSize: size_of::<CM_NOTIFY_FILTER>() as u32,
            FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE,
            ..Default::default()
        };
        // SAFETY: функция только записывает GUID по переданному указателю.
        unsafe { HidD_GetHidGuid(&mut filter.u.DeviceInterface.ClassGuid) };

        let context = Box::into_raw(Box::new(events));
        let mut handle: HCMNOTIFICATION = null_mut();
        // SAFETY: фильтр заполнен; context действителен до отмены подписки.
        let result = unsafe {
            CM_Register_Notification(&filter, context.cast(), Some(callback), &mut handle)
        };
        if result != CR_SUCCESS {
            // SAFETY: подписки нет, указателем больше никто не пользуется.
            drop(unsafe { Box::from_raw(context) });
            return Err(DeviceError::Other(format!(
                "не удалось подписаться на подключения (код {result})"
            )));
        }
        Ok(Watcher { handle, context })
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        // SAFETY: отмена ждёт завершения вызовов callback; после неё context свободен.
        // Если отменить не удалось, память намеренно не освобождается.
        unsafe {
            if CM_Unregister_Notification(self.handle) == CR_SUCCESS {
                drop(Box::from_raw(self.context));
            }
        }
    }
}

/// Вызывается из потока Windows: только передаёт событие в канал, без паник.
unsafe extern "system" fn callback(
    _handle: HCMNOTIFICATION,
    context: *const c_void,
    action: CM_NOTIFY_ACTION,
    data: *const CM_NOTIFY_EVENT_DATA,
    size: u32,
) -> u32 {
    // SAFETY: context это Events из `Watcher::new`, живой на время подписки.
    let events = unsafe { &*context.cast::<Events>() };
    let event = match action {
        CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL => Event::Arrived,
        CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL => {
            // SAFETY: для событий интерфейса Windows передаёт data размером size байт.
            Event::Removed(unsafe { symbolic_link(data, size as usize) })
        }
        _ => return 0,
    };
    // получатель мог уже завершиться
    events.send(event);
    0
}

/// Путь интерфейса из хвоста структуры события.
///
/// # Safety
/// `data` указывает на `size` байт данных события интерфейса.
unsafe fn symbolic_link(data: *const CM_NOTIFY_EVENT_DATA, size: usize) -> DeviceKey {
    let offset =
        offset_of!(CM_NOTIFY_EVENT_DATA, u) + offset_of!(CM_NOTIFY_EVENT_DATA_0_0, SymbolicLink);
    let len = size.saturating_sub(offset) / size_of::<u16>();
    // SAFETY: диапазон лежит внутри data, строка выровнена по u16.
    let text = unsafe { std::slice::from_raw_parts(data.byte_add(offset).cast::<u16>(), len) };
    let end = text.iter().position(|&c| c == 0).unwrap_or(len);
    DeviceKey::new(&String::from_utf16_lossy(&text[..end]))
}
