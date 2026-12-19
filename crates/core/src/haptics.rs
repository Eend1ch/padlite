//! Чистая DSP-логика для USB Audio Haptics (без Windows API).
//!
//! Захваченный через WASAPI Loopback системный звук преобразуется в стерео 48 кГц,
//! проходит через ФНЧ Баттерворта 2-го порядка (80–250 Гц), масштабируется по
//! интенсивности (0–200%), мягко ограничивается (`tanh`) и записывается строго в
//! каналы 3 и 4 (актуаторы DualSense); каналы 1 и 2 (динамик/наушники) обнуляются.

use std::f32::consts::{PI, SQRT_2};

use serde::{Deserialize, Serialize};

use crate::bt_crc;

/// Префикс CRC32 для выходных Bluetooth-отчётов DualSense (`DATA | Output`).
const BT_OUTPUT_PREFIX: u8 = 0xA2;
/// Частота дискретизации 4-канального аудиоинтерфейса DualSense по USB.
pub const HAPTICS_SAMPLE_RATE: u32 = 48_000;
/// Частота дискретизации Bluetooth-хаптики DualSense (`0x32` / `0x33` / `0x39`).
pub const BT_HAPTICS_SAMPLE_RATE: u32 = 3_000;
/// Коэффициент децимации `48000 / 3000 = 16`.
pub const BT_HAPTICS_DECIMATION: usize = (HAPTICS_SAMPLE_RATE / BT_HAPTICS_SAMPLE_RATE) as usize;
/// Один блок Bluetooth-хаптики: 32 стерео-сэмпла i8 = 64 байта (~10.67 мс).
pub const BT_HAPTICS_CHUNK_BYTES: usize = 64;
/// Двойной блок Bluetooth-хаптики: 64 стерео-сэмпла i8 = 128 байт (~21.33 мс).
pub const BT_HAPTICS_DOUBLE_CHUNK_BYTES: usize = BT_HAPTICS_CHUNK_BYTES * 2;
/// Длины выходных BT-отчётов хаптики с учётом ID и CRC32.
pub const BT_HAPTICS_REPORT_32_LEN: usize = 142;
pub const BT_HAPTICS_REPORT_33_LEN: usize = 206;
pub const BT_HAPTICS_REPORT_39_LEN: usize = 547;
/// Допустимые границы частоты среза ФНЧ (Гц).
pub const MIN_CUTOFF_HZ: u16 = 80;
pub const MAX_CUTOFF_HZ: u16 = 250;
pub const DEFAULT_CUTOFF_HZ: u16 = 160;
/// Допустимые границы интенсивности (%).
pub const MAX_INTENSITY_PCT: u16 = 200;
pub const DEFAULT_INTENSITY_PCT: u16 = 100;

/// Настройки USB Audio Haptics (сохраняются в профиле и глобальных настройках).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioHapticsConfig {
    pub enabled: bool,
    /// Интенсивность / усиление в процентах (`0..=200`, по умолчанию `100`).
    pub intensity: u16,
    /// Частота среза ФНЧ в Гц (`80..=250`, по умолчанию `160`).
    pub cutoff_hz: u16,
}

impl Default for AudioHapticsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            intensity: DEFAULT_INTENSITY_PCT,
            cutoff_hz: DEFAULT_CUTOFF_HZ,
        }
    }
}

impl AudioHapticsConfig {
    pub fn validate(&self) -> Result<(), String> {
        if self.intensity > MAX_INTENSITY_PCT {
            return Err(format!(
                "интенсивность аудио-тактики: от 0% до {MAX_INTENSITY_PCT}%"
            ));
        }
        if !(MIN_CUTOFF_HZ..=MAX_CUTOFF_HZ).contains(&self.cutoff_hz) {
            return Err(format!(
                "частота среза ФНЧ: от {MIN_CUTOFF_HZ} до {MAX_CUTOFF_HZ} Гц"
            ));
        }
        Ok(())
    }

    /// Коэффициент усиления `0.0..=2.0`.
    pub fn gain(&self) -> f32 {
        f32::from(self.intensity.min(MAX_INTENSITY_PCT)) / 100.0
    }
}

/// Текущее состояние движка Audio Haptics (USB 4-ch и Bluetooth 0x32/0x33).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HapticsStatus {
    #[default]
    Off,
    Active,
    ActiveBt,
    UsbRequired,
    FullBtRequired,
    FeedbackLoopGuard,
    NoEndpoint,
    Unsupported,
    Passthrough,
}

impl HapticsStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Active => "active",
            Self::ActiveBt => "active_bt",
            Self::UsbRequired => "usb_required",
            Self::FullBtRequired => "full_bt_required",
            Self::FeedbackLoopGuard => "feedback_loop_guard",
            Self::NoEndpoint => "no_endpoint",
            Self::Unsupported => "unsupported",
            Self::Passthrough => "passthrough",
        }
    }
}

/// Стерео ФНЧ Баттерворта 2-го порядка (Direct Form II Transposed), без аллокаций.
#[derive(Debug, Clone)]
pub struct BiquadLowPass {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1_l: f32,
    z2_l: f32,
    z1_r: f32,
    z2_r: f32,
    cutoff_hz: u16,
    sample_rate: u32,
}

impl BiquadLowPass {
    pub fn new(sample_rate: u32, cutoff_hz: u16) -> Self {
        let mut filter = Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1_l: 0.0,
            z2_l: 0.0,
            z1_r: 0.0,
            z2_r: 0.0,
            cutoff_hz: 0,
            sample_rate: 0,
        };
        filter.configure(sample_rate, cutoff_hz);
        filter
    }

    /// ФНЧ с произвольной частотой среза (например, 1150 Гц для антиалиасинга игровой HD-хаптики 48→3 кГц).
    pub fn new_raw(sample_rate: u32, cutoff_hz: f32) -> Self {
        let sr = sample_rate.max(8_000);
        let fc = cutoff_hz.clamp(20.0, (sr as f32) * 0.45);
        let omega = 2.0 * PI * (fc / sr as f32);
        let cos_w = omega.cos();
        let sin_w = omega.sin();
        let alpha = sin_w / SQRT_2;
        let a0 = 1.0 + alpha;
        let b0 = ((1.0 - cos_w) * 0.5) / a0;
        Self {
            b0,
            b1: (1.0 - cos_w) / a0,
            b2: b0,
            a1: (-2.0 * cos_w) / a0,
            a2: (1.0 - alpha) / a0,
            z1_l: 0.0,
            z2_l: 0.0,
            z1_r: 0.0,
            z2_r: 0.0,
            cutoff_hz: fc.round() as u16,
            sample_rate: sr,
        }
    }

    /// Пересчитывает коэффициенты, если изменилась частота дискретизации или срез.
    pub fn configure(&mut self, sample_rate: u32, cutoff_hz: u16) {
        let sr = sample_rate.max(8_000);
        let fc = cutoff_hz.clamp(MIN_CUTOFF_HZ, MAX_CUTOFF_HZ);
        if self.sample_rate == sr && self.cutoff_hz == fc {
            return;
        }
        self.sample_rate = sr;
        self.cutoff_hz = fc;

        let omega = 2.0 * PI * (f32::from(fc) / sr as f32);
        let cos_w = omega.cos();
        let sin_w = omega.sin();
        // Q = 1 / sqrt(2) для максимально плоской АЧХ Баттерворта.
        let alpha = sin_w / SQRT_2;

        let a0 = 1.0 + alpha;
        self.b0 = ((1.0 - cos_w) * 0.5) / a0;
        self.b1 = (1.0 - cos_w) / a0;
        self.b2 = self.b0;
        self.a1 = (-2.0 * cos_w) / a0;
        self.a2 = (1.0 - alpha) / a0;
    }

    pub fn reset(&mut self) {
        self.z1_l = 0.0;
        self.z2_l = 0.0;
        self.z1_r = 0.0;
        self.z2_r = 0.0;
    }

    #[inline]
    pub fn process_stereo(&mut self, left: f32, right: f32) -> (f32, f32) {
        let yl = self.b0 * left + self.z1_l;
        self.z1_l = self.b1 * left - self.a1 * yl + self.z2_l;
        self.z2_l = self.b2 * left - self.a2 * yl;

        let yr = self.b0 * right + self.z1_r;
        self.z1_r = self.b1 * right - self.a1 * yr + self.z2_r;
        self.z2_r = self.b2 * right - self.a2 * yr;

        (yl, yr)
    }
}

/// Мягкое ограничение, защищающее актуаторы от жёсткого клиппинга.
#[inline]
pub fn soft_clip(sample: f32) -> f32 {
    if !sample.is_finite() {
        return 0.0;
    }
    sample.tanh()
}

/// Простой потоковый линейный ресемплер в стерео 48 кГц без аллокаций внутри цикла.
#[derive(Debug, Clone)]
pub struct LinearResampler {
    src_rate: u32,
    dst_rate: u32,
    phase: f64,
    prev_l: f32,
    prev_r: f32,
    has_prev: bool,
}

impl LinearResampler {
    pub fn new(src_rate: u32, dst_rate: u32) -> Self {
        Self {
            src_rate: src_rate.max(8_000),
            dst_rate: dst_rate.max(8_000),
            phase: 0.0,
            prev_l: 0.0,
            prev_r: 0.0,
            has_prev: false,
        }
    }

    pub fn reset(&mut self) {
        self.phase = 0.0;
        self.prev_l = 0.0;
        self.prev_r = 0.0;
        self.has_prev = false;
    }

    /// Преобразует входной блок (`src_channels >= 1`, interleaved f32) в стерео с частотой `dst_rate`.
    /// Записывает пары `(L, R)` в `out_stereo` (предварительно очищая его, но сохраняя capacity).
    pub fn process(&mut self, src: &[f32], src_channels: usize, out_stereo: &mut Vec<f32>) {
        out_stereo.clear();
        if src_channels == 0 || src.len() < src_channels {
            return;
        }
        let frames = src.len() / src_channels;
        if frames == 0 {
            return;
        }
        let sample_lr = |frame_idx: usize| -> (f32, f32) {
            let base = frame_idx * src_channels;
            let l = src[base];
            let r = if src_channels >= 2 { src[base + 1] } else { l };
            (l, r)
        };

        if self.src_rate == self.dst_rate {
            for f in 0..frames {
                let (l, r) = sample_lr(f);
                out_stereo.push(l);
                out_stereo.push(r);
            }
            let (last_l, last_r) = sample_lr(frames - 1);
            self.prev_l = last_l;
            self.prev_r = last_r;
            self.has_prev = true;
            return;
        }

        let step = f64::from(self.src_rate) / f64::from(self.dst_rate);
        if !self.has_prev {
            let (l0, r0) = sample_lr(0);
            self.prev_l = l0;
            self.prev_r = r0;
            self.has_prev = true;
        }

        let mut pos = self.phase;
        let max_pos = frames as f64;
        while pos < max_pos {
            let idx = pos.floor() as isize;
            let frac = (pos - idx as f64) as f32;
            let (l0, r0) = if idx <= 0 {
                (self.prev_l, self.prev_r)
            } else {
                sample_lr((idx as usize).min(frames - 1))
            };
            let (l1, r1) = sample_lr((idx.max(0) as usize).min(frames - 1));
            out_stereo.push(l0 + (l1 - l0) * frac);
            out_stereo.push(r0 + (r1 - r0) * frac);
            pos += step;
        }
        self.phase = pos - max_pos;
        let (last_l, last_r) = sample_lr(frames - 1);
        self.prev_l = last_l;
        self.prev_r = last_r;
    }
}

/// Преобразует стерео-поток 48 кГц в 4-канальный буфер DualSense:
/// - Каналы 1 и 2 (динамик/выход на наушники) **строго 0.0**
/// - Каналы 3 и 4 (левый и правый виброактуаторы) — отфильтрованный бас + усиление + soft-clip.
///
/// Возвращает количество записанных 4-канальных фреймов.
pub fn render_4ch_haptics(
    stereo_48k: &[f32],
    filter: &mut BiquadLowPass,
    gain: f32,
    out_4ch: &mut [f32],
) -> usize {
    let stereo_frames = stereo_48k.len() / 2;
    let max_out_frames = out_4ch.len() / 4;
    let frames = stereo_frames.min(max_out_frames);
    let gain = gain.clamp(0.0, 2.0);
    for i in 0..frames {
        let (fl, fr) = filter.process_stereo(stereo_48k[i * 2], stereo_48k[i * 2 + 1]);
        let hl = soft_clip(fl * gain);
        let hr = soft_clip(fr * gain);
        let dst = i * 4;
        out_4ch[dst] = 0.0;
        out_4ch[dst + 1] = 0.0;
        out_4ch[dst + 2] = hl;
        out_4ch[dst + 3] = hr;
    }
    frames
}

/// Потоковый дециматор 48 кГц стерео `f32` → 3 кГц стерео `i8` (интерливинг `L, R`)
/// для Bluetooth-хаптики DualSense (`0x32` / `0x33`), без аллокаций в рабочем цикле.
#[derive(Debug, Clone)]
pub struct BtHapticsDecimator {
    acc_l: f32,
    acc_r: f32,
    count: usize,
    /// Опциональный 4-полюсный антиалиасинг ~1150 Гц (для широкополосной игровой HD-хаптики).
    aa1: Option<BiquadLowPass>,
    aa2: Option<BiquadLowPass>,
}

impl BtHapticsDecimator {
    /// Для системного звука, который уже отфильтрован басовым ФНЧ (`80..250 Гц`).
    pub fn new_bass() -> Self {
        Self {
            acc_l: 0.0,
            acc_r: 0.0,
            count: 0,
            aa1: None,
            aa2: None,
        }
    }

    /// Для широкополосной игровой HD-хаптики 48 кГц (каналы 3 и 4 виртуального USB DualSense):
    /// мягко режет выше ~1150 Гц (Найквист 3 кГц = 1.5 кГц), сохраняя тонкую текстуру вибрации.
    pub fn new_hd_game() -> Self {
        Self {
            acc_l: 0.0,
            acc_r: 0.0,
            count: 0,
            aa1: Some(BiquadLowPass::new_raw(HAPTICS_SAMPLE_RATE, 1150.0)),
            aa2: Some(BiquadLowPass::new_raw(HAPTICS_SAMPLE_RATE, 1150.0)),
        }
    }

    pub fn reset(&mut self) {
        self.acc_l = 0.0;
        self.acc_r = 0.0;
        self.count = 0;
        if let Some(f) = &mut self.aa1 {
            f.reset();
        }
        if let Some(f) = &mut self.aa2 {
            f.reset();
        }
    }

    #[inline]
    fn push_frame(&mut self, mut l: f32, mut r: f32, out_pcm: &mut Vec<u8>) {
        if let Some(f1) = &mut self.aa1 {
            (l, r) = f1.process_stereo(l, r);
        }
        if let Some(f2) = &mut self.aa2 {
            (l, r) = f2.process_stereo(l, r);
        }
        self.acc_l += l;
        self.acc_r += r;
        self.count += 1;
        if self.count >= BT_HAPTICS_DECIMATION {
            let inv = 1.0 / (BT_HAPTICS_DECIMATION as f32);
            let sl = (self.acc_l * inv).clamp(-1.0, 1.0);
            let sr = (self.acc_r * inv).clamp(-1.0, 1.0);
            let bl = (sl * 127.0).round().clamp(-128.0, 127.0) as i8;
            let br = (sr * 127.0).round().clamp(-128.0, 127.0) as i8;
            out_pcm.push(bl as u8);
            out_pcm.push(br as u8);
            self.acc_l = 0.0;
            self.acc_r = 0.0;
            self.count = 0;
        }
    }

    /// Фильтрует стерео 48 кГц через `filter` + `gain` + `soft_clip` и дописывает байты 3 кГц i8 в `out_pcm`.
    pub fn process_system_audio(
        &mut self,
        stereo_48k: &[f32],
        filter: &mut BiquadLowPass,
        gain: f32,
        out_pcm: &mut Vec<u8>,
    ) {
        let frames = stereo_48k.len() / 2;
        let gain = gain.clamp(0.0, 2.0);
        for i in 0..frames {
            let (fl, fr) = filter.process_stereo(stereo_48k[i * 2], stereo_48k[i * 2 + 1]);
            self.push_frame(soft_clip(fl * gain), soft_clip(fr * gain), out_pcm);
        }
    }

    /// Извлекает каналы 3 и 4 (актуаторы) из 4-канального 48 кГц 16-битного USB-потока игры (LE `i16`)
    /// и дописывает байты 3 кГц i8 в `out_pcm`.
    pub fn process_usb_4ch_i16(&mut self, pcm_4ch_le: &[u8], out_pcm: &mut Vec<u8>) {
        // 1 фрейм = 4 канала × 2 байта = 8 байт: [ch0_L, ch1_R, ch2_HapticL, ch3_HapticR].
        for frame in pcm_4ch_le.as_chunks::<8>().0 {
            let hl = i16::from_le_bytes([frame[4], frame[5]]) as f32 / 32768.0;
            let hr = i16::from_le_bytes([frame[6], frame[7]]) as f32 / 32768.0;
            self.push_frame(hl, hr, out_pcm);
        }
    }
}

/// `true`, если буфер хаптики фактически пустой (тишина или цифровой шум `|s| <= 1`).
pub fn bt_haptics_is_silent(pcm: &[u8]) -> bool {
    pcm.iter().all(|&b| (b as i8).unsigned_abs() <= 1)
}

/// Собирает Bluetooth-отчёт хаптики `0x32` (142 байта, 1 блок = 64 байта ≈ 10.67 мс, формат SAxense).
pub fn build_bt_haptics_32(
    seq: u8,
    counter: u8,
    pcm: &[u8; BT_HAPTICS_CHUNK_BYTES],
) -> [u8; BT_HAPTICS_REPORT_32_LEN] {
    let mut buf = [0u8; BT_HAPTICS_REPORT_32_LEN];
    buf[0] = 0x32;
    buf[1] = (seq & 0x0F) << 4;
    // Подпакет 0x11 (audio control): [0x11 | 0x80, len=7, flags=0xFE, 0,0,0,0, 0xFF, counter]
    buf[2..11].copy_from_slice(&[0x91, 7, 0xFE, 0, 0, 0, 0, 0xFF, counter]);
    // Подпакет 0x12 (haptics): [0x12 | 0x80, len=64] + 64 байта PCM
    buf[11] = 0x92;
    buf[12] = BT_HAPTICS_CHUNK_BYTES as u8;
    buf[13..77].copy_from_slice(pcm);
    let crc = bt_crc(BT_OUTPUT_PREFIX, &buf[..BT_HAPTICS_REPORT_32_LEN - 4]);
    buf[BT_HAPTICS_REPORT_32_LEN - 4..].copy_from_slice(&crc);
    buf
}

/// Собирает Bluetooth-отчёт хаптики `0x33` (206 байт, 2 блока = 128 байт ≈ 21.33 мс, ~47 Гц).
/// Экономит полосу Bluetooth вдвое по сравнению с `0x32` (`counter` увеличивается на `+2`).
pub fn build_bt_haptics_33(
    seq: u8,
    counter: u8,
    pcm: &[u8; BT_HAPTICS_DOUBLE_CHUNK_BYTES],
) -> [u8; BT_HAPTICS_REPORT_33_LEN] {
    let mut buf = [0u8; BT_HAPTICS_REPORT_33_LEN];
    fill_double_haptics_report(&mut buf, 0x33, seq, counter, pcm);
    buf
}

/// Запасной отчёт `0x39` (547 байт, 2 блока = 128 байт), если стек BT не принимает `0x33`.
pub fn build_bt_haptics_39(
    seq: u8,
    counter: u8,
    pcm: &[u8; BT_HAPTICS_DOUBLE_CHUNK_BYTES],
) -> [u8; BT_HAPTICS_REPORT_39_LEN] {
    let mut buf = [0u8; BT_HAPTICS_REPORT_39_LEN];
    fill_double_haptics_report(&mut buf, 0x39, seq, counter, pcm);
    buf
}

fn fill_double_haptics_report(
    buf: &mut [u8],
    report_id: u8,
    seq: u8,
    counter: u8,
    pcm: &[u8; BT_HAPTICS_DOUBLE_CHUNK_BYTES],
) {
    let len = buf.len();
    buf[0] = report_id;
    buf[1] = (seq & 0x0F) << 4;
    // Подпакет 0x11 (DS5Dongle/DS-HapticLink): [0x91, 6, 0x7E, 48, 48, 48, 48, counter]
    buf[2..10].copy_from_slice(&[0x91, 6, 0x7E, 48, 48, 48, 48, counter]);
    // Подпакет 0x12 с флагом 0x40 (2×64 байта): [0xD2, 64] + 128 байт PCM
    buf[10] = 0xD2;
    buf[11] = BT_HAPTICS_CHUNK_BYTES as u8;
    buf[12..140].copy_from_slice(pcm);
    let crc = bt_crc(BT_OUTPUT_PREFIX, &buf[..len - 4]);
    buf[len - 4..].copy_from_slice(&crc);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine_rms(freq_hz: f32, cutoff_hz: u16) -> f32 {
        let mut filter = BiquadLowPass::new(HAPTICS_SAMPLE_RATE, cutoff_hz);
        let total = 4800; // 100 мс
        let settle = 1200;
        let mut sum_sq = 0.0f32;
        let mut count = 0usize;
        for n in 0..total {
            let t = n as f32 / HAPTICS_SAMPLE_RATE as f32;
            let s = (2.0 * PI * freq_hz * t).sin();
            let (out_l, _) = filter.process_stereo(s, s);
            if n >= settle {
                sum_sq += out_l * out_l;
                count += 1;
            }
        }
        (sum_sq / count as f32).sqrt()
    }

    #[test]
    fn low_pass_passes_bass_and_attenuates_highs() {
        let bass = sine_rms(60.0, 160);
        let highs = sine_rms(4000.0, 160);
        assert!(bass > 0.65, "60 Hz bass should pass through, got {bass}");
        assert!(
            highs < 0.02,
            "4 kHz tone should be strongly attenuated, got {highs}"
        );
    }

    #[test]
    fn render_4ch_keeps_speaker_channels_zero_and_soft_clips() {
        let mut filter = BiquadLowPass::new(HAPTICS_SAMPLE_RATE, 160);
        // Постоянный сильный сигнал 50 Гц для прогрева фильтра
        let mut stereo = Vec::with_capacity(960 * 2);
        for n in 0..960 {
            let s = (2.0 * PI * 50.0 * (n as f32 / HAPTICS_SAMPLE_RATE as f32)).sin() * 2.5;
            stereo.push(s);
            stereo.push(-s);
        }
        let mut out = vec![99.0f32; 960 * 4];
        let written = render_4ch_haptics(&stereo, &mut filter, 2.0, &mut out);
        assert_eq!(written, 960);
        let mut max_haptic = 0.0f32;
        for frame in out.as_chunks::<4>().0 {
            assert_eq!(frame[0], 0.0, "Channel 1 must always be zero");
            assert_eq!(frame[1], 0.0, "Channel 2 must always be zero");
            assert!(frame[2].abs() <= 1.0);
            assert!(frame[3].abs() <= 1.0);
            max_haptic = max_haptic.max(frame[2].abs());
        }
        assert!(max_haptic > 0.7, "Haptic channel should carry bass signal");
    }

    #[test]
    fn resampler_matches_target_frame_count() {
        let mut rs = LinearResampler::new(44_100, HAPTICS_SAMPLE_RATE);
        let src = vec![0.5f32; 441 * 2]; // 10 мс при 44.1 кГц
        let mut out = Vec::with_capacity(1024);
        rs.process(&src, 2, &mut out);
        let frames = out.len() / 2;
        assert!(
            (478..=482).contains(&frames),
            "expected ~480 frames for 10ms @ 48kHz, got {frames}"
        );
    }

    #[test]
    fn config_validation_bounds() {
        assert!(AudioHapticsConfig::default().validate().is_ok());
        assert!(AudioHapticsConfig {
            enabled: true,
            intensity: 201,
            cutoff_hz: 160,
        }
        .validate()
        .is_err());
        assert!(AudioHapticsConfig {
            enabled: true,
            intensity: 100,
            cutoff_hz: 50,
        }
        .validate()
        .is_err());
    }

    #[test]
    fn bt_haptics_decimator_produces_exact_3khz_rate_and_extracts_usb_ch34() {
        let mut dec = BtHapticsDecimator::new_hd_game();
        // 512 фреймов @ 48 кГц = 32 фрейма @ 3 кГц = 64 байта PCM.
        let mut usb_4ch = Vec::with_capacity(512 * 8);
        for n in 0..512 {
            let s = (2.0 * PI * 120.0 * (n as f32 / HAPTICS_SAMPLE_RATE as f32)).sin();
            let v = (s * 24000.0) as i16;
            // Каналы 0 и 1 — шум/музыка (должны игнорироваться)
            usb_4ch.extend_from_slice(&30000i16.to_le_bytes());
            usb_4ch.extend_from_slice(&(-30000i16).to_le_bytes());
            // Каналы 2 и 3 — HD-хаптика
            usb_4ch.extend_from_slice(&v.to_le_bytes());
            usb_4ch.extend_from_slice(&(-v).to_le_bytes());
        }
        let mut pcm = Vec::new();
        dec.process_usb_4ch_i16(&usb_4ch, &mut pcm);
        assert_eq!(pcm.len(), BT_HAPTICS_CHUNK_BYTES);
        assert!(!bt_haptics_is_silent(&pcm));
        let peak = pcm
            .iter()
            .map(|&b| (b as i8).unsigned_abs())
            .max()
            .unwrap_or(0);
        assert!(peak > 50, "expected strong 120 Hz haptic peak, got {peak}");
    }

    #[test]
    fn bt_haptics_reports_match_layout_and_crc32() {
        let pcm64 = [0x2Au8; BT_HAPTICS_CHUNK_BYTES];
        let r32 = build_bt_haptics_32(3, 7, &pcm64);
        assert_eq!(r32.len(), 142);
        assert_eq!(r32[0], 0x32);
        assert_eq!(r32[1], 0x30);
        assert_eq!(&r32[2..11], &[0x91, 7, 0xFE, 0, 0, 0, 0, 0xFF, 7]);
        assert_eq!(&r32[11..13], &[0x92, 64]);
        assert_eq!(&r32[13..77], &pcm64);
        assert_eq!(&r32[138..142], &bt_crc(0xA2, &r32[..138]));

        let pcm128 = [0x11u8; BT_HAPTICS_DOUBLE_CHUNK_BYTES];
        let r33 = build_bt_haptics_33(5, 10, &pcm128);
        assert_eq!(r33.len(), 206);
        assert_eq!(r33[0], 0x33);
        assert_eq!(r33[1], 0x50);
        assert_eq!(&r33[2..10], &[0x91, 6, 0x7E, 48, 48, 48, 48, 10]);
        assert_eq!(&r33[10..12], &[0xD2, 64]);
        assert_eq!(&r33[12..140], &pcm128);
        assert_eq!(&r33[202..206], &bt_crc(0xA2, &r33[..202]));

        let r39 = build_bt_haptics_39(1, 2, &pcm128);
        assert_eq!(r39.len(), 547);
        assert_eq!(r39[0], 0x39);
        assert_eq!(&r39[543..547], &bt_crc(0xA2, &r39[..543]));
    }
}
