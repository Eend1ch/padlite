//! Микрофон Windows по умолчанию (Core Audio). Всё общение с аудиослужбой идёт
//! в своём потоке: её задержки не мешают читать геймпад. Опроса нет: поток ждёт
//! команды и уведомления Windows.

use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use padlite_core::{toggle_mic, MicEndpoint};
use windows::Win32::Foundation::{ERROR_NOT_FOUND, PROPERTYKEY};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    eCapture, eConsole, EDataFlow, ERole, IMMDeviceEnumerator, IMMNotificationClient,
    IMMNotificationClient_Impl, MMDeviceEnumerator, AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows_core::{implement, GUID, HRESULT, PCWSTR};

use crate::{DeviceError, Event, Events};

/// Метка наших изменений: уведомления о них пропускаются.
const CONTEXT: GUID = GUID::from_u128(0x6d1f0c52_8a3e_4b7d_9c41_2f5a7e90b3d8);
/// Сколько ждать завершения потока при выходе.
const QUIT_TIMEOUT: Duration = Duration::from_millis(500);

enum Command {
    Toggle,
    /// Изменилось состояние текущего устройства.
    Changed,
    /// Сменилось устройство по умолчанию.
    DefaultChanged,
    Quit,
}

/// Слежение за микрофоном. Состояние приходит событиями [`Event::Mic`]:
/// `Some(выключен)`, `None`, если микрофона нет, или ошибка.
pub struct Mic {
    commands: Sender<Command>,
    finished: Receiver<()>,
}

impl Mic {
    pub fn start(events: Events) -> Result<Mic, DeviceError> {
        let (commands, incoming) = mpsc::channel();
        let (done, finished) = mpsc::channel();
        let callbacks = commands.clone();
        thread::Builder::new().spawn(move || {
            if let Err(error) = run(&events, &incoming, callbacks) {
                events.send(Event::Mic(Err(error.into())));
            }
            // получатель мог уже не дождаться
            let _ = done.send(());
        })?;
        Ok(Mic { commands, finished })
    }

    /// Переключает микрофон, не дожидаясь результата.
    pub fn toggle(&self) {
        // поток мог завершиться с ошибкой, о ней уже сообщено
        let _ = self.commands.send(Command::Toggle);
    }
}

impl Drop for Mic {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Quit);
        // зависшую аудиослужбу не ждём
        let _ = self.finished.recv_timeout(QUIT_TIMEOUT);
    }
}

impl From<windows_core::Error> for DeviceError {
    fn from(error: windows_core::Error) -> Self {
        DeviceError::Audio(error.code().0)
    }
}

/// Инициализация COM на время жизни значения.
struct Com;

impl Com {
    fn new() -> windows_core::Result<Com> {
        // SAFETY: вызывается один раз в новом потоке; пара вызову в `drop`.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
        Ok(Com)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: инициализация прошла; все объекты COM потока уже освобождены.
        unsafe { CoUninitialize() }
    }
}

fn run(
    events: &Events,
    incoming: &Receiver<Command>,
    commands: Sender<Command>,
) -> windows_core::Result<()> {
    // объявлен первым, поэтому освобождается последним
    let _com = Com::new()?;
    // SAFETY: обычное создание системного объекта в инициализированном потоке.
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
    let _defaults = Defaults::register(&enumerator, commands.clone())?;
    let mut endpoint = None;
    let mut command = Command::DefaultChanged;
    loop {
        let state = match command {
            Command::Quit => return Ok(()),
            Command::DefaultChanged => {
                // сначала отписаться от прежнего
                drop(endpoint.take());
                Endpoint::open(&enumerator, &commands).and_then(|opened| {
                    endpoint = opened;
                    endpoint.as_ref().map(|e| e.is_muted()).transpose()
                })
            }
            Command::Changed => endpoint.as_ref().map(|e| e.is_muted()).transpose(),
            // после неудачного открытия нажатие пробует открыть снова
            Command::Toggle => opened(&mut endpoint, || Endpoint::open(&enumerator, &commands))
                .and_then(|endpoint| endpoint.map(toggle_mic).transpose()),
        };
        if !events.send(Event::Mic(state.map_err(DeviceError::from))) {
            return Ok(());
        }
        // `commands` жив, поэтому канал не закрывается сам
        command = incoming.recv().unwrap_or(Command::Quit);
    }
}

/// Уже открытое устройство, а если его нет, то результат новой попытки открыть.
fn opened<T, E>(
    slot: &mut Option<T>,
    open: impl FnOnce() -> Result<Option<T>, E>,
) -> Result<Option<&mut T>, E> {
    if slot.is_none() {
        *slot = open()?;
    }
    Ok(slot.as_mut())
}

/// Устройство записи по умолчанию с подпиской на его изменения.
struct Endpoint {
    volume: IAudioEndpointVolume,
    callback: IAudioEndpointVolumeCallback,
}

impl Endpoint {
    /// `None`: микрофона в системе нет.
    fn open(
        enumerator: &IMMDeviceEnumerator,
        commands: &Sender<Command>,
    ) -> windows_core::Result<Option<Endpoint>> {
        // SAFETY: вызовы системных объектов из потока, где они созданы.
        unsafe {
            let device = match enumerator.GetDefaultAudioEndpoint(eCapture, eConsole) {
                Ok(device) => device,
                Err(e) if e.code() == HRESULT::from_win32(ERROR_NOT_FOUND.0) => return Ok(None),
                Err(e) => return Err(e),
            };
            let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
            let callback: IAudioEndpointVolumeCallback = VolumeWatch(commands.clone()).into();
            volume.RegisterControlChangeNotify(&callback)?;
            Ok(Some(Endpoint { volume, callback }))
        }
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        // SAFETY: отменяется подписка, оформленная в `open`. Устройство могло
        // уже пропасть, тогда отменять нечего.
        let _ = unsafe { self.volume.UnregisterControlChangeNotify(&self.callback) };
    }
}

impl MicEndpoint for Endpoint {
    type Error = windows_core::Error;

    fn is_muted(&self) -> windows_core::Result<bool> {
        // SAFETY: объект жив, вызов из своего потока.
        Ok(unsafe { self.volume.GetMute()? }.as_bool())
    }

    fn set_muted(&mut self, muted: bool) -> windows_core::Result<()> {
        // SAFETY: GUID статический, объект жив.
        unsafe { self.volume.SetMute(muted, &CONTEXT) }
    }
}

/// Подписка на смену устройства по умолчанию.
struct Defaults<'a> {
    enumerator: &'a IMMDeviceEnumerator,
    client: IMMNotificationClient,
}

impl<'a> Defaults<'a> {
    fn register(
        enumerator: &'a IMMDeviceEnumerator,
        commands: Sender<Command>,
    ) -> windows_core::Result<Defaults<'a>> {
        let client: IMMNotificationClient = DefaultWatch(commands).into();
        // SAFETY: объект жив до отмены подписки в `drop`.
        unsafe { enumerator.RegisterEndpointNotificationCallback(&client)? };
        Ok(Defaults { enumerator, client })
    }
}

impl Drop for Defaults<'_> {
    fn drop(&mut self) {
        // SAFETY: отменяется подписка, оформленная в `register`.
        let _ = unsafe {
            self.enumerator
                .UnregisterEndpointNotificationCallback(&self.client)
        };
    }
}

// Уведомления приходят из потоков аудиослужбы. В них нельзя блокироваться и
// обращаться к Core Audio, поэтому они только ставят команду в очередь.

#[implement(IAudioEndpointVolumeCallback)]
struct VolumeWatch(Sender<Command>);

impl IAudioEndpointVolumeCallback_Impl for VolumeWatch_Impl {
    fn OnNotify(&self, data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows_core::Result<()> {
        // SAFETY: Windows передаёт указатель, действительный на время вызова.
        let ours = unsafe { data.as_ref() }.is_some_and(|d| d.guidEventContext == CONTEXT);
        if !ours {
            let _ = self.0.send(Command::Changed);
        }
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct DefaultWatch(Sender<Command>);

impl IMMNotificationClient_Impl for DefaultWatch_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> windows_core::Result<()> {
        Ok(())
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> windows_core::Result<()> {
        Ok(())
    }

    fn OnDeviceRemoved(&self, _: &PCWSTR) -> windows_core::Result<()> {
        Ok(())
    }

    fn OnDefaultDeviceChanged(
        &self,
        flow: EDataFlow,
        role: ERole,
        _: &PCWSTR,
    ) -> windows_core::Result<()> {
        if flow == eCapture && role == eConsole {
            let _ = self.0.send(Command::DefaultChanged);
        }
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> windows_core::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::opened;

    #[test]
    fn failed_open_is_retried_and_differs_from_absence() {
        let mut slot: Option<u8> = None;
        assert_eq!(opened(&mut slot, || Err("сбой")), Err("сбой"));
        assert_eq!(opened(&mut slot, || Ok::<_, &str>(None)), Ok(None));
        assert_eq!(
            opened(&mut slot, || Ok::<_, &str>(Some(1))),
            Ok(Some(&mut 1))
        );
        // открытое повторно не открывается
        assert_eq!(opened(&mut slot, || Err("сбой")), Ok(Some(&mut 1)));
    }
}
