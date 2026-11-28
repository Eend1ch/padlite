//! Настройки и файл конфигурации (SPEC, «Интерфейсы волны 3»).

use std::collections::HashSet;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::{player_pattern, LightEffect, MouseMap, TriggerEffect};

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
}

/// `None`: не трогать.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Settings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub light: Option<LightSetting>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub player_leds: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left_trigger: Option<TriggerEffect>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub right_trigger: Option<TriggerEffect>,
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
    }

    /// Возвращает перечисленные поля в «не задано» (`None`).
    pub fn clear(&mut self, fields: &[SettingField]) {
        for field in fields {
            match field {
                SettingField::Light => self.light = None,
                SettingField::PlayerLeds => self.player_leds = None,
                SettingField::LeftTrigger => self.left_trigger = None,
                SettingField::RightTrigger => self.right_trigger = None,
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
            settings: Settings::default(),
            profiles: Vec::new(),
            active_profile: None,
            auto_switch: true,
            mouse: MouseMap::default(),
        }
    }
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
