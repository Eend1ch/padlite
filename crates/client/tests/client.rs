//! padlite-client против PipeServer (SPEC, «Интерфейсы волны 4»).
//! У каждого теста своё имя канала.
mod common;

use common::*;
use padlite_client::{Client, ClientEvent};
use padlite_core::*;
use padlite_daemon::pipe::{Handler, PipeServer};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// Отвечает `ok` с id запроса и запоминает запросы.
fn server() -> (PipeServer, String, Arc<Mutex<Vec<Request>>>) {
    let name = unique_name();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    let handler: Handler = Arc::new(move |r: Request| {
        let id = r.id;
        sink.lock().unwrap().push(r);
        ok(id)
    });
    let server = PipeServer::start(&name, handler).expect("start");
    (server, name, seen)
}

fn subscribe(client: &Client, events: &Events, input: bool) {
    let id = client.send(RequestBody::Subscribe { input }).unwrap();
    assert_eq!(events.message(), ok(id));
}

#[test]
fn client_is_shareable_between_threads() {
    fn check<T: Send + Sync>() {}
    check::<Client>();
}

#[test]
fn no_server_fails_at_once() {
    timed(|| {
        let started = Instant::now();
        assert!(Client::connect(&unique_name(), |_| {}).is_err());
        assert!(started.elapsed() < Duration::from_secs(2), "ждёт сервер");
    });
}

#[test]
fn bad_names_do_not_panic() {
    timed(|| {
        for name in ["", "мусор-которого-нет", "a\0b"] {
            assert!(Client::connect(name, |_| {}).is_err(), "{name:?}");
        }
    });
}

#[test]
fn stopped_server_fails_at_once() {
    timed(|| {
        let (server, name, _) = server();
        drop(server);
        assert!(Client::connect(&name, |_| {}).is_err());
    });
}

#[test]
fn ids_start_at_one_and_requests_arrive_unchanged() {
    timed(|| {
        let (_server, name, seen) = server();
        let (client, events) = Events::connect(&name);
        let bodies = vec![
            RequestBody::GetState,
            RequestBody::Subscribe { input: false },
            RequestBody::Apply {
                settings: Settings {
                    player_leds: Some(2),
                    light: Some(LightSetting::Rainbow { period_ms: 1000 }),
                    ..Default::default()
                },
            },
            RequestBody::Rumble {
                left: 1,
                right: 2,
                ms: 3,
                pad: Some(1),
            },
            RequestBody::ClearSettings {
                fields: vec![SettingField::Light],
            },
            RequestBody::Configure {
                full_bluetooth: Some(true),
                low_battery_percent: None,
                mic_button: Some(false),
                autostart: None,
                auto_switch: None,
                mouse: None,
                minimize_to_tray: None,
                udp_enabled: None,
                udp_port: None,
                dsu_enabled: None,
                dsu_port: None,
                virtual_pad: None,
                hide_pad: None,
            },
            RequestBody::PowerOff { pad: 4 },
            RequestBody::SaveProfile {
                profile: Profile {
                    name: "Гонки\n\"1\"".into(),
                    settings: Settings::default(),
                    apps: vec!["a.exe".into()],
                },
            },
            RequestBody::DeleteProfile { name: "a".into() },
            RequestBody::ActivateProfile {
                name: Some("a".into()),
            },
            RequestBody::ActivateProfile { name: None },
            RequestBody::Shutdown,
        ];
        for (i, body) in bodies.iter().enumerate() {
            let id = i as u64 + 1;
            assert_eq!(client.send(body.clone()).unwrap(), id);
            assert_eq!(events.message(), ok(id));
        }
        let expected: Vec<Request> = bodies
            .into_iter()
            .enumerate()
            .map(|(i, body)| Request {
                v: PROTOCOL_VERSION,
                id: i as u64 + 1,
                body,
            })
            .collect();
        assert_eq!(*seen.lock().unwrap(), expected);
    });
}

#[test]
fn ids_are_per_client() {
    timed(|| {
        let (_server, name, _) = server();
        for _ in 0..3 {
            let (client, events) = Events::connect(&name);
            assert_eq!(client.send(RequestBody::GetState).unwrap(), 1);
            assert_eq!(events.message(), ok(1));
        }
    });
}

/// Ждущее чтение не должно задерживать запись (на синхронном дескрипторе задержит).
#[test]
fn send_while_reader_is_waiting() {
    timed(|| {
        let (_server, name, _) = server();
        let (client, events) = Events::connect(&name);
        for id in 1..=5 {
            // поток чтения успевает уйти в ожидание
            thread::sleep(Duration::from_millis(50));
            let started = Instant::now();
            assert_eq!(client.send(RequestBody::GetState).unwrap(), id);
            assert!(started.elapsed() < Duration::from_secs(2));
            assert_eq!(events.message(), ok(id));
        }
    });
}

#[test]
fn many_requests_keep_order() {
    timed(|| {
        let (_server, name, _) = server();
        let (client, events) = Events::connect(&name);
        for id in 1..=500 {
            assert_eq!(client.send(RequestBody::GetState).unwrap(), id);
        }
        for id in 1..=500 {
            assert_eq!(events.message(), ok(id));
        }
        events.nothing();
    });
}

#[test]
fn send_from_many_threads() {
    timed(|| {
        let (_server, name, seen) = server();
        let (client, events) = Events::connect(&name);
        let client = Arc::new(client);
        let workers: Vec<_> = (0..4u32)
            .map(|w| {
                let client = client.clone();
                thread::spawn(move || {
                    let mut sent = Vec::new();
                    for i in 0..50 {
                        let pad = w * 1000 + i;
                        let id = client.send(RequestBody::PowerOff { pad }).unwrap();
                        sent.push((id, pad));
                    }
                    assert!(sent.windows(2).all(|p| p[0].0 < p[1].0));
                    sent
                })
            })
            .collect();
        let mut sent: Vec<(u64, u32)> = workers
            .into_iter()
            .flat_map(|w| w.join().unwrap())
            .collect();
        sent.sort();
        assert_eq!(
            sent.iter().map(|s| s.0).collect::<Vec<_>>(),
            (1..=200).collect::<Vec<u64>>()
        );
        let answered: BTreeSet<u64> = (0..200)
            .map(|_| match events.message() {
                ServerMessage::Ok { id, .. } => id,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(answered, (1..=200).collect());
        // строки не перемешались: каждый запрос дошёл со своим id
        let mut got: Vec<(u64, u32)> = seen
            .lock()
            .unwrap()
            .iter()
            .map(|r| match r.body {
                RequestBody::PowerOff { pad } => (r.id, pad),
                ref other => panic!("{other:?}"),
            })
            .collect();
        got.sort();
        assert_eq!(got, sent);
    });
}

#[test]
fn long_request_arrives_whole() {
    timed(|| {
        let (_server, name, seen) = server();
        let (client, events) = Events::connect(&name);
        let body = RequestBody::DeleteProfile {
            name: "x".repeat(60_000),
        };
        let id = client.send(body.clone()).unwrap();
        assert_eq!(events.message(), ok(id));
        assert_eq!(seen.lock().unwrap()[0].body, body);
    });
}

#[test]
fn published_messages_arrive() {
    timed(|| {
        let (server, name, _) = server();
        let (client, events) = Events::connect(&name);
        subscribe(&client, &events, true);
        let state = ServerMessage::State {
            v: 1,
            id: None,
            pads: vec![PadState {
                id: 1,
                model: "dualsense".into(),
                bus: "usb".into(),
                full: true,
                battery_percent: None,
                charging: "unknown".into(),
                verified: true,
                capabilities: padlite_core::Model::DualSense.capabilities(),
            }],
            config: Config::default(),
            autostart: false,
            mic_muted: None,
            auto_profile: None,
            problems: Vec::new(),
            mouse_paused: false,
            haptics_status: "off".into(),
            virtual_status: "off".into(),
            hide_status: "off".into(),
        };
        let input = ServerMessage::Input {
            v: 1,
            pad: 1,
            input: InputView {
                lx: 1,
                ly: 2,
                rx: 3,
                ry: 4,
                l2: 5,
                r2: 6,
                buttons: vec!["cross".into()],
                gyro: Some([0.5, -1.0, 2.0]),
                accel: None,
                touch: vec![[10, 20]],
            },
            hz: Some(250),
        };
        server.publish(&state);
        server.publish(&input);
        server.publish(&note("конец"));
        assert_eq!(events.message(), state);
        assert_eq!(events.message(), input);
        assert_eq!(events.message(), note("конец"));
        events.nothing();
    });
}

#[test]
fn long_published_line_is_accepted() {
    timed(|| {
        let (server, name, _) = server();
        let (client, events) = Events::connect(&name);
        subscribe(&client, &events, false);
        // длиннее предела запроса, но в пределах MAX_LINE * 4
        let big = note(&"x".repeat(MAX_LINE * 3));
        server.publish(&big);
        server.publish(&note("после"));
        assert_eq!(events.message(), big);
        assert_eq!(events.message(), note("после"));
    });
}

#[test]
fn too_long_published_line_closes_connection() {
    timed(|| {
        let (server, name, _) = server();
        let (client, events) = Events::connect(&name);
        subscribe(&client, &events, true);
        server.publish(&note(&"x".repeat(MAX_LINE * 4 + 1)));
        server.publish(&note("после длинной"));
        events.closed();
        events.nothing();
        // сервер видит уход клиента, хотя `Client` ещё жив
        wait_until("соединение не закрыто", || {
            !server.has_input_subscribers()
        });
        drop(client);
    });
}

#[test]
fn closed_once_when_server_stops() {
    timed(|| {
        let (server, name, _) = server();
        let (client, events) = Events::connect(&name);
        let id = client.send(RequestBody::GetState).unwrap();
        assert_eq!(events.message(), ok(id));
        drop(server);
        events.closed();
        events.nothing();
        wait_until("send после обрыва без ошибки", || {
            client.send(RequestBody::GetState).is_err()
        });
        events.nothing();
        drop(client);
        assert!(events.rest().is_empty(), "после Closed ничего не приходит");
    });
}

#[test]
fn drop_closes_connection_and_stops_reader() {
    timed(|| {
        let (server, name, _) = server();
        let token = Arc::new(());
        let held = token.clone();
        let (tx, rx) = mpsc::channel();
        let client = Client::connect(&name, move |event| {
            let _keep = &held;
            let _ = tx.send(event);
        })
        .unwrap();
        client.send(RequestBody::Subscribe { input: true }).unwrap();
        rx.recv_timeout(WAIT).expect("ответ на subscribe");
        assert!(server.has_input_subscribers());

        let started = Instant::now();
        drop(client);
        assert!(started.elapsed() < Duration::from_secs(2), "Drop завис");
        wait_until("сервер не заметил ухода", || {
            !server.has_input_subscribers()
        });
        wait_until(
            "обработчик не освобождён: поток жив",
            || Arc::strong_count(&token) == 1,
        );
    });
}

#[test]
fn drop_while_server_floods() {
    timed(|| {
        let (server, name, _) = server();
        let server = Arc::new(server);
        let stop = Arc::new(AtomicBool::new(false));
        let flood = {
            let (server, stop) = (server.clone(), stop.clone());
            thread::spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    server.publish(&note(&"x".repeat(2000)));
                    thread::yield_now();
                }
            })
        };
        for _ in 0..20 {
            let (client, events) = Events::connect(&name);
            client
                .send(RequestBody::Subscribe { input: false })
                .unwrap();
            events.message();
            drop(client);
        }
        stop.store(true, Ordering::SeqCst);
        flood.join().unwrap();
    });
}

#[test]
fn slow_event_handler_does_not_block_send() {
    timed(|| {
        let (_server, name, _) = server();
        let (tx, rx) = mpsc::channel();
        let client = Client::connect(&name, move |event| {
            thread::sleep(Duration::from_millis(200));
            let _ = tx.send(event);
        })
        .unwrap();
        let started = Instant::now();
        for _ in 0..5 {
            client.send(RequestBody::GetState).unwrap();
        }
        // пять обработчиков подряд заняли бы секунду
        assert!(started.elapsed() < Duration::from_millis(800));
        for id in 1..=5 {
            match rx.recv_timeout(WAIT).unwrap() {
                ClientEvent::Message(m) => assert_eq!(m, ok(id)),
                ClientEvent::Closed => panic!("Closed"),
            }
        }
    });
}

#[test]
fn several_clients_at_once() {
    timed(|| {
        let (server, name, _) = server();
        let clients: Vec<_> = (0..4).map(|_| Events::connect(&name)).collect();
        for (client, events) in &clients {
            subscribe(client, events, false);
        }
        server.publish(&note("всем"));
        for (_, events) in &clients {
            assert_eq!(events.message(), note("всем"));
        }
        drop(server);
        for (_, events) in &clients {
            events.closed();
        }
    });
}
