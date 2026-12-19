//! Раздел «Драйверы» (SPEC, «Волна 6», 6.3): состояние и установка по просьбе
//! пользователя. Без нажатия кнопки PadLite ничего не скачивает.
//!
//! Адрес, размер и SHA-256 вшиты в программу (`padlite_core::DRIVERS`). Файл с другой
//! суммой не запускается. Права администратора получает только установщик, и только
//! через запрос Windows; сам PadLite их не получает.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr::{null, null_mut};
use std::sync::{Mutex, TryLockError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use padlite_core::{
    driver, install_outcome_for, Driver, DriverPackage, InstallOutcome, InstallerKind, DRIVERS,
};
use serde::Serialize;
use tauri::{Emitter, State, Window};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_CANCELLED, ERROR_SUCCESS, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE,
};
use windows_sys::Win32::Security::Cryptography::{
    BCryptCloseAlgorithmProvider, BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash,
    BCryptHashData, BCryptOpenAlgorithmProvider, BCRYPT_SHA256_ALGORITHM,
};
use windows_sys::Win32::System::Com::{
    CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
    KEY_QUERY_VALUE, REG_OPTION_NON_VOLATILE,
};
use windows_sys::Win32::System::SystemInformation::{GetTickCount64, IMAGE_FILE_MACHINE_ARM64};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, IsWow64Process2, WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::{
    ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const HOST: &str = "github.com";
const HTTPS: u16 = 443;
/// `FILE_SHARE_READ`: пока файл открыт, подменить его нельзя.
const SHARE_READ: u32 = 0x1;
/// Событие хода установки.
const EVENT: &str = "driver";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Обычный раздел автозапуска Windows.
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Сколько установщик может работать после появления драйвера, прежде чем подсказать
/// пользователю, что тот ждёт ответа в своём окне.
const SETTLE: Duration = Duration::from_secs(20);
/// Часы могли подвести: время загрузки Windows сравнивается с запасом.
const SAME_BOOT_SECONDS: u64 = 180;

/// Одновременно идёт только одна установка.
#[derive(Default)]
pub struct Installing(Mutex<()>);

#[derive(Serialize)]
pub struct DriverView {
    id: &'static str,
    name: &'static str,
    version: &'static str,
    publisher: &'static str,
    license: &'static str,
    size: u64,
    needs_reboot: bool,
    installed: bool,
    /// Установлен в этом сеансе Windows и заработает после перезагрузки.
    reboot: bool,
    /// Есть ли установщик для этого компьютера.
    supported: bool,
}

#[derive(Clone, Serialize)]
struct Progress {
    id: &'static str,
    /// "download" | "verify" | "install" | "waiting".
    phase: &'static str,
    percent: Option<u8>,
}

/// Код для перевода в окне и подробность, если она есть.
#[derive(Debug, Serialize)]
pub struct DriverError {
    code: &'static str,
    detail: String,
}

fn fail(code: &'static str) -> DriverError {
    DriverError {
        code,
        detail: String::new(),
    }
}

fn because(code: &'static str) -> impl Fn(io::Error) -> DriverError {
    move |error| DriverError {
        code,
        detail: error.to_string(),
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

#[tauri::command(async)]
pub fn drivers_status() -> Vec<DriverView> {
    let arm64 = is_arm64();
    DRIVERS
        .iter()
        .map(|d| {
            let installed = service_exists(d.service);
            let pkg = d.package(arm64);
            DriverView {
                id: d.id,
                name: d.name,
                version: d.version,
                publisher: d.publisher,
                license: d.license,
                size: pkg.map_or(d.x64.size, |p| p.size),
                needs_reboot: d.needs_reboot,
                installed,
                reboot: installed && reboot_pending(d),
                supported: pkg.is_some(),
            }
        })
        .collect()
}

/// Скачивает, проверяет и запускает установщик. Возвращает `true`, если драйвер
/// заработает только после перезагрузки.
#[tauri::command(async)]
pub fn driver_install(
    window: Window,
    running: State<'_, Installing>,
    id: String,
) -> Result<bool, DriverError> {
    let driver = driver(&id).ok_or_else(|| fail("unknown"))?;
    let _running = match running.0.try_lock() {
        Ok(guard) => guard,
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(TryLockError::WouldBlock) => return Err(fail("busy")),
    };
    if service_exists(driver.service) {
        return Ok(reboot_pending(driver));
    }
    let Some(pkg) = driver.package(is_arm64()) else {
        return Err(fail("arch"));
    };
    let owner = window
        .hwnd()
        .map_err(|error| because("failed")(io::Error::other(error.to_string())))?
        .0 as usize;
    let tell = |phase, percent| {
        let progress = Progress {
            id: driver.id,
            phase,
            percent,
        };
        // окно могли закрыть: установке это не мешает
        let _ = window.emit(EVENT, progress);
    };
    let folder = Folder::new(driver)?;
    let path = folder.0.join(pkg.file);
    tell("download", Some(0));
    download(pkg, &path, |percent| tell("download", Some(percent)))?;
    tell("verify", None);
    // с этого места файл открыт без права записи для других: проверяется ровно то,
    // что потом запускается
    let locked = open_checked(pkg, &path)?;
    tell("install", None);
    if driver.installer == InstallerKind::AdvancedInstaller {
        prepare_run_key();
    }
    let code = run_elevated(&path, owner, driver, &|| tell("waiting", None))?;
    drop(locked);
    let reboot = match install_outcome_for(driver.installer, code) {
        InstallOutcome::Done => driver.needs_reboot,
        InstallOutcome::Reboot => true,
        InstallOutcome::Cancelled => return Err(fail("cancelled")),
        InstallOutcome::Busy => return Err(fail("msi_busy")),
        InstallOutcome::Failed(code) => {
            return Err(DriverError {
                code: "failed",
                detail: code.to_string(),
            })
        }
    };
    if !service_exists(driver.service) && !reboot {
        return Err(DriverError {
            code: "failed",
            detail: "0".into(),
        });
    }
    if reboot {
        // без записи окно лишь не напомнит о перезагрузке
        let _ = remember_reboot(driver);
    }
    Ok(reboot)
}

/// Страница проекта в браузере: адрес берётся только из каталога.
#[tauri::command(async)]
pub fn driver_page(id: String) -> Result<(), DriverError> {
    let driver = driver(&id).ok_or_else(|| fail("unknown"))?;
    open(driver.page)
}

/// Список программ Windows. Сам PadLite драйверы не удаляет: ими могут пользоваться
/// DS4Windows, DSX и другие.
#[tauri::command(async)]
pub fn driver_uninstall() -> Result<(), DriverError> {
    open("ms-settings:appsfeatures")
}

fn open(target: &str) -> Result<(), DriverError> {
    Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", target])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
        .map_err(because("failed"))
}

pub fn service_exists(name: &str) -> bool {
    let key = wide(&format!(r"SYSTEM\CurrentControlSet\Services\{name}"));
    let mut handle: HKEY = null_mut();
    // SAFETY: строка завершена нулём; открытый ключ закрывается.
    unsafe {
        let status = RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut handle,
        );
        if status != ERROR_SUCCESS {
            return false;
        }
        RegCloseKey(handle);
    }
    true
}

/// Модуль обновления HidHide записывает себя в автозапуск пользователя. Если у нового
/// пользователя этого раздела реестра ещё нет, он показывает ошибку, и тихая установка
/// ждёт, пока окно закроют. Пустой раздел ничего не запускает.
fn prepare_run_key() {
    let name = wide(RUN_KEY);
    let mut key: HKEY = null_mut();
    // SAFETY: строка завершена нулём; открытый ключ закрывается.
    unsafe {
        let status = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            name.as_ptr(),
            0,
            null(),
            REG_OPTION_NON_VOLATILE,
            KEY_QUERY_VALUE,
            null(),
            &mut key,
            null_mut(),
        );
        // без раздела установка пройдёт, только попросит закрыть окно
        if status == ERROR_SUCCESS {
            RegCloseKey(key);
        }
    }
}

/// Windows на ARM: PadLite там работает через эмуляцию, а драйвер нет.
fn is_arm64() -> bool {
    let (mut process, mut native) = (0, 0);
    // SAFETY: псевдодескриптор процесса и указатели на свои переменные.
    let ok = unsafe { IsWow64Process2(GetCurrentProcess(), &mut process, &mut native) };
    ok != 0 && native == IMAGE_FILE_MACHINE_ARM64
}

// ---------- напоминание о перезагрузке ----------

/// Когда загрузилась Windows, в секундах Unix. «Завершение работы» при быстром запуске
/// это время не меняет, и драйверы оно тоже не перезагружает.
fn boot_time() -> u64 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    // SAFETY: функция без параметров.
    let up = unsafe { GetTickCount64() };
    now.as_secs().saturating_sub(up / 1000)
}

fn reboot_file(driver: &Driver) -> Option<PathBuf> {
    let dir = std::env::var_os("APPDATA").filter(|dir| !dir.is_empty())?;
    Some(
        PathBuf::from(dir)
            .join("PadLite")
            .join(format!("reboot-{}.txt", driver.id)),
    )
}

fn remember_reboot(driver: &Driver) -> io::Result<()> {
    let file = reboot_file(driver).ok_or(io::ErrorKind::NotFound)?;
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(file, boot_time().to_string())
}

fn reboot_pending(driver: &Driver) -> bool {
    let Some(file) = reboot_file(driver) else {
        return false;
    };
    let Ok(text) = fs::read_to_string(&file) else {
        return false;
    };
    let pending = text
        .trim()
        .parse()
        .is_ok_and(|boot: u64| boot.abs_diff(boot_time()) <= SAME_BOOT_SECONDS);
    if !pending {
        // уже перезагрузились
        let _ = fs::remove_file(file);
    }
    pending
}

// ---------- загрузка и проверка ----------

/// Новая папка под установщик; удаляется вместе с ним.
struct Folder(PathBuf);

impl Folder {
    fn new(driver: &Driver) -> Result<Folder, DriverError> {
        let base = std::env::temp_dir();
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let name = format!(
            "PadLite-{}-{}-{}",
            driver.id,
            std::process::id(),
            time.as_nanos()
        );
        let path = base.join(name);
        // папка обязана быть новой: в чужой рядом могла бы лежать посторонняя DLL
        fs::create_dir(&path).map_err(because("disk"))?;
        Ok(Folder(path))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // не получилось: останется во временной папке, её чистит Windows
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Дескриптор WinHTTP.
struct Http(*mut core::ffi::c_void);

impl Http {
    fn checked(handle: *mut core::ffi::c_void) -> Result<Http, DriverError> {
        if handle.is_null() {
            return Err(because("network")(io::Error::last_os_error()));
        }
        Ok(Http(handle))
    }
}

impl Drop for Http {
    fn drop(&mut self) {
        // SAFETY: дескриптор свой и закрывается один раз.
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn network(ok: i32) -> Result<(), DriverError> {
    if ok == 0 {
        return Err(because("network")(io::Error::last_os_error()));
    }
    Ok(())
}

fn download(pkg: &DriverPackage, path: &Path, progress: impl Fn(u8)) -> Result<(), DriverError> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(path)
        .map_err(because("disk"))?;
    let (agent, host) = (wide("PadLite"), wide(HOST));
    let (get, target) = (wide("GET"), wide(pkg.path));
    // SAFETY: строки завершены нулём и живут до конца функции; дескрипторы закрывает
    // `Http` в обратном порядке; длины совпадают с буферами.
    unsafe {
        let session = Http::checked(WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ))?;
        network(WinHttpSetTimeouts(
            session.0, 15_000, 15_000, 30_000, 30_000,
        ))?;
        let connection = Http::checked(WinHttpConnect(session.0, host.as_ptr(), HTTPS, 0))?;
        // перенаправления GitHub на свой сервер файлов WinHTTP проходит сам, с HTTPS
        // на HTTP не переходит
        let request = Http::checked(WinHttpOpenRequest(
            connection.0,
            get.as_ptr(),
            target.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        network(WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0))?;
        network(WinHttpReceiveResponse(request.0, null_mut()))?;
        let mut status = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        network(WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&mut status as *mut u32).cast(),
            &mut size,
            null_mut(),
        ))?;
        if status != 200 {
            return Err(DriverError {
                code: "http",
                detail: status.to_string(),
            });
        }
        let mut buffer = vec![0u8; 64 * 1024];
        let (mut total, mut shown) = (0u64, 0u8);
        loop {
            let mut read = 0u32;
            network(WinHttpReadData(
                request.0,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                &mut read,
            ))?;
            if read == 0 {
                break;
            }
            total += u64::from(read);
            if total > pkg.size {
                return Err(fail("hash"));
            }
            file.write_all(&buffer[..read as usize])
                .map_err(because("disk"))?;
            let percent = (total * 100 / pkg.size) as u8;
            if percent != shown {
                shown = percent;
                progress(percent);
            }
        }
        if total != pkg.size {
            // связь оборвалась или файл на сервере заменили
            return Err(fail("hash"));
        }
    }
    file.sync_all().map_err(because("disk"))
}

/// Открывает файл так, что изменить или удалить его нельзя, и сверяет сумму.
fn open_checked(pkg: &DriverPackage, path: &Path) -> Result<File, DriverError> {
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(SHARE_READ)
        .open(path)
        .map_err(because("disk"))?;
    let sum = sha256(&mut file).map_err(because("disk"))?;
    if sum != pkg.sha256 {
        return Err(fail("hash"));
    }
    Ok(file)
}

fn sha256(from: &mut impl Read) -> io::Result<String> {
    let check = |status: i32| {
        if status < 0 {
            return Err(io::Error::other(format!("BCrypt {status:#x}")));
        }
        Ok(())
    };
    let mut algorithm = null_mut();
    let mut hash = null_mut();
    let mut digest = [0u8; 32];
    // SAFETY: дескрипторы создаются и освобождаются здесь же; длины точные.
    unsafe {
        check(BCryptOpenAlgorithmProvider(
            &mut algorithm,
            BCRYPT_SHA256_ALGORITHM,
            null(),
            0,
        ))?;
        let result = (|| {
            check(BCryptCreateHash(
                algorithm,
                &mut hash,
                null_mut(),
                0,
                null(),
                0,
                0,
            ))?;
            let mut buffer = vec![0u8; 64 * 1024];
            loop {
                let read = from.read(&mut buffer)?;
                if read == 0 {
                    break;
                }
                check(BCryptHashData(hash, buffer.as_ptr(), read as u32, 0))?;
            }
            check(BCryptFinishHash(
                hash,
                digest.as_mut_ptr(),
                digest.len() as u32,
                0,
            ))
        })();
        if !hash.is_null() {
            BCryptDestroyHash(hash);
        }
        BCryptCloseAlgorithmProvider(algorithm, 0);
        result?;
    }
    Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
}

// ---------- запуск ----------

/// Запускает установщик с запросом прав администратора и ждёт его. Возвращает код
/// завершения. `stuck` вызывается один раз, если драйвер уже стоит, а установщик всё
/// не заканчивает.
fn run_elevated(
    path: &Path,
    owner: usize,
    driver: &Driver,
    stuck: &(dyn Fn() + Sync),
) -> Result<u32, DriverError> {
    let path = path.to_str().map(wide).ok_or_else(|| fail("disk"))?;
    let silent = driver.installer.silent_args();
    // запросу прав нужен поток с однопоточным COM
    let run = move || {
        let (verb, arguments) = (wide("runas"), wide(silent));
        // SAFETY: строки и структура живут до конца вызова; дескриптор процесса
        // закрывается; COM освобождается на том же потоке.
        unsafe {
            let com = CoInitializeEx(
                null(),
                (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
            );
            let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
            info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
            info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
            info.hwnd = owner as _;
            info.lpVerb = verb.as_ptr();
            info.lpFile = path.as_ptr();
            info.lpParameters = arguments.as_ptr();
            info.nShow = SW_SHOWNORMAL;
            let started = ShellExecuteExW(&mut info) != 0;
            let error = GetLastError();
            if com >= 0 {
                CoUninitialize();
            }
            if !started {
                return Err(match error {
                    // пользователь нажал «Нет» в запросе Windows
                    ERROR_CANCELLED => fail("cancelled"),
                    _ => because("failed")(io::Error::from_raw_os_error(error as i32)),
                });
            }
            if info.hProcess.is_null() {
                return Err(fail("failed"));
            }
            let mut code = 0;
            let finished = wait(info.hProcess, driver, stuck) == WAIT_OBJECT_0
                && GetExitCodeProcess(info.hProcess, &mut code) != 0;
            let error = io::Error::last_os_error();
            CloseHandle(info.hProcess);
            if !finished {
                return Err(because("failed")(error));
            }
            Ok(code)
        }
    };
    std::thread::scope(|scope| scope.spawn(run).join()).unwrap_or_else(|_| Err(fail("failed")))
}

/// Ждёт конца процесса; возвращает ответ `WaitForSingleObject`.
fn wait(process: HANDLE, driver: &Driver, stuck: &dyn Fn()) -> u32 {
    let mut ready: Option<Instant> = None;
    let mut told = false;
    loop {
        // SAFETY: дескриптор процесса открыт до возврата.
        let answer = unsafe { WaitForSingleObject(process, 1000) };
        if answer != WAIT_TIMEOUT {
            return answer;
        }
        if ready.is_none() && service_exists(driver.service) {
            ready = Some(Instant::now());
        }
        if !told && ready.is_some_and(|at| at.elapsed() >= SETTLE) {
            told = true;
            stuck();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_known_value() {
        assert_eq!(
            sha256(&mut &b"abc"[..]).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn changed_file_is_refused_and_good_one_is_locked() {
        let pkg = DriverPackage {
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ..DRIVERS[0].x64
        };
        let folder = Folder::new(&DRIVERS[0]).unwrap();
        let path = folder.0.join("setup.exe");
        fs::write(&path, b"abc").unwrap();
        let locked = open_checked(&pkg, &path).unwrap();
        assert!(fs::write(&path, b"evil").is_err());
        assert!(fs::remove_file(&path).is_err());
        drop(locked);
        fs::write(&path, b"abd").unwrap();
        assert_eq!(open_checked(&pkg, &path).unwrap_err().code, "hash");
        let dir = folder.0.clone();
        drop(folder);
        assert!(!dir.exists());
    }

    /// Нужна сеть: `cargo test -p padlite-ui -- --ignored`. Ничего не запускает.
    #[test]
    #[ignore]
    fn real_downloads_match_the_catalogue() {
        for driver in &DRIVERS {
            for pkg in driver.all_packages() {
                let folder = Folder::new(driver).unwrap();
                let path = folder.0.join(pkg.file);
                download(pkg, &path, |_| ()).unwrap();
                open_checked(pkg, &path).unwrap();
            }
        }
    }

    #[test]
    fn absent_service() {
        assert!(!service_exists("PadLite-no-such-driver"));
    }
}
