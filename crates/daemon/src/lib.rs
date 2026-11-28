//! Части daemon, которые проверяются тестами: автозапуск и named pipe.
//! Интерфейсы: docs/SPEC.md, «Интерфейсы волны 3».

pub mod autostart;
pub mod pipe;

/// Строка для Windows API: UTF-16 с завершающим нулём.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
