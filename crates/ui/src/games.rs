//! Раздел «Игры» (SPEC, волна 5А): список игр и установка прокси-DLL XInput.
//! Файлы в папках игр меняются только по действию пользователя.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use padlite_games::{
    check, disable, enable, installed, Arch, GameCheck, GameList, Sources, MAX_GAMES,
};
use serde::Serialize;
use tauri::{State, Window};

use crate::dialog::{self, Kind};

const DLL: &str = "padlite_xinput.dll";

/// Команды идут с разных потоков, а файл списка и папки игр общие.
#[derive(Default)]
pub struct Games(Mutex<()>);

impl Games {
    fn lock(&self) -> MutexGuard<'_, ()> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Serialize)]
pub struct GameView {
    path: String,
    name: String,
    /// "x86" | "x64"; `None`: игра не проверена, причина в `problem`.
    arch: Option<&'static str>,
    enabled: bool,
    /// Почему включать нельзя (запасной текст).
    problem: Option<String>,
    /// Стабильный код проблемы для локализации в UI.
    #[serde(skip_serializing_if = "Option::is_none")]
    problem_code: Option<&'static str>,
    /// Параметры к `problem_code` (например, список найденных античитов или чужих DLL).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    problem_args: Vec<String>,
    /// Свои DLL в папке игры.
    dlls: Vec<String>,
}

fn view(exe: &Path, windows: &Path) -> GameView {
    // свои файлы видны, даже если саму игру проверить нельзя
    let own = installed(exe);
    let mut view = GameView {
        path: exe.display().to_string(),
        name: exe
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        arch: None,
        enabled: !own.is_empty(),
        problem: None,
        problem_code: None,
        problem_args: Vec::new(),
        dlls: own,
    };
    if let Err(problem) = disk_available(exe) {
        view.problem = Some(problem);
        view.problem_code = Some("disk_unavailable");
        return view;
    }
    match check(exe, windows) {
        Ok(GameCheck {
            arch,
            dlls,
            anticheat,
            foreign,
            ..
        }) => {
            view.arch = Some(match arch {
                Arch::X86 => "x86",
                Arch::X64 => "x64",
            });
            if !anticheat.is_empty() {
                view.problem = Some(format!(
                    "Найден античит ({}): включать нельзя, это риск блокировки.",
                    anticheat.join(", ")
                ));
                view.problem_code = Some("anticheat");
                view.problem_args = anticheat;
            } else {
                let taken: Vec<_> = foreign
                    .iter()
                    .filter(|name| {
                        dlls.iter()
                            .any(|dll| dll.file_name().eq_ignore_ascii_case(name))
                    })
                    .cloned()
                    .collect();
                if !taken.is_empty() {
                    view.problem = Some(format!(
                        "В папке игры уже есть чужие файлы ({}): PadLite их не заменяет.",
                        taken.join(", ")
                    ));
                    view.problem_code = Some("foreign");
                    view.problem_args = taken;
                }
            }
        }
        Err(error) => view.problem = Some(error.to_string()),
    }
    view
}

/// Без диска игры свои файлы в ней нельзя ни увидеть, ни убрать.
fn disk_available(exe: &Path) -> Result<(), String> {
    match exe.ancestors().last() {
        Some(root) if root.is_dir() => Ok(()),
        _ => Err("Диск с игрой недоступен: подключите его и повторите.".into()),
    }
}

fn windows_dir() -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
}

fn list_file() -> Result<PathBuf, String> {
    let data = std::env::var_os("APPDATA")
        .ok_or_else(|| "Не найдена папка настроек Windows (APPDATA).".to_string())?;
    Ok(PathBuf::from(data).join("PadLite").join("games.json"))
}

fn load() -> Result<(PathBuf, GameList), String> {
    let file = list_file()?;
    let list = GameList::load(&file)?;
    Ok((file, list))
}

fn save(file: &Path, list: &GameList) -> Result<(), String> {
    list.save(file)
        .map_err(|error| format!("Список игр не сохранён: {error}."))
}

/// DLL лежат в `xinput\x64` и `xinput\x86` рядом с окном.
fn sources() -> Result<Sources, String> {
    let exe = std::env::current_exe()
        .map_err(|error| format!("Не удалось найти свою папку: {error}."))?;
    let folder = exe.with_file_name("xinput");
    Ok(Sources {
        x86: folder.join("x86").join(DLL),
        x64: folder.join("x64").join(DLL),
    })
}

/// Путь, вставленный из Проводника, приходит в кавычках.
fn exe_path(text: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(text.trim().trim_matches('"'));
    if !path.is_absolute() {
        return Err("Нужен полный путь к файлу игры, например D:\\Игры\\Game\\game.exe.".into());
    }
    Ok(path)
}

#[tauri::command(async)]
pub fn games_list(games: State<'_, Games>) -> Result<Vec<GameView>, String> {
    let _lock = games.lock();
    let (_, list) = load()?;
    let windows = windows_dir();
    Ok(list.games.iter().map(|exe| view(exe, &windows)).collect())
}

#[tauri::command(async)]
pub fn game_add(games: State<'_, Games>, path: String) -> Result<(), String> {
    let exe = exe_path(&path)?;
    let _lock = games.lock();
    // не игры в список не попадают; игра с античитом попадает, чтобы было видно причину
    check(&exe, &windows_dir()).map_err(|error| error.to_string())?;
    let (file, mut list) = load()?;
    if !list.add(exe) {
        return Err(if list.games.len() >= MAX_GAMES {
            format!("В списке уже {MAX_GAMES} игр.")
        } else {
            "Эта игра уже в списке.".into()
        });
    }
    save(&file, &list)
}

#[tauri::command(async)]
pub fn game_enable(games: State<'_, Games>, path: String) -> Result<(), String> {
    let exe = exe_path(&path)?;
    let sources = sources()?;
    let _lock = games.lock();
    enable(&exe, &sources, &windows_dir())
        .map(drop)
        .map_err(|error| error.to_string())
}

#[tauri::command(async)]
pub fn game_disable(games: State<'_, Games>, path: String) -> Result<(), String> {
    let exe = exe_path(&path)?;
    let _lock = games.lock();
    disk_available(&exe)?;
    disable(&exe).map(drop).map_err(|error| error.to_string())
}

/// Убирает из списка, сначала удалив свои файлы из папки игры.
#[tauri::command(async)]
pub fn game_remove(games: State<'_, Games>, path: String) -> Result<(), String> {
    let exe = exe_path(&path)?;
    let _lock = games.lock();
    // иначе DLL остались бы в игре, а из списка она бы пропала
    disk_available(&exe)?;
    // удалённая папка игры не мешает: `disable` в ней ничего не найдёт
    disable(&exe).map_err(|error| error.to_string())?;
    let (file, mut list) = load()?;
    list.remove(&exe);
    save(&file, &list)
}

/// Системный диалог выбора файла; `None`: пользователь отменил.
#[tauri::command(async)]
pub fn game_pick(window: Window) -> Result<Option<String>, String> {
    dialog::choose(
        &window,
        Kind::Open,
        "Выберите файл игры",
        "Игры (*.exe)\0*.exe\0",
    )
}
