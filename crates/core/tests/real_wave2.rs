//! Настоящие входные дампы fixtures/real/ против логики волны 2.
//! Выходных отчётов, feature 0x20 и нажатий кнопки микрофона в дампах покоя нет:
//! вывод на геймпад эти тесты не проверяют.
use padlite_core::*;
use std::path::PathBuf;

/// Разобранные входные отчёты дампа.
fn inputs(name: &str, bus: Bus) -> Vec<InputState> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/real")
        .join(name);
    let text = std::fs::read_to_string(path).expect(name);
    text.lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let f: Vec<&str> = l.split(' ').collect();
            if f[1] == "05" {
                return None;
            }
            let bytes: Vec<u8> = (0..f[3].len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&f[3][i..i + 2], 16).unwrap())
                .collect();
            Some(parse_input(&bytes, bus).unwrap())
        })
        .collect()
}

#[test]
fn idle_dumps_never_fire_mic_button() {
    for (name, bus) in [("usb-idle.txt", Bus::Usb), ("bt-idle.txt", Bus::Bluetooth)] {
        let states = inputs(name, bus);
        assert!(!states.is_empty(), "{name}");
        let mut button = MicButton::default();
        for s in states {
            assert!(!button.update(s.buttons.mic), "{name}");
        }
    }
}

#[test]
fn bt_dump_allows_writes_only_after_full_report() {
    let states = inputs("bt-idle.txt", Bus::Bluetooth);
    let mut seen = false;
    let (mut before, mut after) = (0, 0);
    for s in states {
        seen |= s.kind == ReportKind::BtFull;
        let allowed = write_allowed(Bus::Bluetooth, false, seen);
        assert_eq!(allowed, seen);
        if allowed {
            after += 1;
        } else {
            before += 1;
        }
    }
    assert!(before > 0 && after > 0, "в дампе нужны оба режима");
}
