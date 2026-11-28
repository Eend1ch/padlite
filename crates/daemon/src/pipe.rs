//! Named pipe: строки JSON (SPEC, «Интерфейсы волны 3»).
//!
//! Поток приёма подключений и по потоку на клиента. Всё на overlapped I/O:
//! потоки спят до события, таймеры есть только при закрытии соединения.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use padlite_core::{
    parse_request, request_line_limit, ProtocolError, Request, RequestBody, ServerMessage,
    MAX_LINE, PROTOCOL_VERSION,
};
use windows_sys::Win32::Foundation::{
    ERROR_IO_INCOMPLETE, ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED,
    HANDLE, INVALID_HANDLE_VALUE, WAIT_FAILED,
};
use windows_sys::Win32::Security::{
    AddAccessAllowedAce, GetTokenInformation, InitializeAcl, InitializeSecurityDescriptor,
    SetSecurityDescriptorDacl, TokenLogonSid, ACL, ACL_REVISION, SECURITY_ATTRIBUTES,
    SECURITY_DESCRIPTOR, TOKEN_GROUPS, TOKEN_QUERY,
};
use windows_sys::Win32::Storage::FileSystem::{
    ReadFile, WriteFile, FILE_ALL_ACCESS, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED,
    PIPE_ACCESS_DUPLEX,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, OpenProcessToken, SetEvent, WaitForMultipleObjects, INFINITE,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

use crate::wide;

pub type Handler = Arc<dyn Fn(Request) -> ServerMessage + Send + Sync>;

/// Одновременных клиентов; следующие ждут свободного места.
const MAX_CLIENTS: u32 = 16;
/// Сколько неотправленных ответов может быть у клиента: дальше запросы не читаются.
const RESPONSE_LIMIT: usize = 8;
/// Сколько рассылаемых сообщений ждут медленного клиента: дальше пропадают старые.
const PUBLISH_LIMIT: usize = 64;
const BUFFER: u32 = 4096;
/// Сколько дочитывать клиента после `too_long`, чтобы он успел получить ошибку.
const CLOSING_TIME: Duration = Duration::from_secs(1);
/// Стек потока клиента: разбор JSON и обработчик.
const STACK: usize = 256 * 1024;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn check(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Событие Windows.
struct Signal(OwnedHandle);

impl Signal {
    /// `manual`: остаётся взведённым до сброса.
    fn new(manual: bool) -> io::Result<Signal> {
        // SAFETY: событие без имени и особых прав.
        let handle = unsafe { CreateEventW(null(), i32::from(manual), 0, null()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: новый дескриптор, владелец один.
        Ok(Signal(unsafe { OwnedHandle::from_raw_handle(handle) }))
    }

    fn raw(&self) -> HANDLE {
        self.0.as_raw_handle()
    }

    fn set(&self) {
        // SAFETY: дескриптор принадлежит `self`.
        unsafe { SetEvent(self.raw()) };
    }
}

fn wait_any(handles: &[HANDLE], timeout: Option<Duration>) -> io::Result<()> {
    let millis = timeout.map_or(INFINITE, |t| {
        u32::try_from(t.as_millis()).map_or(INFINITE - 1, |m| m.min(INFINITE - 1))
    });
    // SAFETY: массив живых дескрипторов указанной длины.
    let result =
        unsafe { WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, millis) };
    if result == WAIT_FAILED {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Одна overlapped-операция на канале вместе с её буфером. Удалять раньше канала:
/// незавершённая операция отменяется и дожидается конца.
struct Operation {
    pipe: HANDLE,
    overlapped: Box<OVERLAPPED>,
    event: Signal,
    buffer: Vec<u8>,
    pending: bool,
}

impl Operation {
    fn new(pipe: &OwnedHandle) -> io::Result<Operation> {
        Ok(Operation {
            pipe: pipe.as_raw_handle(),
            // SAFETY: нулевая OVERLAPPED это допустимое начальное значение.
            overlapped: Box::new(unsafe { std::mem::zeroed() }),
            event: Signal::new(true)?,
            buffer: Vec::new(),
            pending: false,
        })
    }

    fn prepare(&mut self) -> *mut OVERLAPPED {
        // SAFETY: прежняя операция завершена.
        *self.overlapped = unsafe { std::mem::zeroed() };
        self.overlapped.hEvent = self.event.raw();
        &mut *self.overlapped
    }

    /// Разбирает результат запуска. Даже сразу выполненная операция забирается
    /// через [`Operation::finish`].
    fn started(&mut self, ok: i32) -> io::Result<()> {
        if ok == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
                return Err(error);
            }
        }
        self.pending = true;
        Ok(())
    }

    fn read(&mut self) -> io::Result<()> {
        self.buffer.resize(BUFFER as usize, 0);
        let overlapped = self.prepare();
        // SAFETY: буфер и OVERLAPPED живут до завершения операции (см. `Drop`).
        let ok = unsafe {
            ReadFile(
                self.pipe,
                self.buffer.as_mut_ptr(),
                BUFFER,
                null_mut(),
                overlapped,
            )
        };
        self.started(ok)
    }

    fn write(&mut self, data: Vec<u8>) -> io::Result<()> {
        self.buffer = data;
        let overlapped = self.prepare();
        // SAFETY: буфер и OVERLAPPED живут до завершения операции (см. `Drop`).
        let ok = unsafe {
            WriteFile(
                self.pipe,
                self.buffer.as_ptr(),
                self.buffer.len() as u32,
                null_mut(),
                overlapped,
            )
        };
        self.started(ok)
    }

    /// `None`: ещё идёт. Иначе число переданных байт.
    fn finish(&mut self) -> io::Result<Option<usize>> {
        let mut bytes = 0;
        // SAFETY: OVERLAPPED принадлежит запущенной на этом канале операции.
        let ok = unsafe { GetOverlappedResult(self.pipe, &*self.overlapped, &mut bytes, 0) };
        if ok == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_IO_INCOMPLETE as i32) {
                return Ok(None);
            }
            self.pending = false;
            return Err(error);
        }
        self.pending = false;
        Ok(Some(bytes as usize))
    }
}

impl Drop for Operation {
    fn drop(&mut self) {
        if self.pending {
            let mut bytes = 0;
            // SAFETY: отменяется и дожидается операция этого объекта.
            unsafe {
                CancelIoEx(self.pipe, &*self.overlapped);
                GetOverlappedResult(self.pipe, &*self.overlapped, &mut bytes, 1);
            }
        }
    }
}

/// Дескриптор защиты: полный доступ только текущему входу в систему.
struct Security {
    descriptor: Box<SECURITY_DESCRIPTOR>,
    /// Указатель на него лежит в `descriptor`.
    _acl: Vec<u32>,
}

// SAFETY: указатели внутри ссылаются только на собственные буферы в куче, после
// создания ничего не меняется.
unsafe impl Send for Security {}

impl Security {
    fn logon_only() -> io::Result<Security> {
        let mut token = null_mut();
        // SAFETY: псевдодескриптор своего процесса; `token` принимает результат.
        check(unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) })?;
        // SAFETY: новый дескриптор, владелец один.
        let token = unsafe { OwnedHandle::from_raw_handle(token) };
        // u64 ради выравнивания TOKEN_GROUPS
        let mut groups = [0u64; 32];
        let mut size = 0;
        // SAFETY: размер буфера передан в байтах.
        check(unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenLogonSid,
                groups.as_mut_ptr().cast(),
                std::mem::size_of_val(&groups) as u32,
                &mut size,
            )
        })?;
        // SAFETY: Windows заполнила TOKEN_GROUPS в начале выровненного буфера.
        let found = unsafe { &*groups.as_ptr().cast::<TOKEN_GROUPS>() };
        if found.GroupCount == 0 {
            return Err(io::Error::other("у процесса нет SID входа в систему"));
        }
        let sid = found.Groups[0].Sid;

        let mut acl = vec![0u32; 64];
        let acl_ptr: *mut ACL = acl.as_mut_ptr().cast();
        // SAFETY: нулевая структура допустима до инициализации.
        let mut descriptor: Box<SECURITY_DESCRIPTOR> = Box::new(unsafe { std::mem::zeroed() });
        let descriptor_ptr: *mut c_void = (&raw mut *descriptor).cast();
        // SAFETY: буфер ACL указанного размера; SID жив, пока жив `groups`, и
        // копируется в ACL; дескриптор ссылается на ACL, который хранится рядом.
        unsafe {
            check(InitializeAcl(acl_ptr, (acl.len() * 4) as u32, ACL_REVISION))?;
            check(AddAccessAllowedAce(
                acl_ptr,
                ACL_REVISION,
                FILE_ALL_ACCESS,
                sid,
            ))?;
            // 1 это SECURITY_DESCRIPTOR_REVISION
            check(InitializeSecurityDescriptor(descriptor_ptr, 1))?;
            check(SetSecurityDescriptorDacl(descriptor_ptr, 1, acl_ptr, 0))?;
        }
        Ok(Security {
            descriptor,
            _acl: acl,
        })
    }
}

/// Новый экземпляр канала. `first`: имя не должно быть занято.
fn instance(name: &[u16], security: &Security, first: bool) -> io::Result<OwnedHandle> {
    let attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: (&raw const *security.descriptor).cast_mut().cast(),
        bInheritHandle: 0,
    };
    let first = if first {
        FILE_FLAG_FIRST_PIPE_INSTANCE
    } else {
        0
    };
    // SAFETY: имя завершено нулём; атрибуты и дескриптор защиты живы во время вызова.
    let handle = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | first,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            MAX_CLIENTS,
            BUFFER,
            BUFFER,
            0,
            &attributes,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: новый дескриптор, владелец один.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

#[derive(Default)]
struct Queue {
    /// Строки с '\n'; `true`: ответ на запрос, такие не отбрасываются.
    items: VecDeque<(bool, Arc<[u8]>)>,
    responses: usize,
    /// `Some(input)` после `subscribe`.
    subscribed: Option<bool>,
}

/// То, что виден о клиенте вне его потока.
struct Client {
    queue: Mutex<Queue>,
    /// В очереди появилось новое.
    queued: Signal,
}

impl Client {
    fn respond(&self, message: &ServerMessage, subscribe: Option<bool>) {
        let mut queue = lock(&self.queue);
        queue.items.push_back((true, line(message)));
        queue.responses += 1;
        // под тем же замком: рассылка окажется в очереди после ответа
        if subscribe.is_some() {
            queue.subscribed = subscribe;
        }
    }

    fn next(&self) -> Option<Arc<[u8]>> {
        let mut queue = lock(&self.queue);
        let (response, data) = queue.items.pop_front()?;
        if response {
            queue.responses -= 1;
        }
        Some(data)
    }
}

fn line(message: &ServerMessage) -> Arc<[u8]> {
    let mut text = message.to_line();
    text.push('\n');
    text.into_bytes().into()
}

struct Shared {
    handler: Handler,
    /// Взведено: всем потокам выходить.
    stop: Signal,
    /// Клиент ушёл: освободился экземпляр канала.
    left: Signal,
    stopping: AtomicBool,
    clients: Mutex<Vec<Arc<Client>>>,
}

/// Drop отключает клиентов, останавливает сервер и освобождает имя.
pub struct PipeServer {
    shared: Arc<Shared>,
    acceptor: Option<JoinHandle<()>>,
}

impl PipeServer {
    /// Ошибка, если имя занято.
    pub fn start(name: &str, handler: Handler) -> io::Result<PipeServer> {
        let name = wide(name);
        let security = Security::logon_only()?;
        let first = instance(&name, &security, true)?;
        let shared = Arc::new(Shared {
            handler,
            stop: Signal::new(true)?,
            left: Signal::new(false)?,
            stopping: AtomicBool::new(false),
            clients: Mutex::new(Vec::new()),
        });
        let for_thread = shared.clone();
        let acceptor = thread::Builder::new()
            .stack_size(STACK)
            .spawn(move || accept(&for_thread, &name, &security, first))?;
        Ok(PipeServer {
            shared,
            acceptor: Some(acceptor),
        })
    }

    /// Ставит сообщение в очереди подписчиков (`Input` только с `input = true`).
    /// Не ждёт клиентов.
    pub fn publish(&self, message: &ServerMessage) {
        let input = matches!(message, ServerMessage::Input { .. });
        let mut data = None;
        for client in lock(&self.shared.clients).iter() {
            let mut queue = lock(&client.queue);
            if !queue.subscribed.is_some_and(|wants| wants || !input) {
                continue;
            }
            if queue.items.len() - queue.responses >= PUBLISH_LIMIT {
                if let Some(oldest) = queue.items.iter().position(|item| !item.0) {
                    queue.items.remove(oldest);
                }
            }
            let data = data.get_or_insert_with(|| line(message));
            queue.items.push_back((false, data.clone()));
            client.queued.set();
        }
    }

    pub fn has_input_subscribers(&self) -> bool {
        lock(&self.shared.clients)
            .iter()
            .any(|client| lock(&client.queue).subscribed == Some(true))
    }
}

impl Drop for PipeServer {
    fn drop(&mut self) {
        self.shared.stopping.store(true, Ordering::SeqCst);
        self.shared.stop.set();
        if let Some(acceptor) = self.acceptor.take() {
            // паника потока уже напечатана
            let _ = acceptor.join();
        }
    }
}

/// Принимает подключения. Перед выходом дожидается потоков клиентов.
fn accept(shared: &Arc<Shared>, name: &[u16], security: &Security, first: OwnedHandle) {
    let mut workers: Vec<JoinHandle<()>> = Vec::new();
    let mut listening = Some(first);
    while !shared.stopping.load(Ordering::SeqCst) {
        let Some(pipe) = listening.take() else {
            // нет свободного экземпляра: ждать, пока уйдёт клиент
            match instance(name, security, false) {
                Ok(pipe) => listening = Some(pipe),
                Err(error) => {
                    let busy = error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32);
                    // при прочих ошибках повтор через секунду
                    let pause = (!busy).then_some(Duration::from_secs(1));
                    if wait_any(&[shared.stop.raw(), shared.left.raw()], pause).is_err() {
                        break;
                    }
                }
            }
            continue;
        };
        match connect(shared, &pipe) {
            Ok(true) => {}
            Ok(false) => break,
            // клиент успел уйти: экземпляр используется снова
            Err(error) if error.raw_os_error() == Some(ERROR_NO_DATA as i32) => {
                // SAFETY: свой дескриптор канала.
                unsafe { DisconnectNamedPipe(pipe.as_raw_handle()) };
                listening = Some(pipe);
                continue;
            }
            // экземпляр удаляется, будет создан новый
            Err(_) => continue,
        }
        // следующий экземпляр раньше потока: имя не освобождается ни на миг
        listening = instance(name, security, false).ok();
        workers.retain(|worker| !worker.is_finished());
        let Ok(queued) = Signal::new(false) else {
            continue;
        };
        let client = Arc::new(Client {
            queue: Mutex::default(),
            queued,
        });
        lock(&shared.clients).push(client.clone());
        let registered = Registered {
            shared: shared.clone(),
            client,
        };
        // если поток не создан, замыкание удаляется вместе с каналом и записью
        if let Ok(worker) = thread::Builder::new().stack_size(STACK).spawn(move || {
            // порядок удаления: сначала канал, потом сообщение об освобождении
            let registered = registered;
            let pipe = pipe;
            // ошибка канала это уход клиента
            let _ = serve(&registered.shared, &registered.client, &pipe);
            // SAFETY: свой дескриптор; отключение освобождает имя сразу.
            unsafe { DisconnectNamedPipe(pipe.as_raw_handle()) };
        }) {
            workers.push(worker);
        }
    }
    for worker in workers {
        let _ = worker.join();
    }
}

/// Запись о клиенте в общем списке, удаляется и после паники.
struct Registered {
    shared: Arc<Shared>,
    client: Arc<Client>,
}

impl Drop for Registered {
    fn drop(&mut self) {
        lock(&self.shared.clients).retain(|c| !Arc::ptr_eq(c, &self.client));
        self.shared.left.set();
    }
}

/// Ждёт подключения. `false`: сервер останавливается.
fn connect(shared: &Shared, pipe: &OwnedHandle) -> io::Result<bool> {
    let mut operation = Operation::new(pipe)?;
    let overlapped = operation.prepare();
    // SAFETY: OVERLAPPED живёт до завершения операции (см. `Drop`).
    if unsafe { ConnectNamedPipe(operation.pipe, overlapped) } == 0 {
        let error = io::Error::last_os_error();
        match error.raw_os_error().map(|code| code as u32) {
            Some(ERROR_PIPE_CONNECTED) => return Ok(true),
            Some(ERROR_IO_PENDING) => {}
            _ => return Err(error),
        }
    }
    operation.pending = true;
    loop {
        wait_any(&[shared.stop.raw(), operation.event.raw()], None)?;
        if shared.stopping.load(Ordering::SeqCst) {
            return Ok(false);
        }
        if operation.finish()?.is_some() {
            return Ok(true);
        }
    }
}

/// Обслуживает клиента, пока тот не уйдёт или сервер не остановится.
fn serve(shared: &Shared, client: &Client, pipe: &OwnedHandle) -> io::Result<()> {
    let mut reading = Operation::new(pipe)?;
    let mut writing = Operation::new(pipe)?;
    let mut input: Vec<u8> = Vec::new();
    // сколько начальных байт `input` заведомо без '\n'
    let mut scanned = 0;
    // после `too_long`: до какого времени дочитывать
    let mut closing: Option<Instant> = None;
    while !shared.stopping.load(Ordering::SeqCst) {
        // разобрать готовые строки, пока клиент успевает забирать ответы
        let mut waiting_line = false;
        while closing.is_none() {
            let end = input[scanned..].iter().position(|&b| b == b'\n');
            let end = end.map(|at| scanned + at);
            let length = end.unwrap_or(input.len());
            if length > request_line_limit(&input[..length]) {
                client.respond(&protocol_error(ProtocolError::TooLong), None);
                closing = Some(Instant::now() + CLOSING_TIME);
                input = Vec::new();
                scanned = 0;
                break;
            }
            let Some(end) = end else {
                scanned = input.len();
                break;
            };
            if lock(&client.queue).responses >= RESPONSE_LIMIT {
                scanned = end;
                waiting_line = true;
                break;
            }
            answer(shared, client, &input[..end]);
            input.drain(..=end);
            // память после редкой длинной строки не держится
            if input.capacity() > MAX_LINE * 2 {
                input.shrink_to(MAX_LINE);
            }
            scanned = 0;
        }
        if !writing.pending {
            if let Some(data) = client.next() {
                writing.write(data.to_vec())?;
            }
        }
        if !reading.pending && !waiting_line {
            reading.read()?;
        }
        let mut handles = vec![shared.stop.raw(), client.queued.raw()];
        for operation in [&writing, &reading] {
            if operation.pending {
                handles.push(operation.event.raw());
            }
        }
        let timeout = closing.map(|at| at.saturating_duration_since(Instant::now()));
        if timeout == Some(Duration::ZERO) {
            return Ok(());
        }
        wait_any(&handles, timeout)?;
        if writing.pending {
            writing.finish()?;
        }
        if reading.pending {
            if let Some(count) = reading.finish()? {
                if closing.is_none() {
                    input.extend_from_slice(&reading.buffer[..count]);
                }
            }
        }
    }
    Ok(())
}

fn answer(shared: &Shared, client: &Client, bytes: &[u8]) {
    let parsed = std::str::from_utf8(bytes)
        .map_err(|_| ProtocolError::BadJson)
        .and_then(parse_request);
    match parsed {
        Ok(request) => {
            let subscribe = match request.body {
                RequestBody::Subscribe { input } => Some(input),
                _ => None,
            };
            let response = (shared.handler)(request);
            let refused = matches!(response, ServerMessage::Error { .. });
            client.respond(&response, subscribe.filter(|_| !refused));
        }
        Err(error) => client.respond(&protocol_error(error), None),
    }
}

fn protocol_error(error: ProtocolError) -> ServerMessage {
    let (id, code, message) = match error {
        ProtocolError::TooLong => (None, "too_long", "слишком длинная строка"),
        ProtocolError::BadJson => (None, "bad_json", "строка не разобрана"),
        ProtocolError::BadVersion { id } => {
            (Some(id), "bad_version", "неизвестная версия протокола")
        }
    };
    ServerMessage::Error {
        v: PROTOCOL_VERSION,
        id,
        code: code.into(),
        message: message.into(),
    }
}
