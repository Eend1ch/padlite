//! synthetic: импорт и экспорт профилей (SPEC, «Интерфейсы волны 5», 5.4).
mod common;

use common::Rng;
use padlite_core::*;
use serde_json::{json, Value};

fn profile(name: &str, leds: u8) -> Profile {
    Profile {
        name: name.into(),
        settings: Settings {
            player_leds: Some(leds),
            ..Default::default()
        },
        apps: vec!["игра.exe".into()],
    }
}

fn many(n: usize) -> Vec<Profile> {
    (0..n).map(|i| profile(&format!("p{i}"), 1)).collect()
}

fn file(profiles: Value) -> String {
    json!({"format":"padlite-profiles","version":1,"profiles":profiles}).to_string()
}

fn rejected(text: &str) {
    let start: String = text.chars().take(200).collect();
    match import_profiles(text) {
        Ok(p) => panic!("принят {start:?}: {p:?}"),
        Err(e) => assert!(
            e.chars().any(|c| ('а'..='я').contains(&c)),
            "причина не по-русски ({start:?}): {e:?}"
        ),
    }
}

#[test]
fn constants() {
    assert_eq!(PROFILE_FILE_FORMAT, "padlite-profiles");
    assert_eq!(PROFILE_FILE_VERSION, 1);
}

#[test]
fn export_shape() {
    let p = vec![profile("Игра", 2)];
    let j: Value = serde_json::from_str(&export_profiles(&p)).expect("JSON");
    assert_eq!(j["format"], "padlite-profiles");
    assert_eq!(j["version"], 1);
    assert_eq!(j["profiles"], serde_json::to_value(&p).unwrap());
}

#[test]
fn round_trip() {
    let full = Profile {
        name: "Всё \"сразу\"".into(),
        settings: Settings {
            light: Some(LightSetting::Rainbow { period_ms: 3000 }),
            player_leds: Some(5),
            left_trigger: Some(TriggerEffect::preset("hard").unwrap()),
            right_trigger: Some(TriggerEffect::Off),
            ..Default::default()
        },
        apps: vec!["a.exe".into(), "Б.exe".into()],
    };
    for list in [
        vec![full.clone()],
        vec![full, profile("b", 0)],
        many(MAX_PROFILES),
    ] {
        assert_eq!(import_profiles(&export_profiles(&list)), Ok(list));
    }
}

#[test]
fn bom_and_trim() {
    let text = format!("\u{FEFF}{}", file(json!([{"name":"  a b  "}])));
    let got = import_profiles(&text).expect("BOM");
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].name, "a b");
}

#[test]
fn rejects_bad_files() {
    let one = json!([{"name":"a"}]);
    for text in [
        String::new(),
        "мусор".into(),
        "null".into(),
        "[]".into(),
        r#"["padlite-profiles",1,[{"name":"a"}]]"#.into(),
        "{}".into(),
        "{".into(),
        json!({"version":1,"profiles":one}).to_string(),
        json!({"format":"other","version":1,"profiles":one}).to_string(),
        json!({"format":"padlite-profiles","profiles":one}).to_string(),
        json!({"format":"padlite-profiles","version":0,"profiles":one}).to_string(),
        json!({"format":"padlite-profiles","version":2,"profiles":one}).to_string(),
        json!({"format":"padlite-profiles","version":"1","profiles":one}).to_string(),
        json!({"format":"padlite-profiles","version":1}).to_string(),
        file(json!([])),
        file(json!({})),
        file(json!([5])),
        file(json!([{"name":""}])),
        file(json!([{"name":"   "}])),
        file(json!([{"name":"x".repeat(41)}])),
        file(json!([{"name":"a","settings":{"player_leds":6}}])),
        file(json!([{"name":"a","apps":[r"C:\a.exe"]}])),
        file(json!([{"name":"ok"},{"name":""}])),
        file(json!([{"name":"Игра"},{"name":" ИГРА "}])),
        file(serde_json::to_value(many(MAX_PROFILES + 1)).unwrap()),
        "[".repeat(100_000),
    ] {
        rejected(&text);
    }
}

#[test]
fn truncated_and_garbage() {
    let text = export_profiles(&[profile("Игра", 2)]);
    assert!(import_profiles(&text).is_ok());
    let text = text.trim_end();
    for n in (0..text.len()).filter(|&n| text.is_char_boundary(n)) {
        assert!(import_profiles(&text[..n]).is_err(), "{n}");
    }
    let mut rng = Rng(9);
    for i in 0..3000 {
        assert!(import_profiles(&String::from_utf8_lossy(&rng.bytes(i % 150))).is_err());
    }
}

fn config(names: &[&str]) -> Config {
    Config {
        profiles: names.iter().map(|n| profile(n, 1)).collect(),
        ..Config::default()
    }
}

#[test]
fn config_replaces_in_place_and_appends() {
    let mut c = config(&["a", "Игра", "c"]);
    c.activate_profile(Some("Игра")).unwrap();
    c.import_profiles(vec![profile("new", 3), profile("ИГРА", 4)])
        .unwrap();
    let got: Vec<(&str, Option<u8>)> = c
        .profiles
        .iter()
        .map(|p| (p.name.as_str(), p.settings.player_leds))
        .collect();
    assert_eq!(
        got,
        [
            ("a", Some(1)),
            ("ИГРА", Some(4)),
            ("c", Some(1)),
            ("new", Some(3))
        ]
    );
    assert_eq!(c.effective_settings().player_leds, Some(4));
}

#[test]
fn config_is_all_or_nothing() {
    let mut c = config(&["a"]);
    let before = c.clone();
    let bad = vec![profile("a", 5), profile("b", 2), profile("", 1)];
    assert!(c.import_profiles(bad).is_err());
    assert_eq!(c, before);
    assert!(c.import_profiles(vec![profile("b", 9)]).is_err());
    assert_eq!(c, before);
}

#[test]
fn config_limit() {
    let mut c = Config {
        profiles: many(MAX_PROFILES - 1),
        ..Config::default()
    };
    let before = c.clone();
    let over = vec![profile("p0", 5), profile("x", 1), profile("y", 1)];
    assert!(c.import_profiles(over).is_err());
    assert_eq!(c, before);
    c.import_profiles(vec![profile("p0", 5), profile("x", 1)])
        .unwrap();
    assert_eq!(c.profiles.len(), MAX_PROFILES);
    // замена при полном списке разрешена
    c.import_profiles(vec![profile("x", 2)]).unwrap();
    assert_eq!(c.profiles.len(), MAX_PROFILES);
    assert_eq!(c.profiles[MAX_PROFILES - 1].settings.player_leds, Some(2));
}
