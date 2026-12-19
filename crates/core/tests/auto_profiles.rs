//! synthetic: профили под игры и новые поля Config/State/Configure (SPEC, «Интерфейсы волны 5», 5.1).
use padlite_core::*;
use serde_json::{json, Value};

fn leds(n: u8) -> Settings {
    Settings {
        player_leds: Some(n),
        ..Default::default()
    }
}

fn profile(name: &str, settings: Settings, apps: &[&str]) -> Profile {
    Profile {
        name: name.into(),
        settings,
        apps: apps.iter().map(|a| a.to_string()).collect(),
    }
}

fn config() -> Config {
    Config {
        settings: Settings {
            right_trigger: Some(TriggerEffect::Off),
            ..leds(1)
        },
        profiles: vec![
            profile("Первый", leds(2), &["Game.exe", "Игра.exe"]),
            profile("Второй", leds(3), &["game.exe", "other.exe"]),
            profile("Пустой", Settings::default(), &[]),
        ],
        ..Config::default()
    }
}

#[test]
fn profile_for_app_first_match_ignoring_case() {
    let c = config();
    for exe in ["game.exe", "GAME.EXE", "Game.exe", "игра.EXE", "ИГРА.exe"] {
        assert_eq!(c.profile_for_app(exe), Some("Первый"), "{exe}");
    }
    assert_eq!(c.profile_for_app("OTHER.exe"), Some("Второй"));
}

#[test]
fn profile_for_app_no_match() {
    let c = config();
    for exe in [
        "",
        "game",
        "game.exe ",
        "xgame.exe",
        r"C:\g\game.exe",
        "\0",
        "нет.exe",
    ] {
        assert_eq!(c.profile_for_app(exe), None, "{exe:?}");
    }
    assert_eq!(Config::default().profile_for_app("game.exe"), None);
}

#[test]
fn settings_for_auto_replaces_active() {
    let mut c = config();
    c.activate_profile(Some("Первый")).unwrap();
    let s = c.settings_for(Some("Второй"));
    assert_eq!(s.player_leds, Some(3));
    assert_eq!(s.right_trigger, Some(TriggerEffect::Off));
    // авто-профиль не меняет active_profile
    assert_eq!(c.active_profile.as_deref(), Some("Первый"));
}

#[test]
fn settings_for_falls_back_to_active() {
    let mut c = config();
    c.activate_profile(Some("Первый")).unwrap();
    for auto in [None, Some("нет такого"), Some("")] {
        assert_eq!(c.settings_for(auto).player_leds, Some(2), "{auto:?}");
        assert_eq!(c.settings_for(auto).right_trigger, Some(TriggerEffect::Off));
    }
    assert_eq!(c.effective_settings(), c.settings_for(None));
}

#[test]
fn settings_for_empty_auto_profile_is_base_only() {
    let mut c = config();
    c.activate_profile(Some("Первый")).unwrap();
    assert_eq!(c.settings_for(Some("Пустой")), c.settings);
}

#[test]
fn settings_for_without_active() {
    let c = config();
    assert_eq!(c.settings_for(None), c.settings);
    assert_eq!(c.settings_for(Some("Второй")).player_leds, Some(3));
}

#[test]
fn needs_foreground_rules() {
    let mut c = config();
    assert!(c.needs_foreground());
    c.auto_switch = false;
    assert!(!c.needs_foreground());
    c.auto_switch = true;
    c.profiles.iter_mut().for_each(|p| p.apps.clear());
    assert!(!c.needs_foreground());
    c.profiles[2].apps.push("a.exe".into());
    assert!(c.needs_foreground());
    assert!(!Config::default().needs_foreground());
}

#[test]
fn file_name_of_cases() {
    for (path, name) in [
        (r"C:\Games\Foo\game.exe", "game.exe"),
        ("C:/Games/game.exe", "game.exe"),
        (r"C:\Games/sub\игра с пробелом.exe", "игра с пробелом.exe"),
        (r"a/b\c", "c"),
        ("game.exe", "game.exe"),
        (r"\\?\C:\x.exe", "x.exe"),
        (r"C:\dir\", ""),
        ("/", ""),
        ("", ""),
    ] {
        assert_eq!(file_name_of(path), name, "{path:?}");
    }
}

#[test]
fn config_auto_switch_default_and_round_trip() {
    assert!(Config::default().auto_switch);
    assert!(Config::from_json("{}").unwrap().auto_switch);
    let c = Config::from_json(r#"{"auto_switch":false}"#).unwrap();
    assert!(!c.auto_switch);
    assert_eq!(Config::from_json(&c.to_json()), Ok(c));
    assert!(Config::from_json(r#"{"auto_switch":1}"#).is_err());
}

#[test]
fn config_validates_mouse() {
    for bad in [
        r#"{"mouse":{"touch_speed":0}}"#,
        r#"{"mouse":{"gyro_deadzone":31}}"#,
        r#"{"mouse":{"gyro_button":"nope"}}"#,
        r#"{"mouse":{"bindings":[{"button":"r1","action":{"kind":"key","value":"nope"}}]}}"#,
        r#"{"mouse":{"bindings":[{"button":"r1","action":{"kind":"wheel","value":2}}]}}"#,
        r#"{"mouse":5}"#,
    ] {
        assert!(Config::from_json(bad).is_err(), "{bad}");
    }
    let c = Config::from_json(r#"{"mouse":{"enabled":true}}"#).unwrap();
    assert!(c.mouse.enabled && c.mouse.touchpad);
    assert_eq!(c.mouse.bindings.len(), 3);
    assert_eq!(Config::from_json(&c.to_json()), Ok(c));
}

#[test]
fn state_new_fields_default_when_absent() {
    let line = json!({"type":"state","v":1,"id":null,"pads":[],"config":{},
                      "autostart":false,"mic_muted":null});
    match ServerMessage::from_line(line.to_string().as_bytes()) {
        Some(ServerMessage::State {
            auto_profile,
            problems,
            config,
            ..
        }) => {
            assert_eq!(auto_profile, None);
            assert!(problems.is_empty());
            assert!(config.auto_switch);
            // без поля mouse берётся описанное в SPEC значение по умолчанию
            assert_eq!(config.mouse.bindings.len(), 3);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn state_new_fields_round_trip() {
    let state = ServerMessage::State {
        v: 1,
        id: None,
        pads: Vec::new(),
        config: Config::default(),
        autostart: false,
        mic_muted: None,
        auto_profile: Some("Игра".into()),
        problems: vec!["не удалось записать".into()],
        mouse_paused: false,
        haptics_status: "off".into(),
        virtual_status: "off".into(),
        hide_status: "off".into(),
    };
    let line = state.to_line();
    let j: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(j["auto_profile"], "Игра");
    assert_eq!(j["problems"], json!(["не удалось записать"]));
    assert_eq!(j["config"]["auto_switch"], true);
    assert_eq!(j["config"]["mouse"]["gyro"], "off");
    assert_eq!(ServerMessage::from_line(line.as_bytes()), Some(state));
}

#[test]
fn configure_new_fields() {
    let old = parse_request(r#"{"v":1,"id":1,"type":"configure"}"#).unwrap();
    assert!(matches!(
        old.body,
        RequestBody::Configure {
            auto_switch: None,
            mouse: None,
            ..
        }
    ));
    let new = parse_request(
        r#"{"v":1,"id":2,"type":"configure","auto_switch":false,"mouse":{"enabled":true,"gyro":"while_held"}}"#,
    )
    .unwrap();
    match &new.body {
        RequestBody::Configure {
            auto_switch,
            mouse: Some(mouse),
            ..
        } => {
            assert_eq!(*auto_switch, Some(false));
            assert!(mouse.enabled && mouse.touchpad);
            assert_eq!(mouse.gyro, GyroMode::WhileHeld);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(parse_request(&new.to_line()), Ok(new));
}

#[test]
fn import_profiles_request() {
    let r = parse_request(
        r#"{"v":1,"id":3,"type":"import_profiles","profiles":[{"name":"a","settings":{},"apps":["a.exe"]}]}"#,
    )
    .unwrap();
    assert_eq!(
        r.body,
        RequestBody::ImportProfiles {
            profiles: vec![profile("a", Settings::default(), &["a.exe"])]
        }
    );
    assert_eq!(parse_request(&r.to_line()), Ok(r));
    for bad in [
        r#"{"v":1,"id":3,"type":"import_profiles"}"#,
        r#"{"v":1,"id":3,"type":"import_profiles","profiles":5}"#,
        r#"{"v":1,"id":3,"type":"import_profiles","profiles":[5]}"#,
    ] {
        assert_eq!(parse_request(bad), Err(ProtocolError::BadJson), "{bad}");
    }
}
