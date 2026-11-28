//! Клиент named pipe для окна (SPEC, «Интерфейсы волны 4»).
//!
//! Один поток чтения, который спит до данных или закрытия. Всё на overlapped I/O:
//! на синхронном дескрипторе ждущее чтение задержало бы запись.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};

use padlite_core::{
    request_line_limit, Request, RequestBody, ServerMessage, MAX_LINE, MAX_PROFILES_LINE,
    PROTOCOL_VERSION,
};
use windows_sys::Win32::Foundation::{ERROR_IO_PENDING, ERROR_PIPE_BUSY, HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::Storage::FileSystem::{
    ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, SECURITY_IDENTIFICATION,
};
use windows_sys::Win32::System::Pipes::WaitNamedPipeW;
use windows_sys::Win32::System::Threading::{
    CreateEventW, SetEvent, WaitForMultipleObjects, WaitForSingleObject, INFINITE,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

const PIPE_PREFIX: &str = r"\\.\pipe\";
/// Сколько ждать свободного экземпляра канала у занятого сервера.
const BUSY_WAIT_MS: u32 = 500;
const BUSY_ATTEMPTS: u32 = 4;
/// Сколько ждать, пока сервер примет запрос.
const SEND_LIMIT_MS: u32 = 5000;
/// Предел длины строки сервера. Состоянию со всеми профилями можно больше:
/// [`MAX_PROFILES_LINE`].
const LINE_LIMIT: usize = MAX_LINE * 4;
/// Так начинается [`ServerMessage::State`].
const STATE_START: &[u8] = br#"{"type":"state","#;
const BUFFER: usize = 16 * 1024;

#[derive(Debug, Clone, PartialEq)]
// сообщения редкие и сразу разбираются: выделять под них память незачем
#[allow(clippy::large_enum_variant)]
pub enum ClientEvent {
    Message(ServerMessage),
    Closed,
}

/// Drop закрывает соединение и завершает поток чтения.
pub struct Client {
    shared: Arc<Shared>,
    reader: Option<JoinHandle<()>>,
}

struct Shared {
    /// Взведено: соединение закрыто, всем ожиданиям выходить.
    stop: OwnedHandle,
    writer: Mutex<Writer>,
}

struct Writer {
    /// `None`: соединение закрыто.
    pipe: Option<Arc<File>>,
    last_id: u64,
}

impl Shared {
    fn writer(&self) -> MutexGuard<'_, Writer> {
        self.writer.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn stop(&self) {
        // SAFETY: событие принадлежит `self`.
        unsafe { SetEvent(self.stop.as_raw_handle()) };
    }

    fn stopped(&self) -> bool {
        // SAFETY: событие принадлежит `self`; нулевой срок только проверяет его.
        unsafe { WaitForSingleObject(self.stop.as_raw_handle(), 0) == WAIT_OBJECT_0 }
    }
}

/// Событие Windows с ручным сбросом.
fn event() -> io::Result<OwnedHandle> {
    // SAFETY: событие без имени и особых прав.
    let handle = unsafe { CreateEventW(null(), 1, 0, null()) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: новый дескриптор, владелец один.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn open(name: &str) -> io::Result<File> {
    if !name.starts_with(PIPE_PREFIX) || name.contains('\0') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "неверное имя канала",
        ));
    }
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let mut attempt = 1;
    loop {
        let opened = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(FILE_FLAG_OVERLAPPED)
            // сервер не может действовать от имени клиента
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(name);
        match opened {
            // сервер есть, но следующий экземпляр канала ещё не готов
            Err(error)
                if error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32)
                    && attempt < BUSY_ATTEMPTS =>
            {
                attempt += 1;
                // SAFETY: имя завершено нулём. Неудача видна при следующем открытии.
                unsafe { WaitNamedPipeW(wide.as_ptr(), BUSY_WAIT_MS) };
            }
            other => return other,
        }
    }
}

/// Одна overlapped-операция от запуска до конца: ждёт её, закрытия соединения или
/// срока. Возвращается только после того, как Windows перестала трогать буфер.
fn operation(
    pipe: &File,
    stop: &OwnedHandle,
    done: &OwnedHandle,
    limit: u32,
    start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> i32,
) -> io::Result<usize> {
    let pipe = pipe.as_raw_handle();
    // SAFETY: нулевая OVERLAPPED это допустимое начальное значение.
    let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
    overlapped.hEvent = done.as_raw_handle();
    if start(pipe, &mut overlapped) == 0 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
            return Err(error);
        }
    }
    let handles = [stop.as_raw_handle(), done.as_raw_handle()];
    // SAFETY: массив живых дескрипторов указанной длины.
    let waited = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, limit) };
    let finished = waited == WAIT_OBJECT_0 + 1;
    let mut bytes = 0;
    // SAFETY: отменяется и дожидается операция, запущенная выше; `overlapped` и
    // буфер вызывающего живы до этого момента.
    let ok = unsafe {
        if !finished {
            CancelIoEx(pipe, &overlapped);
        }
        GetOverlappedResult(pipe, &overlapped, &mut bytes, 1)
    };
    // причина берётся сразу, пока другие вызовы её не заменили
    let error = (ok == 0).then(io::Error::last_os_error);
    match error {
        _ if !finished => Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "соединение закрыто или фоновая программа не отвечает",
        )),
        Some(error) => Err(error),
        None => Ok(bytes as usize),
    }
}

impl Client {
    /// Нет сервера: ошибка сразу.
    pub fn connect(
        name: &str,
        on_event: impl Fn(ClientEvent) + Send + 'static,
    ) -> io::Result<Client> {
        let pipe = Arc::new(open(name)?);
        let shared = Arc::new(Shared {
            stop: event()?,
            writer: Mutex::new(Writer {
                pipe: Some(pipe.clone()),
                last_id: 0,
            }),
        });
        let done = event()?;
        let for_thread = shared.clone();
        let reader = thread::Builder::new().spawn(move || {
            // причина обрыва вызывающему не нужна: он получает `Closed`
            let _ = read(&for_thread, &pipe, &done, &on_event);
            let by_drop = for_thread.stopped();
            // сначала разбудить идущую запись, потом закрыть канал
            for_thread.stop();
            for_thread.writer().pipe = None;
            drop(pipe);
            if !by_drop {
                on_event(ClientEvent::Closed);
            }
        })?;
        Ok(Client {
            shared,
            reader: Some(reader),
        })
    }

    /// Возвращает id запроса: по возрастанию с 1.
    pub fn send(&self, body: RequestBody) -> io::Result<u64> {
        // под замком: строки не перемешиваются, id идут в порядке отправки
        let mut writer = self.shared.writer();
        let Some(pipe) = writer.pipe.clone() else {
            return Err(io::ErrorKind::NotConnected.into());
        };
        let id = writer.last_id + 1;
        let mut line = Request {
            v: PROTOCOL_VERSION,
            id,
            body,
        }
        .to_line();
        if line.len() > request_line_limit(line.as_bytes()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "слишком длинный запрос",
            ));
        }
        line.push('\n');
        let done = event()?;
        writer.last_id = id;
        let mut rest = line.as_bytes();
        while !rest.is_empty() {
            let length = rest.len() as u32;
            let result = operation(
                &pipe,
                &self.shared.stop,
                &done,
                SEND_LIMIT_MS,
                // SAFETY: `rest` и `overlapped` живут до конца `operation`.
                |handle, overlapped| unsafe {
                    WriteFile(handle, rest.as_ptr(), length, null_mut(), overlapped)
                },
            );
            match result {
                Ok(count) if count > 0 => rest = &rest[count.min(rest.len())..],
                failed => {
                    // часть строки могла уйти: дальше канал непригоден
                    self.shared.stop();
                    return Err(failed.err().unwrap_or(io::ErrorKind::WriteZero.into()));
                }
            }
        }
        Ok(id)
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.shared.stop();
        if let Some(reader) = self.reader.take() {
            // из обработчика событий поток не может ждать сам себя
            if reader.thread().id() != thread::current().id() {
                // паника обработчика уже напечатана
                let _ = reader.join();
            }
        }
    }
}

/// Читает строки, пока соединение не закроется.
fn read(
    shared: &Shared,
    pipe: &File,
    done: &OwnedHandle,
    on_event: &impl Fn(ClientEvent),
) -> io::Result<()> {
    let mut buffer = vec![0u8; BUFFER];
    let mut line: Vec<u8> = Vec::new();
    while !shared.stopped() {
        let count = operation(
            pipe,
            &shared.stop,
            done,
            INFINITE,
            // SAFETY: буфер и `overlapped` живут до конца `operation`.
            |handle, overlapped| unsafe {
                ReadFile(
                    handle,
                    buffer.as_mut_ptr(),
                    BUFFER as u32,
                    null_mut(),
                    overlapped,
                )
            },
        )?;
        let mut parts = buffer[..count].split(|&b| b == b'\n').peekable();
        while let Some(part) = parts.next() {
            line.extend_from_slice(part);
            let limit = if line.starts_with(STATE_START) {
                MAX_PROFILES_LINE
            } else {
                LINE_LIMIT
            };
            if line.len() > limit {
                return Err(io::ErrorKind::InvalidData.into());
            }
            // после последней части нет '\n': строка ещё не закончена
            if parts.peek().is_none() {
                break;
            }
            // неразборчивые строки пропускаются
            if let Some(message) = ServerMessage::from_line(&line) {
                if shared.stopped() {
                    return Ok(());
                }
                on_event(ClientEvent::Message(message));
            }
            line.clear();
        }
    }
    Ok(())
}
