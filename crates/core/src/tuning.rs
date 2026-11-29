//! Настройка стиков, мёртвых зон, кривых отклика, гироскопа, Smart Reload и UDP-телеметрии (v1.1.0).
//! Чистая логика без Windows API.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::{player_pattern, Calibration, InputState, TriggerEffect};

/// Форма мёртвой зоны стика.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeadzoneShape {
    #[default]
    Radial,
    Axial,
}

/// Кривая отклика стика.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ResponseCurve {
    #[default]
    Linear,
    /// Плавная S-кривая для точного прицеливания у центра и быстрого разворота на краях.
    Precision,
    /// Агрессивный быстрый выход для резкого отклика.
    Aggressive,
    /// 3 настраиваемые точки `(x, y)` в диапазоне `[0.05..=0.95]` (x строго возрастает).
    Custom { points: [[f32; 2]; 3] },
}

impl ResponseCurve {
    pub fn default_custom_points() -> [[f32; 2]; 3] {
        [[0.25, 0.18], [0.55, 0.50], [0.80, 0.85]]
    }

    pub fn validate(&self) -> Result<(), String> {
        if let Self::Custom { points } = self {
            let mut prev_x = 0.0f32;
            for (i, &[x, y]) in points.iter().enumerate() {
                if !(0.05..=0.95).contains(&x) || !(0.0..=1.0).contains(&y) {
                    return Err(format!("точка кривой {}: координаты вне диапазона", i + 1));
                }
                if x <= prev_x + 0.02 {
                    return Err("точки кривой должны идти строго слева направо".into());
                }
                prev_x = x;
            }
        }
        Ok(())
    }

    /// Вычисляет выход кривой для нормализованного входа `t` в `[0.0, 1.0]`.
    pub fn eval(&self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Linear => t,
            Self::Precision => {
                // Плавная S-подобная кривая: мягкая около центра, ускорение к краю
                let sq = t * t;
                let cb = sq * t;
                (0.45 * t + 0.55 * cb).clamp(0.0, 1.0)
            }
            Self::Aggressive => {
                // Быстрый выход: sqrt-смешение
                t.powf(0.65).clamp(0.0, 1.0)
            }
            Self::Custom { points } => {
                let knots = [[0.0, 0.0], points[0], points[1], points[2], [1.0, 1.0]];
                for pair in knots.windows(2) {
                    let [x0, y0] = pair[0];
                    let [x1, y1] = pair[1];
                    if t <= x1 || (x1 - 1.0).abs() < f32::EPSILON {
                        let span = (x1 - x0).max(1e-5);
                        let u = ((t - x0) / span).clamp(0.0, 1.0);
                        return (y0 + (y1 - y0) * u).clamp(0.0, 1.0);
                    }
                }
                1.0
            }
        }
    }
}

/// Независимые настройки одного аналогового стика.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StickTuning {
    /// Внутренняя мёртвая зона, `0.0..=0.30` (0–30%).
    pub inner_deadzone: f32,
    /// Внешняя мёртвая зона, `0.70..=1.00` (70–100%).
    pub outer_deadzone: f32,
    /// Компенсация игровой мёртвой зоны, `0.0..=0.25` (0–25%).
    pub anti_deadzone: f32,
    pub shape: DeadzoneShape,
    pub curve: ResponseCurve,
}

impl Default for StickTuning {
    fn default() -> Self {
        Self {
            inner_deadzone: 0.05,
            outer_deadzone: 1.0,
            anti_deadzone: 0.0,
            shape: DeadzoneShape::Radial,
            curve: ResponseCurve::Linear,
        }
    }
}

impl StickTuning {
    pub fn validate(&self) -> Result<(), String> {
        if !(0.0..=0.30).contains(&self.inner_deadzone) {
            return Err("внутренняя мёртвая зона: от 0% до 30%".into());
        }
        if !(0.70..=1.00).contains(&self.outer_deadzone) {
            return Err("внешняя мёртвая зона: от 70% до 100%".into());
        }
        if !(0.0..=0.25).contains(&self.anti_deadzone) {
            return Err("анти-мёртвая зона: от 0% до 25%".into());
        }
        if self.outer_deadzone <= self.inner_deadzone + 0.05 {
            return Err("внешняя мёртвая зона должна быть больше внутренней".into());
        }
        self.curve.validate()
    }

    /// Применяет мёртвые зоны, форму, кривую и anti-deadzone к сырому стику `0..=255`.
    /// Возвращает `(x, y)` в `[-1.0, 1.0]` (ось Y: вниз положительная, как у DualSense).
    pub fn apply(&self, raw_x: u8, raw_y: u8) -> (f32, f32) {
        let nx = ((f32::from(raw_x) - 127.5) / 127.5).clamp(-1.0, 1.0);
        let ny = ((f32::from(raw_y) - 127.5) / 127.5).clamp(-1.0, 1.0);
        self.apply_normalized(nx, ny)
    }

    pub fn apply_normalized(&self, nx: f32, ny: f32) -> (f32, f32) {
        let inner = self.inner_deadzone.clamp(0.0, 0.30);
        let outer = self.outer_deadzone.clamp(inner + 0.05, 1.0);
        let anti = self.anti_deadzone.clamp(0.0, 0.25);
        let span = (outer - inner).max(0.05);

        let remap_scalar = |v: f32| -> f32 {
            let mag = v.abs();
            if mag <= inner {
                return 0.0;
            }
            let t = ((mag - inner) / span).clamp(0.0, 1.0);
            let curved = self.curve.eval(t);
            let out = if curved > 0.0 {
                (anti + curved * (1.0 - anti)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            out.copysign(v)
        };

        match self.shape {
            DeadzoneShape::Axial => (remap_scalar(nx), remap_scalar(ny)),
            DeadzoneShape::Radial => {
                let mag = nx.hypot(ny);
                if mag <= inner || mag < 1e-6 {
                    return (0.0, 0.0);
                }
                let t = ((mag - inner) / span).clamp(0.0, 1.0);
                let curved = self.curve.eval(t);
                let out_mag = if curved > 0.0 {
                    (anti + curved * (1.0 - anti)).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let scale = out_mag / mag;
                ((nx * scale).clamp(-1.0, 1.0), (ny * scale).clamp(-1.0, 1.0))
            }
        }
    }
}

/// Режим вывода гироскопа в системе тюнинга.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GyroOutputMode {
    #[default]
    Off,
    RightStick,
    Mouse,
}

/// Триггер активации гироскопа.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GyroActivation {
    Always,
    #[default]
    HoldL2,
    TouchTouchpad,
}

/// Настройки прицеливания гироскопом.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GyroTuning {
    pub mode: GyroOutputMode,
    pub activation: GyroActivation,
    /// Чувствительность по X, `0.1..=5.0`.
    pub sensitivity_x: f32,
    /// Чувствительность по Y, `0.1..=5.0`.
    pub sensitivity_y: f32,
    /// Коэффициент сглаживания, `0.0..=0.95`.
    pub smoothing: f32,
}

impl Default for GyroTuning {
    fn default() -> Self {
        Self {
            mode: GyroOutputMode::Off,
            activation: GyroActivation::HoldL2,
            sensitivity_x: 1.0,
            sensitivity_y: 1.0,
            smoothing: 0.3,
        }
    }
}

impl GyroTuning {
    pub fn validate(&self) -> Result<(), String> {
        if !(0.1..=5.0).contains(&self.sensitivity_x) || !(0.1..=5.0).contains(&self.sensitivity_y)
        {
            return Err("чувствительность гироскопа: от 0.1 до 5.0".into());
        }
        if !(0.0..=0.95).contains(&self.smoothing) {
            return Err("сглаживание гироскопа: от 0.0 до 0.95".into());
        }
        Ok(())
    }

    pub fn is_active(&self, state: &InputState) -> bool {
        if self.mode == GyroOutputMode::Off {
            return false;
        }
        match self.activation {
            GyroActivation::Always => true,
            GyroActivation::HoldL2 => state.buttons.l2 || state.l2 > 32,
            GyroActivation::TouchTouchpad => {
                state
                    .touch
                    .as_ref()
                    .is_some_and(|t| t.iter().any(|p| p.active))
                    || state.buttons.touchpad
            }
        }
    }
}

/// Состояние EMA-сглаживания гироскопа.
#[derive(Debug, Default, Clone)]
pub struct GyroFilter {
    smooth_x: f32,
    smooth_y: f32,
    carry_x: f64,
    carry_y: f64,
}

impl GyroFilter {
    pub const fn new() -> Self {
        Self {
            smooth_x: 0.0,
            smooth_y: 0.0,
            carry_x: 0.0,
            carry_y: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.smooth_x = 0.0;
        self.smooth_y = 0.0;
        self.carry_x = 0.0;
        self.carry_y = 0.0;
    }

    /// Возвращает отклонение для правого стика `(dx, dy)` в `[-1.0, 1.0]` (Y вверх для XInput).
    pub fn update_stick(
        &mut self,
        tuning: &GyroTuning,
        state: &InputState,
        calibration: &Calibration,
    ) -> (f32, f32) {
        if tuning.mode != GyroOutputMode::RightStick || !tuning.is_active(state) {
            self.smooth_x = 0.0;
            self.smooth_y = 0.0;
            return (0.0, 0.0);
        }
        let Some(raw) = &state.sensors else {
            return (0.0, 0.0);
        };
        let motion = calibration.apply(raw);
        // Поворот по оси Y (yaw) -> горизонталь X, наклон по X (pitch) -> вертикаль Y.
        let raw_x = (-motion.gyro_dps[1] / 120.0) * tuning.sensitivity_x;
        let raw_y = (motion.gyro_dps[0] / 120.0) * tuning.sensitivity_y;
        let alpha = 1.0 - tuning.smoothing.clamp(0.0, 0.95);
        self.smooth_x += (raw_x - self.smooth_x) * alpha;
        self.smooth_y += (raw_y - self.smooth_y) * alpha;
        (
            self.smooth_x.clamp(-1.0, 1.0),
            self.smooth_y.clamp(-1.0, 1.0),
        )
    }

    /// Возвращает относительное движение мыши `(dx, dy)` в пикселях.
    pub fn update_mouse(
        &mut self,
        tuning: &GyroTuning,
        state: &InputState,
        calibration: &Calibration,
        dt: Duration,
    ) -> (i32, i32) {
        if tuning.mode != GyroOutputMode::Mouse || !tuning.is_active(state) {
            self.reset();
            return (0, 0);
        }
        let Some(raw) = &state.sensors else {
            return (0, 0);
        };
        let motion = calibration.apply(raw);
        let alpha = 1.0 - tuning.smoothing.clamp(0.0, 0.95);
        let target_x = -motion.gyro_dps[1];
        let target_y = -motion.gyro_dps[0];
        self.smooth_x += (target_x - self.smooth_x) * alpha;
        self.smooth_y += (target_y - self.smooth_y) * alpha;

        let secs = dt.min(Duration::from_millis(50)).as_secs_f64();
        let scale = 12.0 * secs;
        self.carry_x += f64::from(self.smooth_x) * f64::from(tuning.sensitivity_x) * scale;
        self.carry_y += f64::from(self.smooth_y) * f64::from(tuning.sensitivity_y) * scale;
        let dx = self.carry_x.trunc() as i32;
        let dy = self.carry_y.trunc() as i32;
        self.carry_x -= f64::from(dx);
        self.carry_y -= f64::from(dy);
        (dx.clamp(-1000, 1000), dy.clamp(-1000, 1000))
    }
}

/// Допустимые целевые кнопки геймпада для переназначения лепестков и Fn DualSense Edge.
pub const EDGE_TARGET_BUTTONS: &[&str] = &[
    "cross", "circle", "square", "triangle", "l1", "r1", "l3", "r3", "up", "down", "left", "right",
    "create", "options", "ps",
];

/// Действие для дополнительной кнопки DualSense Edge (лепестки LB/RB и FnL/FnR).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EdgeButtonAction {
    #[default]
    None,
    /// Эмулировать стандартную кнопку геймпада (через XInput proxy-DLL).
    Button { name: String },
    /// Нажать клавишу клавиатуры Windows (через `daemon/mouse.rs`).
    Key { key: String },
    /// Переключить на следующий профиль по кругу.
    NextProfile,
    /// Активировать конкретный профиль по имени.
    Profile { name: String },
}

impl EdgeButtonAction {
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::None | Self::NextProfile => Ok(()),
            Self::Button { name } => {
                if EDGE_TARGET_BUTTONS.contains(&name.as_str()) {
                    Ok(())
                } else {
                    Err("Edge: неизвестная целевая кнопка геймпада".into())
                }
            }
            Self::Key { key } => {
                if crate::key_code(key).is_some() {
                    Ok(())
                } else {
                    Err(format!("Edge: неизвестная клавиша «{key}»"))
                }
            }
            Self::Profile { name } => {
                if name.trim().is_empty() {
                    Err("Edge: имя профиля не может быть пустым".into())
                } else {
                    Ok(())
                }
            }
        }
    }

    pub fn xinput_bit(&self) -> u16 {
        let Self::Button { name } = self else {
            return 0;
        };
        match name.as_str() {
            "up" => 0x0001,
            "down" => 0x0002,
            "left" => 0x0004,
            "right" => 0x0008,
            "options" => 0x0010,
            "create" => 0x0020,
            "l3" => 0x0040,
            "r3" => 0x0080,
            "l1" => 0x0100,
            "r1" => 0x0200,
            "ps" => 0x0400,
            "cross" => 0x1000,
            "circle" => 0x2000,
            "square" => 0x4000,
            "triangle" => 0x8000,
            _ => 0,
        }
    }
}

/// Назначения для 4 дополнительных аппаратных кнопок DualSense Edge.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct EdgeRemap {
    pub back_left: EdgeButtonAction,
    pub back_right: EdgeButtonAction,
    pub fn1: EdgeButtonAction,
    pub fn2: EdgeButtonAction,
}

impl EdgeRemap {
    pub fn validate(&self) -> Result<(), String> {
        self.back_left.validate()?;
        self.back_right.validate()?;
        self.fn1.validate()?;
        self.fn2.validate()
    }

    pub fn is_empty(&self) -> bool {
        self.back_left == EdgeButtonAction::None
            && self.back_right == EdgeButtonAction::None
            && self.fn1 == EdgeButtonAction::None
            && self.fn2 == EdgeButtonAction::None
    }

    /// Возвращает все 4 слота `(pressed, &EdgeButtonAction)` для текущего кадра ввода.
    pub fn slots<'a>(&'a self, state: &InputState) -> [(bool, &'a EdgeButtonAction); 4] {
        [
            (state.buttons.back_left, &self.back_left),
            (state.buttons.back_right, &self.back_right),
            (state.buttons.fn1, &self.fn1),
            (state.buttons.fn2, &self.fn2),
        ]
    }
}

/// Полный блок тюнинга стиков, гироскопа и кнопок Edge (сохраняется в профиле и настройках).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ControllerTuning {
    pub left_stick: StickTuning,
    pub right_stick: StickTuning,
    pub gyro: GyroTuning,
    pub edge_remap: EdgeRemap,
}

impl ControllerTuning {
    pub fn validate(&self) -> Result<(), String> {
        self.left_stick.validate()?;
        self.right_stick.validate()?;
        self.gyro.validate()?;
        self.edge_remap.validate()
    }

    pub fn from_json(s: &str) -> Result<Self, String> {
        let tuning: Self = serde_json::from_str(s).map_err(|e| e.to_string())?;
        tuning.validate()?;
        Ok(tuning)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }
}

/// Допустимые кнопки для правила Smart Reload.
pub const SMART_RELOAD_BUTTONS: &[&str] = &[
    "square", "cross", "circle", "triangle", "l1", "r1", "l3", "r3", "up", "down", "left", "right",
    "touchpad",
];

/// Tier 1 Smart Reload: при нажатии кнопки перезарядки временно снимает сопротивление R2.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SmartReload {
    pub enabled: bool,
    pub button: String,
    /// Длительность паузы сопротивления R2 в мс (`100..=10000`).
    pub duration_ms: u32,
}

impl Default for SmartReload {
    fn default() -> Self {
        Self {
            enabled: false,
            button: "square".into(),
            duration_ms: 1500,
        }
    }
}

impl SmartReload {
    pub fn validate(&self) -> Result<(), String> {
        if !SMART_RELOAD_BUTTONS.contains(&self.button.as_str()) {
            return Err("Smart Reload: неизвестная кнопка перезарядки".into());
        }
        if !(100..=10_000).contains(&self.duration_ms) {
            return Err("Smart Reload: длительность от 100 до 10000 мс".into());
        }
        Ok(())
    }

    pub fn is_pressed(&self, state: &InputState) -> bool {
        let b = &state.buttons;
        match self.button.as_str() {
            "square" => b.square,
            "cross" => b.cross,
            "circle" => b.circle,
            "triangle" => b.triangle,
            "l1" => b.l1,
            "r1" => b.r1,
            "l3" => b.l3,
            "r3" => b.r3,
            "up" => b.dpad == crate::Dpad::Up,
            "down" => b.dpad == crate::Dpad::Down,
            "left" => b.dpad == crate::Dpad::Left,
            "right" => b.dpad == crate::Dpad::Right,
            "touchpad" => b.touchpad,
            _ => false,
        }
    }
}

/// Tier 2 Local UDP Telemetry API пакет (JSON от локальных модов/утилит на `127.0.0.1`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UdpPacket {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left_trigger: Option<TriggerEffect>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub right_trigger: Option<TriggerEffect>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lightbar: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub player_leds: Option<u8>,
    /// Если `true`, сбрасывает UDP-оверрайд обратно к настройкам активного профиля.
    #[serde(default)]
    pub reset: bool,
}

pub const UDP_MAX_PACKET: usize = 4096;
pub const DEFAULT_UDP_PORT: u16 = 6969;

impl UdpPacket {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.is_empty() || bytes.len() > UDP_MAX_PACKET {
            return Err("размер UDP-пакета вне допустимого диапазона".into());
        }
        let text = std::str::from_utf8(bytes).map_err(|_| "UDP-пакет не UTF-8".to_string())?;
        if !text.trim_start().starts_with('{') {
            return Err("UDP-пакет должен быть объектом JSON".into());
        }
        let packet: Self = serde_json::from_str(text).map_err(|e| e.to_string())?;
        packet.validate()?;
        Ok(packet)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self
            .player_leds
            .is_some_and(|n| player_pattern(n).is_none())
        {
            return Err("player_leds: от 0 до 5".into());
        }
        if self
            .left_trigger
            .as_ref()
            .is_some_and(|e| e.encode().is_err())
        {
            return Err("left_trigger: значение вне диапазона".into());
        }
        if self
            .right_trigger
            .as_ref()
            .is_some_and(|e| e.encode().is_err())
        {
            return Err("right_trigger: значение вне диапазона".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radial_and_axial_deadzones() {
        let radial = StickTuning {
            inner_deadzone: 0.2,
            outer_deadzone: 1.0,
            anti_deadzone: 0.0,
            shape: DeadzoneShape::Radial,
            curve: ResponseCurve::Linear,
        };
        assert_eq!(radial.apply_normalized(0.1, 0.1), (0.0, 0.0));
        let (x, y) = radial.apply_normalized(0.6, 0.0);
        assert!((x - 0.5).abs() < 1e-4 && y == 0.0);

        let axial = StickTuning {
            shape: DeadzoneShape::Axial,
            ..radial
        };
        // X вне мёртвой зоны, Y внутри: axial обнуляет только Y
        let (ax, ay) = axial.apply_normalized(0.6, 0.15);
        assert!((ax - 0.5).abs() < 1e-4);
        assert_eq!(ay, 0.0);
    }

    #[test]
    fn anti_deadzone_and_curves() {
        let precision = StickTuning {
            inner_deadzone: 0.0,
            outer_deadzone: 1.0,
            anti_deadzone: 0.1,
            shape: DeadzoneShape::Radial,
            curve: ResponseCurve::Precision,
        };
        let (mid, _) = precision.apply_normalized(0.5, 0.0);
        // На 0.5 precision меньше линейной (0.5), но с anti-deadzone 0.1 > 0.1
        assert!(mid > 0.1 && mid < 0.5);

        let aggressive = ResponseCurve::Aggressive;
        assert!(aggressive.eval(0.5) > 0.5);

        let custom = ResponseCurve::Custom {
            points: [[0.25, 0.5], [0.5, 0.75], [0.75, 0.9]],
        };
        assert!(custom.validate().is_ok());
        assert!((custom.eval(0.25) - 0.5).abs() < 1e-5);
        assert!((custom.eval(0.5) - 0.75).abs() < 1e-5);
    }

    #[test]
    fn udp_packet_parsing() {
        let json = br#"{
            "left_trigger": {"mode": "feedback", "position": 2, "strength": 6},
            "right_trigger": {"mode": "weapon", "start": 2, "end": 6, "strength": 7},
            "lightbar": [255, 128, 0],
            "player_leds": 2
        }"#;
        let p = UdpPacket::from_bytes(json).unwrap();
        assert_eq!(p.lightbar, Some([255, 128, 0]));
        assert_eq!(p.player_leds, Some(2));
        assert!(p.left_trigger.is_some());
        assert!(p.right_trigger.is_some());

        assert!(UdpPacket::from_bytes(br#"{"player_leds": 9}"#).is_err());
    }
}
