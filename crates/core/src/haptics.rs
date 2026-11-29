//! Чистая DSP-логика для USB Audio Haptics (без Windows API).
//!
//! Захваченный через WASAPI Loopback системный звук преобразуется в стерео 48 кГц,
//! проходит через ФНЧ Баттерворта 2-го порядка (80–250 Гц), масштабируется по
//! интенсивности (0–200%), мягко ограничивается (`tanh`) и записывается строго в
//! каналы 3 и 4 (актуаторы DualSense); каналы 1 и 2 (динамик/наушники) обнуляются.

use std::f32::consts::{PI, SQRT_2};

use serde::{Deserialize, Serialize};

/// Частота дискретизации 4-канального аудиоинтерфейса DualSense по USB.
pub const HAPTICS_SAMPLE_RATE: u32 = 48_000;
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

/// Текущее состояние движка USB Audio Haptics (для статус-бейджа в UI).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HapticsStatus {
    #[default]
    Off,
    Active,
    UsbRequired,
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
            Self::UsbRequired => "usb_required",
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
}
