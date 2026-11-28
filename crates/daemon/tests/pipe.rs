//! Named pipe (SPEC, «Интерфейсы волны 3»). У каждого теста своё имя канала.
//! Не проверяет DACL и отказ удалённым клиентам: это в HARDWARE_CHECKLIST.
//! Клиент: синхронный дескриптор, поэтому пишет и читает по очереди из одного потока.
use padlite_core::*;
use padlite_daemon::pipe::{Handler, PipeServer};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const LIMIT: Duration = Duration::from_secs(20);
const ERROR_PIPE_BUSY: i32 = 231;

/// Выполняет тест в отдельном потоке: зависание это провал, а не вечное ожидание.
fn timed(test: impl FnOnce() + Send + 'static) {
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

fn unique_name() -> String {
    static N: AtomicU32 = AtomicU32::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!(
        r"\\.\pipe\padlite-test-{}-{nanos}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

fn ok(id: u64) -> ServerMessage {
    ServerMessage::Ok { v: 1, id }
}

fn echo() -> Handler {
    Arc::new(|r: Request| ok(r.id))
}

fn note(text: &str) -> ServerMessage {
    ServerMessage::Error {
        v: 1,
        id: None,
        code: "note".into(),
        message: text.into(),
    }
}

fn input_message(pad: u32) -> ServerMessage {
    ServerMessage::Input {
        v: 1,
        pad,
        input: InputView {
            lx: 1,
            ly: 2,
            rx: 3,
            ry: 4,
            l2: 5,
            r2: 6,
            buttons: vec!["cross".into()],
            gyro: None,
            accel: None,
            touch: vec![],
        },
        hz: None,
    }
}

/// Отвечает `ok` с id запроса и считает вызовы.
fn server() -> (PipeServer, String, Arc<AtomicU32>) {
    let name = unique_name();
    let calls = Arc::new(AtomicU32::new(0));
    let counter = calls.clone();
    let handler: Handler = Arc::new(move |r: Request| {
        counter.fetch_add(1, Ordering::SeqCst);
        // медленные ответы на часть запросов не должны менять порядок
        if r.id % 7 == 3 {
            thread::sleep(Duration::from_millis(10));
        }
        ok(r.id)
    });
    let server = PipeServer::start(&name, handler).expect("start");
    (server, name, calls)
}

struct Client(BufReader<File>);

impl Client {
    fn connect(name: &str) -> Client {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match OpenOptions::new().read(true).write(true).open(name) {
                Ok(file) => return Client(BufReader::new(file)),
                Err(e) => {
                    assert_eq!(e.raw_os_error(), Some(ERROR_PIPE_BUSY), "open: {e}");
                    assert!(Instant::now() < deadline, "все экземпляры заняты");
                    thread::sleep(Duration::from_millis(5));
                }
            }
        }
    }

    fn send(&mut self, bytes: &[u8]) {
        self.0.get_mut().write_all(bytes).expect("write");
    }

    fn request(&mut self, id: u64, body: &str) {
        self.send(format!("{{\"v\":1,\"id\":{id},{body}}}\n").as_bytes());
    }

    fn recv(&mut self) -> ServerMessage {
        let mut line = Vec::new();
        self.0.read_until(b'\n', &mut line).expect("read");
        assert_eq!(
            line.pop(),
            Some(b'\n'),
            "соединение закрыто или строка без \\n"
        );
        serde_json::from_slice(&line).expect("ответ не JSON")
    }

    fn ping(&mut self, id: u64) {
        self.request(id, r#""type":"get_state""#);
        assert_eq!(self.recv(), ok(id));
    }

    fn subscribe(&mut self, id: u64, input: bool) {
        self.request(id, &format!(r#""type":"subscribe","input":{input}"#));
        assert_eq!(self.recv(), ok(id));
    }

    fn expect_error(&mut self, code: &str, id: Option<u64>) {
        match self.recv() {
            ServerMessage::Error {
                v,
                id: got_id,
                code: got,
                ..
            } => assert_eq!((v, got.as_str(), got_id), (1, code, id)),
            other => panic!("ожидалась ошибка {code}, пришло {other:?}"),
        }
    }

    /// Конец потока или разорванный канал.
    fn expect_closed(&mut self) {
        let mut rest = Vec::new();
        if let Ok(n) = self.0.read_until(b'\n', &mut rest) {
            assert_eq!(n, 0, "после закрытия пришло {n} байт");
        }
    }
}

#[test]
fn request_and_response() {
    timed(|| {
        let (_server, name, calls) = server();
        let mut c = Client::connect(&name);
        for id in 1..=20 {
            c.ping(id);
        }
        assert_eq!(calls.load(Ordering::SeqCst), 20);
    });
}

#[test]
fn handler_receives_parsed_request() {
    timed(|| {
        let name = unique_name();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        let handler: Handler = Arc::new(move |r: Request| {
            sink.lock().unwrap().push(r.clone());
            ok(r.id)
        });
        let _server = PipeServer::start(&name, handler).unwrap();
        let mut c = Client::connect(&name);
        c.request(8, r#""type":"rumble","left":1,"right":2,"ms":3"#);
        assert_eq!(c.recv(), ok(8));
        assert_eq!(
            *seen.lock().unwrap(),
            [Request {
                v: 1,
                id: 8,
                body: RequestBody::Rumble {
                    left: 1,
                    right: 2,
                    ms: 3,
                    pad: None,
                }
            }]
        );
    });
}

#[test]
fn many_lines_in_one_write_keep_order() {
    timed(|| {
        let (_server, name, _) = server();
        let mut c = Client::connect(&name);
        let batch: String = (1..=40)
            .map(|id| format!("{{\"v\":1,\"id\":{id},\"type\":\"get_state\"}}\n"))
            .collect();
        c.send(batch.as_bytes());
        for id in 1..=40 {
            assert_eq!(c.recv(), ok(id));
        }
    });
}

#[test]
fn line_split_across_writes() {
    timed(|| {
        let (_server, name, _) = server();
        let mut c = Client::connect(&name);
        for part in [&b"{\"v\":1,\"id\""[..], b":5,\"type\":", b"\"get_state\"}"] {
            c.send(part);
            thread::sleep(Duration::from_millis(20));
        }
        c.send(b"\n");
        assert_eq!(c.recv(), ok(5));
    });
}

#[test]
fn bad_lines_get_errors_and_connection_survives() {
    timed(|| {
        let (_server, name, calls) = server();
        let mut c = Client::connect(&name);
        for garbage in [
            &b"hello\n"[..],
            b"{\n",
            b"{}\n",
            b"\xff\xfe\x00\x80\n",
            b"{\"v\":1,\"id\":1,\"type\":\"\xc3\x28\"}\n",
            b"\0\0\0\0\n",
        ] {
            c.send(garbage);
            c.expect_error("bad_json", None);
        }
        c.send(b"{\"v\":2,\"id\":33,\"type\":\"get_state\"}\n");
        c.expect_error("bad_version", Some(33));
        assert_eq!(
            calls.load(Ordering::SeqCst),
            0,
            "handler не вызывается для мусора"
        );
        c.ping(34);
    });
}

#[test]
fn errors_keep_order_with_responses() {
    timed(|| {
        let (_server, name, _) = server();
        let mut c = Client::connect(&name);
        c.send(
            b"{\"v\":1,\"id\":3,\"type\":\"get_state\"}\nxx\n{\"v\":1,\"id\":4,\"type\":\"get_state\"}\n",
        );
        assert_eq!(c.recv(), ok(3));
        c.expect_error("bad_json", None);
        assert_eq!(c.recv(), ok(4));
    });
}

#[test]
fn line_of_max_length_is_accepted() {
    timed(|| {
        let (_server, name, _) = server();
        let mut c = Client::connect(&name);
        let base = r#"{"v":1,"id":2,"type":"get_state"}"#;
        let line = format!("{base}{}\n", " ".repeat(MAX_LINE - base.len()));
        c.send(line.as_bytes());
        assert_eq!(c.recv(), ok(2));
        c.ping(3);
    });
}

#[test]
fn too_long_line_closes_connection() {
    timed(|| {
        let (_server, name, calls) = server();
        let mut c = Client::connect(&name);
        let mut line = vec![b'x'; MAX_LINE + 1];
        line.push(b'\n');
        c.send(&line);
        c.expect_error("too_long", None);
        c.expect_closed();
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        Client::connect(&name).ping(1);
    });
}

/// Сервер не копит строку без конца в ожидании '\n'.
#[test]
fn too_long_without_newline() {
    timed(|| {
        let (_server, name, _) = server();
        let mut c = Client::connect(&name);
        c.send(&vec![b' '; MAX_LINE + 1]);
        c.expect_error("too_long", None);
        c.expect_closed();
        Client::connect(&name).ping(1);
    });
}

#[test]
fn abrupt_disconnects_and_random_garbage() {
    timed(|| {
        let (server, name, _) = server();
        let mut x = 0x1234_5678_9ABC_DEF0u64;
        for i in 0..40usize {
            let mut c = Client::connect(&name);
            let junk: Vec<u8> = (0..i * 37 % 100)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    (x >> 24) as u8
                })
                .collect();
            // ответы не читаются: клиент просто уходит, часть строк оборвана
            let _ = c.0.get_mut().write_all(&junk);
            drop(c);
            if i % 3 == 0 {
                Client::connect(&name).subscribe(1, true);
            }
        }
        server.publish(&note("после ухода клиентов"));
        Client::connect(&name).ping(2);
    });
}

#[test]
fn subscriber_receives_published_in_order() {
    timed(|| {
        let (server, name, _) = server();
        let mut c = Client::connect(&name);
        c.subscribe(1, false);
        for i in 0..10 {
            server.publish(&note(&i.to_string()));
        }
        for i in 0..10 {
            assert_eq!(c.recv(), note(&i.to_string()));
        }
        // подписчик по-прежнему может спрашивать
        c.ping(2);
    });
}

#[test]
fn not_subscribed_receives_nothing() {
    timed(|| {
        let (server, name, _) = server();
        let mut quiet = Client::connect(&name);
        quiet.ping(1);
        let mut sub = Client::connect(&name);
        sub.subscribe(2, true);
        server.publish(&note("только подписчикам"));
        server.publish(&input_message(1));
        quiet.ping(3);
        assert_eq!(sub.recv(), note("только подписчикам"));
        assert_eq!(sub.recv(), input_message(1));
    });
}

#[test]
fn input_only_for_input_subscribers() {
    timed(|| {
        let (server, name, _) = server();
        let mut plain = Client::connect(&name);
        plain.subscribe(1, false);
        let mut live = Client::connect(&name);
        live.subscribe(2, true);
        server.publish(&input_message(7));
        server.publish(&note("метка"));
        assert_eq!(plain.recv(), note("метка"));
        assert_eq!(live.recv(), input_message(7));
        assert_eq!(live.recv(), note("метка"));
    });
}

#[test]
fn has_input_subscribers_follows_clients() {
    timed(|| {
        let (server, name, _) = server();
        assert!(!server.has_input_subscribers());
        let mut plain = Client::connect(&name);
        plain.ping(1);
        plain.subscribe(2, false);
        assert!(!server.has_input_subscribers());
        let mut live = Client::connect(&name);
        live.subscribe(3, true);
        assert!(server.has_input_subscribers());
        drop(live);
        // отключение замечается по событию; публикация не обязательна
        let deadline = Instant::now() + Duration::from_secs(5);
        while server.has_input_subscribers() {
            assert!(Instant::now() < deadline, "ушедший подписчик не забыт");
            thread::sleep(Duration::from_millis(10));
        }
    });
}

#[test]
fn publish_without_clients_does_not_block() {
    timed(|| {
        let (server, _name, _) = server();
        for _ in 0..1000 {
            server.publish(&input_message(1));
            server.publish(&note("никого"));
        }
    });
}

#[test]
fn four_clients_at_once() {
    timed(|| {
        let (server, name, _) = server();
        let mut clients: Vec<Client> = (0..4).map(|_| Client::connect(&name)).collect();
        for (i, c) in clients.iter_mut().enumerate().rev() {
            c.subscribe(i as u64, false);
        }
        server.publish(&note("всем"));
        for c in &mut clients {
            assert_eq!(c.recv(), note("всем"));
        }
        for (i, c) in clients.iter_mut().enumerate() {
            c.ping(100 + i as u64);
        }
    });
}

#[test]
fn parallel_clients_get_own_responses() {
    timed(|| {
        let (_server, name, _) = server();
        let workers: Vec<_> = (0..4u64)
            .map(|w| {
                let name = name.clone();
                thread::spawn(move || {
                    let mut c = Client::connect(&name);
                    for i in 0..50 {
                        c.ping(w * 1000 + i);
                    }
                })
            })
            .collect();
        for w in workers {
            w.join().unwrap();
        }
    });
}

#[test]
fn slow_client_does_not_block_others() {
    timed(|| {
        let (server, name, _) = server();
        let mut slow = Client::connect(&name);
        slow.subscribe(1, true);
        // шлёт запрос и не читает ответ
        let mut deaf = Client::connect(&name);
        deaf.request(1, r#""type":"get_state""#);
        let mut good = Client::connect(&name);
        good.ping(2);

        let big = note(&"x".repeat(8000));
        let started = Instant::now();
        for _ in 0..3000 {
            server.publish(&big);
        }
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "publish блокируется"
        );

        good.ping(3);
        let mut fresh = Client::connect(&name);
        fresh.subscribe(4, false);
        server.publish(&note("жив"));
        assert_eq!(fresh.recv(), note("жив"));
        // Drop при забитой очереди тоже не зависает
        drop(server);
        drop((slow, deaf));
    });
}

#[test]
fn second_server_on_same_name_fails() {
    timed(|| {
        let (_server, name, _) = server();
        assert!(PipeServer::start(&name, echo()).is_err());
        let mut c = Client::connect(&name);
        c.ping(1);
        // имя занято и тогда, когда клиент уже подключён
        assert!(PipeServer::start(&name, echo()).is_err());
        c.ping(2);
    });
}

#[test]
fn drop_releases_name() {
    timed(|| {
        let (first, name, _) = server();
        Client::connect(&name).ping(1);
        drop(first);
        assert!(OpenOptions::new()
            .read(true)
            .write(true)
            .open(&name)
            .is_err());
        let handler: Handler = Arc::new(|r: Request| ok(r.id + 1));
        let _second = PipeServer::start(&name, handler).expect("имя освобождено");
        let mut c = Client::connect(&name);
        c.request(5, r#""type":"get_state""#);
        assert_eq!(c.recv(), ok(6));
    });
}

#[test]
fn drop_with_connected_clients() {
    timed(|| {
        let (first, name, _) = server();
        let mut idle = Client::connect(&name);
        let mut sub = Client::connect(&name);
        sub.subscribe(1, true);
        idle.ping(2);
        drop(first);
        idle.expect_closed();
        sub.expect_closed();
        // клиенты ещё держат свои дескрипторы
        let _second = PipeServer::start(&name, echo()).expect("имя освобождено");
        Client::connect(&name).ping(3);
    });
}
