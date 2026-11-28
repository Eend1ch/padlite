//! То, что переживает перезапуск: `config.json` и значение автозапуска.

use std::io;
use std::path::PathBuf;

use padlite_core::{autostart_command, Config};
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

    /// Через временный файл: обрыв записи не портит прежние настройки.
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
        std::fs::rename(temporary, path)
    }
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
}
