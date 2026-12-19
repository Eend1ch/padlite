//! Виртуальный проводной USB DualSense по Bluetooth (через необязательный драйвер `usbip-win2`).
//!
//! Поднимает локальный USB/IP v1.1.1 сервер на `127.0.0.1:3240`, экспортирует
//! составной Sony DualSense (`VID 0x054C, PID 0x0CE6`: HID + 4-канальный UAC1 48 кГц)
//! и подключает его к Windows через `usbip.exe attach -r 127.0.0.1 -b 1-1`.
//!
//! Игры видят обычный проводной DualSense: работают родные адаптивные триггеры,
//! подсветка, гироскоп и 4-канальная HD-хаптика (каналы 3 и 4 → BT `0x33`/`0x32`).
//! Пока опция выключена — ни сокет, ни потоки, ни `usbip.exe` не запускаются.

use std::collections::{HashSet, VecDeque};
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command as ProcCommand, Stdio};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use padlite_core::{
    bt_feature_to_usb, bt_haptics_is_silent, bt_report_to_usb_input, build_bt_haptics_32,
    build_bt_haptics_33, build_bt_haptics_39, encode_ret_submit, encode_ret_unlink,
    neutral_usb_input, parse_op_header, parse_urb_header, parse_usbip_port, usb_output_to_bt_31,
    BtHapticsDecimator, Bus, ControlEffect, ControlOutcome, Ds5ControlState, PadId, UsbIpHeader,
    UsbIpIsoPacket, BT_HAPTICS_CHUNK_BYTES, BT_HAPTICS_DOUBLE_CHUNK_BYTES, DS5_LIVE_FEATURES,
    OP_REQ_DEVLIST, OP_REQ_IMPORT, USBIP_DIR_IN, USBIP_DIR_OUT, USBIP_ECONNRESET, USBIP_EPIPE,
    USBIP_PORT, VIRTUAL_DS5_BUSID, VIRTUAL_DS5_INFO,
};
use padlite_daemon::wide;
use padlite_device::{Device, DeviceKey, Events, Hid, RawWriter};
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, REG_SZ,
};

use crate::engine::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const USBIP_SERVICE: &str = "usbip2_ude";
const USBIP_UNINSTALL_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{199505b0-b93d-4521-a8c7-897818e0205a}_is1";
const STATE_REFRESH: Duration = Duration::from_millis(250);
const ATTACH_SETTLE: Duration = Duration::from_millis(3500);
const ISO_RESYNC: Duration = Duration::from_millis(120);
const ISO_PACKET_TIME: Duration = Duration::from_millis(1);
const BT_SILENT_TAIL: u8 = 5;
const HAPTIC_MAX_QUEUE: usize = BT_HAPTICS_DOUBLE_CHUNK_BYTES * 6;
const BT_PERIOD_SINGLE: Duration = Duration::from_micros(10_667);
const BT_PERIOD_DOUBLE: Duration = Duration::from_micros(21_333);

/// Физический Bluetooth DualSense, для которого строится виртуальный проводной DualSense.
#[derive(Clone)]
pub struct BtTarget {
    pub pad: PadId,
    pub source: u32,
    pub device: Device,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BtOutMode {
    Report33,
    Report32,
    Report39,
}

impl BtOutMode {
    fn chunk_bytes(self) -> usize {
        match self {
            Self::Report32 => BT_HAPTICS_CHUNK_BYTES,
            Self::Report33 | Self::Report39 => BT_HAPTICS_DOUBLE_CHUNK_BYTES,
        }
    }

    fn period(self) -> Duration {
        match self {
            Self::Report32 => BT_PERIOD_SINGLE,
            Self::Report33 | Self::Report39 => BT_PERIOD_DOUBLE,
        }
    }

    fn step(self) -> u8 {
        match self {
            Self::Report32 => 1,
            Self::Report33 | Self::Report39 => 2,
        }
    }
}

enum BtOutMsg {
    Output02(Vec<u8>),
    Feature(Vec<u8>),
    ResetHaptics,
    Quit,
}

struct InputWaiter {
    seqnum: u32,
    buf_len: u32,
}

struct InputBridge {
    latest: [u8; 64],
    fresh: bool,
    waiters: VecDeque<InputWaiter>,
    writer: Option<Arc<Mutex<TcpStream>>>,
}

impl Default for InputBridge {
    fn default() -> Self {
        Self {
            latest: neutral_usb_input(0x2A),
            fresh: false,
            waiters: VecDeque::new(),
            writer: None,
        }
    }
}

struct IsoScheduled {
    due: Instant,
    bytes: Vec<u8>,
    writer: Arc<Mutex<TcpStream>>,
}

struct IsoPacer {
    queue: Mutex<(VecDeque<IsoScheduled>, bool)>,
    cv: Condvar,
}

impl IsoPacer {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            queue: Mutex::new((VecDeque::new(), false)),
            cv: Condvar::new(),
        })
    }

    fn push(&self, due: Instant, bytes: Vec<u8>, writer: Arc<Mutex<TcpStream>>) {
        let mut guard = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        if guard.1 {
            return;
        }
        guard.0.push_back(IsoScheduled { due, bytes, writer });
        self.cv.notify_one();
    }

    fn stop(&self) {
        let mut guard = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        guard.1 = true;
        guard.0.clear();
        self.cv.notify_all();
    }

    fn run(self: Arc<Self>) {
        let mut guard = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if guard.1 {
                return;
            }
            let Some(front_due) = guard.0.front().map(|item| item.due) else {
                guard = self.cv.wait(guard).unwrap_or_else(|e| e.into_inner());
                continue;
            };
            let now = Instant::now();
            if front_due > now {
                let wait = front_due.saturating_duration_since(now);
                let (next, _) = self
                    .cv
                    .wait_timeout(guard, wait)
                    .unwrap_or_else(|e| e.into_inner());
                guard = next;
                continue;
            }
            let Some(item) = guard.0.pop_front() else {
                continue;
            };
            drop(guard);
            if let Ok(mut sock) = item.writer.lock() {
                let _ = sock.write_all(&item.bytes);
            }
            guard = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        }
    }
}

struct Session {
    pad: PadId,
    source: u32,
    device_key: DeviceKey,
    stop: Arc<AtomicBool>,
    attached_port: Arc<Mutex<Option<u32>>>,
    usbip_exe: PathBuf,
    bt_out_tx: Sender<BtOutMsg>,
    pacer: Arc<IsoPacer>,
    handles: Vec<JoinHandle<()>>,
}

impl Session {
    fn shutdown(mut self) {
        self.stop.store(true, Ordering::Release);
        let port = self
            .attached_port
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(p) = port {
            let _ = run_usbip(&self.usbip_exe, &["detach", "-p", &p.to_string()]);
        }
        let _ = self.bt_out_tx.send(BtOutMsg::Quit);
        self.pacer.stop();
        // Будим TcpListener::accept локальным подключением.
        let _ = TcpStream::connect_timeout(
            &std::net::SocketAddr::from(([127, 0, 0, 1], USBIP_PORT)),
            Duration::from_millis(100),
        );
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
    }
}

struct SharedState {
    status: &'static str,
    virtual_keys: HashSet<DeviceKey>,
    session: Option<Session>,
}

/// Менеджер виртуального проводного USB DualSense по Bluetooth.
pub struct VirtualDs5 {
    active_source: AtomicU32,
    attaching: AtomicBool,
    input: Arc<Mutex<InputBridge>>,
    state: Mutex<SharedState>,
}

impl Default for VirtualDs5 {
    fn default() -> Self {
        Self {
            active_source: AtomicU32::new(0),
            attaching: AtomicBool::new(false),
            input: Arc::new(Mutex::new(InputBridge::default())),
            state: Mutex::new(SharedState {
                status: "off",
                virtual_keys: HashSet::new(),
                session: None,
            }),
        }
    }
}

impl VirtualDs5 {
    pub fn status(&self) -> &'static str {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).status
    }

    pub fn is_active(&self) -> bool {
        self.status() == "active"
    }

    /// Идентификатор физического BT-геймпада, для которого виртуальный USB DualSense уже подключён.
    pub fn active_pad(&self) -> Option<PadId> {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if guard.status == "active" {
            guard.session.as_ref().map(|s| s.pad)
        } else {
            None
        }
    }

    /// `true`, если это наш собственный виртуальный USB DualSense (или сейчас идёт `attach`):
    /// `Engine::rescan()` пропускает его, чтобы не открыть свой же виртуальный контроллер.
    pub fn is_ignored_device(&self, device: &Device) -> bool {
        if device.bus != Bus::Usb || !device.model.is_dualsense_family() {
            return false;
        }
        if self.attaching.load(Ordering::Acquire) {
            return true;
        }
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.virtual_keys.contains(&device.key())
    }

    /// Прямой путь из потока чтения HID физического BT DualSense → EP4 IN виртуального USB.
    pub fn push_bt_report(&self, source_id: u32, raw_bt: &[u8]) {
        if self.active_source.load(Ordering::Relaxed) != source_id {
            return;
        }
        let Some(usb_in) = bt_report_to_usb_input(raw_bt) else {
            return;
        };
        let (waiter, writer) = {
            let mut bridge = match self.input.try_lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            bridge.latest = usb_in;
            match (bridge.waiters.pop_front(), bridge.writer.clone()) {
                (Some(w), Some(sock)) => (w, sock),
                _ => {
                    bridge.fresh = true;
                    return;
                }
            }
        };
        let len = (waiter.buf_len as usize).min(usb_in.len());
        let reply = encode_ret_submit(
            waiter.seqnum,
            USBIP_DIR_IN,
            0,
            len as i32,
            0,
            0,
            &usb_in[..len],
            None,
        );
        if let Ok(mut sock) = writer.lock() {
            let _ = sock.write_all(&reply);
        };
    }

    /// Полная остановка и отсоединение виртуального USB DualSense (при выходе или выключении).
    pub fn stop(&self) {
        self.active_source.store(0, Ordering::Release);
        self.attaching.store(false, Ordering::Release);
        let old = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.status = "off";
            guard.virtual_keys.clear();
            guard.session.take()
        };
        if let Some(session) = old {
            session.shutdown();
        }
        let mut bridge = self.input.lock().unwrap_or_else(|e| e.into_inner());
        bridge.writer = None;
        bridge.waiters.clear();
        bridge.fresh = false;
    }

    /// Приводит виртуальный проводной DualSense в соответствие с выбранным BT-контроллером.
    #[allow(clippy::too_many_arguments)]
    pub fn sync(
        self: &Arc<Self>,
        enabled: bool,
        usb_real_present: bool,
        bt_needs_full: bool,
        target: Option<BtTarget>,
        retry: bool,
        commands: Sender<Command>,
        events: Events,
    ) {
        if !enabled {
            self.stop();
            return;
        }
        if usb_real_present {
            self.stop_with_status("usb_connected");
            return;
        }
        let Some(target) = target else {
            let next = if bt_needs_full {
                "need_full_bt"
            } else {
                "no_pad"
            };
            self.stop_with_status(next);
            return;
        };

        let target_key = target.device.key();
        {
            let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(sess) = &guard.session {
                if sess.source == target.source
                    && sess.device_key == target_key
                    && !matches!(guard.status, "error" | "no_driver" | "port_busy")
                {
                    return;
                }
            }
            if !retry && matches!(guard.status, "no_driver" | "port_busy" | "error") {
                return;
            }
        }

        self.stop_with_status("starting");

        let Some(usbip_exe) = find_usbip_exe() else {
            self.set_status("no_driver");
            return;
        };
        if !service_exists(USBIP_SERVICE) {
            self.set_status("no_driver");
            return;
        }

        let listener = match TcpListener::bind(("127.0.0.1", USBIP_PORT)) {
            Ok(l) => l,
            Err(_) => {
                self.set_status("port_busy");
                return;
            }
        };

        let Ok(hid) = Hid::new() else {
            self.set_status("error");
            return;
        };
        let Ok(bt_writer) = hid.raw_writer(&target.device) else {
            self.set_status("error");
            return;
        };

        // Заполняем контрольное состояние EP0 живыми feature-отчётами (калибровка, MAC, прошивка).
        let mut control = Ds5ControlState::default();
        for (rid, size) in DS5_LIVE_FEATURES {
            if let Ok(raw) = hid.get_feature_raw(&target.device, rid, size) {
                if let Some(usb_feat) = bt_feature_to_usb(rid, &raw, size) {
                    control.set_live_feature(rid, usb_feat);
                }
            }
        }

        let stop = Arc::new(AtomicBool::new(false));
        let attached_port = Arc::new(Mutex::new(None));
        let imported = Arc::new((Mutex::new(false), Condvar::new()));
        let haptic_queue: Arc<Mutex<VecDeque<u8>>> =
            Arc::new(Mutex::new(VecDeque::with_capacity(HAPTIC_MAX_QUEUE)));
        let (bt_out_tx, bt_out_rx) = mpsc::channel();
        let pacer = IsoPacer::new();

        // Очищаем состояние EP4 input bridge перед стартом новой сессии.
        {
            let mut bridge = self.input.lock().unwrap_or_else(|e| e.into_inner());
            bridge.latest = neutral_usb_input(0x2A);
            bridge.fresh = false;
            bridge.waiters.clear();
            bridge.writer = None;
        }
        self.active_source.store(target.source, Ordering::Release);

        let mut handles = Vec::new();

        // 1. Поток ISO pacer (возвращает ISO URB строго по 1 мс на пакет, не блокируя TCP-чтение).
        {
            let p = Arc::clone(&pacer);
            if let Ok(h) = thread::Builder::new()
                .name("padlite-vds5-iso".into())
                .spawn(move || p.run())
            {
                handles.push(h);
            }
        }

        // 2. Единый поток BT-вывода (сериализует `0x31` эффекты игры и `0x33`/`0x32` HD-хаптику).
        {
            let stop_out = Arc::clone(&stop);
            let hq = Arc::clone(&haptic_queue);
            let dev_clone = target.device.clone();
            if let Ok(h) = thread::Builder::new()
                .name("padlite-vds5-bt".into())
                .spawn(move || bt_output_loop(bt_writer, dev_clone, bt_out_rx, hq, stop_out))
            {
                handles.push(h);
            }
        }

        // 3. Поток USB/IP TCP сервера.
        {
            let stop_srv = Arc::clone(&stop);
            let input_ref = Arc::clone(&self.input);
            let imp_ref = Arc::clone(&imported);
            let out_tx = bt_out_tx.clone();
            let hq = Arc::clone(&haptic_queue);
            let pacer_ref = Arc::clone(&pacer);
            if let Ok(h) = thread::Builder::new()
                .name("padlite-vds5-srv".into())
                .spawn(move || {
                    usbip_server_loop(
                        listener, control, input_ref, imp_ref, out_tx, hq, pacer_ref, stop_srv,
                    );
                })
            {
                handles.push(h);
            }
        }

        // 4. Поток подключения через `usbip.exe attach -r 127.0.0.1 -b 1-1` и запоминания виртуального пути.
        {
            let this = Arc::clone(self);
            let stop_att = Arc::clone(&stop);
            let port_slot = Arc::clone(&attached_port);
            let imp_ref = Arc::clone(&imported);
            let exe = usbip_exe.clone();
            if let Ok(h) = thread::Builder::new()
                .name("padlite-vds5-attach".into())
                .spawn(move || {
                    attach_worker(this, exe, port_slot, imp_ref, stop_att, commands, events);
                })
            {
                handles.push(h);
            }
        }

        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.status = "starting";
        guard.session = Some(Session {
            pad: target.pad,
            source: target.source,
            device_key: target_key,
            stop,
            attached_port,
            usbip_exe,
            bt_out_tx,
            pacer,
            handles,
        });
    }

    fn stop_with_status(&self, status: &'static str) {
        self.stop();
        self.set_status(status);
    }

    fn set_status(&self, next: &'static str) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.status = next;
    }
}

fn scan_usb_dualsense_keys() -> HashSet<DeviceKey> {
    let Ok(mut hid) = Hid::new() else {
        return HashSet::new();
    };
    let Ok(scan) = hid.scan() else {
        return HashSet::new();
    };
    scan.devices
        .into_iter()
        .filter(|d| d.bus == Bus::Usb && d.model.is_dualsense_family())
        .map(|d| d.key())
        .collect()
}

fn attach_worker(
    vds5: Arc<VirtualDs5>,
    usbip_exe: PathBuf,
    port_slot: Arc<Mutex<Option<u32>>>,
    imported: Arc<(Mutex<bool>, Condvar)>,
    stop: Arc<AtomicBool>,
    commands: Sender<Command>,
    events: Events,
) {
    let before = scan_usb_dualsense_keys();
    vds5.attaching.store(true, Ordering::Release);

    let result = run_usbip(
        &usbip_exe,
        &["attach", "-r", "127.0.0.1", "-b", VIRTUAL_DS5_BUSID],
    );
    if stop.load(Ordering::Acquire) {
        vds5.attaching.store(false, Ordering::Release);
        return;
    }

    let port = match result {
        Ok((0, out)) => parse_usbip_port(&out),
        Ok((code, out)) => {
            log!("usbip attach вернул код {code}: {out}");
            None
        }
        Err(err) => {
            log!("Не удалось запустить usbip.exe: {err}");
            None
        }
    };

    let Some(port) = port else {
        vds5.attaching.store(false, Ordering::Release);
        vds5.set_status("error");
        let _ = commands.send(Command::VirtualPad);
        events.wake();
        return;
    };

    *port_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(port);

    // Ждём до 4 с, пока драйвер usbip-win2 подключится к нашему TCP-серверу (OP_REQ_IMPORT).
    {
        let (lock, cv) = &*imported;
        let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        let _ = cv.wait_timeout_while(guard, Duration::from_secs(4), |done| {
            !*done && !stop.load(Ordering::Acquire)
        });
    }

    // Определяем HID-путь появившегося виртуального DualSense, чтобы Engine::rescan его игнорировал.
    let deadline = Instant::now() + ATTACH_SETTLE;
    let mut learned = HashSet::new();
    while !stop.load(Ordering::Acquire) && Instant::now() < deadline {
        let now_keys = scan_usb_dualsense_keys();
        let diff: HashSet<DeviceKey> = now_keys.difference(&before).cloned().collect();
        if !diff.is_empty() {
            learned = diff;
            break;
        }
        thread::sleep(Duration::from_millis(150));
    }

    {
        let mut guard = vds5.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.virtual_keys.extend(learned);
        if !stop.load(Ordering::Acquire) {
            guard.status = "active";
        }
    }
    vds5.attaching.store(false, Ordering::Release);
    let _ = commands.send(Command::VirtualPad);
    events.wake();
}

#[allow(clippy::too_many_arguments)]
fn usbip_server_loop(
    listener: TcpListener,
    mut control: Ds5ControlState,
    input: Arc<Mutex<InputBridge>>,
    imported: Arc<(Mutex<bool>, Condvar)>,
    bt_out: Sender<BtOutMsg>,
    haptic_queue: Arc<Mutex<VecDeque<u8>>>,
    pacer: Arc<IsoPacer>,
    stop: Arc<AtomicBool>,
) {
    for stream in listener.incoming() {
        if stop.load(Ordering::Acquire) {
            break;
        }
        let Ok(mut sock) = stream else {
            continue;
        };
        let _ = sock.set_nodelay(true);
        let mut op = [0u8; 8];
        if sock.read_exact(&mut op).is_err() {
            continue;
        }
        let (_ver, code, _status) = parse_op_header(&op);
        match code {
            OP_REQ_DEVLIST => {
                let _ = sock.write_all(&VIRTUAL_DS5_INFO.encode_devlist_reply());
            }
            OP_REQ_IMPORT => {
                let mut bus_raw = [0u8; 32];
                if sock.read_exact(&mut bus_raw).is_err() {
                    continue;
                }
                let busid = std::str::from_utf8(&bus_raw)
                    .unwrap_or("")
                    .trim_end_matches('\0');
                let ok = busid == VIRTUAL_DS5_BUSID;
                let _ = sock.write_all(&VIRTUAL_DS5_INFO.encode_import_reply(ok));
                if !ok {
                    continue;
                }
                {
                    let (lock, cv) = &*imported;
                    let mut done = lock.lock().unwrap_or_else(|e| e.into_inner());
                    *done = true;
                    cv.notify_all();
                }
                handle_import_session(
                    sock,
                    &mut control,
                    &input,
                    &bt_out,
                    &haptic_queue,
                    &pacer,
                    &stop,
                );
                control.reset_streaming();
                let _ = bt_out.send(BtOutMsg::ResetHaptics);
                {
                    let mut bridge = input.lock().unwrap_or_else(|e| e.into_inner());
                    bridge.writer = None;
                    bridge.waiters.clear();
                }
            }
            _ => {}
        }
    }
}

fn handle_import_session(
    mut reader: TcpStream,
    control: &mut Ds5ControlState,
    input: &Arc<Mutex<InputBridge>>,
    bt_out: &Sender<BtOutMsg>,
    haptic_queue: &Arc<Mutex<VecDeque<u8>>>,
    pacer: &Arc<IsoPacer>,
    stop: &Arc<AtomicBool>,
) {
    let Ok(writer_sock) = reader.try_clone() else {
        return;
    };
    let writer = Arc::new(Mutex::new(writer_sock));
    {
        let mut bridge = input.lock().unwrap_or_else(|e| e.into_inner());
        bridge.writer = Some(Arc::clone(&writer));
    }

    let mut decimator = BtHapticsDecimator::new_hd_game();
    let mut pcm_scratch = Vec::with_capacity(1024);
    let session_started = Instant::now();
    let mut iso_clock: [Option<Instant>; 4] = [None; 4];
    let mut hdr_buf = [0u8; 48];

    while !stop.load(Ordering::Acquire) {
        if reader.read_exact(&mut hdr_buf).is_err() {
            break;
        }
        let Some(hdr) = parse_urb_header(&hdr_buf) else {
            break;
        };
        match hdr {
            UsbIpHeader::Unlink {
                seqnum,
                unlink_seqnum,
            } => {
                let removed = {
                    let mut bridge = input.lock().unwrap_or_else(|e| e.into_inner());
                    let before = bridge.waiters.len();
                    bridge.waiters.retain(|w| w.seqnum != unlink_seqnum);
                    bridge.waiters.len() != before
                };
                let status = if removed { USBIP_ECONNRESET } else { 0 };
                let reply = encode_ret_unlink(seqnum, status);
                if let Ok(mut sock) = writer.lock() {
                    if sock.write_all(&reply).is_err() {
                        break;
                    }
                }
            }
            UsbIpHeader::Submit {
                seqnum,
                direction,
                ep,
                buffer_length,
                number_of_packets,
                setup,
                ..
            } => {
                let mut data = if direction == USBIP_DIR_OUT && buffer_length > 0 {
                    let mut d = vec![0u8; buffer_length as usize];
                    if reader.read_exact(&mut d).is_err() {
                        break;
                    }
                    d
                } else {
                    Vec::new()
                };

                let mut iso = if number_of_packets > 0 {
                    let count = number_of_packets as usize;
                    let mut raw = vec![0u8; count * 16];
                    if reader.read_exact(&mut raw).is_err() {
                        break;
                    }
                    let mut packets = Vec::with_capacity(count);
                    for chunk in raw.as_chunks::<16>().0 {
                        packets.push(UsbIpIsoPacket::from_bytes(chunk));
                    }
                    Some(packets)
                } else {
                    None
                };

                match (ep, direction) {
                    // EP0: Control
                    (0, _) => {
                        {
                            let bridge = input.lock().unwrap_or_else(|e| e.into_inner());
                            control.latest_input = bridge.latest;
                        }
                        let reply = match control.handle_control(setup, &data) {
                            ControlOutcome::Stall => encode_ret_submit(
                                seqnum,
                                direction,
                                USBIP_EPIPE,
                                0,
                                0,
                                0,
                                &[],
                                None,
                            ),
                            ControlOutcome::Ok { data: resp, effect } => {
                                match effect {
                                    ControlEffect::AudioAltChanged { itf: 1, alt: 0 } => {
                                        decimator.reset();
                                        let _ = bt_out.send(BtOutMsg::ResetHaptics);
                                    }
                                    ControlEffect::OutputReport(rep) => {
                                        let _ = bt_out.send(BtOutMsg::Output02(rep));
                                    }
                                    ControlEffect::FeatureReport(feat) => {
                                        let _ = bt_out.send(BtOutMsg::Feature(feat));
                                    }
                                    _ => {}
                                }
                                let actual = if direction == USBIP_DIR_IN {
                                    resp.len() as i32
                                } else {
                                    data.len() as i32
                                };
                                encode_ret_submit(seqnum, direction, 0, actual, 0, 0, &resp, None)
                            }
                        };
                        if let Ok(mut sock) = writer.lock() {
                            if sock.write_all(&reply).is_err() {
                                break;
                            }
                        }
                    }
                    // EP4 IN: HID Input (64 bytes USB 0x01)
                    (4, USBIP_DIR_IN) => {
                        let immediate = {
                            let mut bridge = input.lock().unwrap_or_else(|e| e.into_inner());
                            if bridge.fresh {
                                bridge.fresh = false;
                                Some(bridge.latest)
                            } else {
                                bridge.waiters.push_back(InputWaiter {
                                    seqnum,
                                    buf_len: buffer_length,
                                });
                                None
                            }
                        };
                        if let Some(report) = immediate {
                            let n = (buffer_length as usize).min(report.len());
                            let reply = encode_ret_submit(
                                seqnum,
                                USBIP_DIR_IN,
                                0,
                                n as i32,
                                0,
                                0,
                                &report[..n],
                                None,
                            );
                            if let Ok(mut sock) = writer.lock() {
                                if sock.write_all(&reply).is_err() {
                                    break;
                                }
                            }
                        }
                    }
                    // EP3 OUT: HID Output (игровые эффекты 0x02: триггеры, лайтбар, rumble, LED)
                    (3, USBIP_DIR_OUT) => {
                        if !data.is_empty() {
                            let _ = bt_out.send(BtOutMsg::Output02(std::mem::take(&mut data)));
                        }
                        let reply = encode_ret_submit(
                            seqnum,
                            USBIP_DIR_OUT,
                            0,
                            buffer_length as i32,
                            0,
                            0,
                            &[],
                            None,
                        );
                        if let Ok(mut sock) = writer.lock() {
                            if sock.write_all(&reply).is_err() {
                                break;
                            }
                        }
                    }
                    // EP1 OUT: UAC1 4-ch 48 kHz 16-bit Audio OUT (каналы 3 и 4 → HD-хаптика BT)
                    (1, USBIP_DIR_OUT) => {
                        let packets = iso.as_deref_mut().unwrap_or(&mut []);
                        let mut total_len = 0u32;
                        if control.alt[1] != 0 {
                            pcm_scratch.clear();
                            for p in packets.iter() {
                                let start = p.offset as usize;
                                let end = start.saturating_add(p.length as usize).min(data.len());
                                if start < end {
                                    decimator
                                        .process_usb_4ch_i16(&data[start..end], &mut pcm_scratch);
                                }
                            }
                            if !pcm_scratch.is_empty() {
                                let mut q = haptic_queue.lock().unwrap_or_else(|e| e.into_inner());
                                q.extend(&pcm_scratch);
                                while q.len() > HAPTIC_MAX_QUEUE {
                                    q.pop_front();
                                }
                            }
                        }
                        for p in packets.iter_mut() {
                            p.actual_length = p.length;
                            p.status = 0;
                            total_len = total_len.saturating_add(p.length);
                        }
                        let (due, frame) =
                            pace_iso(&mut iso_clock[1], session_started, packets.len());
                        let reply = encode_ret_submit(
                            seqnum,
                            USBIP_DIR_OUT,
                            0,
                            total_len as i32,
                            frame,
                            0,
                            &[],
                            iso.as_deref(),
                        );
                        pacer.push(due, reply, Arc::clone(&writer));
                    }
                    // EP2 IN: UAC1 2-ch 48 kHz Mic IN (тишина)
                    (2, USBIP_DIR_IN) => {
                        let packets = iso.as_deref_mut().unwrap_or(&mut []);
                        let mut total_len = 0usize;
                        for p in packets.iter_mut() {
                            let n = (p.length as usize).min(192);
                            p.actual_length = n as u32;
                            p.status = 0;
                            total_len += n;
                        }
                        let silence = vec![0u8; total_len];
                        let (due, frame) =
                            pace_iso(&mut iso_clock[2], session_started, packets.len());
                        let reply = encode_ret_submit(
                            seqnum,
                            USBIP_DIR_IN,
                            0,
                            total_len as i32,
                            frame,
                            0,
                            &silence,
                            iso.as_deref(),
                        );
                        pacer.push(due, reply, Arc::clone(&writer));
                    }
                    _ => {
                        let reply =
                            encode_ret_submit(seqnum, direction, USBIP_EPIPE, 0, 0, 0, &[], None);
                        if let Ok(mut sock) = writer.lock() {
                            if sock.write_all(&reply).is_err() {
                                break;
                            }
                        }
                    }
                }
            }
        }
    }
}

fn pace_iso(
    clock: &mut Option<Instant>,
    session_started: Instant,
    packet_count: usize,
) -> (Instant, i32) {
    let now = Instant::now();
    let start = match *clock {
        Some(prev) if now.saturating_duration_since(prev) <= ISO_RESYNC => prev,
        _ => now,
    };
    let end = start + ISO_PACKET_TIME * (packet_count.max(1) as u32);
    *clock = Some(end);
    let frame = (start.saturating_duration_since(session_started).as_millis() as i32) & 0x7FF;
    (end, frame)
}

fn bt_output_loop(
    mut writer: RawWriter,
    device: Device,
    rx: Receiver<BtOutMsg>,
    haptic_queue: Arc<Mutex<VecDeque<u8>>>,
    stop: Arc<AtomicBool>,
) {
    let mut seq = 0u8;
    let mut haptic_counter = 0u8;
    let mut mode = BtOutMode::Report33;
    let mut silent_run = BT_SILENT_TAIL;
    let mut last_state: Option<[u8; 47]> = None;
    let mut last_state_at = Instant::now();
    let mut next_haptic = Instant::now();
    let mut chunk_buf = [0u8; BT_HAPTICS_DOUBLE_CHUNK_BYTES];
    let feature_hid = Hid::new().ok();

    while !stop.load(Ordering::Acquire) {
        let wait = next_haptic
            .saturating_duration_since(Instant::now())
            .min(Duration::from_millis(5));
        match rx.recv_timeout(wait) {
            Ok(BtOutMsg::Quit) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(BtOutMsg::ResetHaptics) => {
                if let Ok(mut q) = haptic_queue.lock() {
                    q.clear();
                }
                if silent_run < BT_SILENT_TAIL {
                    send_haptic_packet(
                        &mut writer,
                        &mut mode,
                        &mut seq,
                        &mut haptic_counter,
                        &[0u8; BT_HAPTICS_DOUBLE_CHUNK_BYTES],
                    );
                    silent_run = BT_SILENT_TAIL;
                }
            }
            Ok(BtOutMsg::Feature(feat)) => {
                if let Some(hid) = &feature_hid {
                    let _ = hid.send_feature_raw(&device, &feat);
                }
            }
            Ok(BtOutMsg::Output02(usb_rep)) => {
                if usb_rep.len() >= 48 && usb_rep[0] == 0x02 {
                    let mut state = [0u8; 47];
                    state.copy_from_slice(&usb_rep[1..48]);
                    let now = Instant::now();
                    let same = last_state.as_ref() == Some(&state);
                    if !same || now.saturating_duration_since(last_state_at) >= STATE_REFRESH {
                        if let Some(bt31) = usb_output_to_bt_31(&usb_rep, seq) {
                            seq = (seq + 1) & 0x0F;
                            if writer.write(&bt31).is_ok() {
                                last_state = Some(state);
                                last_state_at = now;
                            }
                        }
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
        }

        // Отправка накопленной игровой 4-канальной HD-хаптики по BT `0x33`/`0x32`.
        let now = Instant::now();
        if now >= next_haptic {
            let need = mode.chunk_bytes();
            let have = {
                let mut q = haptic_queue.lock().unwrap_or_else(|e| e.into_inner());
                if q.len() >= need {
                    for slot in &mut chunk_buf[..need] {
                        *slot = q.pop_front().unwrap_or(0);
                    }
                    true
                } else {
                    false
                }
            };
            if have {
                let slice = &chunk_buf[..need];
                if bt_haptics_is_silent(slice) {
                    if silent_run < BT_SILENT_TAIL {
                        silent_run += 1;
                        send_haptic_packet(
                            &mut writer,
                            &mut mode,
                            &mut seq,
                            &mut haptic_counter,
                            slice,
                        );
                    }
                } else {
                    silent_run = 0;
                    send_haptic_packet(
                        &mut writer,
                        &mut mode,
                        &mut seq,
                        &mut haptic_counter,
                        slice,
                    );
                }
                let period = mode.period();
                next_haptic =
                    if now.saturating_duration_since(next_haptic) > Duration::from_millis(80) {
                        now + period
                    } else {
                        next_haptic + period
                    };
            } else {
                next_haptic = now + Duration::from_millis(5);
            }
        }
    }

    // При выходе глушим активную хаптику.
    if silent_run < BT_SILENT_TAIL {
        send_haptic_packet(
            &mut writer,
            &mut mode,
            &mut seq,
            &mut haptic_counter,
            &[0u8; BT_HAPTICS_DOUBLE_CHUNK_BYTES],
        );
    }
}

fn send_haptic_packet(
    writer: &mut RawWriter,
    mode: &mut BtOutMode,
    seq: &mut u8,
    counter: &mut u8,
    pcm: &[u8],
) {
    let s = *seq;
    *seq = (*seq + 1) & 0x0F;
    *counter = counter.wrapping_add(mode.step());

    match *mode {
        BtOutMode::Report33 => {
            let mut block = [0u8; BT_HAPTICS_DOUBLE_CHUNK_BYTES];
            let n = pcm.len().min(block.len());
            block[..n].copy_from_slice(&pcm[..n]);
            let r33 = build_bt_haptics_33(s, *counter, &block);
            if writer.write(&r33).is_ok() {
                return;
            }
            *mode = BtOutMode::Report32;
            let mut half = [0u8; BT_HAPTICS_CHUNK_BYTES];
            half.copy_from_slice(&block[..BT_HAPTICS_CHUNK_BYTES]);
            let r32 = build_bt_haptics_32(s, *counter, &half);
            if writer.write(&r32).is_ok() {
                return;
            }
            *mode = BtOutMode::Report39;
            let r39 = build_bt_haptics_39(s, *counter, &block);
            let _ = writer.write(&r39);
        }
        BtOutMode::Report32 => {
            let mut half = [0u8; BT_HAPTICS_CHUNK_BYTES];
            let n = pcm.len().min(half.len());
            half[..n].copy_from_slice(&pcm[..n]);
            let r32 = build_bt_haptics_32(s, *counter, &half);
            let _ = writer.write(&r32);
        }
        BtOutMode::Report39 => {
            let mut block = [0u8; BT_HAPTICS_DOUBLE_CHUNK_BYTES];
            let n = pcm.len().min(block.len());
            block[..n].copy_from_slice(&pcm[..n]);
            let r39 = build_bt_haptics_39(s, *counter, &block);
            let _ = writer.write(&r39);
        }
    }
}

fn run_usbip(exe: &PathBuf, args: &[&str]) -> io::Result<(i32, String)> {
    let out = ProcCommand::new(exe)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()?;
    let code = out.status.code().unwrap_or(-1);
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    let err = String::from_utf8_lossy(&out.stderr);
    if !err.trim().is_empty() {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(err.trim());
    }
    Ok((code, text.trim().to_string()))
}

fn find_usbip_exe() -> Option<PathBuf> {
    if let Some(dir) =
        read_registry_string(HKEY_LOCAL_MACHINE, USBIP_UNINSTALL_KEY, "InstallLocation")
    {
        let candidate = PathBuf::from(dir).join("usbip.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    for env_key in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(base) = std::env::var_os(env_key) {
            let candidate = PathBuf::from(base).join("USBip").join("usbip.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn service_exists(name: &str) -> bool {
    let key = wide(&format!(r"SYSTEM\CurrentControlSet\Services\{name}"));
    let mut handle: HKEY = null_mut();
    // SAFETY: строка завершена нулём; открытый ключ закрывается.
    unsafe {
        let status = RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut handle,
        );
        if status != ERROR_SUCCESS {
            return false;
        }
        RegCloseKey(handle);
    }
    true
}

fn read_registry_string(root: HKEY, subkey: &str, value_name: &str) -> Option<String> {
    let key_w = wide(subkey);
    let val_w = wide(value_name);
    let mut handle: HKEY = null_mut();
    // SAFETY: строки завершены нулём; ключ и буфер контролируются здесь же.
    unsafe {
        if RegOpenKeyExW(root, key_w.as_ptr(), 0, KEY_QUERY_VALUE, &mut handle) != ERROR_SUCCESS {
            return None;
        }
        let mut reg_type = 0u32;
        let mut size = 0u32;
        let ok = RegQueryValueExW(
            handle,
            val_w.as_ptr(),
            null_mut(),
            &mut reg_type,
            null_mut(),
            &mut size,
        );
        if ok != ERROR_SUCCESS || reg_type != REG_SZ || size == 0 || size > 4096 {
            RegCloseKey(handle);
            return None;
        }
        let mut buf = vec![0u16; (size as usize).div_ceil(2)];
        let ok = RegQueryValueExW(
            handle,
            val_w.as_ptr(),
            null_mut(),
            &mut reg_type,
            buf.as_mut_ptr().cast(),
            &mut size,
        );
        RegCloseKey(handle);
        if ok != ERROR_SUCCESS {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..len]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use padlite_core::{
        DS5_DEVICE_DESC, OP_REP_DEVLIST, OP_REP_IMPORT, USBIP_CMD_SUBMIT, USBIP_CMD_UNLINK,
        USBIP_ISO_NONE, USBIP_RET_SUBMIT, USBIP_RET_UNLINK, USBIP_VERSION,
    };

    fn submit_hdr(
        seq: u32,
        dir: u32,
        ep: u32,
        buf_len: u32,
        num_pkts: i32,
        setup: [u8; 8],
    ) -> [u8; 48] {
        let mut h = [0u8; 48];
        h[0..4].copy_from_slice(&USBIP_CMD_SUBMIT.to_be_bytes());
        h[4..8].copy_from_slice(&seq.to_be_bytes());
        h[12..16].copy_from_slice(&dir.to_be_bytes());
        h[16..20].copy_from_slice(&ep.to_be_bytes());
        h[24..28].copy_from_slice(&buf_len.to_be_bytes());
        h[32..36].copy_from_slice(&num_pkts.to_be_bytes());
        h[40..48].copy_from_slice(&setup);
        h
    }

    #[test]
    fn usbip_virtual_dualsense_loopback_end_to_end() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let vds5 = Arc::new(VirtualDs5::default());
        vds5.active_source.store(9, Ordering::Release);
        let imported = Arc::new((Mutex::new(false), Condvar::new()));
        let haptic_queue = Arc::new(Mutex::new(VecDeque::new()));
        let (bt_tx, bt_rx) = mpsc::channel();
        let pacer = IsoPacer::new();
        let stop = Arc::new(AtomicBool::new(false));

        let pacer_bg = Arc::clone(&pacer);
        let pacer_h = thread::spawn(move || pacer_bg.run());

        let srv_input = Arc::clone(&vds5.input);
        let srv_imp = Arc::clone(&imported);
        let srv_hq = Arc::clone(&haptic_queue);
        let srv_pacer = Arc::clone(&pacer);
        let srv_stop = Arc::clone(&stop);
        let srv_h = thread::spawn(move || {
            usbip_server_loop(
                listener,
                Ds5ControlState::default(),
                srv_input,
                srv_imp,
                bt_tx,
                srv_hq,
                srv_pacer,
                srv_stop,
            );
        });

        // 1. OP_REQ_DEVLIST
        {
            let mut s = TcpStream::connect(addr).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut req = [0u8; 8];
            req[0..2].copy_from_slice(&USBIP_VERSION.to_be_bytes());
            req[2..4].copy_from_slice(&OP_REQ_DEVLIST.to_be_bytes());
            s.write_all(&req).unwrap();
            let mut rep = vec![0u8; 12 + 312 + 16];
            s.read_exact(&mut rep).unwrap();
            assert_eq!(u16::from_be_bytes([rep[2], rep[3]]), OP_REP_DEVLIST);
            assert_eq!(u32::from_be_bytes([rep[8], rep[9], rep[10], rep[11]]), 1);
        }

        // 2. OP_REQ_IMPORT ("1-1")
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut imp = vec![0u8; 40];
        imp[0..2].copy_from_slice(&USBIP_VERSION.to_be_bytes());
        imp[2..4].copy_from_slice(&OP_REQ_IMPORT.to_be_bytes());
        imp[8..11].copy_from_slice(b"1-1");
        s.write_all(&imp).unwrap();
        let mut imp_rep = vec![0u8; 8 + 312];
        s.read_exact(&mut imp_rep).unwrap();
        assert_eq!(u16::from_be_bytes([imp_rep[2], imp_rep[3]]), OP_REP_IMPORT);
        assert_eq!(
            u32::from_be_bytes([imp_rep[4], imp_rep[5], imp_rep[6], imp_rep[7]]),
            0
        );

        // 3. EP0 GET_DESCRIPTOR(Device)
        s.write_all(&submit_hdr(
            1,
            USBIP_DIR_IN,
            0,
            18,
            USBIP_ISO_NONE,
            [0x80, 0x06, 0x00, 0x01, 0x00, 0x00, 18, 0],
        ))
        .unwrap();
        let mut ret = [0u8; 48];
        s.read_exact(&mut ret).unwrap();
        assert_eq!(
            u32::from_be_bytes([ret[0], ret[1], ret[2], ret[3]]),
            USBIP_RET_SUBMIT
        );
        let mut desc = [0u8; 18];
        s.read_exact(&mut desc).unwrap();
        assert_eq!(desc, DS5_DEVICE_DESC);

        // 4. EP0 SET_REPORT(Feature 0x08 — power off) must succeed to game without forwarding to BT
        s.write_all(&submit_hdr(
            2,
            USBIP_DIR_OUT,
            0,
            4,
            USBIP_ISO_NONE,
            [0x21, 0x09, 0x08, 0x03, 0x03, 0x00, 4, 0],
        ))
        .unwrap();
        s.write_all(&[0x08, 0x02, 0x00, 0x00]).unwrap();
        s.read_exact(&mut ret).unwrap();
        assert!(bt_rx.try_recv().is_err());

        // 5. EP4 IN waits for BT 0x31 input, receives USB 0x01
        s.write_all(&submit_hdr(3, USBIP_DIR_IN, 4, 64, USBIP_ISO_NONE, [0; 8]))
            .unwrap();
        thread::sleep(Duration::from_millis(30));
        let mut bt_in = [0u8; 78];
        bt_in[0] = 0x31;
        bt_in[2] = 0x55; // LX
        let mut crc = crc32fast::Hasher::new();
        crc.update(&[0xA1]);
        crc.update(&bt_in[..74]);
        bt_in[74..78].copy_from_slice(&crc.finalize().to_le_bytes());
        vds5.push_bt_report(9, &bt_in);

        s.read_exact(&mut ret).unwrap();
        let mut usb_in = [0u8; 64];
        s.read_exact(&mut usb_in).unwrap();
        assert_eq!(usb_in[0], 0x01);
        assert_eq!(usb_in[1], 0x55);

        // 6. EP3 OUT forwards game USB 0x02 report to BT thread
        let mut usb_out = [0u8; 48];
        usb_out[0] = 0x02;
        usb_out[45] = 0xAA;
        s.write_all(&submit_hdr(4, USBIP_DIR_OUT, 3, 48, USBIP_ISO_NONE, [0; 8]))
            .unwrap();
        s.write_all(&usb_out).unwrap();
        s.read_exact(&mut ret).unwrap();
        assert!(matches!(
            bt_rx.recv_timeout(Duration::from_secs(1)),
            Ok(BtOutMsg::Output02(ref d)) if d[45] == 0xAA
        ));

        // 7. EP0 SET_INTERFACE(IF1, alt 1) + EP1 ISO OUT feeds 3 kHz haptic queue
        s.write_all(&submit_hdr(
            5,
            USBIP_DIR_OUT,
            0,
            0,
            USBIP_ISO_NONE,
            [0x01, 0x0B, 0x01, 0x00, 0x01, 0x00, 0, 0],
        ))
        .unwrap();
        s.read_exact(&mut ret).unwrap();

        // 256 frames (4 ch * 2 bytes = 2048 B) with strong tone on ch 3 & 4
        let mut audio = Vec::with_capacity(256 * 8);
        for n in 0..256 {
            let v =
                ((2.0 * std::f32::consts::PI * 100.0 * n as f32 / 48000.0).sin() * 24000.0) as i16;
            audio.extend_from_slice(&0i16.to_le_bytes());
            audio.extend_from_slice(&0i16.to_le_bytes());
            audio.extend_from_slice(&v.to_le_bytes());
            audio.extend_from_slice(&(-v).to_le_bytes());
        }
        s.write_all(&submit_hdr(
            6,
            USBIP_DIR_OUT,
            1,
            audio.len() as u32,
            1,
            [0; 8],
        ))
        .unwrap();
        s.write_all(&audio).unwrap();
        let mut iso_desc = Vec::new();
        UsbIpIsoPacket {
            offset: 0,
            length: audio.len() as u32,
            actual_length: 0,
            status: 0,
        }
        .write_to(&mut iso_desc);
        s.write_all(&iso_desc).unwrap();
        s.read_exact(&mut ret).unwrap();
        let mut ret_iso = [0u8; 16];
        s.read_exact(&mut ret_iso).unwrap();
        assert!(!haptic_queue.lock().unwrap().is_empty());

        // 8. EP4 IN + CMD_UNLINK returns ECONNRESET
        s.write_all(&submit_hdr(7, USBIP_DIR_IN, 4, 64, USBIP_ISO_NONE, [0; 8]))
            .unwrap();
        let mut unl = [0u8; 48];
        unl[0..4].copy_from_slice(&USBIP_CMD_UNLINK.to_be_bytes());
        unl[4..8].copy_from_slice(&8u32.to_be_bytes());
        unl[20..24].copy_from_slice(&7u32.to_be_bytes());
        s.write_all(&unl).unwrap();
        s.read_exact(&mut ret).unwrap();
        assert_eq!(
            u32::from_be_bytes([ret[0], ret[1], ret[2], ret[3]]),
            USBIP_RET_UNLINK
        );
        assert_eq!(
            i32::from_be_bytes([ret[20], ret[21], ret[22], ret[23]]),
            USBIP_ECONNRESET
        );

        stop.store(true, Ordering::Release);
        drop(s);
        pacer.stop();
        let _ = TcpStream::connect(addr);
        let _ = srv_h.join();
        let _ = pacer_h.join();
    }
}
