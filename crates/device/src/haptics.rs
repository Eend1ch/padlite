//! Бесдрайверный USB Audio Haptics через пользовательский WASAPI Loopback.
//!
//! Захватывает системный аудиопоток Windows (`AUDCLNT_STREAMFLAGS_LOOPBACK`),
//! фильтрует низкие частоты (ФНЧ Баттерворта 2-го порядка) и выводит их строго
//! в 3-й и 4-й каналы 4-канального USB-аудиоустройства DualSense (каналы 1 и 2
//! всегда обнуляются). Никаких драйверов ядра или виртуальных аудиокабелей.
//!
//! Включает защиту от петли обратной связи (Audio Feedback Loop Guard): если
//! сам DualSense выбран устройством вывода Windows по умолчанию, захват
//! приостанавливается с понятным статусом `FeedbackLoopGuard`.

use std::collections::VecDeque;
use std::slice;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use padlite_core::{
    bt_haptics_is_silent, build_bt_haptics_32, build_bt_haptics_33, build_bt_haptics_39,
    render_4ch_haptics, AudioHapticsConfig, BiquadLowPass, BtHapticsDecimator, HapticsStatus,
    LinearResampler, BT_HAPTICS_CHUNK_BYTES, BT_HAPTICS_DOUBLE_CHUNK_BYTES, HAPTICS_SAMPLE_RATE,
};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioCaptureClient, IAudioClient, IAudioRenderClient, IMMDevice,
    IMMDeviceEnumerator, MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_LOOPBACK, DEVICE_STATE_ACTIVE, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
};
use windows::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
use windows::Win32::Media::Multimedia::{KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED, STGM_READ,
};
use windows_core::PWSTR;

use crate::{Device, DeviceError, Events, Hid, RawWriter};

const QUIT_TIMEOUT: Duration = Duration::from_millis(600);
const BUFFER_DURATION_100NS: i64 = 200_000; // 20 мс
const LOOP_CADENCE: Duration = Duration::from_millis(5);
const RETRY_INTERVAL: Duration = Duration::from_millis(1200);
const DEFAULT_CHECK_INTERVAL: Duration = Duration::from_millis(500);
const BT_SILENT_TAIL_PACKETS: u8 = 5;
const BT_MAX_QUEUE_BYTES: usize = BT_HAPTICS_DOUBLE_CHUNK_BYTES * 4;
const BT_PERIOD_SINGLE: Duration = Duration::from_micros(10_667);
const BT_PERIOD_DOUBLE: Duration = Duration::from_micros(21_333);

/// Целевое состояние движка, передаваемое из `Engine`.
#[derive(Clone, Default)]
pub struct HapticsTarget {
    pub config: AudioHapticsConfig,
    /// Подключён ли поддерживаемый контроллер (DualSense / DualSense Edge).
    pub has_supported_pad: bool,
    /// Подключён ли он сейчас по USB (4-канальный WASAPI 48 кГц).
    pub usb_connected: bool,
    /// Подключённый DualSense по Bluetooth в полном режиме (HID `0x33`/`0x32` 3 кГц).
    pub bt_device: Option<Device>,
    /// Есть DualSense по Bluetooth, но ещё не включён «Полный режим Bluetooth».
    pub bt_needs_full: bool,
    /// Включён ли Native Passthrough или виртуальный USB DualSense (приостанавливаем аудио-тактику).
    pub passthrough: bool,
}

enum Cmd {
    Update(HapticsTarget),
    Quit,
}

pub struct AudioHaptics {
    tx: Sender<Cmd>,
    status: Arc<AtomicU8>,
    finished: Receiver<()>,
}

impl AudioHaptics {
    pub fn start(events: Events) -> Result<Self, DeviceError> {
        let (tx, rx) = mpsc::channel();
        let (done_tx, finished) = mpsc::channel();
        let status = Arc::new(AtomicU8::new(encode_status(HapticsStatus::Off)));
        let status_bg = status.clone();
        thread::Builder::new()
            .name("padlite-haptics".into())
            .spawn(move || {
                run(rx, status_bg, events);
                let _ = done_tx.send(());
            })?;
        Ok(Self {
            tx,
            status,
            finished,
        })
    }

    pub fn update(&self, target: HapticsTarget) {
        let _ = self.tx.send(Cmd::Update(target));
    }

    pub fn status(&self) -> HapticsStatus {
        decode_status(self.status.load(Ordering::Relaxed))
    }
}

impl Drop for AudioHaptics {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Quit);
        let _ = self.finished.recv_timeout(QUIT_TIMEOUT);
    }
}

fn encode_status(s: HapticsStatus) -> u8 {
    match s {
        HapticsStatus::Off => 0,
        HapticsStatus::Active => 1,
        HapticsStatus::UsbRequired => 2,
        HapticsStatus::FeedbackLoopGuard => 3,
        HapticsStatus::NoEndpoint => 4,
        HapticsStatus::Unsupported => 5,
        HapticsStatus::Passthrough => 6,
        HapticsStatus::ActiveBt => 7,
        HapticsStatus::FullBtRequired => 8,
    }
}

fn decode_status(v: u8) -> HapticsStatus {
    match v {
        1 => HapticsStatus::Active,
        2 => HapticsStatus::UsbRequired,
        3 => HapticsStatus::FeedbackLoopGuard,
        4 => HapticsStatus::NoEndpoint,
        5 => HapticsStatus::Unsupported,
        6 => HapticsStatus::Passthrough,
        7 => HapticsStatus::ActiveBt,
        8 => HapticsStatus::FullBtRequired,
        _ => HapticsStatus::Off,
    }
}

fn set_status(slot: &AtomicU8, events: &Events, next: HapticsStatus) {
    let encoded = encode_status(next);
    if slot.swap(encoded, Ordering::Relaxed) != encoded {
        events.wake();
    }
}

struct Com;

impl Com {
    fn new() -> windows_core::Result<Self> {
        // SAFETY: вызывается один раз в фоновом потоке; пара вызову в `drop`.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
        Ok(Self)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: все COM-объекты потока уже освобождены перед выходом из `run`.
        unsafe { CoUninitialize() };
    }
}

struct FormatInfo {
    channels: usize,
    sample_rate: u32,
    is_float: bool,
    bits_per_sample: u16,
}

fn inspect_format(fmt: &WAVEFORMATEX) -> FormatInfo {
    let is_float = if fmt.wFormatTag == WAVE_FORMAT_IEEE_FLOAT as u16 {
        true
    } else if fmt.wFormatTag == WAVE_FORMAT_EXTENSIBLE as u16 && fmt.cbSize >= 22 {
        // SAFETY: `cbSize >= 22` гарантирует, что за `WAVEFORMATEX` лежит `WAVEFORMATEXTENSIBLE`.
        let ext = unsafe { &*(fmt as *const WAVEFORMATEX as *const WAVEFORMATEXTENSIBLE) };
        let sub = ext.SubFormat;
        sub == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
    } else {
        false
    };
    FormatInfo {
        channels: usize::from(fmt.nChannels),
        sample_rate: fmt.nSamplesPerSec,
        is_float,
        bits_per_sample: fmt.wBitsPerSample,
    }
}

fn pwstr_to_string_and_free(ptr: PWSTR) -> String {
    if ptr.is_null() {
        return String::new();
    }
    // SAFETY: строка выделена Core Audio через CoTaskMemAlloc и оканчивается нулём.
    let s = unsafe { ptr.to_string().unwrap_or_default() };
    unsafe { CoTaskMemFree(Some(ptr.0.cast())) };
    s
}

fn device_id(device: &IMMDevice) -> windows_core::Result<String> {
    // SAFETY: `device` валиден в текущем потоке COM.
    let raw = unsafe { device.GetId()? };
    Ok(pwstr_to_string_and_free(raw))
}

fn device_friendly_name(device: &IMMDevice) -> Option<String> {
    // SAFETY: стандартное чтение `PKEY_Device_FriendlyName` из `IPropertyStore`.
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        let prop = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
        Some(prop.to_string())
    }
}

/// Ищет активный 4-канальный USB-выход DualSense (`Wireless Controller` / `DualSense`).
fn find_dualsense_endpoint(
    enumerator: &IMMDeviceEnumerator,
) -> windows_core::Result<Option<(IMMDevice, String)>> {
    // SAFETY: вызовы Core Audio в COM-потоке.
    unsafe {
        let collection = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        let count = collection.GetCount()?;
        for i in 0..count {
            let Ok(dev) = collection.Item(i) else {
                continue;
            };
            let Some(name) = device_friendly_name(&dev) else {
                continue;
            };
            let lower = name.to_ascii_lowercase();
            if !lower.contains("wireless controller") && !lower.contains("dualsense") {
                continue;
            }
            let Ok(client): windows_core::Result<IAudioClient> = dev.Activate(CLSCTX_ALL, None)
            else {
                continue;
            };
            let Ok(fmt_ptr) = client.GetMixFormat() else {
                continue;
            };
            let fmt = inspect_format(&*fmt_ptr);
            CoTaskMemFree(Some(fmt_ptr.cast()));
            if fmt.channels >= 4 && fmt.sample_rate == HAPTICS_SAMPLE_RATE {
                if let Ok(id) = device_id(&dev) {
                    return Ok(Some((dev, id)));
                }
            }
        }
    }
    Ok(None)
}

fn run(rx: Receiver<Cmd>, status: Arc<AtomicU8>, events: Events) {
    let Ok(_com) = Com::new() else {
        set_status(&status, &events, HapticsStatus::NoEndpoint);
        return;
    };
    // SAFETY: создание системного перечислителя аудиоустройств в COM-потоке.
    let Ok(enumerator): windows_core::Result<IMMDeviceEnumerator> =
        (unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) })
    else {
        set_status(&status, &events, HapticsStatus::NoEndpoint);
        return;
    };

    let mut target = HapticsTarget::default();
    let mut scratch = ScratchBuffers::new();

    loop {
        if !target.config.enabled {
            set_status(&status, &events, HapticsStatus::Off);
            match rx.recv() {
                Ok(Cmd::Update(next)) => {
                    target = next;
                    continue;
                }
                Ok(Cmd::Quit) | Err(_) => return,
            }
        }
        if target.passthrough {
            set_status(&status, &events, HapticsStatus::Passthrough);
            match rx.recv() {
                Ok(Cmd::Update(next)) => {
                    target = next;
                    continue;
                }
                Ok(Cmd::Quit) | Err(_) => return,
            }
        }
        if !target.has_supported_pad {
            set_status(&status, &events, HapticsStatus::Unsupported);
            match rx.recv() {
                Ok(Cmd::Update(next)) => {
                    target = next;
                    continue;
                }
                Ok(Cmd::Quit) | Err(_) => return,
            }
        }
        if !target.usb_connected {
            if let Some(bt_dev) = target.bt_device.clone() {
                // SAFETY: вызов в COM-потоке.
                let default_dev =
                    match unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) } {
                        Ok(d) => d,
                        Err(_) => {
                            set_status(&status, &events, HapticsStatus::NoEndpoint);
                            if !wait_or_update(&rx, &mut target, RETRY_INTERVAL) {
                                return;
                            }
                            continue;
                        }
                    };
                let default_id = device_id(&default_dev).unwrap_or_default();
                let Ok(hid) = Hid::new() else {
                    set_status(&status, &events, HapticsStatus::NoEndpoint);
                    if !wait_or_update(&rx, &mut target, RETRY_INTERVAL) {
                        return;
                    }
                    continue;
                };
                let Ok(writer) = hid.raw_writer(&bt_dev) else {
                    set_status(&status, &events, HapticsStatus::NoEndpoint);
                    if !wait_or_update(&rx, &mut target, RETRY_INTERVAL) {
                        return;
                    }
                    continue;
                };
                match stream_bt_loop(
                    &enumerator,
                    &default_dev,
                    &default_id,
                    &bt_dev,
                    writer,
                    &rx,
                    &mut target,
                    &status,
                    &events,
                    &mut scratch,
                ) {
                    StreamExit::Quit => return,
                    StreamExit::Reevaluate => continue,
                    StreamExit::Error => {
                        set_status(&status, &events, HapticsStatus::NoEndpoint);
                        if !wait_or_update(&rx, &mut target, RETRY_INTERVAL) {
                            return;
                        }
                        continue;
                    }
                }
            }
            if target.bt_needs_full {
                set_status(&status, &events, HapticsStatus::FullBtRequired);
            } else {
                set_status(&status, &events, HapticsStatus::UsbRequired);
            }
            match rx.recv() {
                Ok(Cmd::Update(next)) => {
                    target = next;
                    continue;
                }
                Ok(Cmd::Quit) | Err(_) => return,
            }
        }

        // Ищем 4-канальный USB-интерфейс DualSense и сравниваем с системным устройством вывода.
        let dualsense = match find_dualsense_endpoint(&enumerator) {
            Ok(Some(found)) => found,
            Ok(None) | Err(_) => {
                set_status(&status, &events, HapticsStatus::NoEndpoint);
                if !wait_or_update(&rx, &mut target, RETRY_INTERVAL) {
                    return;
                }
                continue;
            }
        };

        // SAFETY: вызов в COM-потоке.
        let default_dev = match unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) } {
            Ok(d) => d,
            Err(_) => {
                set_status(&status, &events, HapticsStatus::NoEndpoint);
                if !wait_or_update(&rx, &mut target, RETRY_INTERVAL) {
                    return;
                }
                continue;
            }
        };
        let default_id = device_id(&default_dev).unwrap_or_default();

        // Защита от петли обратной связи: нельзя захватывать звук с самого DualSense!
        if !default_id.is_empty() && default_id.eq_ignore_ascii_case(&dualsense.1) {
            set_status(&status, &events, HapticsStatus::FeedbackLoopGuard);
            if !wait_or_update(&rx, &mut target, RETRY_INTERVAL) {
                return;
            }
            continue;
        }

        match stream_loop(
            &enumerator,
            &default_dev,
            &default_id,
            &dualsense.0,
            &rx,
            &mut target,
            &status,
            &events,
            &mut scratch,
        ) {
            StreamExit::Quit => return,
            StreamExit::Reevaluate => continue,
            StreamExit::Error => {
                set_status(&status, &events, HapticsStatus::NoEndpoint);
                if !wait_or_update(&rx, &mut target, RETRY_INTERVAL) {
                    return;
                }
            }
        }
    }
}

fn wait_or_update(rx: &Receiver<Cmd>, target: &mut HapticsTarget, wait: Duration) -> bool {
    match rx.recv_timeout(wait) {
        Ok(Cmd::Update(next)) => {
            *target = next;
            true
        }
        Ok(Cmd::Quit) | Err(RecvTimeoutError::Disconnected) => false,
        Err(RecvTimeoutError::Timeout) => true,
    }
}

enum StreamExit {
    Quit,
    Reevaluate,
    Error,
}

/// Предварительно выделенные буферы: ноль аллокаций в основном аудиоцикле.
struct ScratchBuffers {
    capture_f32: Vec<f32>,
    stereo_48k: Vec<f32>,
    out_4ch: Vec<f32>,
    bt_pcm: Vec<u8>,
}

impl ScratchBuffers {
    fn new() -> Self {
        Self {
            capture_f32: Vec::with_capacity(8192),
            stereo_48k: Vec::with_capacity(8192),
            out_4ch: Vec::with_capacity(16384),
            bt_pcm: Vec::with_capacity(1024),
        }
    }
}

struct ActiveCapture {
    cap_client: IAudioClient,
}

impl Drop for ActiveCapture {
    fn drop(&mut self) {
        // SAFETY: останавливаем поток захвата перед освобождением COM-объекта.
        unsafe {
            let _ = self.cap_client.Stop();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BtReportMode {
    /// 0x33 (206 B, 2×64 B, 21.33 мс) — вдвое меньше трафика Bluetooth.
    Report33,
    /// 0x32 (142 B, 1×64 B, 10.67 мс) — формат SAxense, максимальная совместимость.
    Report32,
    /// 0x39 (547 B, 2×64 B, 21.33 мс) — запасной формат DS5Dongle.
    Report39,
}

impl BtReportMode {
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

    fn counter_step(self) -> u8 {
        match self {
            Self::Report32 => 1,
            Self::Report33 | Self::Report39 => 2,
        }
    }
}

struct BtHapticsSender {
    writer: RawWriter,
    mode: BtReportMode,
    seq: u8,
    counter: u8,
    silent_run: u8,
}

impl BtHapticsSender {
    fn new(writer: RawWriter) -> Self {
        Self {
            writer,
            mode: BtReportMode::Report33,
            seq: 0,
            counter: 0,
            silent_run: BT_SILENT_TAIL_PACKETS,
        }
    }

    fn write_chunk(&mut self, pcm: &[u8]) -> Result<(), DeviceError> {
        let silent = bt_haptics_is_silent(pcm);
        if silent {
            if self.silent_run >= BT_SILENT_TAIL_PACKETS {
                return Ok(());
            }
            self.silent_run += 1;
        } else {
            self.silent_run = 0;
        }
        self.write_raw_chunk(pcm)
    }

    fn write_silence_stop(&mut self) {
        if self.silent_run >= BT_SILENT_TAIL_PACKETS {
            return;
        }
        let zeros = [0u8; BT_HAPTICS_DOUBLE_CHUNK_BYTES];
        for _ in 0..2 {
            let chunk = &zeros[..self.mode.chunk_bytes()];
            let _ = self.write_raw_chunk(chunk);
        }
        self.silent_run = BT_SILENT_TAIL_PACKETS;
    }

    fn write_raw_chunk(&mut self, pcm: &[u8]) -> Result<(), DeviceError> {
        let seq = self.seq;
        self.seq = (self.seq + 1) & 0x0F;
        self.counter = self.counter.wrapping_add(self.mode.counter_step());

        match self.mode {
            BtReportMode::Report33 => {
                let mut block = [0u8; BT_HAPTICS_DOUBLE_CHUNK_BYTES];
                let n = pcm.len().min(block.len());
                block[..n].copy_from_slice(&pcm[..n]);
                let report = build_bt_haptics_33(seq, self.counter, &block);
                if self.writer.write(&report).is_ok() {
                    return Ok(());
                }
                // Если стек Bluetooth / прошивка не принимает 0x33, падаем на универсальный 0x32.
                self.mode = BtReportMode::Report32;
                let mut half = [0u8; BT_HAPTICS_CHUNK_BYTES];
                half.copy_from_slice(&block[..BT_HAPTICS_CHUNK_BYTES]);
                let fallback = build_bt_haptics_32(seq, self.counter, &half);
                if self.writer.write(&fallback).is_ok() {
                    return Ok(());
                }
                self.mode = BtReportMode::Report39;
                let full = build_bt_haptics_39(seq, self.counter, &block);
                self.writer.write(&full).map(drop)
            }
            BtReportMode::Report32 => {
                let mut half = [0u8; BT_HAPTICS_CHUNK_BYTES];
                let n = pcm.len().min(half.len());
                half[..n].copy_from_slice(&pcm[..n]);
                let report = build_bt_haptics_32(seq, self.counter, &half);
                self.writer.write(&report).map(drop)
            }
            BtReportMode::Report39 => {
                let mut block = [0u8; BT_HAPTICS_DOUBLE_CHUNK_BYTES];
                let n = pcm.len().min(block.len());
                block[..n].copy_from_slice(&pcm[..n]);
                let report = build_bt_haptics_39(seq, self.counter, &block);
                self.writer.write(&report).map(drop)
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn stream_bt_loop(
    enumerator: &IMMDeviceEnumerator,
    default_dev: &IMMDevice,
    default_id: &str,
    bt_dev: &Device,
    writer: RawWriter,
    rx: &Receiver<Cmd>,
    target: &mut HapticsTarget,
    status: &AtomicU8,
    events: &Events,
    scratch: &mut ScratchBuffers,
) -> StreamExit {
    // SAFETY: вся работа с WASAPI идёт в одном COM-потоке с контролем времени жизни.
    unsafe {
        let Ok(cap_client): windows_core::Result<IAudioClient> =
            default_dev.Activate(CLSCTX_ALL, None)
        else {
            return StreamExit::Error;
        };
        let Ok(cap_fmt_ptr) = cap_client.GetMixFormat() else {
            return StreamExit::Error;
        };
        let cap_fmt = inspect_format(&*cap_fmt_ptr);
        let cap_init = cap_client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK,
            BUFFER_DURATION_100NS,
            0,
            cap_fmt_ptr,
            None,
        );
        CoTaskMemFree(Some(cap_fmt_ptr.cast()));
        if cap_init.is_err() || cap_fmt.channels == 0 {
            return StreamExit::Error;
        }
        let Ok(capture): windows_core::Result<IAudioCaptureClient> = cap_client.GetService() else {
            return StreamExit::Error;
        };
        if cap_client.Start().is_err() {
            return StreamExit::Error;
        }
        let _guard = ActiveCapture { cap_client };

        let mut resampler = LinearResampler::new(cap_fmt.sample_rate, HAPTICS_SAMPLE_RATE);
        let mut filter = BiquadLowPass::new(HAPTICS_SAMPLE_RATE, target.config.cutoff_hz);
        let mut decimator = BtHapticsDecimator::new_bass();
        let mut queue: VecDeque<u8> = VecDeque::with_capacity(BT_MAX_QUEUE_BYTES);
        let mut sender = BtHapticsSender::new(writer);
        let mut chunk_buf = [0u8; BT_HAPTICS_DOUBLE_CHUNK_BYTES];
        let mut next_send = Instant::now();
        let mut last_default_check = Instant::now();
        let bt_key = bt_dev.key();

        set_status(status, events, HapticsStatus::ActiveBt);

        loop {
            while let Ok(cmd) = rx.try_recv() {
                match cmd {
                    Cmd::Quit => {
                        sender.write_silence_stop();
                        return StreamExit::Quit;
                    }
                    Cmd::Update(next) => {
                        let same_bt = next.bt_device.as_ref().is_some_and(|d| d.key() == bt_key);
                        let keep_running = next.config.enabled
                            && next.has_supported_pad
                            && !next.usb_connected
                            && same_bt
                            && !next.passthrough;
                        *target = next;
                        if !keep_running {
                            sender.write_silence_stop();
                            return StreamExit::Reevaluate;
                        }
                        filter.configure(HAPTICS_SAMPLE_RATE, target.config.cutoff_hz);
                    }
                }
            }

            if last_default_check.elapsed() >= DEFAULT_CHECK_INTERVAL {
                last_default_check = Instant::now();
                let current_id = enumerator
                    .GetDefaultAudioEndpoint(eRender, eConsole)
                    .ok()
                    .and_then(|d| device_id(&d).ok())
                    .unwrap_or_default();
                if !current_id.eq_ignore_ascii_case(default_id) {
                    sender.write_silence_stop();
                    return StreamExit::Reevaluate;
                }
            }

            let gain = target.config.gain();
            loop {
                let Ok(packet_frames) = capture.GetNextPacketSize() else {
                    sender.write_silence_stop();
                    return StreamExit::Error;
                };
                if packet_frames == 0 {
                    break;
                }
                let mut data_ptr = std::ptr::null_mut();
                let mut num_frames = 0u32;
                let mut flags = 0u32;
                if capture
                    .GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
                    .is_err()
                {
                    sender.write_silence_stop();
                    return StreamExit::Error;
                }

                let sample_count = (num_frames as usize) * cap_fmt.channels;
                scratch.capture_f32.clear();
                if flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || data_ptr.is_null() {
                    scratch.capture_f32.resize(sample_count, 0.0);
                } else if cap_fmt.is_float && cap_fmt.bits_per_sample == 32 {
                    let src = slice::from_raw_parts(data_ptr as *const f32, sample_count);
                    scratch.capture_f32.extend_from_slice(src);
                } else if !cap_fmt.is_float && cap_fmt.bits_per_sample == 16 {
                    let src = slice::from_raw_parts(data_ptr as *const i16, sample_count);
                    for &s in src {
                        scratch.capture_f32.push(f32::from(s) / 32768.0);
                    }
                } else {
                    scratch.capture_f32.resize(sample_count, 0.0);
                }
                let _ = capture.ReleaseBuffer(num_frames);

                resampler.process(
                    &scratch.capture_f32,
                    cap_fmt.channels,
                    &mut scratch.stereo_48k,
                );
                scratch.bt_pcm.clear();
                decimator.process_system_audio(
                    &scratch.stereo_48k,
                    &mut filter,
                    gain,
                    &mut scratch.bt_pcm,
                );
                queue.extend(&scratch.bt_pcm);
                while queue.len() > BT_MAX_QUEUE_BYTES {
                    queue.pop_front();
                }
            }

            let now = Instant::now();
            let need = sender.mode.chunk_bytes();
            if queue.len() >= need && now >= next_send {
                for slot in &mut chunk_buf[..need] {
                    *slot = queue.pop_front().unwrap_or(0);
                }
                if sender.write_chunk(&chunk_buf[..need]).is_err() {
                    return StreamExit::Error;
                }
                let period = sender.mode.period();
                next_send = if now.saturating_duration_since(next_send) > Duration::from_millis(80)
                {
                    now + period
                } else {
                    next_send + period
                };
            }

            thread::sleep(LOOP_CADENCE);
        }
    }
}

struct ActiveStream {
    cap_client: IAudioClient,
    ren_client: IAudioClient,
}

impl Drop for ActiveStream {
    fn drop(&mut self) {
        // SAFETY: останавливаем оба потока перед освобождением COM-интерфейсов.
        unsafe {
            let _ = self.cap_client.Stop();
            let _ = self.ren_client.Stop();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn stream_loop(
    enumerator: &IMMDeviceEnumerator,
    default_dev: &IMMDevice,
    default_id: &str,
    dualsense_dev: &IMMDevice,
    rx: &Receiver<Cmd>,
    target: &mut HapticsTarget,
    status: &AtomicU8,
    events: &Events,
    scratch: &mut ScratchBuffers,
) -> StreamExit {
    // SAFETY: вся работа с WASAPI идёт в одном COM-потоке с контролем времени жизни.
    unsafe {
        let Ok(cap_client): windows_core::Result<IAudioClient> =
            default_dev.Activate(CLSCTX_ALL, None)
        else {
            return StreamExit::Error;
        };
        let Ok(cap_fmt_ptr) = cap_client.GetMixFormat() else {
            return StreamExit::Error;
        };
        let cap_fmt = inspect_format(&*cap_fmt_ptr);
        let cap_init = cap_client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK,
            BUFFER_DURATION_100NS,
            0,
            cap_fmt_ptr,
            None,
        );
        CoTaskMemFree(Some(cap_fmt_ptr.cast()));
        if cap_init.is_err() || cap_fmt.channels == 0 {
            return StreamExit::Error;
        }
        let Ok(capture): windows_core::Result<IAudioCaptureClient> = cap_client.GetService() else {
            return StreamExit::Error;
        };

        let Ok(ren_client): windows_core::Result<IAudioClient> =
            dualsense_dev.Activate(CLSCTX_ALL, None)
        else {
            return StreamExit::Error;
        };
        let Ok(ren_fmt_ptr) = ren_client.GetMixFormat() else {
            return StreamExit::Error;
        };
        let ren_fmt = inspect_format(&*ren_fmt_ptr);
        let ren_init = ren_client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            0,
            BUFFER_DURATION_100NS,
            0,
            ren_fmt_ptr,
            None,
        );
        CoTaskMemFree(Some(ren_fmt_ptr.cast()));
        if ren_init.is_err() || ren_fmt.channels < 4 {
            return StreamExit::Error;
        }
        let Ok(ren_buffer_frames) = ren_client.GetBufferSize() else {
            return StreamExit::Error;
        };
        let Ok(render): windows_core::Result<IAudioRenderClient> = ren_client.GetService() else {
            return StreamExit::Error;
        };

        if cap_client.Start().is_err() || ren_client.Start().is_err() {
            return StreamExit::Error;
        }
        let _guard = ActiveStream {
            cap_client,
            ren_client: ren_client.clone(),
        };

        let mut resampler = LinearResampler::new(cap_fmt.sample_rate, HAPTICS_SAMPLE_RATE);
        let mut filter = BiquadLowPass::new(HAPTICS_SAMPLE_RATE, target.config.cutoff_hz);
        let mut last_default_check = Instant::now();

        set_status(status, events, HapticsStatus::Active);

        loop {
            while let Ok(cmd) = rx.try_recv() {
                match cmd {
                    Cmd::Quit => return StreamExit::Quit,
                    Cmd::Update(next) => {
                        let keep_running = next.config.enabled
                            && next.has_supported_pad
                            && next.usb_connected
                            && !next.passthrough;
                        *target = next;
                        if !keep_running {
                            return StreamExit::Reevaluate;
                        }
                        filter.configure(HAPTICS_SAMPLE_RATE, target.config.cutoff_hz);
                    }
                }
            }

            if last_default_check.elapsed() >= DEFAULT_CHECK_INTERVAL {
                last_default_check = Instant::now();
                let current_id = enumerator
                    .GetDefaultAudioEndpoint(eRender, eConsole)
                    .ok()
                    .and_then(|d| device_id(&d).ok())
                    .unwrap_or_default();
                if !current_id.eq_ignore_ascii_case(default_id) {
                    return StreamExit::Reevaluate;
                }
            }

            let gain = target.config.gain();
            loop {
                let Ok(packet_frames) = capture.GetNextPacketSize() else {
                    return StreamExit::Error;
                };
                if packet_frames == 0 {
                    break;
                }
                let mut data_ptr = std::ptr::null_mut();
                let mut num_frames = 0u32;
                let mut flags = 0u32;
                if capture
                    .GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
                    .is_err()
                {
                    return StreamExit::Error;
                }

                let sample_count = (num_frames as usize) * cap_fmt.channels;
                scratch.capture_f32.clear();
                if flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || data_ptr.is_null() {
                    scratch.capture_f32.resize(sample_count, 0.0);
                } else if cap_fmt.is_float && cap_fmt.bits_per_sample == 32 {
                    let src = slice::from_raw_parts(data_ptr as *const f32, sample_count);
                    scratch.capture_f32.extend_from_slice(src);
                } else if !cap_fmt.is_float && cap_fmt.bits_per_sample == 16 {
                    let src = slice::from_raw_parts(data_ptr as *const i16, sample_count);
                    for &s in src {
                        scratch.capture_f32.push(f32::from(s) / 32768.0);
                    }
                } else {
                    scratch.capture_f32.resize(sample_count, 0.0);
                }

                let _ = capture.ReleaseBuffer(num_frames);

                resampler.process(
                    &scratch.capture_f32,
                    cap_fmt.channels,
                    &mut scratch.stereo_48k,
                );
                let out_frames = scratch.stereo_48k.len() / 2;
                if out_frames == 0 {
                    continue;
                }
                let needed_4ch = out_frames * 4;
                if scratch.out_4ch.len() < needed_4ch {
                    scratch.out_4ch.resize(needed_4ch, 0.0);
                }
                let written = render_4ch_haptics(
                    &scratch.stereo_48k,
                    &mut filter,
                    gain,
                    &mut scratch.out_4ch[..needed_4ch],
                );
                if written == 0 {
                    continue;
                }

                let Ok(padding) = ren_client.GetCurrentPadding() else {
                    return StreamExit::Error;
                };
                let available = ren_buffer_frames.saturating_sub(padding) as usize;
                let to_write = written.min(available);
                if to_write == 0 {
                    continue;
                }
                let Ok(dst_ptr) = render.GetBuffer(to_write as u32) else {
                    return StreamExit::Error;
                };
                let ren_ch = ren_fmt.channels;
                if ren_fmt.is_float && ren_fmt.bits_per_sample == 32 {
                    let dst = slice::from_raw_parts_mut(dst_ptr as *mut f32, to_write * ren_ch);
                    for i in 0..to_write {
                        let src = i * 4;
                        let base = i * ren_ch;
                        // Каналы 1 и 2 (динамик/наушники) строго нули!
                        dst[base] = 0.0;
                        dst[base + 1] = 0.0;
                        dst[base + 2] = scratch.out_4ch[src + 2];
                        dst[base + 3] = scratch.out_4ch[src + 3];
                        for extra in 4..ren_ch {
                            dst[base + extra] = 0.0;
                        }
                    }
                } else if !ren_fmt.is_float && ren_fmt.bits_per_sample == 16 {
                    let dst = slice::from_raw_parts_mut(dst_ptr as *mut i16, to_write * ren_ch);
                    for i in 0..to_write {
                        let src = i * 4;
                        let base = i * ren_ch;
                        dst[base] = 0;
                        dst[base + 1] = 0;
                        dst[base + 2] =
                            (scratch.out_4ch[src + 2].clamp(-1.0, 1.0) * 32767.0) as i16;
                        dst[base + 3] =
                            (scratch.out_4ch[src + 3].clamp(-1.0, 1.0) * 32767.0) as i16;
                        for extra in 4..ren_ch {
                            dst[base + extra] = 0;
                        }
                    }
                }
                if render.ReleaseBuffer(to_write as u32, 0).is_err() {
                    return StreamExit::Error;
                }
            }

            thread::sleep(LOOP_CADENCE);
        }
    }
}
