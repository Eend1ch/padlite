//! Настоящие дампы из fixtures/real/ (они важнее synthetic).
//! Пока там нет файлов, тест проходит и НИЧЕГО не доказывает.
use padlite_core::*;
use std::path::PathBuf;

const HEADER: &str = "# padlite-dump v1 ";

#[test]
fn real_dumps_parse() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/real");
    let mut files = 0;
    for entry in std::fs::read_dir(&dir).into_iter().flatten() {
        let path = entry.unwrap().path();
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        if !text.starts_with(HEADER) {
            continue;
        }
        files += 1;
        let mut bus = None;
        for (n, line) in text.lines().enumerate() {
            let at = format!("{}:{}", path.display(), n + 1);
            if let Some(rest) = line.strip_prefix(HEADER) {
                bus = Some(match rest.split(' ').next() {
                    Some("bus=usb") => Bus::Usb,
                    Some("bus=bt") => Bus::Bluetooth,
                    _ => panic!("{at}: неизвестная шина"),
                });
                continue;
            }
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let f: Vec<&str> = line.split(' ').collect();
            assert_eq!(f.len(), 4, "{at}: формат");
            assert!(matches!(f[1], "01" | "31" | "05"), "{at}: запрещённый ID");
            assert!(f[3].is_ascii() && f[3].len().is_multiple_of(2), "{at}: hex");
            let bytes: Vec<u8> = (0..f[3].len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&f[3][i..i + 2], 16).expect(&at))
                .collect();
            assert_eq!(f[2].parse::<usize>().ok(), Some(bytes.len()), "{at}: длина");
            let bus = bus.expect("шапка");
            if f[1] == "05" {
                assert!(Calibration::from_feature(&bytes, bus).is_ok(), "{at}");
            } else if let Err(e) = parse_input(&bytes, bus) {
                panic!("{at}: {e:?}");
            }
        }
    }
    if files == 0 {
        eprintln!("fixtures/real/ пуст: настоящие дампы не проверялись");
    }
}
