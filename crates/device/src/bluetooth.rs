//! Разрыв соединения Bluetooth средствами Windows, без прав администратора
//! (protocol.md §6; на железе не проверено).

use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null_mut;

use padlite_core::Mac;
use windows_sys::Win32::Devices::Bluetooth::{
    BluetoothFindFirstRadio, BluetoothFindNextRadio, BluetoothFindRadioClose,
    BLUETOOTH_FIND_RADIO_PARAMS,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

use crate::DeviceError;

const IOCTL_BTH_DISCONNECT_DEVICE: u32 = 0x0041_000C;

/// Просит адаптеры Bluetooth отключить устройство с этим адресом. Успех: хотя бы
/// один согласился.
pub fn disconnect(mac: Mac) -> Result<(), DeviceError> {
    let params = BLUETOOTH_FIND_RADIO_PARAMS {
        dwSize: size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32,
    };
    let mut radio = null_mut();
    // SAFETY: структура заполнена, `radio` принимает дескриптор.
    let search = unsafe { BluetoothFindFirstRadio(&params, &mut radio) };
    if search.is_null() {
        return Err(DeviceError::Other("адаптер Bluetooth не найден".into()));
    }
    let address = mac.address();
    let mut result = Err(DeviceError::Other(
        "адаптер Bluetooth не отключил геймпад".into(),
    ));
    loop {
        // SAFETY: дескриптор получен от поиска и больше никому не принадлежит.
        let owned = unsafe { OwnedHandle::from_raw_handle(radio) };
        let mut returned = 0;
        // SAFETY: вход 8 байт живёт до конца синхронного вызова, выхода нет.
        let ok = unsafe {
            DeviceIoControl(
                owned.as_raw_handle(),
                IOCTL_BTH_DISCONNECT_DEVICE,
                (&raw const address).cast(),
                size_of::<u64>() as u32,
                null_mut(),
                0,
                &mut returned,
                null_mut(),
            )
        };
        if ok != 0 {
            result = Ok(());
        }
        // SAFETY: `search` действителен до `BluetoothFindRadioClose`.
        if unsafe { BluetoothFindNextRadio(search, &mut radio) } == 0 {
            break;
        }
    }
    // SAFETY: поиск закрывается один раз.
    unsafe { BluetoothFindRadioClose(search) };
    result
}
