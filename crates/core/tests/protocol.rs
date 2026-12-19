//! synthetic: протокол pipe (SPEC, «Интерфейсы волны 3»).
mod common;

use common::Rng;
use padlite_core::*;
use serde_json::{json, Value};

fn req(id: u64, body: RequestBody) -> Request {
    Request { v: 1, id, body }
}

fn value<T: serde::Serialize>(t: &T) -> Value {
    serde_json::to_value(t).unwrap()
}

fn every_body() -> Vec<(Value, RequestBody)> {
    vec![
        (json!({"type":"get_state"}), RequestBody::GetState),
        (
            json!({"type":"subscribe","input":true}),
            RequestBody::Subscribe { input: true },
        ),
        (
            json!({"type":"subscribe","input":false}),
            RequestBody::Subscribe { input: false },
        ),
        (
            json!({"type":"apply","settings":{"player_leds":3}}),
            RequestBody::Apply {
                settings: Settings {
                    player_leds: Some(3),
                    ..Default::default()
                },
            },
        ),
        (
            json!({"type":"rumble","left":255,"right":0,"ms":1500}),
            RequestBody::Rumble {
                left: 255,
                right: 0,
                ms: 1500,
                pad: None,
            },
        ),
        (
            json!({"type":"rumble","left":128,"right":64,"ms":500,"pad":2}),
            RequestBody::Rumble {
                left: 128,
                right: 64,
                ms: 500,
                pad: Some(2),
            },
        ),
        (
            json!({"type":"clear_settings","fields":["light","player_leds"]}),
            RequestBody::ClearSettings {
                fields: vec![SettingField::Light, SettingField::PlayerLeds],
            },
        ),
        (
            json!({"type":"configure","full_bluetooth":true,"low_battery_percent":15,
                   "mic_button":false,"autostart":true}),
            RequestBody::Configure {
                full_bluetooth: Some(true),
                low_battery_percent: Some(15),
                mic_button: Some(false),
                autostart: Some(true),
                auto_switch: None,
                mouse: None,
                minimize_to_tray: None,
                udp_enabled: None,
                udp_port: None,
                dsu_enabled: None,
                dsu_port: None,
                virtual_pad: None,
                hide_pad: None,
            },
        ),
        (
            json!({"type":"power_off","pad":2}),
            RequestBody::PowerOff { pad: 2 },
        ),
        (json!({"type":"shutdown"}), RequestBody::Shutdown),
    ]
}

#[test]
fn constants() {
    assert_eq!(PIPE_NAME, r"\\.\pipe\padlite");
    assert_eq!(PROTOCOL_VERSION, 1);
    assert_eq!(MAX_LINE, 65536);
}

#[test]
fn parses_every_request() {
    for (mut j, body) in every_body() {
        j["v"] = json!(1);
        j["id"] = json!(7);
        assert_eq!(parse_request(&j.to_string()), Ok(req(7, body)), "{j}");
    }
}

#[test]
fn optional_fields_have_defaults() {
    assert_eq!(
        parse_request(r#"{"v":1,"id":0,"type":"subscribe"}"#),
        Ok(req(0, RequestBody::Subscribe { input: false }))
    );
    assert_eq!(
        parse_request(r#"{"type":"configure","id":18446744073709551615,"v":1}"#),
        Ok(req(
            u64::MAX,
            RequestBody::Configure {
                full_bluetooth: None,
                low_battery_percent: None,
                mic_button: None,
                autostart: None,
                auto_switch: None,
                mouse: None,
                minimize_to_tray: None,
                udp_enabled: None,
                udp_port: None,
                dsu_enabled: None,
                dsu_port: None,
                virtual_pad: None,
                hide_pad: None,
            }
        ))
    );
    assert_eq!(
        parse_request(r#"{"v":1,"id":1,"type":"apply","settings":{}}"#),
        Ok(req(
            1,
            RequestBody::Apply {
                settings: Settings::default()
            }
        ))
    );
}

#[test]
fn request_round_trip() {
    for (_, body) in every_body() {
        let r = req(42, body);
        let line = serde_json::to_string(&r).unwrap();
        assert_eq!(parse_request(&line), Ok(r), "{line}");
    }
}

#[test]
fn request_json_shape_is_flat() {
    assert_eq!(
        value(&req(5, RequestBody::PowerOff { pad: 1 })),
        json!({"v":1,"id":5,"type":"power_off","pad":1})
    );
    assert_eq!(
        value(&req(6, RequestBody::GetState)),
        json!({"v":1,"id":6,"type":"get_state"})
    );
}

#[test]
fn bad_json() {
    for line in [
        "",
        " ",
        "мусор",
        "\0\0\0",
        "{",
        "}",
        "null",
        "1",
        "\"get_state\"",
        "[]",
        "{}",
        r#"{"v":1,"id":1}"#,
        r#"{"v":1,"type":"get_state"}"#,
        r#"{"id":1,"type":"get_state"}"#,
        r#"{"v":"1","id":1,"type":"get_state"}"#,
        r#"{"v":1,"id":"1","type":"get_state"}"#,
        r#"{"v":1,"id":-1,"type":"get_state"}"#,
        r#"{"v":1,"id":1.5,"type":"get_state"}"#,
        r#"{"v":1,"id":1,"type":"nope"}"#,
        r#"{"v":1,"id":1,"type":"GetState"}"#,
        r#"{"v":1,"id":1,"type":5}"#,
        r#"{"v":1,"id":1,"type":"apply"}"#,
        r#"{"v":1,"id":1,"type":"apply","settings":5}"#,
        r#"{"v":1,"id":1,"type":"apply","settings":{"left_trigger":{"mode":"nope"}}}"#,
        r#"{"v":1,"id":1,"type":"apply","settings":{"left_trigger":{"mode":"feedback"}}}"#,
        r#"{"v":1,"id":1,"type":"rumble","left":1,"right":1}"#,
        r#"{"v":1,"id":1,"type":"rumble","left":256,"right":0,"ms":1}"#,
        r#"{"v":1,"id":1,"type":"rumble","left":-1,"right":0,"ms":1}"#,
        r#"{"v":1,"id":1,"type":"power_off"}"#,
        r#"{"v":1,"id":1,"type":"subscribe","input":"yes"}"#,
        r#"{"v":1,"id":1,"type":"get_state"} хвост"#,
        r#"{"v":1,"id":1,"type":"get_state"}{"v":1,"id":2,"type":"get_state"}"#,
        // версия чужая, но id не читается
        r#"{"v":2,"type":"get_state"}"#,
        r#"{"v":2,"id":"x","type":"get_state"}"#,
    ] {
        assert_eq!(parse_request(line), Err(ProtocolError::BadJson), "{line:?}");
    }
}

#[test]
fn bad_version_keeps_id() {
    for line in [
        r#"{"v":2,"id":9,"type":"get_state"}"#,
        r#"{"v":0,"id":9,"type":"get_state"}"#,
        r#"{"v":2,"id":9,"type":"from_the_future","x":[1]}"#,
        r#"{"v":2,"id":9}"#,
    ] {
        assert_eq!(
            parse_request(line),
            Err(ProtocolError::BadVersion { id: 9 }),
            "{line}"
        );
    }
}

#[test]
fn length_limit() {
    let base = r#"{"v":1,"id":1,"type":"get_state"}"#;
    let exact = format!("{base}{}", " ".repeat(MAX_LINE - base.len()));
    assert_eq!(parse_request(&exact), Ok(req(1, RequestBody::GetState)));
    assert_eq!(
        parse_request(&format!("{exact} ")),
        Err(ProtocolError::TooLong)
    );
    assert_eq!(
        parse_request(&"x".repeat(MAX_LINE + 1)),
        Err(ProtocolError::TooLong)
    );
    assert_eq!(
        parse_request(&"[".repeat(1 << 20)),
        Err(ProtocolError::TooLong)
    );
}

#[test]
fn deep_nesting_does_not_overflow() {
    assert_eq!(
        parse_request(&"[".repeat(MAX_LINE)),
        Err(ProtocolError::BadJson)
    );
    let nested = format!(
        r#"{{"v":1,"id":1,"type":"apply","settings":{}"#,
        "{\"a\":".repeat(10_000)
    );
    assert_eq!(parse_request(&nested), Err(ProtocolError::BadJson));
}

#[test]
fn truncated_and_garbage_never_panic() {
    let full =
        r#"{"v":1,"id":1,"type":"apply","settings":{"light":{"effect":"static","color":[1,2,3]}}}"#;
    assert!(parse_request(full).is_ok());
    for n in 0..full.len() {
        assert_eq!(
            parse_request(&full[..n]),
            Err(ProtocolError::BadJson),
            "{n}"
        );
    }
    let mut rng = Rng(0x5EED);
    for i in 0..5000 {
        let bytes = rng.bytes(i % 200);
        let _ = parse_request(&String::from_utf8_lossy(&bytes));
        // порча одного байта правильной строки
        let mut broken = full.as_bytes().to_vec();
        let at = rng.next() as usize % broken.len();
        broken[at] = rng.next() as u8;
        let _ = parse_request(&String::from_utf8_lossy(&broken));
    }
}

#[test]
fn trigger_effect_json() {
    use TriggerEffect as T;
    let zones = [0, 1, 2, 3, 4, 5, 6, 7, 8, 0];
    for (effect, j) in [
        (T::Off, json!({"mode":"off"})),
        (
            T::Feedback {
                position: 4,
                strength: 8,
            },
            json!({"mode":"feedback","position":4,"strength":8}),
        ),
        (
            T::Weapon {
                start: 2,
                end: 5,
                strength: 6,
            },
            json!({"mode":"weapon","start":2,"end":5,"strength":6}),
        ),
        (
            T::Vibration {
                position: 1,
                amplitude: 2,
                frequency: 3,
            },
            json!({"mode":"vibration","position":1,"amplitude":2,"frequency":3}),
        ),
        (
            T::MultiFeedback { zones },
            json!({"mode":"multi_feedback","zones":zones}),
        ),
        (
            T::MultiVibration {
                zones,
                frequency: 9,
            },
            json!({"mode":"multi_vibration","zones":zones,"frequency":9}),
        ),
        (
            T::Bow {
                start: 1,
                end: 6,
                strength: 5,
                snap: 4,
            },
            json!({"mode":"bow","start":1,"end":6,"strength":5,"snap":4}),
        ),
        (
            T::Galloping {
                start: 1,
                end: 8,
                first: 1,
                second: 5,
                frequency: 8,
            },
            json!({"mode":"galloping","start":1,"end":8,"first":1,"second":5,"frequency":8}),
        ),
        (
            T::Machine {
                start: 1,
                end: 8,
                amp_a: 3,
                amp_b: 6,
                frequency: 20,
                period: 5,
            },
            json!({"mode":"machine","start":1,"end":8,"amp_a":3,"amp_b":6,"frequency":20,"period":5}),
        ),
    ] {
        assert_eq!(value(&effect), j);
        assert_eq!(serde_json::from_value::<T>(j).unwrap(), effect);
    }
    assert!(serde_json::from_value::<T>(json!({"mode":"multi_feedback","zones":[1,2]})).is_err());
}

fn pad() -> PadState {
    PadState {
        id: 1,
        model: "dualsense-edge".into(),
        bus: "bt".into(),
        full: false,
        battery_percent: Some(45),
        charging: "not_charging".into(),
        verified: false,
        capabilities: padlite_core::Model::DualSenseEdge.capabilities(),
    }
}

/// Строка без '\n', разбирается обратно в то же сообщение.
fn line_value(m: &ServerMessage) -> Value {
    let line = m.to_line();
    assert!(!line.contains('\n') && !line.contains('\r'), "{line:?}");
    assert_eq!(&serde_json::from_str::<ServerMessage>(&line).unwrap(), m);
    serde_json::from_str(&line).unwrap()
}

#[test]
fn ok_and_error_lines() {
    assert_eq!(
        line_value(&ServerMessage::Ok { v: 1, id: 3 }),
        json!({"type":"ok","v":1,"id":3})
    );
    let j = line_value(&ServerMessage::Error {
        v: 1,
        id: Some(4),
        code: "power_off_usb".into(),
        message: "две\nстроки \"в кавычках\"\r\n".into(),
    });
    assert_eq!(j["type"], "error");
    assert_eq!(j["id"], 4);
    assert_eq!(j["code"], "power_off_usb");
    assert_eq!(j["message"], "две\nстроки \"в кавычках\"\r\n");
    // None: поле null или отсутствует, спека не уточняет
    let j = line_value(&ServerMessage::Error {
        v: 1,
        id: None,
        code: "bad_json".into(),
        message: String::new(),
    });
    assert!(j["id"].is_null());
}

#[test]
fn state_line() {
    let config = Config {
        full_bluetooth: true,
        low_battery_percent: 30,
        mic_button: false,
        settings: Settings::default(),
        ..Default::default()
    };
    let j = line_value(&ServerMessage::State {
        v: 1,
        id: Some(2),
        pads: vec![pad()],
        config,
        autostart: false,
        mic_muted: Some(true),
        auto_profile: None,
        problems: Vec::new(),
        mouse_paused: false,
        haptics_status: "off".into(),
        virtual_status: "off".into(),
        hide_status: "off".into(),
    });
    assert_eq!(j["type"], "state");
    assert_eq!(j["pads"][0]["id"], 1);
    assert_eq!(j["pads"][0]["model"], "dualsense-edge");
    assert_eq!(j["pads"][0]["bus"], "bt");
    assert_eq!(j["pads"][0]["full"], false);
    assert_eq!(j["pads"][0]["battery_percent"], 45);
    assert_eq!(j["pads"][0]["charging"], "not_charging");
    assert_eq!(j["pads"][0]["verified"], false);
    assert_eq!(j["pads"][0]["capabilities"]["extra_buttons"], true);
    let mut config = j["config"].as_object().unwrap().clone();
    // поля волны 5 проверяются в auto_profiles.rs
    assert_eq!(config.remove("auto_switch"), Some(json!(true)));
    assert!(config.remove("mouse").is_some_and(|m| m.is_object()));
    // поля волны 4; null или отсутствие у active_profile спека не уточняет
    assert_eq!(config.remove("profiles"), Some(json!([])));
    assert!(config
        .remove("active_profile")
        .unwrap_or_default()
        .is_null());
    assert_eq!(config.remove("minimize_to_tray"), Some(json!(true)));
    assert_eq!(config.remove("udp_enabled"), Some(json!(false)));
    assert_eq!(config.remove("udp_port"), Some(json!(6969)));
    assert_eq!(config.remove("dsu_enabled"), Some(json!(false)));
    assert_eq!(config.remove("dsu_port"), Some(json!(26760)));
    // драйверы по умолчанию не нужны
    assert_eq!(config.remove("virtual_pad"), Some(json!(false)));
    assert_eq!(config.remove("hide_pad"), Some(json!(false)));
    assert_eq!(
        Value::Object(config),
        json!({"full_bluetooth":true,"low_battery_percent":30,"mic_button":false,"settings":{}})
    );
    assert_eq!(j["autostart"], false);
    assert_eq!(j["mic_muted"], true);
}

#[test]
fn input_line() {
    let input = InputView {
        lx: 1,
        ly: 2,
        rx: 3,
        ry: 4,
        l2: 5,
        r2: 6,
        buttons: vec!["up".into(), "cross".into()],
        gyro: Some([0.5, -1.0, 2.0]),
        accel: None,
        touch: vec![[100, 200]],
    };
    let j = line_value(&ServerMessage::Input {
        v: 1,
        pad: 9,
        input,
        hz: Some(500),
    });
    assert_eq!(j["type"], "input");
    assert_eq!(j["pad"], 9);
    assert_eq!(j["hz"], 500);
    assert_eq!(j["input"]["lx"], 1);
    assert_eq!(j["input"]["ry"], 4);
    assert_eq!(j["input"]["buttons"], json!(["up", "cross"]));
    assert_eq!(j["input"]["gyro"], json!([0.5, -1.0, 2.0]));
    assert!(j["input"]["accel"].is_null());
    assert_eq!(j["input"]["touch"], json!([[100, 200]]));
}
