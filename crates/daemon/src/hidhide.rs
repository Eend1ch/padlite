//! Скрытие настоящего геймпада от игр через HidHide (SPEC, «Волна 6», 6.2).
//!
//! Списки HidHide общие для всех программ и переживают перезагрузку. Поэтому daemon
//! сначала записывает в файл, что собирается добавить, и только потом меняет драйвер:
//! после любого сбоя следующий запуск уберёт ровно своё.

use std::fmt;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::thread;
use std::time::Duration;

use padlite_core::{
    from_multi_sz, plan_hide, plan_release, to_multi_sz, ForeignDevices, HideLists, HideRecord,
};
use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, QueryFullProcessImageNameW, PROCESS_NAME_NATIVE,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

const CONTROL: &str = r"\\.\HidHide";
/// `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE`.
const SHARE_ALL: u32 = 0x7;
/// Устройство управления открывает только одна программа за раз.
const ATTEMPTS: u32 = 5;
const PAUSE: Duration = Duration::from_millis(60);

/// `CTL_CODE(32769, function, METHOD_BUFFERED, FILE_READ_DATA)`.
const fn ioctl(function: u32) -> u32 {
    (32769 << 16) | (1 << 14) | (function << 2)
}
const GET_APPS: u32 = ioctl(2048);
const SET_APPS: u32 = ioctl(2049);
const GET_DEVICES: u32 = ioctl(2050);
const SET_DEVICES: u32 = ioctl(2051);
const GET_ACTIVE: u32 = ioctl(2052);
const SET_ACTIVE: u32 = ioctl(2053);
const GET_INVERSE: u32 = ioctl(2054);

#[derive(Debug)]
pub enum HideError {
    NoDriver,
    /// Открыто окно настроек HidHide.
    Busy,
    /// В HidHide список программ работает наоборот.
    Inverse,
    /// Скрытие выключено, а в списке есть чужие устройства.
    Foreign,
    Io(io::Error),
}

impl HideError {
    pub fn code(&self) -> &'static str {
        match self {
            HideError::NoDriver => "no_driver",
            HideError::Busy => "busy",
            HideError::Inverse => "inverse",
            HideError::Foreign => "foreign",
            HideError::Io(_) => "error",
        }
    }
}

impl fmt::Display for HideError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HideError::NoDriver => write!(f, "драйвер HidHide не найден"),
            HideError::Busy => write!(f, "HidHide занят: закройте окно его настроек"),
            HideError::Inverse => write!(f, "в HidHide включён обратный список программ"),
            HideError::Foreign => write!(f, "в списке HidHide есть другие устройства"),
            HideError::Io(error) => write!(f, "{error}"),
        }
    }
}

impl From<io::Error> for HideError {
    fn from(error: io::Error) -> HideError {
        HideError::Io(error)
    }
}

/// Открытое устройство управления.
struct Control(File);

impl Control {
    fn open() -> Result<Control, HideError> {
        let mut attempt = 1;
        loop {
            let opened = OpenOptions::new()
                .read(true)
                .share_mode(SHARE_ALL)
                .open(CONTROL);
            let error = match opened {
                Ok(file) => return Ok(Control(file)),
                Err(error) => error,
            };
            let code = error.raw_os_error().map(|c| c as u32);
            let busy = matches!(code, Some(ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION));
            if error.kind() == io::ErrorKind::NotFound {
                return Err(HideError::NoDriver);
            }
            if !busy {
                return Err(error.into());
            }
            if attempt >= ATTEMPTS {
                return Err(HideError::Busy);
            }
            attempt += 1;
            thread::sleep(PAUSE);
        }
    }

    /// Сколько байтов вернул драйвер. Длины в байтах.
    fn call<T>(&self, code: u32, input: &[T], output: &mut [T]) -> io::Result<usize> {
        let mut returned = 0u32;
        let from = if input.is_empty() {
            null()
        } else {
            input.as_ptr()
        };
        let to = if output.is_empty() {
            null_mut()
        } else {
            output.as_mut_ptr()
        };
        // SAFETY: дескриптор открыт; буферы живут до конца синхронного вызова, длины точные.
        let ok = unsafe {
            DeviceIoControl(
                self.0.as_raw_handle(),
                code,
                from.cast(),
                std::mem::size_of_val(input) as u32,
                to.cast(),
                std::mem::size_of_val(output) as u32,
                &mut returned,
                null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(returned as usize)
    }

    fn list(&self, code: u32) -> io::Result<Vec<String>> {
        // первый вызов сообщает нужную длину
        let size = self.call::<u16>(code, &[], &mut [])?;
        let mut buffer = vec![0u16; (size / 2).max(2)];
        self.call(code, &[], &mut buffer)?;
        Ok(from_multi_sz(&buffer))
    }

    fn flag(&self, code: u32) -> io::Result<bool> {
        let mut value = [0u8];
        self.call(code, &[], &mut value)?;
        Ok(value[0] != 0)
    }

    fn read(&self) -> io::Result<HideLists> {
        Ok(HideLists {
            apps: self.list(GET_APPS)?,
            devices: self.list(GET_DEVICES)?,
            active: self.flag(GET_ACTIVE)?,
        })
    }

    /// Программы добавляются до скрытия, а убираются после показа: иначе сам daemon
    /// мог бы потерять геймпад.
    fn write(&self, old: &HideLists, new: &HideLists) -> io::Result<()> {
        let apps = |list: &[String]| self.call(SET_APPS, &to_multi_sz(list), &mut []);
        let hiding = new.active && new.devices.len() >= old.devices.len();
        if hiding && new.apps != old.apps {
            apps(&new.apps)?;
        }
        if new.devices != old.devices {
            self.call(SET_DEVICES, &to_multi_sz(&new.devices), &mut [])?;
        }
        if new.active != old.active {
            self.call(SET_ACTIVE, &[u8::from(new.active)], &mut [])?;
        }
        if !hiding && new.apps != old.apps {
            apps(&new.apps)?;
        }
        Ok(())
    }
}

/// Путь своей программы в том виде, в каком его видит драйвер: `\Device\...`.
fn own_path() -> io::Result<String> {
    let mut buffer = vec![0u16; 1024];
    let mut length = buffer.len() as u32;
    // SAFETY: псевдодескриптор процесса; длина совпадает с буфером.
    let ok = unsafe {
        QueryFullProcessImageNameW(
            GetCurrentProcess(),
            PROCESS_NAME_NATIVE,
            buffer.as_mut_ptr(),
            &mut length,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(String::from_utf16_lossy(&buffer[..length as usize]))
}

pub struct Hider {
    /// `None`: помнить своё негде, поэтому и скрывать нельзя.
    file: Option<PathBuf>,
    record: HideRecord,
}

impl Hider {
    /// Читает, что осталось от прошлого запуска.
    pub fn new(file: Option<PathBuf>) -> Hider {
        let record = file
            .as_ref()
            .and_then(|file| std::fs::read_to_string(file).ok())
            .and_then(|text| HideRecord::from_json(&text))
            .unwrap_or_default();
        Hider { file, record }
    }

    /// Есть что убрать из HidHide.
    pub fn pending(&self) -> bool {
        !self.record.is_empty()
    }

    fn remember(&mut self, record: HideRecord) -> io::Result<()> {
        let Some(file) = &self.file else {
            return Err(io::Error::other("папка настроек не найдена"));
        };
        if record.is_empty() {
            match std::fs::remove_file(file) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        } else {
            if let Some(dir) = file.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let temporary = file.with_extension("json.tmp");
            std::fs::write(&temporary, record.to_json())?;
            std::fs::rename(temporary, file)?;
        }
        self.record = record;
        Ok(())
    }

    /// Скрывает ровно `devices`.
    pub fn hide(&mut self, devices: &[String]) -> Result<(), HideError> {
        let control = Control::open()?;
        if control.flag(GET_INVERSE)? {
            return Err(HideError::Inverse);
        }
        let now = control.read()?;
        let (next, record) = plan_hide(&now, &self.record, devices, &own_path()?)
            .map_err(|ForeignDevices| HideError::Foreign)?;
        // на время смены помнить и прежнее, и новое
        let mut both = record.clone();
        both.devices.extend(self.record.devices.iter().cloned());
        both.app = both.app.or_else(|| self.record.app.clone());
        both.activated |= self.record.activated;
        self.remember(both)?;
        control.write(&now, &next)?;
        self.remember(record)?;
        Ok(())
    }

    /// Возвращает настройки HidHide, какими они были до PadLite.
    pub fn release(&mut self) -> Result<(), HideError> {
        if !self.pending() {
            return Ok(());
        }
        let control = match Control::open() {
            // драйвер удалён вместе со своими списками
            Err(HideError::NoDriver) => {
                self.remember(HideRecord::default())?;
                return Ok(());
            }
            control => control?,
        };
        let now = control.read()?;
        let (next, changed) = plan_release(&now, &self.record);
        if changed {
            control.write(&now, &next)?;
        }
        self.remember(HideRecord::default())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_codes_match_the_driver() {
        // значения макроса CTL_CODE из HidHide/src/Logic.h
        assert_eq!(GET_APPS, 0x8001_6000);
        assert_eq!(SET_DEVICES, 0x8001_600C);
        assert_eq!(GET_INVERSE, 0x8001_6018);
    }

    #[test]
    fn own_path_is_native() {
        assert!(own_path().unwrap().starts_with('\\'));
    }

    #[test]
    fn record_survives_restart_and_clears() {
        let dir = std::env::temp_dir().join(format!("padlite-hide-{}", std::process::id()));
        let file = dir.join("hidden.json");
        let mut hider = Hider::new(Some(file.clone()));
        assert!(!hider.pending());
        let record = HideRecord {
            devices: vec![r"HID\VID_054C&PID_0CE6\1".into()],
            app: Some(r"\Device\HarddiskVolume3\padlite-daemon.exe".into()),
            activated: true,
        };
        hider.remember(record.clone()).unwrap();
        let mut again = Hider::new(Some(file.clone()));
        assert_eq!(again.record, record);
        // без драйвера убирать нечего: запись удаляется
        again.release().unwrap();
        assert!(!again.pending() && !file.exists());
        assert!(Hider::new(None).remember(record).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
