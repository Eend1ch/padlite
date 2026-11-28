//! Автозапуск: только в тестовом ключе HKCU\Software\PadLiteTest\<уникально>.
//! Настоящий RUN_KEY не читается и не изменяется.
use padlite_daemon::autostart::{read, write, RUN_KEY};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteKeyW, RegDeleteTreeW, RegOpenKeyExW, RegQueryValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_QUERY_VALUE, REG_SZ,
};

const PARENT: &str = r"Software\PadLiteTest";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Уникальный тестовый ключ, удаляется вместе с содержимым даже при панике.
struct TestKey(String);

impl TestKey {
    fn new() -> TestKey {
        static N: AtomicU32 = AtomicU32::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        TestKey(format!(
            r"{PARENT}\{}-{nanos}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ))
    }
}

impl Drop for TestKey {
    fn drop(&mut self) {
        assert!(self.0.starts_with(r"Software\PadLiteTest\"));
        // SAFETY: строки завершены нулём и живут до конца вызовов.
        unsafe {
            RegDeleteTreeW(HKEY_CURRENT_USER, wide(&self.0).as_ptr());
            // удаляется, только если подключей других тестов не осталось
            RegDeleteKeyW(HKEY_CURRENT_USER, wide(PARENT).as_ptr());
        }
    }
}

#[test]
fn run_key_constant() {
    assert_eq!(RUN_KEY, r"Software\Microsoft\Windows\CurrentVersion\Run");
}

#[test]
fn missing_key_and_value_are_none() {
    let key = TestKey::new();
    assert_eq!(read(&key.0, "PadLite").unwrap(), None);
    write(&key.0, "Other", Some("x")).unwrap();
    assert_eq!(read(&key.0, "PadLite").unwrap(), None);
}

#[test]
fn write_read_overwrite_delete() {
    let key = TestKey::new();
    let long = r#""C:\Program Files\Пад Лайт\очень длинный путь\padlite-daemon.exe""#;
    write(&key.0, "PadLite", Some(long)).unwrap();
    assert_eq!(read(&key.0, "PadLite").unwrap().as_deref(), Some(long));
    // более короткое значение не оставляет хвоста
    write(&key.0, "PadLite", Some("a")).unwrap();
    assert_eq!(read(&key.0, "PadLite").unwrap().as_deref(), Some("a"));
    write(&key.0, "PadLite", None).unwrap();
    assert_eq!(read(&key.0, "PadLite").unwrap(), None);
}

#[test]
fn long_and_empty_values() {
    let key = TestKey::new();
    for value in ["я".repeat(260), "z".repeat(4000), String::new()] {
        write(&key.0, "PadLite", Some(&value)).unwrap();
        assert_eq!(read(&key.0, "PadLite").unwrap(), Some(value));
    }
}

#[test]
fn deleting_absent_is_ok() {
    let key = TestKey::new();
    // ключа ещё нет
    write(&key.0, "PadLite", None).unwrap();
    // ключ есть, значения нет
    write(&key.0, "Other", Some("x")).unwrap();
    write(&key.0, "PadLite", None).unwrap();
    write(&key.0, "PadLite", None).unwrap();
}

#[test]
fn other_values_stay() {
    let key = TestKey::new();
    write(&key.0, "Other", Some("keep")).unwrap();
    write(&key.0, "PadLite", Some("mine")).unwrap();
    write(&key.0, "PadLite", None).unwrap();
    assert_eq!(read(&key.0, "Other").unwrap().as_deref(), Some("keep"));
}

/// Run читает только строковые значения; без раскрытия переменных.
#[test]
fn value_is_reg_sz() {
    let key = TestKey::new();
    let command = r#""C:\%TEMP%\padlite-daemon.exe""#;
    write(&key.0, "PadLite", Some(command)).unwrap();
    let mut handle: HKEY = std::ptr::null_mut();
    // SAFETY: строка завершена нулём, handle живёт до конца вызова.
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            wide(&key.0).as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut handle,
        )
    };
    assert_eq!(status, 0);
    let mut kind = 0u32;
    let mut size = 0u32;
    // SAFETY: handle открыт выше; запрашиваются только тип и размер, буфер не передаётся.
    // RegQueryValueExW, в отличие от RegGetValueW, возвращает размер ровно как в реестре.
    let status = unsafe {
        let status = RegQueryValueExW(
            handle,
            wide("PadLite").as_ptr(),
            std::ptr::null(),
            &mut kind,
            std::ptr::null_mut(),
            &mut size,
        );
        RegCloseKey(handle);
        status
    };
    assert_eq!(status, 0);
    assert_eq!(kind, REG_SZ);
    // UTF-16 с одним завершающим нулём
    assert_eq!(size as usize, (command.encode_utf16().count() + 1) * 2);
    assert_eq!(read(&key.0, "PadLite").unwrap().as_deref(), Some(command));
}
