#![allow(dead_code)]

use padlite_client::{Client, ClientEvent};
use padlite_core::ServerMessage;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const LIMIT: Duration = Duration::from_secs(20);
pub const WAIT: Duration = Duration::from_secs(5);

/// Выполняет тест в отдельном потоке: зависание это провал, а не вечное ожидание.
pub fn timed(test: impl FnOnce() + Send + 'static) {
    let (done, wait) = mpsc::channel();
    let worker = thread::spawn(move || {
        test();
        let _ = done.send(());
    });
    if wait.recv_timeout(LIMIT) == Err(mpsc::RecvTimeoutError::Timeout) {
        panic!("тест завис дольше {LIMIT:?}");
    }
    if let Err(panic) = worker.join() {
        std::panic::resume_unwind(panic);
    }
}

pub fn unique_name() -> String {
    static N: AtomicU32 = AtomicU32::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!(
        r"\\.\pipe\padlite-client-test-{}-{nanos}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

pub fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        thread::sleep(Duration::from_millis(10));
    }
}

pub fn ok(id: u64) -> ServerMessage {
    ServerMessage::Ok { v: 1, id }
}

pub fn note(text: &str) -> ServerMessage {
    ServerMessage::Error {
        v: 1,
        id: None,
        code: "note".into(),
        message: text.into(),
    }
}

/// События клиента по порядку.
pub struct Events(mpsc::Receiver<ClientEvent>);

impl Events {
    pub fn connect(name: &str) -> (Client, Events) {
        let (tx, rx) = mpsc::channel();
        let client = Client::connect(name, move |event| {
            let _ = tx.send(event);
        })
        .expect("connect");
        (client, Events(rx))
    }

    fn next(&self) -> ClientEvent {
        self.0.recv_timeout(WAIT).expect("нет события")
    }

    pub fn message(&self) -> ServerMessage {
        match self.next() {
            ClientEvent::Message(m) => m,
            ClientEvent::Closed => panic!("вместо сообщения пришло Closed"),
        }
    }

    pub fn closed(&self) {
        match self.next() {
            ClientEvent::Closed => {}
            ClientEvent::Message(m) => panic!("вместо Closed пришло {m:?}"),
        }
    }

    /// Короткое время ничего не приходит.
    pub fn nothing(&self) {
        match self.0.recv_timeout(Duration::from_millis(200)) {
            Err(_) => {}
            Ok(ClientEvent::Closed) => panic!("лишнее Closed"),
            Ok(ClientEvent::Message(m)) => panic!("лишнее сообщение: {m:?}"),
        }
    }

    /// Всё, что пришло и ещё не прочитано.
    pub fn rest(&self) -> Vec<ClientEvent> {
        self.0.try_iter().collect()
    }
}
