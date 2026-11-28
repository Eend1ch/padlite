//! Установка и удаление DLL в папке игры. Чужие файлы не меняются и не удаляются.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::pe::inspect_reader;
use crate::{
    anticheat, dll_names, inspect_exe, is_ours, Arch, ExeInfo, GameCheck, GameError, PeError,
    Sources, XInputDll,
};

const MAX_EXE: u64 = 512 * 1024 * 1024;
/// Наша DLL около мегабайта; файл крупнее этого предела читается не целиком.
const MAX_DLL: u64 = 64 * 1024 * 1024;
/// Отдельная сборка с точными ординалами `xinput9_1_0.dll` рядом с основной DLL.
const XINPUT9_1_0_SOURCE: &str = "padlite_xinput9_1_0.dll";

/// Файл в папке игры с именем одной из DLL XInput.
struct Found {
    dll: XInputDll,
    /// Имя как на диске.
    name: OsString,
    /// Содержит наш маркер. Папки и нечитаемые файлы своими не считаются.
    own: bool,
}

impl Found {
    fn text(&self) -> String {
        self.name.to_string_lossy().into_owned()
    }
}

fn read_limited(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?.take(limit).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Разрядность и импорт программы; читаются только нужные части.
fn read_exe(path: &Path) -> io::Result<Result<ExeInfo, PeError>> {
    let file = File::open(path)?;
    let len = file.metadata()?.len().min(MAX_EXE);
    inspect_reader(file, len)
}

fn io_error(path: &Path, error: io::Error) -> GameError {
    let name = path.file_name().unwrap_or(path.as_os_str());
    GameError::Io(format!("{}: {error}", name.to_string_lossy()))
}

fn folder(exe: &Path) -> &Path {
    match exe.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    }
}

/// Имена файлов из `XInputDll::ALL`, какие есть в папке.
fn xinput_names(dir: &Path) -> io::Result<Vec<(XInputDll, OsString)>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir)? {
        let name = entry?.file_name();
        let text = name.to_string_lossy();
        if let Some(dll) = XInputDll::ALL
            .into_iter()
            .find(|dll| text.eq_ignore_ascii_case(dll.file_name()))
        {
            found.push((dll, name));
        }
    }
    found.sort_by_key(|(dll, _)| *dll);
    Ok(found)
}

fn own_file(path: &Path) -> io::Result<bool> {
    if !fs::metadata(path)?.is_file() {
        return Ok(false);
    }
    Ok(is_ours(&read_limited(path, MAX_DLL)?))
}

/// Без учёта регистра и ссылок.
fn inside(path: &Path, dir: &Path) -> bool {
    // раскрывать ссылки можно только у обоих сразу, иначе формы путей не совпадут
    let (path, dir) = match (fs::canonicalize(path), fs::canonicalize(dir)) {
        (Ok(path), Ok(dir)) => (path, dir),
        _ => (path.to_path_buf(), dir.to_path_buf()),
    };
    let lower = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
    !dir.as_os_str().is_empty() && lower(&path).starts_with(lower(&dir))
}

/// Всё, что нужно знать об игре, и найденные в её папке файлы XInput.
fn inspect(exe: &Path, windows_dir: &Path) -> Result<(GameCheck, Vec<Found>), GameError> {
    let is_exe = exe
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
    if !is_exe || !exe.is_file() {
        return Err(GameError::NotExe);
    }
    if inside(exe, windows_dir) {
        return Err(GameError::SystemFolder);
    }
    let info = read_exe(exe)
        .map_err(|e| io_error(exe, e))?
        .map_err(GameError::Pe)?;
    let dir = folder(exe);
    let files: Vec<Found> = xinput_names(dir)
        .map_err(|e| io_error(dir, e))?
        .into_iter()
        .map(|(dll, name)| {
            let own = own_file(&dir.join(&name)).unwrap_or(false);
            Found { dll, name, own }
        })
        .collect();
    let check = GameCheck {
        arch: info.arch,
        dlls: dll_names(&info),
        enabled: files.iter().any(|f| f.own),
        anticheat: anticheat(exe),
        foreign: files.iter().filter(|f| !f.own).map(Found::text).collect(),
    };
    Ok((check, files))
}

/// Что можно сделать с игрой. Ничего не меняет.
pub fn check(exe: &Path, windows_dir: &Path) -> Result<GameCheck, GameError> {
    inspect(exe, windows_dir).map(|(check, _)| check)
}

/// Что мешает положить DLL разрядности `arch` под именами `dlls`: свои DLL другой
/// разрядности и другие программы той же папки, которым нужны те же имена.
fn arch_conflicts(
    exe: &Path,
    arch: Arch,
    dlls: &[XInputDll],
    files: &[Found],
) -> io::Result<Vec<String>> {
    let dir = folder(exe);
    let mut conflicts = Vec::new();
    for file in files.iter().filter(|f| f.own && dlls.contains(&f.dll)) {
        let bytes = read_limited(&dir.join(&file.name), MAX_DLL)?;
        // неразборчивый свой файл повреждён: его можно заменить
        if inspect_exe(&bytes).is_ok_and(|info| info.arch != arch) {
            conflicts.push(file.text());
        }
    }
    for entry in fs::read_dir(dir)? {
        let name = entry?.file_name();
        let is_exe = Path::new(&name)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
        if !is_exe || exe.file_name() == Some(name.as_os_str()) {
            continue;
        }
        // нечитаемые и не похожие на программы файлы не мешают
        if let Ok(Ok(info)) = read_exe(&dir.join(&name)) {
            if info.arch != arch && info.imports.iter().any(|dll| dlls.contains(dll)) {
                conflicts.push(name.to_string_lossy().into_owned());
            }
        }
    }
    conflicts.sort();
    Ok(conflicts)
}

/// Новый временный файл в папке `target` с этим содержимым.
fn write_temp(target: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_nanos());
    let mut name = target.as_os_str().to_owned();
    name.push(format!(".{}-{nanos}.padlite-tmp", std::process::id()));
    let temp = PathBuf::from(name);
    // чужой файл с таким именем не затирается
    let mut file = File::create_new(&temp)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    match written {
        Ok(()) => Ok(temp),
        Err(error) => {
            // убрать за собой; важнее ошибка записи
            let _ = fs::remove_file(&temp);
            Err(error)
        }
    }
}

/// Путь новой DLL, прежнее содержимое (если файл уже был) и байты новой DLL.
type Target<'a> = (PathBuf, Option<Vec<u8>>, &'a [u8]);

/// Кладёт нужные DLL под всеми путями: сначала во временные файлы, потом переименование,
/// так что файл всегда прежний или новый целиком. При ошибке всё возвращается как было.
fn install(targets: &[Target<'_>]) -> Result<(), GameError> {
    let mut temps = Vec::new();
    let mut replaced = 0;
    let result = (|| {
        // все временные файлы до первой замены: нехватка места не тронет прежние
        for (target, _, dll) in targets {
            temps.push(write_temp(target, dll).map_err(|e| io_error(target, e))?);
        }
        for ((target, _, _), temp) in targets.iter().zip(&temps) {
            fs::rename(temp, target).map_err(|e| io_error(target, e))?;
            replaced += 1;
        }
        Ok(())
    })();
    if result.is_err() {
        // откат по возможности: сообщается первая ошибка
        for temp in temps.iter().skip(replaced) {
            let _ = fs::remove_file(temp);
        }
        for (target, old, _) in &targets[..replaced] {
            let _ = match old {
                Some(bytes) => write_temp(target, bytes).and_then(|temp| fs::rename(temp, target)),
                None => fs::remove_file(target),
            };
        }
    }
    result
}

/// Копирует DLL нужной разрядности в папку игры. Все проверки до первой записи.
pub fn enable(exe: &Path, sources: &Sources, windows_dir: &Path) -> Result<GameCheck, GameError> {
    let (before, files) = inspect(exe, windows_dir)?;
    if !before.anticheat.is_empty() {
        return Err(GameError::AntiCheat(before.anticheat));
    }
    let blocking: Vec<String> = files
        .iter()
        .filter(|f| !f.own && before.dlls.contains(&f.dll))
        .map(Found::text)
        .collect();
    if !blocking.is_empty() {
        return Err(GameError::Foreign(blocking));
    }
    let dir = folder(exe);
    let conflicts =
        arch_conflicts(exe, before.arch, &before.dlls, &files).map_err(|e| io_error(dir, e))?;
    if !conflicts.is_empty() {
        return Err(GameError::ArchConflict(conflicts));
    }
    let source = match before.arch {
        Arch::X86 => &sources.x86,
        Arch::X64 => &sources.x64,
    };
    let dll = read_limited(source, MAX_DLL).map_err(|_| GameError::SourceMissing)?;
    if !is_ours(&dll) {
        return Err(GameError::SourceMissing);
    }
    // Если рядом лежит сборка с точными ординалами xinput9_1_0.dll, используем её для V9_1_0.
    let dll_v9 = if before.dlls.contains(&XInputDll::V9_1_0) {
        let alt = source.with_file_name(XINPUT9_1_0_SOURCE);
        if alt.is_file() {
            let bytes = read_limited(&alt, MAX_DLL).map_err(|_| GameError::SourceMissing)?;
            if !is_ours(&bytes) {
                return Err(GameError::SourceMissing);
            }
            Some(bytes)
        } else {
            None
        }
    } else {
        None
    };

    let mut targets = Vec::new();
    for &name in &before.dlls {
        let payload: &[u8] = if name == XInputDll::V9_1_0 {
            dll_v9.as_deref().unwrap_or(&dll)
        } else {
            &dll
        };
        // прежний свой файл запоминается для отката
        targets.push(match files.iter().find(|f| f.dll == name) {
            Some(file) => {
                let path = dir.join(&file.name);
                let old = read_limited(&path, MAX_DLL).map_err(|e| io_error(&path, e))?;
                (path, Some(old), payload)
            }
            None => (dir.join(name.file_name()), None, payload),
        });
    }
    install(&targets)?;
    check(exe, windows_dir)
}

/// Имена своих DLL в папке игры. Самого exe может не быть; недоступные папка и файлы
/// пропускаются.
pub fn installed(exe: &Path) -> Vec<String> {
    let dir = folder(exe);
    xinput_names(dir)
        .unwrap_or_default()
        .into_iter()
        .filter(|(_, name)| own_file(&dir.join(name)).unwrap_or(false))
        .map(|(_, name)| name.to_string_lossy().into_owned())
        .collect()
}

/// Удаляет только свои DLL; возвращает их имена.
pub fn disable(exe: &Path) -> Result<Vec<String>, GameError> {
    let dir = folder(exe);
    let names = match xinput_names(dir) {
        Ok(names) => names,
        // папки игры больше нет: удалять нечего
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(io_error(dir, e)),
    };
    let mut removed = Vec::new();
    let mut failed = None;
    // ошибка с одним файлом не мешает удалить остальные
    for (_, name) in names {
        let path = dir.join(&name);
        let result = own_file(&path).and_then(|own| {
            if own {
                fs::remove_file(&path)?;
                removed.push(name.to_string_lossy().into_owned());
            }
            Ok(())
        });
        if let Err(error) = result {
            failed = Some(io_error(&path, error));
        }
    }
    match failed {
        Some(error) => Err(error),
        None => Ok(removed),
    }
}
