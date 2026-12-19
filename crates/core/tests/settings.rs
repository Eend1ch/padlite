//! synthetic: Settings и Config (SPEC, «Интерфейсы волны 3»).
mod common;

use common::Rng;
use padlite_core::*;
use serde_json::{json, Value};
use std::time::Duration;

fn full_settings() -> Settings {
    Settings {
        light: Some(LightSetting::Breathe {
            color: [1, 2, 3],
            period_ms: 2000,
        }),
        player_leds: Some(5),
        left_trigger: Some(TriggerEffect::Off),
        right_trigger: Some(TriggerEffect::Weapon {
            start: 2,
            end: 6,
            strength: 8,
        }),
        ..Default::default()
    }
}

fn leds(n: u8) -> Settings {
    Settings {
        player_leds: Some(n),
        ..Default::default()
    }
}

#[test]
fn light_setting_json_and_effect() {
    for (setting, j, effect) in [
        (
            LightSetting::Static {
                color: [255, 0, 16],
            },
            json!({"effect":"static","color":[255,0,16]}),
            LightEffect::Static([255, 0, 16]),
        ),
        (
            LightSetting::Breathe {
                color: [1, 2, 3],
                period_ms: 1500,
            },
            json!({"effect":"breathe","color":[1,2,3],"period_ms":1500}),
            LightEffect::Breathe {
                color: [1, 2, 3],
                period: Duration::from_millis(1500),
            },
        ),
        (
            LightSetting::Rainbow { period_ms: 3000 },
            json!({"effect":"rainbow","period_ms":3000}),
            LightEffect::Rainbow {
                period: Duration::from_millis(3000),
            },
        ),
    ] {
        assert_eq!(serde_json::to_value(&setting).unwrap(), j);
        assert_eq!(serde_json::from_value::<LightSetting>(j).unwrap(), setting);
        assert_eq!(setting.effect(), effect);
    }
}

#[test]
fn extreme_periods_do_not_panic() {
    for period_ms in [0, 1, u32::MAX] {
        LightSetting::Rainbow { period_ms }
            .effect()
            .color_at(Duration::from_secs(100));
    }
}

#[test]
fn settings_default_and_json() {
    let empty = Settings {
        light: None,
        player_leds: None,
        left_trigger: None,
        right_trigger: None,
        tuning: None,
        smart_reload: None,
        native_passthrough: None,
        audio_haptics: None,
    };
    assert_eq!(Settings::default(), empty);
    // None не сериализуется
    assert_eq!(serde_json::to_value(&empty).unwrap(), json!({}));
    assert_eq!(
        serde_json::to_value(leds(0)).unwrap(),
        json!({"player_leds":0})
    );
    assert_eq!(serde_json::from_str::<Settings>("{}").unwrap(), empty);
    let s = full_settings();
    let text = serde_json::to_string(&s).unwrap();
    assert_eq!(serde_json::from_str::<Settings>(&text).unwrap(), s);
}

#[test]
fn validate_player_leds() {
    assert!(Settings::default().validate().is_ok());
    assert!(full_settings().validate().is_ok());
    for n in 0..=255u8 {
        assert_eq!(leds(n).validate().is_ok(), n <= 5, "{n}");
    }
}

#[test]
fn validate_triggers() {
    let bad = TriggerEffect::Feedback {
        position: 10,
        strength: 1,
    };
    let zones = TriggerEffect::MultiFeedback { zones: [9; 10] };
    for effect in [bad, zones] {
        for s in [
            Settings {
                left_trigger: Some(effect.clone()),
                ..Default::default()
            },
            Settings {
                right_trigger: Some(effect.clone()),
                ..Default::default()
            },
        ] {
            let message = s.validate().expect_err("недопустимый триггер");
            assert!(!message.is_empty());
        }
    }
    // допустимый эффект, который кодируется в Off
    let s = Settings {
        left_trigger: Some(TriggerEffect::Feedback {
            position: 0,
            strength: 0,
        }),
        ..Default::default()
    };
    assert!(s.validate().is_ok());
}

#[test]
fn merge_replaces_only_some() {
    let mut s = full_settings();
    s.merge(&Settings::default());
    assert_eq!(s, full_settings());

    s.merge(&leds(0));
    assert_eq!(
        s,
        Settings {
            player_leds: Some(0),
            ..full_settings()
        }
    );

    let patch = Settings {
        light: Some(LightSetting::Static { color: [0; 3] }),
        player_leds: Some(2),
        left_trigger: Some(TriggerEffect::preset("hard").unwrap()),
        right_trigger: Some(TriggerEffect::Off),
        ..Default::default()
    };
    s.merge(&patch);
    assert_eq!(s, patch);

    let mut empty = Settings::default();
    empty.merge(&patch);
    assert_eq!(empty, patch);
}

#[test]
fn settings_clear_fields() {
    let mut s = full_settings();
    s.clear(&[SettingField::Light, SettingField::LeftTrigger]);
    assert_eq!(s.light, None);
    assert_eq!(s.left_trigger, None);
    assert!(s.player_leds.is_some());
    assert!(s.right_trigger.is_some());

    s.clear(&[SettingField::PlayerLeds, SettingField::RightTrigger]);
    assert_eq!(s, Settings::default());
}

fn defaults() -> Config {
    Config {
        full_bluetooth: false,
        low_battery_percent: 20,
        mic_button: true,
        minimize_to_tray: true,
        udp_enabled: false,
        udp_port: DEFAULT_UDP_PORT,
        dsu_enabled: false,
        dsu_port: DSU_DEFAULT_PORT,
        virtual_pad: false,
        hide_pad: false,
        settings: Settings::default(),
        profiles: Vec::new(),
        active_profile: None,
        auto_switch: true,
        mouse: MouseMap::default(),
    }
}

#[test]
fn config_defaults() {
    assert_eq!(Config::default(), defaults());
    assert_eq!(Config::from_json("{}"), Ok(defaults()));
}

#[test]
fn config_partial_and_unknown_fields() {
    assert_eq!(
        Config::from_json(r#"{"full_bluetooth":true}"#),
        Ok(Config {
            full_bluetooth: true,
            ..defaults()
        })
    );
    assert_eq!(
        Config::from_json(r#"{"mic_button":false,"from_the_future":{"a":[1]}}"#),
        Ok(Config {
            mic_button: false,
            ..defaults()
        })
    );
    assert_eq!(
        Config::from_json(r#"{"settings":{"player_leds":4}}"#),
        Ok(Config {
            settings: leds(4),
            ..defaults()
        })
    );
}

#[test]
fn config_percent_range() {
    for p in [0u8, 1, 99, 100] {
        let c = Config::from_json(&format!(r#"{{"low_battery_percent":{p}}}"#));
        assert_eq!(
            c,
            Ok(Config {
                low_battery_percent: p,
                ..defaults()
            })
        );
    }
    for p in ["101", "255", "256", "-1", "1.5", "\"20\"", "null"] {
        let c = Config::from_json(&format!(r#"{{"low_battery_percent":{p}}}"#));
        assert!(c.is_err(), "{p}");
    }
}

#[test]
fn config_rejects_bad_settings_and_garbage() {
    for s in [
        r#"{"settings":{"player_leds":6}}"#,
        r#"{"settings":{"left_trigger":{"mode":"feedback","position":10,"strength":1}}}"#,
        r#"{"settings":{"right_trigger":{"mode":"nope"}}}"#,
        r#"{"settings":{"light":{"effect":"static","color":[1,2]}}}"#,
        r#"{"settings":{"light":{"effect":"static","color":[1,2,256]}}}"#,
        r#"{"settings":5}"#,
        r#"{"full_bluetooth":"yes"}"#,
        "",
        "null",
        "5",
        "\"{}\"",
        "{",
        "{}}",
        "мусор",
        "\0",
    ] {
        assert!(Config::from_json(s).is_err(), "{s:?}");
    }
}

#[test]
fn config_round_trip() {
    for c in [
        defaults(),
        Config {
            full_bluetooth: true,
            low_battery_percent: 0,
            mic_button: false,
            settings: full_settings(),
            ..defaults()
        },
    ] {
        let text = c.to_json();
        assert!(serde_json::from_str::<Value>(&text).unwrap().is_object());
        assert_eq!(Config::from_json(&text), Ok(c));
    }
}

#[test]
fn config_truncated_and_garbage_never_panic() {
    let text = Config {
        settings: full_settings(),
        ..defaults()
    }
    .to_json();
    let text = text.trim_end();
    for n in (0..text.len()).filter(|&n| text.is_char_boundary(n)) {
        assert!(Config::from_json(&text[..n]).is_err(), "{n}");
    }
    let mut rng = Rng(77);
    for i in 0..3000 {
        let _ = Config::from_json(&String::from_utf8_lossy(&rng.bytes(i % 150)));
    }
    assert!(Config::from_json(&"[".repeat(1 << 20)).is_err());
}
