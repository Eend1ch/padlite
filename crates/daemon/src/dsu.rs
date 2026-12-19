//! Локальный UDP-сервер Cemuhook / DSU (`127.0.0.1:26760`) без драйверов ядра.
//!
//! Стримит кнопки, стики, тачпад, акселерометр и гироскоп напрямую из потока чтения
//! HID в эмуляторы (Cemu, Ryujinx, Dolphin, RPCS3 и др.) и передаёт запросы вибрации
//! обратно в `Engine`. Пока выключен в настройках — не открывает сокет и не создаёт потоков.

use std::collections::HashMap;
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use padlite_core::{
    encode_dsu_motor_count, encode_dsu_pad_data, encode_dsu_port_info, encode_dsu_version,
    parse_dsu_request, Calibration, DsuRequest, DsuSlotMeta, InputState, PadId, DSU_MAX_SLOTS,
};
use padlite_device::Events;

use crate::engine::Command;

const CLIENT_TTL: Duration = Duration::from_secs(5);
const READ_TIMEOUT: Duration = Duration::from_millis(250);
const MAX_CLIENTS: usize = 16;

/// Подключённый слот контроллера для DSU.
#[derive(Clone)]
pub struct DsuSlotAssignment {
    pub slot: u8,
    pub pad: PadId,
    pub source: u32,
    pub meta: DsuSlotMeta,
    pub calibration: Calibration,
    pub can_rumble: bool,
}

struct SlotEntry {
    pad: PadId,
    source: u32,
    meta: DsuSlotMeta,
    calibration: Calibration,
    can_rumble: bool,
    latest: Option<InputState>,
    latest_us: u64,
    packet_num: u32,
    rumble: [u8; 2],
}

struct Subscriber {
    addr: SocketAddr,
    flags: u8,
    slot: u8,
    mac: [u8; 6],
    last_seen: Instant,
}

struct Inner {
    slots: [Option<SlotEntry>; DSU_MAX_SLOTS],
    subscribers: Vec<Subscriber>,
    send_sock: Option<UdpSocket>,
    pending_rumble: HashMap<PadId, [u8; 2]>,
    server_id: u32,
    started: Instant,
}

struct Running {
    port: u16,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Running {
    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Будим `recv_from` пустым локальным дейтаграммой для мгновенного выхода.
        if let Ok(poke) = UdpSocket::bind("127.0.0.1:0") {
            let _ = poke.send_to(&[], ("127.0.0.1", self.port));
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

pub struct DsuHub {
    active: AtomicBool,
    sub_count: AtomicUsize,
    inner: Mutex<Inner>,
    running: Mutex<Option<Running>>,
}

impl Default for DsuHub {
    fn default() -> Self {
        let server_id = std::process::id() ^ 0x504C_4453; // "PLDS"
        Self {
            active: AtomicBool::new(false),
            sub_count: AtomicUsize::new(0),
            inner: Mutex::new(Inner {
                slots: [None, None, None, None],
                subscribers: Vec::new(),
                send_sock: None,
                pending_rumble: HashMap::new(),
                server_id,
                started: Instant::now(),
            }),
            running: Mutex::new(None),
        }
    }
}

impl DsuHub {
    /// Включает, выключает или перезапускает сервер на новом порту.
    pub fn configure(
        self: &Arc<Self>,
        enabled: bool,
        port: u16,
        commands: Sender<Command>,
        events: Events,
    ) -> io::Result<()> {
        let mut guard = self.running.lock().unwrap_or_else(|e| e.into_inner());
        if !enabled {
            if let Some(mut old) = guard.take() {
                self.active.store(false, Ordering::Relaxed);
                old.shutdown();
            }
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.send_sock = None;
            inner.subscribers.clear();
            inner.pending_rumble.clear();
            self.sub_count.store(0, Ordering::Relaxed);
            return Ok(());
        }

        if guard.as_ref().is_some_and(|r| r.port == port) {
            return Ok(());
        }

        if let Some(mut old) = guard.take() {
            self.active.store(false, Ordering::Relaxed);
            old.shutdown();
        }

        let socket = UdpSocket::bind(("127.0.0.1", port))?;
        socket.set_read_timeout(Some(READ_TIMEOUT))?;
        let send_sock = socket.try_clone()?;
        let _ = send_sock.set_nonblocking(true);

        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.send_sock = Some(send_sock);
            inner.subscribers.clear();
            inner.pending_rumble.clear();
            self.sub_count.store(0, Ordering::Relaxed);
        }

        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let hub = Arc::clone(self);
        let handle = thread::Builder::new()
            .name("padlite-dsu".into())
            .spawn(move || serve(socket, stop_bg, hub, commands, events))?;

        self.active.store(true, Ordering::Relaxed);
        *guard = Some(Running {
            port,
            stop,
            handle: Some(handle),
        });
        Ok(())
    }

    pub fn stop(&self) {
        let mut guard = self.running.lock().unwrap_or_else(|e| e.into_inner());
        self.active.store(false, Ordering::Relaxed);
        if let Some(mut old) = guard.take() {
            old.shutdown();
        }
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.send_sock = None;
        inner.subscribers.clear();
        inner.pending_rumble.clear();
        self.sub_count.store(0, Ordering::Relaxed);
    }

    /// Обновляет состав активных контроллеров (до 4 слотов).
    pub fn assign_slots(&self, assignments: Vec<DsuSlotAssignment>) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut next: [Option<SlotEntry>; DSU_MAX_SLOTS] = [None, None, None, None];
        for item in assignments {
            let idx = usize::from(item.slot);
            if idx >= DSU_MAX_SLOTS {
                continue;
            }
            let prev = inner.slots[idx]
                .as_ref()
                .filter(|old| old.source == item.source);
            next[idx] = Some(SlotEntry {
                pad: item.pad,
                source: item.source,
                meta: item.meta,
                calibration: item.calibration,
                can_rumble: item.can_rumble,
                latest: prev.and_then(|p| p.latest.clone()),
                latest_us: prev.map_or(0, |p| p.latest_us),
                packet_num: prev.map_or(0, |p| p.packet_num),
                rumble: prev.map_or([0, 0], |p| p.rumble),
            });
        }
        inner.slots = next;
    }

    /// Вызывается напрямую из потока чтения HID: не будит главный поток `Engine`.
    pub fn report(&self, source_id: u32, at: Instant, state: &InputState) {
        if !self.active.load(Ordering::Relaxed) || self.sub_count.load(Ordering::Relaxed) == 0 {
            return;
        }
        let mut inner = match self.inner.try_lock() {
            Ok(guard) => guard,
            Err(_) => return,
        };
        let now = Instant::now();
        inner
            .subscribers
            .retain(|sub| now.saturating_duration_since(sub.last_seen) <= CLIENT_TTL);
        let remaining = inner.subscribers.len();
        self.sub_count.store(remaining, Ordering::Relaxed);
        if remaining == 0 {
            return;
        }

        let ts_us = at.saturating_duration_since(inner.started).as_micros() as u64;
        let server_id = inner.server_id;

        let Some(slot_idx) = inner
            .slots
            .iter()
            .position(|slot| slot.as_ref().is_some_and(|s| s.source == source_id))
        else {
            return;
        };

        let Some(slot) = inner.slots[slot_idx].as_mut() else {
            return;
        };
        if let Some(bat) = &state.battery {
            slot.meta.battery = Some(bat.clone());
        }
        slot.latest = Some(state.clone());
        slot.latest_us = ts_us;
        slot.packet_num = slot.packet_num.wrapping_add(1);
        let packet = encode_dsu_pad_data(
            server_id,
            &slot.meta,
            state,
            &slot.calibration,
            slot.packet_num,
            ts_us,
        );
        let meta = slot.meta.clone();

        if let Some(sock) = &inner.send_sock {
            for sub in &inner.subscribers {
                if meta.matches(sub.flags, sub.slot, sub.mac) {
                    let _ = sock.send_to(&packet, sub.addr);
                }
            }
        }
    }

    /// Забирает накопленные запросы вибрации от эмуляторов.
    pub fn take_rumble(&self) -> Vec<(PadId, [u8; 2])> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.pending_rumble.drain().collect()
    }
}

fn serve(
    socket: UdpSocket,
    stop: Arc<AtomicBool>,
    hub: Arc<DsuHub>,
    commands: Sender<Command>,
    events: Events,
) {
    let mut buf = [0u8; 512];
    while !stop.load(Ordering::Relaxed) {
        let (len, from) = match socket.recv_from(&mut buf) {
            Ok(res) => res,
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            Err(_) => {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
                continue;
            }
        };
        if stop.load(Ordering::Relaxed) || len < 20 {
            continue;
        }
        let Some(req) = parse_dsu_request(&buf[..len]) else {
            continue;
        };

        let mut wake_rumble = false;
        {
            let mut inner = hub.inner.lock().unwrap_or_else(|e| e.into_inner());
            let server_id = inner.server_id;
            let now = Instant::now();
            inner
                .subscribers
                .retain(|sub| now.saturating_duration_since(sub.last_seen) <= CLIENT_TTL);

            match req {
                DsuRequest::Version => {
                    let reply = encode_dsu_version(server_id);
                    let _ = socket.send_to(&reply, from);
                }
                DsuRequest::PortsInfo { slots } => {
                    for slot_num in slots {
                        let meta = inner
                            .slots
                            .get(usize::from(slot_num))
                            .and_then(|s| s.as_ref())
                            .map(|s| s.meta.clone())
                            .unwrap_or_else(|| DsuSlotMeta::disconnected(slot_num));
                        let reply = encode_dsu_port_info(server_id, &meta);
                        let _ = socket.send_to(&reply, from);
                    }
                }
                DsuRequest::PadData { flags, slot, mac } => {
                    if let Some(existing) = inner.subscribers.iter_mut().find(|s| {
                        s.addr == from && s.flags == flags && s.slot == slot && s.mac == mac
                    }) {
                        existing.last_seen = now;
                    } else if inner.subscribers.len() < MAX_CLIENTS {
                        inner.subscribers.push(Subscriber {
                            addr: from,
                            flags,
                            slot,
                            mac,
                            last_seen: now,
                        });
                    }
                    hub.sub_count
                        .store(inner.subscribers.len(), Ordering::Relaxed);

                    // Сразу отвечаем последним известным кадром, чтобы клиент не ждал движения стика.
                    for entry in inner.slots.iter_mut().flatten() {
                        if entry.meta.matches(flags, slot, mac) {
                            if let Some(state) = entry.latest.clone() {
                                entry.packet_num = entry.packet_num.wrapping_add(1);
                                let reply = encode_dsu_pad_data(
                                    server_id,
                                    &entry.meta,
                                    &state,
                                    &entry.calibration,
                                    entry.packet_num,
                                    entry.latest_us,
                                );
                                let _ = socket.send_to(&reply, from);
                            }
                        }
                    }
                }
                DsuRequest::MotorCount { flags, slot, mac } => {
                    for entry in inner.slots.iter().flatten() {
                        if entry.meta.matches(flags, slot, mac) {
                            let count = if entry.can_rumble { 2 } else { 0 };
                            let reply = encode_dsu_motor_count(server_id, &entry.meta, count);
                            let _ = socket.send_to(&reply, from);
                        }
                    }
                }
                DsuRequest::Rumble {
                    flags,
                    slot,
                    mac,
                    motor,
                    strength,
                } => {
                    let mut updates = Vec::new();
                    for entry in inner.slots.iter_mut().flatten() {
                        if entry.can_rumble && entry.meta.matches(flags, slot, mac) {
                            let idx = usize::from(motor.min(1));
                            if entry.rumble[idx] != strength {
                                entry.rumble[idx] = strength;
                                updates.push((entry.pad, entry.rumble));
                            }
                        }
                    }
                    for (pad, motors) in updates {
                        inner.pending_rumble.insert(pad, motors);
                        wake_rumble = true;
                    }
                }
            }
            hub.sub_count
                .store(inner.subscribers.len(), Ordering::Relaxed);
        }

        if wake_rumble && commands.send(Command::DsuRumble).is_ok() {
            events.wake();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use padlite_core::{
        Bus, Buttons, Dpad, RawSensors, ReportKind, Stick, DSU_MAGIC_CLIENT, DSU_MAGIC_SERVER,
        DSU_MSG_MOTOR_COUNT, DSU_MSG_PAD_DATA, DSU_MSG_PORTS_INFO, DSU_MSG_RUMBLE, DSU_MSG_VERSION,
        DSU_VERSION,
    };
    use padlite_device::channel;
    use std::sync::mpsc;

    fn client_pkt(msg_type: u32, body: &[u8]) -> Vec<u8> {
        let mut p = vec![0u8; 20 + body.len()];
        p[0..4].copy_from_slice(&DSU_MAGIC_CLIENT);
        p[4..6].copy_from_slice(&DSU_VERSION.to_le_bytes());
        p[6..8].copy_from_slice(&((4 + body.len()) as u16).to_le_bytes());
        p[12..16].copy_from_slice(&7u32.to_le_bytes());
        p[16..20].copy_from_slice(&msg_type.to_le_bytes());
        p[20..].copy_from_slice(body);
        let mut h = crc32fast::Hasher::new();
        h.update(&p[0..8]);
        h.update(&[0u8; 4]);
        h.update(&p[12..]);
        p[8..12].copy_from_slice(&h.finalize().to_le_bytes());
        p
    }

    #[test]
    fn dsu_server_udp_roundtrip_and_rumble() {
        let probe = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = probe.local_addr().unwrap().port();
        drop(probe);

        let (events, _incoming) = channel();
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let hub = Arc::new(DsuHub::default());
        hub.configure(true, port, cmd_tx, events).unwrap();
        hub.assign_slots(vec![DsuSlotAssignment {
            slot: 0,
            pad: PadId(1),
            source: 42,
            meta: DsuSlotMeta {
                slot: 0,
                connected: true,
                has_gyro: true,
                bus: Bus::Bluetooth,
                mac: [0x11, 0x22, 0x33, 0x44, 0x55, 0x66],
                battery: None,
            },
            calibration: Calibration::default(),
            can_rumble: true,
        }]);

        let client = UdpSocket::bind("127.0.0.1:0").unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let server = ("127.0.0.1", port);
        let mut buf = [0u8; 256];

        // 1. Version
        client
            .send_to(&client_pkt(DSU_MSG_VERSION, &[]), server)
            .unwrap();
        let (n, _) = client.recv_from(&mut buf).unwrap();
        assert_eq!(n, 22);
        assert_eq!(&buf[0..4], &DSU_MAGIC_SERVER);
        assert_eq!(u16::from_le_bytes([buf[20], buf[21]]), DSU_VERSION);

        // 2. Ports info
        client
            .send_to(&client_pkt(DSU_MSG_PORTS_INFO, &[1, 0, 0, 0, 0]), server)
            .unwrap();
        let (n, _) = client.recv_from(&mut buf).unwrap();
        assert_eq!(n, 32);
        assert_eq!(buf[20], 0);
        assert_eq!(buf[21], 2); // Connected

        // 3. Subscribe & stream live controller state
        client
            .send_to(
                &client_pkt(DSU_MSG_PAD_DATA, &[1, 0, 0, 0, 0, 0, 0, 0]),
                server,
            )
            .unwrap();
        thread::sleep(Duration::from_millis(40));
        let input = InputState {
            kind: ReportKind::BtFull,
            left_stick: Stick { x: 50, y: 10 },
            right_stick: Stick { x: 128, y: 128 },
            l2: 0,
            r2: 200,
            buttons: Buttons {
                dpad: Dpad::Up,
                square: false,
                cross: true,
                circle: false,
                triangle: false,
                l1: false,
                r1: false,
                l2: false,
                r2: true,
                create: false,
                options: false,
                l3: false,
                r3: false,
                ps: false,
                touchpad: false,
                mic: false,
                fn1: false,
                fn2: false,
                back_left: false,
                back_right: false,
            },
            sensors: Some(RawSensors {
                gyro: [0, 0, 0],
                accel: [0, 8192, 0],
                timestamp: 100,
            }),
            touch: None,
            battery: None,
        };
        hub.report(42, Instant::now(), &input);
        let (n, _) = client.recv_from(&mut buf).unwrap();
        assert_eq!(n, 100);
        assert_eq!(buf[40], 50);
        assert_eq!(buf[41], 245); // 255 - 10
        assert_eq!(buf[54], 200); // R2

        // 4. Motor count & rumble back to Engine
        client
            .send_to(
                &client_pkt(DSU_MSG_MOTOR_COUNT, &[1, 0, 0, 0, 0, 0, 0, 0]),
                server,
            )
            .unwrap();
        let (n, _) = client.recv_from(&mut buf).unwrap();
        assert_eq!(n, 32);
        assert_eq!(buf[31], 2);

        client
            .send_to(
                &client_pkt(DSU_MSG_RUMBLE, &[1, 0, 0, 0, 0, 0, 0, 0, 0, 180]),
                server,
            )
            .unwrap();
        assert!(matches!(
            cmd_rx.recv_timeout(Duration::from_secs(1)),
            Ok(Command::DsuRumble)
        ));
        assert_eq!(hub.take_rumble(), vec![(PadId(1), [180, 0])]);

        hub.stop();
    }
}
