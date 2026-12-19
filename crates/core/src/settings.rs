//! Настройки и файл конфигурации (SPEC, «Интерфейсы волны 3»).

use std::collections::HashSet;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::{
    player_pattern, AudioHapticsConfig, ControllerTuning, DeadzoneShape, EdgeRemap, GyroActivation,
    GyroOutputMode, GyroTuning, LightEffect, MouseMap, ResponseCurve, SmartReload, StickTuning,
    TriggerEffect, DEFAULT_UDP_PORT, DSU_DEFAULT_PORT,
};

/// Часть пути после последнего `\` или `/`.
pub fn file_name_of(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or_default()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "effect", rename_all = "snake_case")]
pub enum LightSetting {
    Static { color: [u8; 3] },
    Breathe { color: [u8; 3], period_ms: u32 },
    Rainbow { period_ms: u32 },
}

impl LightSetting {
    pub fn effect(&self) -> LightEffect {
        let ms = |ms: u32| Duration::from_millis(ms.into());
        match *self {
            LightSetting::Static { color } => LightEffect::Static(color),
            LightSetting::Breathe { color, period_ms } => LightEffect::Breathe {
                color,
                period: ms(period_ms),
            },
            LightSetting::Rainbow { period_ms } => LightEffect::Rainbow {
                period: ms(period_ms),
            },
        }
    }
}

/// Поля [`Settings`], которые можно сбросить обратно в «не задано».
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingField {
    Light,
    PlayerLeds,
    LeftTrigger,
    RightTrigger,
    Tuning,
    SmartReload,
    NativePassthrough,
    AudioHaptics,
}

/// `None`: не трогать.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub light: Option<LightSetting>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub player_leds: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left_trigger: Option<TriggerEffect>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub right_trigger: Option<TriggerEffect>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tuning: Option<ControllerTuning>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub smart_reload: Option<SmartReload>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_passthrough: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_haptics: Option<AudioHapticsConfig>,
}

impl Settings {
    pub fn validate(&self) -> Result<(), String> {
        if self
            .player_leds
            .is_some_and(|n| player_pattern(n).is_none())
        {
            return Err("индикаторы игрока: число от 0 до 5".into());
        }
        let triggers = [
            ("левый", &self.left_trigger),
            ("правый", &self.right_trigger),
        ];
        for (side, effect) in triggers {
            if effect.as_ref().is_some_and(|e| e.encode().is_err()) {
                return Err(format!("{side} триггер: значение вне диапазона"));
            }
        }
        if let Some(tuning) = &self.tuning {
            tuning.validate()?;
        }
        if let Some(smart) = &self.smart_reload {
            smart.validate()?;
        }
        if let Some(haptics) = &self.audio_haptics {
            haptics.validate()?;
        }
        Ok(())
    }

    /// Заполненные поля `patch` заменяют свои.
    pub fn merge(&mut self, patch: &Settings) {
        fn replace<T: Clone>(to: &mut Option<T>, from: &Option<T>) {
            if from.is_some() {
                to.clone_from(from);
            }
        }
        replace(&mut self.light, &patch.light);
        replace(&mut self.player_leds, &patch.player_leds);
        replace(&mut self.left_trigger, &patch.left_trigger);
        replace(&mut self.right_trigger, &patch.right_trigger);
        replace(&mut self.tuning, &patch.tuning);
        replace(&mut self.smart_reload, &patch.smart_reload);
        replace(&mut self.native_passthrough, &patch.native_passthrough);
        replace(&mut self.audio_haptics, &patch.audio_haptics);
    }

    /// Возвращает перечисленные поля в «не задано» (`None`).
    pub fn clear(&mut self, fields: &[SettingField]) {
        for field in fields {
            match field {
                SettingField::Light => self.light = None,
                SettingField::PlayerLeds => self.player_leds = None,
                SettingField::LeftTrigger => self.left_trigger = None,
                SettingField::RightTrigger => self.right_trigger = None,
                SettingField::Tuning => self.tuning = None,
                SettingField::SmartReload => self.smart_reload = None,
                SettingField::NativePassthrough => self.native_passthrough = None,
                SettingField::AudioHaptics => self.audio_haptics = None,
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub name: String,
    pub settings: Settings,
    /// Имена exe: пока их окно активно, действует этот профиль.
    pub apps: Vec<String>,
}

impl Profile {
    pub fn validate(&self) -> Result<(), String> {
        let name = self.name.trim();
        if !(1..=MAX_NAME).contains(&name.chars().count()) {
            return Err(format!("имя профиля: от 1 до {MAX_NAME} символов"));
        }
        if name.chars().any(char::is_control) {
            return Err("имя профиля: без управляющих символов".into());
        }
        self.settings.validate()?;
        if self.apps.len() > MAX_APPS {
            return Err(format!("программ в профиле: не больше {MAX_APPS}"));
        }
        // управляющих символов в именах файлов Windows не бывает
        let file_name = |app: &String| {
            (1..=MAX_APP).contains(&app.chars().count())
                && !app.contains(|c: char| c == '\\' || c == '/' || c.is_control())
        };
        if !self.apps.iter().all(file_name) {
            return Err(format!(
                "программы профиля: имена файлов без пути, до {MAX_APP} символов"
            ));
        }
        Ok(())
    }
}

pub const MAX_PROFILES: usize = 32;
const MAX_NAME: usize = 40;
const MAX_APPS: usize = 20;
const MAX_APP: usize = 100;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub full_bluetooth: bool,
    pub low_battery_percent: u8,
    pub mic_button: bool,
    pub minimize_to_tray: bool,
    pub udp_enabled: bool,
    pub udp_port: u16,
    /// Локальный сервер Cemuhook / DSU (UDP) для эмуляторов без драйверов.
    pub dsu_enabled: bool,
    pub dsu_port: u16,
    /// Виртуальный проводной DualSense по Bluetooth (драйвер usbip-win2).
    pub virtual_pad: bool,
    /// Пока он работает, прятать настоящий геймпад от игр (драйвер HidHide).
    pub hide_pad: bool,
    pub settings: Settings,
    pub profiles: Vec<Profile>,
    pub active_profile: Option<String>,
    pub auto_switch: bool,
    pub mouse: MouseMap,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            full_bluetooth: false,
            low_battery_percent: 20,
            mic_button: true,
            minimize_to_tray: true,
            udp_enabled: false,
            udp_port: DEFAULT_UDP_PORT,
            dsu_enabled: false,
            dsu_port: DSU_DEFAULT_PORT,
            virtual_pad: false,
            hide_pad: false,
            settings: Settings::default(),
            profiles: Vec::new(),
            active_profile: None,
            auto_switch: true,
            mouse: MouseMap::default(),
        }
    }
}

/// 4 встроенных стартовых пресета профилей (Milestone 3).
pub fn starter_profiles() -> Vec<Profile> {
    vec![
        Profile {
            name: "Default (Native Passthrough)".into(),
            settings: Settings {
                native_passthrough: Some(true),
                ..Settings::default()
            },
            apps: Vec::new(),
        },
        Profile {
            name: "Competitive FPS".into(),
            settings: Settings {
                right_trigger: TriggerEffect::preset("rigid_wall"),
                smart_reload: Some(SmartReload {
                    enabled: true,
                    button: "square".into(),
                    duration_ms: 1500,
                }),
                tuning: Some(ControllerTuning {
                    left_stick: StickTuning {
                        inner_deadzone: 0.03,
                        outer_deadzone: 0.98,
                        anti_deadzone: 0.04,
                        shape: DeadzoneShape::Radial,
                        curve: ResponseCurve::Linear,
                    },
                    right_stick: StickTuning {
                        inner_deadzone: 0.03,
                        outer_deadzone: 0.98,
                        anti_deadzone: 0.04,
                        shape: DeadzoneShape::Radial,
                        curve: ResponseCurve::Precision,
                    },
                    gyro: GyroTuning::default(),
                    edge_remap: EdgeRemap::default(),
                }),
                native_passthrough: Some(false),
                ..Settings::default()
            },
            apps: Vec::new(),
        },
        Profile {
            name: "Sim Racing".into(),
            settings: Settings {
                left_trigger: TriggerEffect::preset("slope"),
                right_trigger: TriggerEffect::preset("soft"),
                audio_haptics: Some(AudioHapticsConfig {
                    enabled: true,
                    intensity: 115,
                    cutoff_hz: 150,
                }),
                tuning: Some(ControllerTuning {
                    left_stick: StickTuning {
                        inner_deadzone: 0.02,
                        outer_deadzone: 1.0,
                        anti_deadzone: 0.0,
                        shape: DeadzoneShape::Radial,
                        curve: ResponseCurve::Linear,
                    },
                    right_stick: StickTuning {
                        inner_deadzone: 0.05,
                        outer_deadzone: 1.0,
                        anti_deadzone: 0.0,
                        shape: DeadzoneShape::Radial,
                        curve: ResponseCurve::Linear,
                    },
                    gyro: GyroTuning::default(),
                    edge_remap: EdgeRemap::default(),
                }),
                native_passthrough: Some(false),
                ..Settings::default()
            },
            apps: Vec::new(),
        },
        Profile {
            name: "Action / RPG".into(),
            settings: Settings {
                left_trigger: TriggerEffect::preset("bow"),
                right_trigger: TriggerEffect::preset("weapon"),
                audio_haptics: Some(AudioHapticsConfig {
                    enabled: true,
                    intensity: 100,
                    cutoff_hz: 165,
                }),
                tuning: Some(ControllerTuning {
                    left_stick: StickTuning::default(),
                    right_stick: StickTuning {
                        inner_deadzone: 0.05,
                        outer_deadzone: 1.0,
                        anti_deadzone: 0.0,
                        shape: DeadzoneShape::Radial,
                        curve: ResponseCurve::Precision,
                    },
                    gyro: GyroTuning {
                        mode: GyroOutputMode::RightStick,
                        activation: GyroActivation::HoldL2,
                        sensitivity_x: 1.0,
                        sensitivity_y: 1.0,
                        smoothing: 0.35,
                    },
                    edge_remap: EdgeRemap::default(),
                }),
                native_passthrough: Some(false),
                ..Settings::default()
            },
            apps: Vec::new(),
        },
    ]
}

impl Config {
    pub fn from_json(s: &str) -> Result<Config, String> {
        // serde принял бы и массив значений по порядку полей
        if !s.trim_start().starts_with('{') {
            return Err("настройки должны быть объектом JSON".into());
        }
        let mut config: Config = serde_json::from_str(s).map_err(|e| e.to_string())?;
        if config.low_battery_percent > 100 {
            return Err("порог заряда: от 0 до 100".into());
        }
        if config.dsu_port < 1024 {
            return Err("DSU-порт: от 1024 до 65535".into());
        }
        config.settings.validate()?;
        config.mouse.validate()?;
        let mut names = HashSet::new();
        for profile in &mut config.profiles {
            profile.validate()?;
            profile.name = profile.name.trim().to_string();
            if !names.insert(profile.name.to_lowercase()) {
                return Err(format!("два профиля с именем «{}»", profile.name));
            }
        }
        // профиля с таким именем нет: активного не остаётся
        let active = config.active_profile.take();
        config.active_profile = active.and_then(|name| {
            let at = config.position(&name)?;
            Some(config.profiles[at].name.clone())
        });
        Ok(config)
    }

    /// Профиль с тем же именем заменяется на месте, новый добавляется в конец.
    pub fn save_profile(&mut self, mut profile: Profile) -> Result<(), String> {
        profile.validate()?;
        profile.name = profile.name.trim().to_string();
        match self.position(&profile.name) {
            Some(at) => {
                if self.active_profile.as_ref() == Some(&self.profiles[at].name) {
                    self.active_profile = Some(profile.name.clone());
                }
                self.profiles[at] = profile;
            }
            None if self.profiles.len() >= MAX_PROFILES => {
                return Err(format!("профилей не больше {MAX_PROFILES}"));
            }
            None => self.profiles.push(profile),
        }
        Ok(())
    }

    /// `false`: такого профиля нет.
    pub fn delete_profile(&mut self, name: &str) -> bool {
        let Some(at) = self.position(name) else {
            return false;
        };
        let removed = self.profiles.remove(at);
        if self.active_profile == Some(removed.name) {
            self.active_profile = None;
        }
        true
    }

    /// Переименовывает профиль, сохраняя его позицию и активность.
    pub fn rename_profile(&mut self, old_name: &str, new_name: &str) -> Result<(), String> {
        let trimmed = new_name.trim();
        let Some(at) = self.position(old_name) else {
            return Err("такого профиля нет".into());
        };
        let mut candidate = self.profiles[at].clone();
        candidate.name = trimmed.to_string();
        candidate.validate()?;
        if let Some(other) = self.position(trimmed) {
            if other != at {
                return Err(format!("профиль с именем «{trimmed}» уже существует"));
            }
        }
        let was_active = self.active_profile.as_deref() == Some(self.profiles[at].name.as_str());
        self.profiles[at].name = candidate.name.clone();
        if was_active {
            self.active_profile = Some(candidate.name);
        }
        Ok(())
    }

    /// Создаёт копию профиля с уникальным именем (`Name (2)`, `Name (3)`, …).
    pub fn duplicate_profile(&mut self, name: &str) -> Result<String, String> {
        let Some(at) = self.position(name) else {
            return Err("такого профиля нет".into());
        };
        if self.profiles.len() >= MAX_PROFILES {
            return Err(format!("профилей не больше {MAX_PROFILES}"));
        }
        let base = self.profiles[at].name.clone();
        let mut copy_name = String::new();
        for idx in 2..=99 {
            let suffix = format!(" ({idx})");
            let max_base = MAX_NAME.saturating_sub(suffix.chars().count());
            let prefix: String = base.chars().take(max_base).collect();
            let candidate = format!("{}{suffix}", prefix.trim_end());
            if self.position(&candidate).is_none() {
                copy_name = candidate;
                break;
            }
        }
        if copy_name.is_empty() {
            return Err("не удалось подобрать уникальное имя для копии".into());
        }
        let mut copy = self.profiles[at].clone();
        copy.name = copy_name.clone();
        copy.apps.clear();
        copy.validate()?;
        self.profiles.push(copy);
        Ok(copy_name)
    }

    /// `None`: без профиля.
    pub fn activate_profile(&mut self, name: Option<&str>) -> Result<(), String> {
        self.active_profile = match name {
            Some(name) => {
                let at = self.position(name).ok_or("такого профиля нет")?;
                Some(self.profiles[at].name.clone())
            }
            None => None,
        };
        Ok(())
    }

    /// Базовые настройки, поверх них настройки активного профиля.
    pub fn effective_settings(&self) -> Settings {
        self.settings_for(None)
    }

    /// Базовые настройки, поверх них профиль `auto`, а если такого нет, активный.
    pub fn settings_for(&self, auto: Option<&str>) -> Settings {
        let mut settings = self.settings.clone();
        let find = |name: Option<&str>| name.and_then(|name| self.position(name));
        if let Some(at) = find(auto).or_else(|| find(self.active_profile.as_deref())) {
            settings.merge(&self.profiles[at].settings);
        }
        settings
    }

    /// Первый по порядку профиль, в котором есть программа с именем `exe`.
    pub fn profile_for_app(&self, exe: &str) -> Option<&str> {
        // пустых имён в проверенных профилях нет, но поля открыты
        if exe.is_empty() {
            return None;
        }
        let exe = exe.to_lowercase();
        self.profiles
            .iter()
            .find(|p| p.apps.iter().any(|app| app.to_lowercase() == exe))
            .map(|p| p.name.as_str())
    }

    /// Нужно ли следить за активным окном.
    pub fn needs_foreground(&self) -> bool {
        self.auto_switch && self.profiles.iter().any(|p| !p.apps.is_empty())
    }

    /// Всё или ничего: одноимённые профили заменяются, новые добавляются в конец.
    pub fn import_profiles(&mut self, profiles: Vec<Profile>) -> Result<(), String> {
        let mut changed = self.clone();
        for profile in profiles {
            changed.save_profile(profile)?;
        }
        *self = changed;
        Ok(())
    }

    /// Имена сравниваются без учёта регистра.
    fn position(&self, name: &str) -> Option<usize> {
        let name = name.to_lowercase();
        self.profiles
            .iter()
            .position(|p| p.name.to_lowercase() == name)
    }

    pub fn to_json(&self) -> String {
        // в этих типах нет ничего, что не записывается в JSON
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".into())
    }
}
