//! То, что переживает перезапуск: `config.json` и значение автозапуска.

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};

use padlite_core::{
    autostart_command, export_profile, import_profiles, starter_profiles, Config, ControllerTuning,
    Profile,
};
use padlite_daemon::autostart::{self, RUN_KEY};

const AUTOSTART_NAME: &str = "PadLite";
/// Отличает запуск при входе в Windows от запуска пользователем.
pub const AUTOSTART_FLAG: &str = "--autostart";
/// Предел длины команды в ключе `Run`.
const RUN_LIMIT: usize = 260;

pub struct Store {
    /// `None`: сохранять некуда или нельзя.
    path: Option<PathBuf>,
}

impl Store {
    /// `%APPDATA%\PadLite\config.json`.
    pub fn from_env() -> Store {
        Store {
            path: std::env::var_os("APPDATA")
                .filter(|dir| !dir.is_empty())
                .map(|dir| PathBuf::from(dir).join("PadLite").join("config.json")),
        }
    }

    /// Настройки и, если что-то не так, сообщение для пользователя. Повреждённый
    /// файл переименовывается в `config.json.bad`; непрочитанный не перезаписывается.
    pub fn load(&mut self) -> (Config, Option<String>) {
        let Some(path) = &self.path else {
            return (
                Config::default(),
                Some("Папка настроек не найдена, настройки не сохранятся.".into()),
            );
        };
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return (Config::default(), None);
            }
            Err(error) => {
                self.path = None;
                return (
                    Config::default(),
                    Some(format!("Настройки не прочитаны: {error}. Файл не изменён.")),
                );
            }
        };
        let parsed = String::from_utf8(bytes)
            .map_err(|_| "не UTF-8".to_string())
            // Блокнот может добавить метку порядка байтов
            .and_then(|text| Config::from_json(text.trim_start_matches('\u{feff}')));
        match parsed {
            Ok(config) => (config, None),
            Err(reason) => {
                let bad = path.with_extension("json.bad");
                let note = match std::fs::rename(path, bad) {
                    Ok(()) => format!(
                        "Файл настроек повреждён ({reason}). Он сохранён как config.json.bad."
                    ),
                    Err(error) => {
                        self.path = None;
                        format!(
                            "Файл настроек повреждён ({reason}) и не переименован: {error}. \
                             Настройки не сохраняются."
                        )
                    }
                };
                (Config::default(), Some(note))
            }
        }
    }

    /// True, если `config.json` ещё не существует (первый запуск).
    pub fn is_first_run(&self) -> bool {
        self.path.as_ref().is_some_and(|p| !p.exists())
    }

    /// Предзаполняет 4 встроенных стартовых пресета при первом запуске и сохраняет их.
    pub fn seed_starter_profiles(&self, config: &mut Config) {
        if config.profiles.is_empty() {
            for profile in starter_profiles() {
                let _ = config.save_profile(profile);
            }
            let _ = self.save(config);
        }
    }

    /// Что PadLite добавил в HidHide: нужно, чтобы убрать это после сбоя.
    pub fn hidden_pads_file(&self) -> Option<PathBuf> {
        Some(self.path.as_ref()?.with_file_name("hidden_pads.json"))
    }

    /// Папка `%APPDATA%\PadLite\profiles`.
    fn profiles_dir(&self) -> Option<PathBuf> {
        Some(self.path.as_ref()?.parent()?.join("profiles"))
    }

    /// Подхватывает вручную положенные пользователем `.json` файлы из папки `profiles/`.
    pub fn load_external_profiles(&self, config: &mut Config) {
        let Some(dir) = self.profiles_dir() else {
            return;
        };
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut changed = false;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(profiles) = import_profiles(&text) else {
                continue;
            };
            for profile in profiles {
                let exists = config
                    .profiles
                    .iter()
                    .any(|p| p.name.eq_ignore_ascii_case(profile.name.trim()));
                if !exists && config.save_profile(profile).is_ok() {
                    changed = true;
                }
            }
        }
        if changed {
            let _ = self.save(config);
        }
    }

    /// Через временный файл: обрыв записи не портит прежние настройки.
    /// Дополнительно синхронизирует читаемые `.json` файлы в подпапке `profiles/`.
    pub fn save(&self, config: &Config) -> io::Result<()> {
        let path = self
            .path
            .as_ref()
            .ok_or_else(|| io::Error::other("настройки не сохраняются"))?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, config.to_json())?;
        std::fs::rename(temporary, path)?;
        let _ = self.sync_profile_files(&config.profiles);
        Ok(())
    }

    /// Сохраняет каждый профиль как отдельный читаемый `.json` в `profiles/`.
    fn sync_profile_files(&self, profiles: &[Profile]) -> io::Result<()> {
        let Some(dir) = self.profiles_dir() else {
            return Ok(());
        };
        std::fs::create_dir_all(&dir)?;
        let mut expected = HashSet::new();
        for profile in profiles {
            let file_name = profile_file_name(&profile.name);
            expected.insert(file_name.to_lowercase());
            let target = dir.join(&file_name);
            let json = export_profile(profile);
            let tmp = dir.join(format!("{file_name}.tmp"));
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(tmp, target);
            }
        }
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("json") {
                    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                        if !expected.contains(&name.to_lowercase()) {
                            let _ = std::fs::remove_file(&path);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Атомарно пишет актуальный тюнинг стиков и гироскопа в `live_tuning.json`
    /// для `padlite_xinput.dll` (без драйверов ядра).
    pub fn save_live_tuning(&self, tuning: Option<&ControllerTuning>) {
        let Some(dir) = self.path.as_ref().and_then(|p| p.parent()) else {
            return;
        };
        let target = dir.join("live_tuning.json");
        match tuning {
            Some(tuning) => {
                let _ = std::fs::create_dir_all(dir);
                let json = tuning.to_json();
                let tmp = dir.join("live_tuning.json.tmp");
                if std::fs::write(&tmp, json).is_ok() {
                    let _ = std::fs::rename(tmp, target);
                }
            }
            None => {
                if Path::new(&target).exists() {
                    let _ = std::fs::remove_file(&target);
                }
            }
        }
    }
}

/// Безопасное имя файла Windows для профиля: `Competitive FPS` -> `Competitive FPS.json`.
fn profile_file_name(name: &str) -> String {
    let mut clean: String = name
        .trim()
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    while clean.ends_with(['.', ' ']) {
        clean.pop();
    }
    if clean.is_empty() {
        clean.push_str("profile");
    }
    format!("{clean}.json")
}

pub fn autostart_enabled() -> bool {
    matches!(autostart::read(RUN_KEY, AUTOSTART_NAME), Ok(Some(_)))
}

/// Только по действию пользователя.
pub fn set_autostart(on: bool) -> Result<(), String> {
    let command = if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let command = exe.to_str().and_then(run_command);
        Some(command.ok_or("путь к программе не годится для автозапуска")?)
    } else {
        None
    };
    autostart::write(RUN_KEY, AUTOSTART_NAME, command.as_deref()).map_err(|e| e.to_string())
}

/// Значение автозапуска: путь в кавычках и [`AUTOSTART_FLAG`].
fn run_command(exe: &str) -> Option<String> {
    let command = format!("{} {AUTOSTART_FLAG}", autostart_command(exe)?);
    (command.chars().count() <= RUN_LIMIT).then_some(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autostart_value_has_flag_and_fits() {
        assert_eq!(
            run_command(r"C:\a b\p.exe").as_deref(),
            Some(r#""C:\a b\p.exe" --autostart"#)
        );
        assert!(run_command(&"п".repeat(246)).is_some());
        assert!(run_command(&"п".repeat(247)).is_none());
    }

    #[test]
    fn load_save_and_damaged_file() {
        let dir = std::env::temp_dir().join(format!("padlite-store-{}", std::process::id()));
        let path = dir.join("PadLite").join("config.json");
        let mut store = Store {
            path: Some(path.clone()),
        };
        assert_eq!(store.load(), (Config::default(), None));
        let config = Config {
            mic_button: false,
            ..Config::default()
        };
        store.save(&config).unwrap();
        // повторная запись заменяет файл
        store.save(&config).unwrap();
        assert_eq!(store.load(), (config.clone(), None));

        std::fs::write(&path, format!("\u{feff}{}", config.to_json())).unwrap();
        assert_eq!(store.load(), (config, None));

        std::fs::write(&path, [0xFF, 0x00]).unwrap();
        let (loaded, note) = store.load();
        assert_eq!(loaded, Config::default());
        assert!(note.is_some());
        assert!(!path.exists());
        let bad = path.with_extension("json.bad");
        assert_eq!(std::fs::read(bad).unwrap(), [0xFF, 0x00]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn v110_settings_and_presets_persist_across_reload() {
        use padlite_core::{
            AudioHapticsConfig, DeadzoneShape, EdgeButtonAction, EdgeRemap, GyroActivation,
            GyroOutputMode, GyroTuning, ResponseCurve, SmartReload, StickTuning, TriggerEffect,
        };

        let dir = std::env::temp_dir().join(format!("padlite-persist-{}", std::process::id()));
        let path = dir.join("PadLite").join("config.json");
        let mut store = Store {
            path: Some(path.clone()),
        };

        let mut config = Config {
            full_bluetooth: true,
            low_battery_percent: 35,
            mic_button: false,
            minimize_to_tray: false,
            udp_enabled: true,
            udp_port: 7777,
            auto_switch: true,
            ..Config::default()
        };
        store.seed_starter_profiles(&mut config);
        assert_eq!(config.profiles.len(), 4);

        config.settings.left_trigger = TriggerEffect::preset("bow");
        config.settings.right_trigger = TriggerEffect::preset("rigid_wall");
        config.settings.audio_haptics = Some(AudioHapticsConfig {
            enabled: true,
            intensity: 135,
            cutoff_hz: 145,
        });
        config.settings.smart_reload = Some(SmartReload {
            enabled: true,
            button: "square".into(),
            duration_ms: 1400,
        });
        config.settings.tuning = Some(ControllerTuning {
            left_stick: StickTuning {
                inner_deadzone: 0.04,
                outer_deadzone: 0.96,
                anti_deadzone: 0.05,
                shape: DeadzoneShape::Axial,
                curve: ResponseCurve::Aggressive,
            },
            right_stick: StickTuning::default(),
            gyro: GyroTuning {
                mode: GyroOutputMode::RightStick,
                activation: GyroActivation::HoldL2,
                sensitivity_x: 1.5,
                sensitivity_y: 1.2,
                smoothing: 0.25,
            },
            edge_remap: EdgeRemap {
                back_left: EdgeButtonAction::Button {
                    name: "cross".into(),
                },
                back_right: EdgeButtonAction::Key {
                    key: "space".into(),
                },
                fn1: EdgeButtonAction::NextProfile,
                fn2: EdgeButtonAction::None,
            },
        });
        config.activate_profile(Some("Competitive FPS")).unwrap();
        store.save(&config).unwrap();

        let (reloaded, note) = store.load();
        assert_eq!(note, None);
        assert_eq!(reloaded, config);
        assert_eq!(reloaded.active_profile.as_deref(), Some("Competitive FPS"));
        assert_eq!(reloaded.profiles.len(), 4);

        // Внешние файлы в profiles/ созданы и синхронизированы
        let profiles_dir = dir.join("PadLite").join("profiles");
        assert!(profiles_dir.join("Competitive FPS.json").is_file());
        assert!(profiles_dir.join("Sim Racing.json").is_file());

        std::fs::remove_dir_all(dir).unwrap();
    }
}
