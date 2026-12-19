//! HID-устройства DualSense в Windows: поиск, чтение, события подключения.
//! Общий код для CLI и daemon.
//!
//! Режим совместимости Bluetooth (docs/SPEC.md): `scan`, `open`, чтение и `mac`
//! по Bluetooth не делают feature-запросов и записей. Проверено по коду hidapi 2.6.7
//! (`windows_native`): перечисление и открытие читают только атрибуты, строки и
//! описание отчётов. На железе не проверено.
//!
//! Путь устройства, серийная строка и MAC наружу не выводятся.

mod bluetooth;
mod console;
mod error;
mod events;
#[cfg(feature = "mic")]
mod haptics;
#[cfg(feature = "mic")]
mod mic;
mod notify;
mod retry;

use std::ffi::{CStr, CString};
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use hidapi::{BusType, HidApi, HidDevice};
use padlite_core::{
    bt_power_off_report, build_output_for, hid_instance_id, identify_hid, rumble_mode, Bus,
    Calibration, Mac, Model, OutputCommand, RumbleMode,
};
use windows_sys::Win32::System::IO::CancelSynchronousIo;

pub use bluetooth::disconnect as bluetooth_disconnect;

pub use console::{on_exit, ExitGuard};
pub use error::DeviceError;
pub use events::{channel, Events, Incoming};
#[cfg(feature = "mic")]
pub use haptics::{AudioHaptics, HapticsTarget};
#[cfg(feature = "mic")]
pub use mic::Mic;
pub use notify::Watcher;
pub use retry::{Problem, Retries};

const ATTEMPTS: u32 = 3;
const RETRY_PAUSE: Duration = Duration::from_millis(200);
const FEATURE_TIMEOUT: Duration = Duration::from_secs(1);
/// `FILE_SHARE_READ | FILE_SHARE_WRITE`, как у hidapi.
const SHARE_READ_WRITE: u32 = 0x1 | 0x2;

/// Ключ интерфейса устройства. Содержит путь, поэтому без `Debug` и `Display`.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct DeviceKey(String);

impl DeviceKey {
    /// Windows пишет один и тот же путь в разном регистре.
    fn new(path: &str) -> DeviceKey {
        DeviceKey(path.to_ascii_lowercase())
    }
}

/// Найденный DualSense. Без `Debug`: внутри путь и MAC.
#[derive(Clone)]
pub struct Device {
    pub model: Model,
    pub bus: Bus,
    path: CString,
    serial_mac: Option<Mac>,
}

impl Device {
    pub fn key(&self) -> DeviceKey {
        DeviceKey::new(&self.path.to_string_lossy())
    }

    /// Имя экземпляра устройства для HidHide. Может содержать MAC: в журнал и окно
    /// не выводить.
    pub fn instance_id(&self) -> Option<String> {
        hid_instance_id(&self.path.to_string_lossy())
    }

    /// MAC из серийной строки, без обращения к устройству.
    pub fn serial_mac(&self) -> Option<Mac> {
        self.serial_mac
    }
}

pub struct Scan {
    pub devices: Vec<Device>,
    /// DualSense с неопределённым типом подключения. Они пропущены: нельзя угадывать,
    /// допустимы ли feature-запросы.
    pub unknown_bus: usize,
}

/// События для одного общего канала: подключения и прочитанные отчёты.
pub enum Event {
    /// Появился HID-интерфейс (любой): пора перечитать список.
    Arrived,
    /// HID-интерфейс пропал.
    Removed(DeviceKey),
    Report {
        source: u32,
        at: Instant,
        data: Vec<u8>,
    },
    /// Чтение прекращено из-за ошибки.
    Closed { source: u32, error: DeviceError },
    /// Просьба завершиться: Ctrl+C, закрытие консоли (см. [`on_exit`]).
    Stop,
    /// Микрофон выключен или включён; `None`, если микрофона нет (см. [`Mic`]).
    Mic(Result<Option<bool>, DeviceError>),
    /// Разбудить получателя: его ждёт что-то вне этого канала (см. [`Events::wake`]).
    Wake,
}

pub struct Hid {
    api: HidApi,
}

impl Hid {
    pub fn new() -> Result<Hid, DeviceError> {
        Ok(Hid {
            api: HidApi::new()?,
        })
    }

    pub fn scan(&mut self) -> Result<Scan, DeviceError> {
        self.api.reset_devices()?;
        // Перечисляем все HID-устройства (DualSense, DualSense Edge, DualShock 4, Switch Pro, Generic HID).
        self.api.add_devices(0, 0)?;
        let mut scan = Scan {
            devices: Vec::new(),
            unknown_bus: 0,
        };
        for info in self.api.device_list() {
            let Some(model) = identify_hid(
                info.vendor_id(),
                info.product_id(),
                info.usage_page(),
                info.usage(),
            ) else {
                continue;
            };
            // У некоторых контроллеров есть несколько HID-коллекций (например, аудио/тачпад/vendor);
            // для известных берём только коллекцию Gamepad/Joystick (или если usage_page == 0x01).
            if info.usage_page() != 0x01 || !matches!(info.usage(), 0x04 | 0x05) {
                continue;
            }
            let bus = match info.bus_type() {
                BusType::Usb => Bus::Usb,
                BusType::Bluetooth => Bus::Bluetooth,
                _ => {
                    scan.unknown_bus += 1;
                    continue;
                }
            };
            scan.devices.push(Device {
                model,
                bus,
                path: info.path().to_owned(),
                serial_mac: info.serial_number().and_then(Mac::from_serial),
            });
        }
        Ok(scan)
    }

    /// Открывает устройство для чтения. Сразу после подключения оно бывает
    /// не готово, поэтому несколько попыток.
    pub fn open(&self, device: &Device) -> Result<Reader, DeviceError> {
        self.open_retrying(&device.path).map(Reader)
    }

    /// Windows отказывает этой программе в доступе к геймпаду. Ничего не читает и не
    /// пишет; прочие ошибки, например отключение, отказом не считаются.
    pub fn denied(&self, device: &Device) -> bool {
        matches!(probe_read_write(&device.path),
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied)
    }

    /// Отдельный дескриптор для записи: чтение в другом потоке ему не мешает.
    /// Ничего не пишет, пока не вызван [`Writer::send`]. По Bluetooth запись
    /// переводит геймпад в полный режим: см. `padlite_core::write_allowed`.
    pub fn writer(&self, device: &Device) -> Result<Writer, DeviceError> {
        Ok(Writer {
            handle: self.open_retrying(&device.path)?,
            model: device.model,
            bus: device.bus,
            seq: 0,
        })
    }

    /// Отдельный сырой дескриптор для отправки произвольных HID-отчётов (например,
    /// Bluetooth-хаптики `0x32`/`0x33` или форвардинга `0x31` из виртуального USB).
    pub fn raw_writer(&self, device: &Device) -> Result<RawWriter, DeviceError> {
        Ok(RawWriter {
            handle: self.open_retrying(&device.path)?,
        })
    }

    /// Читает произвольный feature-отчёт с таймаутом (для живого кэша виртуального USB DualSense).
    pub fn get_feature_raw(
        &self,
        device: &Device,
        id: u8,
        len: usize,
    ) -> Result<Vec<u8>, DeviceError> {
        self.feature_once(device, id, len, FEATURE_TIMEOUT)
    }

    /// Отправляет произвольный feature-отчёт с таймаутом (для SET_REPORT из виртуального USB).
    pub fn send_feature_raw(&self, device: &Device, report: &[u8]) -> Result<(), DeviceError> {
        let handle = self.open_read_write(&device.path)?;
        let payload = report.to_vec();
        let (tx, rx) = mpsc::channel();
        let worker = thread::Builder::new().spawn(move || {
            let _ = tx.send(handle.send_feature_report(&payload));
        })?;
        match rx.recv_timeout(FEATURE_TIMEOUT) {
            Ok(result) => Ok(result?),
            Err(_) => {
                // SAFETY: дескриптор потока валиден, пока жив `worker`.
                unsafe { CancelSynchronousIo(worker.as_raw_handle()) };
                Err(DeviceError::Timeout)
            }
        }
    }

    fn open_retrying(&self, path: &CStr) -> Result<HidDevice, DeviceError> {
        let mut attempt = 1;
        loop {
            match self.open_read_write(path) {
                Ok(handle) => return Ok(handle),
                Err(e) if attempt >= ATTEMPTS => return Err(e),
                Err(_) => thread::sleep(RETRY_PAUSE),
            }
            attempt += 1;
        }
    }

    /// hidapi при отказе в доступе на чтение и запись молча открывает устройство без
    /// доступа. Поэтому сначала открываем сами с полным доступом и держим дескриптор,
    /// пока открывает hidapi: тогда другая программа не может между этими шагами
    /// захватить устройство монопольно.
    fn open_read_write(&self, path: &CStr) -> Result<HidDevice, DeviceError> {
        let _probe = probe_read_write(path)?;
        Ok(self.api.open_path(path)?)
    }

    /// MAC: по USB из feature `0x09`, по Bluetooth только из серийной строки.
    pub fn mac(&self, device: &Device) -> Result<Option<Mac>, DeviceError> {
        self.mac_until(device, None)
    }

    /// Как [`Hid::mac`], но после `until` ответа не ждёт и запрос не повторяет.
    pub fn mac_until(
        &self,
        device: &Device,
        until: Option<Instant>,
    ) -> Result<Option<Mac>, DeviceError> {
        if !device.model.is_dualsense_family() {
            return Ok(device.serial_mac);
        }
        match device.bus {
            Bus::Bluetooth => Ok(device.serial_mac),
            Bus::Usb => self
                .feature(device, 0x09, 20, until, |r| {
                    Mac::from_pairing_report(r).is_some()
                })
                .map(|r| Mac::from_pairing_report(&r)),
        }
    }

    /// Feature `0x05`. По Bluetooth переводит геймпад в полный режим: вызывать только
    /// если отчёты `0x31` уже идут или пользователь включил полный режим.
    pub fn calibration_report(&self, device: &Device) -> Result<Vec<u8>, DeviceError> {
        if !device.model.is_dualsense_family() {
            return Err(DeviceError::Other(
                "калибровка feature 0x05 только для DualSense".into(),
            ));
        }
        let bus = device.bus;
        self.feature(device, 0x05, 41, None, |r| {
            Calibration::from_feature(r, bus).is_ok()
        })
    }

    /// Feature `0x20` (прошивка). По Bluetooth переводит геймпад в полный режим,
    /// как и [`Hid::calibration_report`].
    pub fn firmware_report(&self, device: &Device) -> Result<Vec<u8>, DeviceError> {
        if !device.model.is_dualsense_family() {
            return Err(DeviceError::Other(
                "прошивка feature 0x20 только для DualSense".into(),
            ));
        }
        self.feature(device, 0x20, 64, None, |r| r.len() >= 46 && r[0] == 0x20)
    }

    /// Способ вибрации по прошивке. Только когда писать уже разрешено: по Bluetooth
    /// feature-запрос переключает режим. Если версия не прочитана, берётся v2 и
    /// возвращается причина: на железе по USB ответ не пришёл, а старый режим
    /// вибрировал неправильно; прошивки без v2 выпущены давно.
    pub fn rumble_mode(&self, device: &Device) -> (RumbleMode, Option<DeviceError>) {
        if device.model == Model::DualSenseEdge || !device.model.is_dualsense_family() {
            return (rumble_mode(device.model, None), None);
        }
        match self.firmware_report(device) {
            Ok(firmware) => (rumble_mode(device.model, Some(&firmware)), None),
            Err(error) => (RumbleMode::V2, Some(error)),
        }
    }

    /// Просит геймпад выключиться (feature `0x08`). Только по Bluetooth. Успех
    /// вызова не значит, что геймпад выключился: это видно по отключению.
    pub fn bt_power_off(&self, device: &Device) -> Result<(), DeviceError> {
        if device.bus != Bus::Bluetooth {
            return Err(DeviceError::Other("выключение только по Bluetooth".into()));
        }
        let handle = self.open_read_write(&device.path)?;
        let (tx, rx) = mpsc::channel();
        let worker = thread::Builder::new().spawn(move || {
            // получатель мог уже не дождаться
            let _ = tx.send(handle.send_feature_report(&bt_power_off_report()));
        })?;
        match rx.recv_timeout(FEATURE_TIMEOUT) {
            Ok(result) => Ok(result?),
            Err(_) => {
                // SAFETY: дескриптор потока валиден, пока жив `worker`.
                unsafe { CancelSynchronousIo(worker.as_raw_handle()) };
                Err(DeviceError::Timeout)
            }
        }
    }

    /// hidapi ждёт ответ на feature-запрос без ограничения по времени, поэтому запрос
    /// идёт в отдельном потоке со своим дескриптором. При таймауте отменяем синхронный I/O.
    fn feature(
        &self,
        device: &Device,
        id: u8,
        len: usize,
        until: Option<Instant>,
        valid: impl Fn(&[u8]) -> bool,
    ) -> Result<Vec<u8>, DeviceError> {
        let mut last = DeviceError::BadReply;
        for attempt in 0..ATTEMPTS {
            if attempt > 0 {
                if until.is_some_and(|until| until <= Instant::now()) {
                    break;
                }
                thread::sleep(RETRY_PAUSE);
            }
            let wait = until.map_or(FEATURE_TIMEOUT, |until| {
                FEATURE_TIMEOUT.min(until.saturating_duration_since(Instant::now()))
            });
            match self.feature_once(device, id, len, wait) {
                Ok(report) if valid(&report) => return Ok(report),
                Ok(_) => last = DeviceError::BadReply,
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    fn feature_once(
        &self,
        device: &Device,
        id: u8,
        len: usize,
        wait: Duration,
    ) -> Result<Vec<u8>, DeviceError> {
        let handle = self.open_read_write(&device.path)?;
        let (tx, rx) = mpsc::channel();
        let worker = thread::Builder::new().spawn(move || {
            // с запасом: Windows отклоняет буфер короче отчёта
            let mut buf = [0u8; 128];
            buf[0] = id;
            let result = handle
                .get_feature_report(&mut buf)
                .map(|n| buf[..n.min(len)].to_vec());
            // получатель мог уже не дождаться
            let _ = tx.send(result);
        })?;
        match rx.recv_timeout(wait) {
            Ok(result) => Ok(result?),
            Err(_) => {
                // SAFETY: дескриптор потока валиден, пока жив `worker`.
                unsafe { CancelSynchronousIo(worker.as_raw_handle()) };
                Err(DeviceError::Timeout)
            }
        }
    }
}

/// Открывает на чтение и запись, ничего не читая и не записывая.
fn probe_read_write(path: &CStr) -> io::Result<File> {
    let path = path
        .to_str()
        .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(SHARE_READ_WRITE)
        .open(path)
}

/// Запись выходных отчётов через `WriteFile` (hidapi `write`).
///
/// После ошибки [`Writer::send`] этот `Writer` нужно удалить: hidapi не отменяет
/// запись, не уложившуюся в срок, а следующая заняла бы ту же структуру `OVERLAPPED`.
pub struct Writer {
    handle: HidDevice,
    model: Model,
    bus: Bus,
    /// Номер отчёта по Bluetooth, 0..15 по кругу.
    seq: u8,
}

impl Writer {
    pub fn send(&mut self, command: &OutputCommand) -> Result<(), DeviceError> {
        let Some(report) = build_output_for(self.model, command, self.bus, self.seq)
            .map_err(|_| DeviceError::Other("значение эффекта вне диапазона".into()))?
        else {
            return Ok(());
        };
        self.seq = (self.seq + 1) & 0x0F;
        self.handle.write(&report)?;
        Ok(())
    }
}

/// Сырой дескриптор записи HID (собственный `OVERLAPPED` в Windows).
pub struct RawWriter {
    handle: HidDevice,
}

impl RawWriter {
    pub fn write(&mut self, report: &[u8]) -> Result<usize, DeviceError> {
        Ok(self.handle.write(report)?)
    }
}

/// Открытое устройство, чтение ещё не начато.
pub struct Reader(HidDevice);

impl Reader {
    /// Блокирующее чтение в отдельном потоке. Поток завершается после ошибки чтения
    /// или когда получатель канала закрыт.
    pub fn spawn(self, source: u32, events: Events) -> Result<(), DeviceError> {
        self.spawn_filtered(source, events, |_, _| true)
    }

    /// Как [`Reader::spawn`], но отчёты, для которых `keep` вернула `false`,
    /// остаются в потоке чтения: получатель из-за них не просыпается.
    pub fn spawn_filtered(
        self,
        source: u32,
        events: Events,
        mut keep: impl FnMut(Instant, &[u8]) -> bool + Send + 'static,
    ) -> Result<(), DeviceError> {
        thread::Builder::new().spawn(move || {
            let mut buf = [0u8; 256];
            loop {
                let event = match self.0.read_timeout(&mut buf, -1) {
                    Ok(0) => continue,
                    Ok(n) => {
                        let at = Instant::now();
                        if !keep(at, &buf[..n]) {
                            continue;
                        }
                        Event::Report {
                            source,
                            at,
                            data: buf[..n].to_vec(),
                        }
                    }
                    Err(e) => {
                        let error = e.into();
                        events.send(Event::Closed { source, error });
                        break;
                    }
                };
                if !events.send(event) {
                    break;
                }
            }
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Вместо устройства обычный файл: правила совместного доступа те же.
    #[test]
    fn exclusively_held_path_is_busy() {
        let path = std::env::temp_dir().join(format!("padlite-probe-{}", std::process::id()));
        let owner = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let name = CString::new(path.to_str().unwrap()).unwrap();
        let busy = probe_read_write(&name).map_err(DeviceError::from);
        drop(owner);
        let free = probe_read_write(&name).map(drop);
        std::fs::remove_file(&path).unwrap();
        assert!(matches!(busy, Err(DeviceError::Busy)));
        assert!(free.is_ok());
    }
}
