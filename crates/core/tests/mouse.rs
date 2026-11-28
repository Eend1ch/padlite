//! synthetic: MouseMap, клавиши и проверка настроек (SPEC, «Интерфейсы волны 5», 5.5).
use padlite_core::*;
use serde_json::json;

const BUTTONS: [&str; 27] = [
    "up",
    "up_right",
    "right",
    "down_right",
    "down",
    "down_left",
    "left",
    "up_left",
    "square",
    "cross",
    "circle",
    "triangle",
    "l1",
    "r1",
    "l2",
    "r2",
    "create",
    "options",
    "l3",
    "r3",
    "ps",
    "touchpad",
    "mic",
    "fn1",
    "fn2",
    "back_left",
    "back_right",
];

fn bind(button: &str, action: Action) -> Binding {
    Binding {
        button: button.into(),
        action,
    }
}

fn expected_keys() -> Vec<(String, u16)> {
    let mut keys: Vec<(String, u16)> = Vec::new();
    keys.extend((0..26u8).map(|i| (char::from(b'a' + i).to_string(), 0x41 + u16::from(i))));
    keys.extend((0..10u16).map(|i| (i.to_string(), 0x30 + i)));
    keys.extend((1..=12u16).map(|i| (format!("f{i}"), 0x6F + i)));
    for (name, vk) in [
        ("enter", 0x0D),
        ("escape", 0x1B),
        ("space", 0x20),
        ("tab", 0x09),
        ("backspace", 0x08),
        ("delete", 0x2E),
        ("up", 0x26),
        ("down", 0x28),
        ("left", 0x25),
        ("right", 0x27),
        ("home", 0x24),
        ("end", 0x23),
        ("page_up", 0x21),
        ("page_down", 0x22),
        ("shift", 0x10),
        ("ctrl", 0x11),
        ("alt", 0x12),
        ("win", 0x5B),
        ("volume_up", 0xAF),
        ("volume_down", 0xAE),
        ("volume_mute", 0xAD),
        ("media_play", 0xB3),
        ("media_next", 0xB0),
        ("media_prev", 0xB1),
    ] {
        keys.push((name.into(), vk));
    }
    keys
}

#[test]
fn key_names_list() {
    let want: Vec<String> = expected_keys().into_iter().map(|k| k.0).collect();
    let want: Vec<&str> = want.iter().map(String::as_str).collect();
    assert_eq!(KEY_NAMES.to_vec(), want);
}

#[test]
fn key_codes() {
    for (name, vk) in expected_keys() {
        assert_eq!(key_code(&name), Some(vk), "{name}");
        assert_eq!(key_code(&name.to_uppercase()), Some(vk), "{name}");
    }
}

#[test]
fn unknown_keys() {
    for name in [
        "", " ", "aa", "f0", "f13", "10", "esc", " a", "a ", "я", "mouse", "\0",
    ] {
        assert_eq!(key_code(name), None, "{name:?}");
    }
}

#[test]
fn defaults() {
    let m = MouseMap::default();
    assert!(!m.enabled);
    assert!(m.touchpad);
    assert_eq!(m.touch_speed, 1.0);
    assert_eq!(m.gyro, GyroMode::Off);
    assert_eq!(m.gyro_button, "l2");
    assert_eq!(m.gyro_speed, 1.0);
    assert_eq!(m.gyro_deadzone, 2.0);
    assert_eq!(m.stick, StickMouse::Off);
    assert_eq!(m.stick_speed, 1.0);
    assert_eq!(m.stick_deadzone, 0.15);
    assert_eq!(
        m.bindings,
        vec![
            bind("touchpad", Action::Mouse(MouseButton::Left)),
            bind("r1", Action::Mouse(MouseButton::Left)),
            bind("l1", Action::Mouse(MouseButton::Right)),
        ]
    );
    assert_eq!(m.validate(), Ok(()));
}

#[test]
fn json_shape() {
    let m: MouseMap = serde_json::from_value(json!({
        "gyro":"while_held","stick":"right",
        "bindings":[
            {"button":"cross","action":{"kind":"key","value":"enter"}},
            {"button":"up","action":{"kind":"wheel","value":-1}},
            {"button":"r3","action":{"kind":"mouse","value":"middle"}}
        ]
    }))
    .unwrap();
    assert_eq!(m.gyro, GyroMode::WhileHeld);
    assert_eq!(m.stick, StickMouse::Right);
    assert!(m.touchpad);
    assert_eq!(m.touch_speed, 1.0);
    assert_eq!(
        m.bindings,
        vec![
            bind("cross", Action::Key("enter".into())),
            bind("up", Action::Wheel(-1)),
            bind("r3", Action::Mouse(MouseButton::Middle)),
        ]
    );
    let back: MouseMap = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
    assert_eq!(back, m);
    assert_eq!(serde_json::to_value(GyroMode::Always).unwrap(), "always");
    assert_eq!(serde_json::to_value(StickMouse::Left).unwrap(), "left");
}

type Set = fn(&mut MouseMap, f32);

#[test]
fn ranges() {
    let fields: [(&str, Set, f32, f32); 5] = [
        ("touch_speed", |m, v| m.touch_speed = v, 0.1, 5.0),
        ("gyro_speed", |m, v| m.gyro_speed = v, 0.1, 5.0),
        ("gyro_deadzone", |m, v| m.gyro_deadzone = v, 0.0, 30.0),
        ("stick_speed", |m, v| m.stick_speed = v, 0.1, 5.0),
        ("stick_deadzone", |m, v| m.stick_deadzone = v, 0.0, 0.9),
    ];
    for (name, set, min, max) in fields {
        // исходное значение должно проходить, иначе отказы ниже ничего не доказывают
        assert_eq!(MouseMap::default().validate(), Ok(()));
        for v in [min, max] {
            let mut m = MouseMap::default();
            set(&mut m, v);
            assert_eq!(m.validate(), Ok(()), "{name} {v}");
        }
        for v in [
            min - 0.01,
            max + 0.01,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ] {
            let mut m = MouseMap::default();
            set(&mut m, v);
            assert!(m.validate().is_err(), "{name} {v}");
        }
    }
}

#[test]
fn button_names() {
    for name in BUTTONS {
        let m = MouseMap {
            gyro_button: name.into(),
            bindings: vec![bind(name, Action::Wheel(1))],
            ..MouseMap::default()
        };
        assert_eq!(m.validate(), Ok(()), "{name}");
    }
    for name in ["", "L1", "l1 ", "x", "options2"] {
        // гироскоп выключен, имя всё равно проверяется
        let m = MouseMap {
            gyro_button: name.into(),
            ..MouseMap::default()
        };
        assert!(m.validate().is_err(), "gyro_button {name:?}");
        let m = MouseMap {
            bindings: vec![bind(name, Action::Wheel(1))],
            ..MouseMap::default()
        };
        assert!(m.validate().is_err(), "binding {name:?}");
    }
}

#[test]
fn bindings_limits() {
    let map = |bindings| MouseMap {
        bindings,
        ..MouseMap::default()
    };
    let one = bind("cross", Action::Key("a".into()));
    assert_eq!(map(Vec::new()).validate(), Ok(()));
    assert_eq!(map(vec![one.clone(); 40]).validate(), Ok(()));
    assert!(map(vec![one; 41]).validate().is_err());
    for n in [-128, -2, 0, 2, 127] {
        assert!(
            map(vec![bind("up", Action::Wheel(n))]).validate().is_err(),
            "{n}"
        );
    }
    for key in ["", "nope", "f13"] {
        let m = map(vec![bind("up", Action::Key(key.into()))]);
        assert!(m.validate().is_err(), "{key:?}");
    }
}
