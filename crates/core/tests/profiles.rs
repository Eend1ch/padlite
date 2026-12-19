//! synthetic: профили и новые запросы (SPEC, «Интерфейсы волны 4»).
mod common;

use common::Rng;
use padlite_core::*;
use serde_json::{json, Value};

fn leds(n: u8) -> Settings {
    Settings {
        player_leds: Some(n),
        ..Default::default()
    }
}

fn profile(name: &str, settings: Settings) -> Profile {
    Profile {
        name: name.into(),
        settings,
        apps: Vec::new(),
    }
}

fn named(name: &str) -> Profile {
    profile(name, Settings::default())
}

fn with_apps(apps: Vec<String>) -> Profile {
    Profile { apps, ..named("p") }
}

fn config_with(names: &[&str]) -> Config {
    let mut c = Config::default();
    for name in names {
        c.save_profile(named(name)).expect(name);
    }
    c
}

fn names(c: &Config) -> Vec<&str> {
    c.profiles.iter().map(|p| p.name.as_str()).collect()
}

fn base() -> Settings {
    Settings {
        light: Some(LightSetting::Static { color: [1, 2, 3] }),
        player_leds: Some(1),
        left_trigger: Some(TriggerEffect::Off),
        right_trigger: None,
        ..Default::default()
    }
}

fn overlay() -> Settings {
    Settings {
        player_leds: Some(4),
        right_trigger: Some(TriggerEffect::preset("hard").unwrap()),
        ..Default::default()
    }
}

fn merged() -> Settings {
    let mut s = base();
    s.merge(&overlay());
    s
}

#[test]
fn limits_and_defaults() {
    assert_eq!(MAX_PROFILES, 32);
    let c = Config::default();
    assert!(c.profiles.is_empty());
    assert_eq!(c.active_profile, None);
}

#[test]
fn profile_json() {
    let p = Profile {
        name: "Гонки".into(),
        settings: leds(2),
        apps: vec!["game.exe".into()],
    };
    let j = json!({"name":"Гонки","settings":{"player_leds":2},"apps":["game.exe"]});
    assert_eq!(serde_json::to_value(&p).unwrap(), j);
    assert_eq!(serde_json::from_value::<Profile>(j).unwrap(), p);
    // отсутствующие поля пустые
    assert_eq!(
        serde_json::from_str::<Profile>(r#"{"name":"a"}"#).unwrap(),
        named("a")
    );
}

#[test]
fn validate_name() {
    for name in [
        "a".to_string(),
        "Профиль 1".to_string(),
        "я".repeat(40),
        // длина считается после trim, в символах
        format!("   {}   ", "я".repeat(40)),
        "  a  ".to_string(),
    ] {
        assert_eq!(named(&name).validate(), Ok(()), "{name:?}");
    }
    for name in [
        String::new(),
        " ".to_string(),
        "     ".to_string(),
        "a".repeat(41),
        "я".repeat(41),
        "a\nb".to_string(),
        "a\tb".to_string(),
        "a\0b".to_string(),
        "a\u{1b}b".to_string(),
        "a\u{7f}b".to_string(),
        "a\u{85}b".to_string(),
    ] {
        let message = named(&name).validate().expect_err(&format!("{name:?}"));
        assert!(!message.is_empty());
    }
}

#[test]
fn validate_checks_settings() {
    assert!(profile("p", base()).validate().is_ok());
    assert!(profile("p", leds(6)).validate().is_err());
    let bad = Settings {
        left_trigger: Some(TriggerEffect::Feedback {
            position: 10,
            strength: 1,
        }),
        ..Default::default()
    };
    assert!(profile("p", bad).validate().is_err());
}

#[test]
fn validate_apps() {
    let different = |n: usize| (0..n).map(|i| format!("{i}.exe")).collect::<Vec<_>>();
    for apps in [
        vec![],
        vec!["game.exe".to_string()],
        vec!["Моя игра (x64).exe".to_string()],
        // 100 символов, а не байт
        vec!["я".repeat(100)],
        different(20),
    ] {
        let p = with_apps(apps);
        assert_eq!(p.validate(), Ok(()), "{:?}", p.apps);
    }
    for apps in [
        vec![String::new()],
        vec!["ok.exe".to_string(), String::new()],
        vec!["a".repeat(101)],
        vec!["я".repeat(101)],
        vec![r"C:\Games\game.exe".to_string()],
        vec![r"dir\game.exe".to_string()],
        vec!["dir/game.exe".to_string()],
        vec!["ok.exe".to_string(), "/".to_string()],
        vec![r"\".to_string()],
        different(21),
    ] {
        let p = with_apps(apps);
        assert!(p.validate().is_err(), "{:?}", p.apps);
    }
}

#[test]
fn save_trims_and_appends() {
    let c = config_with(&["  Первый ", "Второй", "Третий"]);
    assert_eq!(names(&c), ["Первый", "Второй", "Третий"]);
    assert_eq!(c.active_profile, None, "сохранение не активирует");
    assert_eq!(c.settings, Settings::default());
}

#[test]
fn save_replaces_same_name_in_place() {
    // регистр не учитывается, в том числе у кириллицы
    for (old, new) in [
        ("Гонки", "Гонки"),
        ("Гонки", "ГОНКИ"),
        ("Racing", " racing "),
    ] {
        let mut c = config_with(&["a", old, "b"]);
        c.save_profile(profile(new, leds(3))).unwrap();
        assert_eq!(names(&c), ["a", new.trim(), "b"]);
        assert_eq!(c.profiles[1].settings, leds(3));
    }
}

/// Замена активного профиля не снимает активность, в том числе после перезапуска.
#[test]
fn save_replace_keeps_profile_active() {
    for new in ["Игра", "ИГРА", "  игра "] {
        let mut c = Config {
            settings: base(),
            ..Config::default()
        };
        c.save_profile(named("Игра")).unwrap();
        c.activate_profile(Some("Игра")).unwrap();
        c.save_profile(profile(new, overlay())).unwrap();
        assert_eq!(c.effective_settings(), merged(), "{new:?}");
        let loaded = Config::from_json(&c.to_json()).unwrap();
        assert_eq!(loaded.effective_settings(), merged(), "{new:?}");
    }
}

#[test]
fn save_limit() {
    let mut c = Config::default();
    for i in 0..MAX_PROFILES {
        c.save_profile(named(&format!("p{i}"))).unwrap();
    }
    let full = c.clone();
    let message = c.save_profile(named("лишний")).expect_err("свыше предела");
    assert!(!message.is_empty());
    assert_eq!(c, full);
    // замена в полном списке разрешена
    c.save_profile(profile("P7", leds(2))).unwrap();
    assert_eq!(c.profiles.len(), MAX_PROFILES);
    assert_eq!(c.profiles[7], profile("P7", leds(2)));
    // после удаления место освобождается
    assert!(c.delete_profile("p0"));
    c.save_profile(named("новый")).unwrap();
    assert_eq!(c.profiles.last().unwrap().name, "новый");
}

#[test]
fn save_rejects_invalid_and_changes_nothing() {
    let mut c = config_with(&["a"]);
    let before = c.clone();
    for bad in [
        named(""),
        named("   "),
        named(&"x".repeat(41)),
        profile("a", leds(6)),
        with_apps(vec!["dir/a.exe".into()]),
    ] {
        assert!(c.save_profile(bad.clone()).is_err(), "{bad:?}");
        assert_eq!(c, before);
    }
}

#[test]
fn delete() {
    let mut c = config_with(&["a", "Гонки", "b"]);
    c.activate_profile(Some("b")).unwrap();
    assert!(!c.delete_profile("нет такого"));
    assert!(!c.delete_profile(""));
    assert_eq!(c.profiles.len(), 3);

    assert!(c.delete_profile("гОНКИ"));
    assert_eq!(names(&c), ["a", "b"]);
    assert_eq!(c.active_profile.as_deref(), Some("b"), "удалён не активный");
    assert!(!c.delete_profile("Гонки"));

    assert!(c.delete_profile("B"));
    assert_eq!(c.active_profile, None);
    assert_eq!(names(&c), ["a"]);
}

#[test]
fn activate() {
    let mut c = config_with(&["a", "Гонки"]);
    c.activate_profile(Some("Гонки")).unwrap();
    assert_eq!(c.active_profile.as_deref(), Some("Гонки"));

    let before = c.clone();
    for missing in ["нет", "", "Гонки2"] {
        let message = c.activate_profile(Some(missing)).expect_err(missing);
        assert!(!message.is_empty());
        assert_eq!(c, before, "ошибка ничего не меняет");
    }

    c.activate_profile(Some("a")).unwrap();
    assert_eq!(c.active_profile.as_deref(), Some("a"));
    c.activate_profile(None).unwrap();
    assert_eq!(c.active_profile, None);
    c.activate_profile(None).unwrap();
}

/// Находить ли имя в другом регистре, спека прямо не говорит; если находит,
/// запоминается имя профиля, а не переданное.
#[test]
fn activate_stores_profile_name() {
    let mut c = config_with(&["Гонки"]);
    match c.activate_profile(Some("ГОНКИ")) {
        Ok(()) => assert_eq!(c.active_profile.as_deref(), Some("Гонки")),
        Err(_) => assert_eq!(c.active_profile, None),
    }
}

#[test]
fn effective() {
    let mut c = Config {
        settings: base(),
        ..Config::default()
    };
    assert_eq!(c.effective_settings(), base());
    c.save_profile(profile("p", overlay())).unwrap();
    c.save_profile(named("пустой")).unwrap();
    assert_eq!(c.effective_settings(), base(), "не активирован");

    c.activate_profile(Some("p")).unwrap();
    assert_eq!(c.effective_settings(), merged());
    assert_eq!(c.settings, base(), "базовые настройки не меняются");

    c.activate_profile(Some("пустой")).unwrap();
    assert_eq!(c.effective_settings(), base());

    c.activate_profile(Some("p")).unwrap();
    c.delete_profile("p");
    assert_eq!(c.effective_settings(), base());

    // имя без профиля, заданное напрямую
    c.active_profile = Some("призрак".into());
    assert_eq!(c.effective_settings(), base());
}

#[test]
fn from_json_profiles() {
    let c = Config::from_json(
        r#"{"profiles":[{"name":"a"},{"name":"b","settings":{"player_leds":2},"apps":["b.exe"]}],
            "active_profile":"b"}"#,
    )
    .unwrap();
    assert_eq!(names(&c), ["a", "b"]);
    assert_eq!(c.profiles[1].apps, ["b.exe"]);
    assert_eq!(c.active_profile.as_deref(), Some("b"));
    assert_eq!(c.effective_settings(), leds(2));

    // файл волны 3 читается как раньше
    let old = Config::from_json(r#"{"full_bluetooth":true,"settings":{"player_leds":1}}"#).unwrap();
    assert!(old.profiles.is_empty());
    assert_eq!(old.active_profile, None);
}

#[test]
fn from_json_unknown_active_becomes_none() {
    for s in [
        r#"{"active_profile":"нет"}"#,
        r#"{"profiles":[],"active_profile":""}"#,
        r#"{"profiles":[{"name":"a"}],"active_profile":"b"}"#,
    ] {
        let c = Config::from_json(s).expect(s);
        assert_eq!(c.active_profile, None, "{s}");
    }
}

#[test]
fn from_json_rejects_bad_profiles() {
    let many_apps = json!({"profiles":[{"name":"a","apps":vec!["a.exe"; 21]}]}).to_string();
    for s in [
        r#"{"profiles":[{"name":""}]}"#,
        r#"{"profiles":[{}]}"#,
        r#"{"profiles":[{"name":"  "}]}"#,
        r#"{"profiles":[{"name":"a\nb"}]}"#,
        r#"{"profiles":[{"name":"a","settings":{"player_leds":6}}]}"#,
        r#"{"profiles":[{"name":"a","apps":["x/y.exe"]}]}"#,
        r#"{"profiles":[{"name":"a","apps":[""]}]}"#,
        r#"{"profiles":[{"name":"a"},{"name":"b","apps":[5]}]}"#,
        r#"{"profiles":[{"name":5}]}"#,
        r#"{"profiles":{}}"#,
        r#"{"profiles":null}"#,
        r#"{"profiles":[null]}"#,
        r#"{"active_profile":5}"#,
        // повтор имён
        r#"{"profiles":[{"name":"a"},{"name":"a"}]}"#,
        r#"{"profiles":[{"name":"Игра"},{"name":"b"},{"name":"ИГРА"}]}"#,
        many_apps.as_str(),
    ] {
        assert!(Config::from_json(s).is_err(), "{s}");
    }
}

#[test]
fn config_with_profiles_round_trip() {
    let mut c = Config {
        settings: base(),
        ..Config::default()
    };
    c.save_profile(Profile {
        apps: vec!["a.exe".into(), "Игра.exe".into()],
        ..profile("Гонки \"1\"", overlay())
    })
    .unwrap();
    c.save_profile(named("пустой")).unwrap();
    c.activate_profile(Some("пустой")).unwrap();
    let text = c.to_json();
    assert_eq!(Config::from_json(&text), Ok(c));

    let text = text.trim_end();
    for n in (0..text.len()).filter(|&n| text.is_char_boundary(n)) {
        assert!(Config::from_json(&text[..n]).is_err(), "обрезано на {n}");
    }
    let mut rng = Rng(404);
    for _ in 0..3000 {
        let mut broken = text.as_bytes().to_vec();
        let at = rng.next() as usize % broken.len();
        broken[at] = rng.next() as u8;
        if let Ok(c) = Config::from_json(&String::from_utf8_lossy(&broken)) {
            // всё принятое должно быть верным
            for p in &c.profiles {
                assert_eq!(p.validate(), Ok(()));
            }
            c.effective_settings();
        }
    }
}

fn profile_requests() -> Vec<(Value, RequestBody)> {
    vec![
        (
            json!({"type":"save_profile","profile":
                   {"name":"a","settings":{"player_leds":1},"apps":["a.exe"]}}),
            RequestBody::SaveProfile {
                profile: Profile {
                    name: "a".into(),
                    settings: leds(1),
                    apps: vec!["a.exe".into()],
                },
            },
        ),
        (
            json!({"type":"delete_profile","name":"Гонки"}),
            RequestBody::DeleteProfile {
                name: "Гонки".into(),
            },
        ),
        (
            json!({"type":"activate_profile","name":"a"}),
            RequestBody::ActivateProfile {
                name: Some("a".into()),
            },
        ),
        (
            json!({"type":"activate_profile","name":null}),
            RequestBody::ActivateProfile { name: None },
        ),
    ]
}

#[test]
fn profile_requests_parse_and_round_trip() {
    for (mut j, body) in profile_requests() {
        j["v"] = json!(1);
        j["id"] = json!(3);
        let request = Request { v: 1, id: 3, body };
        assert_eq!(parse_request(&j.to_string()), Ok(request.clone()), "{j}");
        let line = serde_json::to_string(&request).unwrap();
        assert!(!line.contains('\n'));
        assert_eq!(parse_request(&line), Ok(request), "{line}");
        for n in (0..line.len()).filter(|&n| line.is_char_boundary(n)) {
            assert_eq!(parse_request(&line[..n]), Err(ProtocolError::BadJson));
        }
    }
    assert_eq!(
        parse_request(r#"{"v":1,"id":1,"type":"save_profile","profile":{"name":"a"}}"#)
            .unwrap()
            .body,
        RequestBody::SaveProfile {
            profile: named("a")
        }
    );
    assert_eq!(
        parse_request(r#"{"v":1,"id":1,"type":"activate_profile"}"#)
            .unwrap()
            .body,
        RequestBody::ActivateProfile { name: None }
    );
}

#[test]
fn bad_profile_requests() {
    for body in [
        r#""type":"save_profile""#,
        r#""type":"save_profile","profile":null"#,
        r#""type":"save_profile","profile":"a""#,
        r#""type":"save_profile","profile":{"name":5}"#,
        r#""type":"save_profile","profile":{"name":"a","apps":"a.exe"}"#,
        r#""type":"delete_profile""#,
        r#""type":"delete_profile","name":null"#,
        r#""type":"delete_profile","name":1"#,
        r#""type":"activate_profile","name":1"#,
        r#""type":"activate_profile","name":["a"]"#,
        r#""type":"SaveProfile","profile":{"name":"a"}"#,
    ] {
        let line = format!(r#"{{"v":1,"id":1,{body}}}"#);
        assert_eq!(parse_request(&line), Err(ProtocolError::BadJson), "{line}");
    }
}

#[test]
fn state_carries_profiles() {
    let mut config = Config::default();
    config.save_profile(profile("p", overlay())).unwrap();
    config.activate_profile(Some("p")).unwrap();
    let state = ServerMessage::State {
        v: 1,
        id: None,
        pads: Vec::new(),
        config,
        autostart: false,
        mic_muted: None,
        auto_profile: None,
        problems: Vec::new(),
        mouse_paused: false,
        haptics_status: "off".into(),
        virtual_status: "off".into(),
        hide_status: "off".into(),
    };
    let line = state.to_line();
    assert!(!line.contains('\n'));
    let j: Value = serde_json::from_str(&line).unwrap();
    assert!(j["id"].is_null());
    assert_eq!(j["config"]["active_profile"], "p");
    assert_eq!(j["config"]["profiles"][0]["name"], "p");
    assert_eq!(serde_json::from_str::<ServerMessage>(&line).unwrap(), state);
}
