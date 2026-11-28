//! Mapper (SPEC, «Интерфейсы волны 5», 5.5). Тест `real_idle_dumps_produce_no_events` читает
//! fixtures/real/, остальные synthetic: они не доказывают, что мышь на настоящем геймпаде удобна.
mod common;

use common::Rng;
use padlite_core::*;
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

const DT: Duration = Duration::from_millis(10);
const LONG: Duration = Duration::from_millis(50);
const LEFT: Action = Action::Mouse(MouseButton::Left);

fn idle() -> InputView {
    InputView {
        lx: 128,
        ly: 128,
        rx: 128,
        ry: 128,
        l2: 0,
        r2: 0,
        buttons: Vec::new(),
        gyro: None,
        accel: None,
        touch: Vec::new(),
    }
}

fn press(buttons: &[&str]) -> InputView {
    InputView {
        buttons: buttons.iter().map(|b| b.to_string()).collect(),
        ..idle()
    }
}

fn touch(x: u16, y: u16) -> InputView {
    InputView {
        touch: vec![[x, y]],
        ..idle()
    }
}

fn gyro(pitch: f32, yaw: f32, roll: f32) -> InputView {
    InputView {
        gyro: Some([pitch, yaw, roll]),
        ..idle()
    }
}

fn left_stick(x: u8, y: u8) -> InputView {
    InputView {
        lx: x,
        ly: y,
        ..idle()
    }
}

/// Включено, без привязок. Все поля заданы явно, чтобы не зависеть от `Default`.
fn on() -> MouseMap {
    MouseMap {
        enabled: true,
        touchpad: true,
        touch_speed: 1.0,
        gyro: GyroMode::Off,
        gyro_button: "l2".into(),
        gyro_speed: 1.0,
        gyro_deadzone: 2.0,
        stick: StickMouse::Off,
        stick_speed: 1.0,
        stick_deadzone: 0.15,
        bindings: Vec::new(),
    }
}

fn bound(list: &[(&str, Action)]) -> MouseMap {
    let bindings = list
        .iter()
        .map(|(b, a)| Binding {
            button: b.to_string(),
            action: a.clone(),
        })
        .collect();
    MouseMap { bindings, ..on() }
}

fn key(name: &str) -> Action {
    Action::Key(name.into())
}

fn button(down: bool) -> OutEvent {
    OutEvent::Button {
        button: MouseButton::Left,
        down,
    }
}

fn a_key(down: bool) -> OutEvent {
    OutEvent::Key { vk: 0x41, down }
}

/// Сумма движений; любой Move не пустой, других событий нет.
fn moved(events: &[OutEvent]) -> (i32, i32) {
    events.iter().fold((0, 0), |(x, y), e| match *e {
        OutEvent::Move { dx, dy } => {
            assert!(dx != 0 || dy != 0, "пустой Move");
            (x + dx, y + dy)
        }
        ref other => panic!("не движение: {other:?}"),
    })
}

fn run(
    m: &mut Mapper,
    map: &MouseMap,
    input: &InputView,
    times: usize,
    dt: Duration,
) -> (i32, i32) {
    let mut all = Vec::new();
    for _ in 0..times {
        all.extend(m.update(map, input, dt));
    }
    moved(&all)
}

/// Способ округления спека не задаёт: допуск один пиксель.
fn near(got: (i32, i32), want: (f32, f32)) {
    assert!(
        (got.0 as f32 - want.0).abs() <= 1.01 && (got.1 as f32 - want.1).abs() <= 1.01,
        "{got:?} != {want:?}"
    );
}

#[test]
fn idle_gives_nothing() {
    let mut m = Mapper::default();
    assert!(m.active());
    let map = MouseMap {
        enabled: true,
        ..MouseMap::default()
    };
    for _ in 0..10 {
        assert_eq!(m.update(&map, &idle(), DT), []);
    }
    assert_eq!(m.release_all(), []);
}

#[test]
fn button_edges_only() {
    let mut m = Mapper::default();
    let map = bound(&[("cross", key("a"))]);
    assert_eq!(m.update(&map, &press(&["cross"]), DT), [a_key(true)]);
    assert_eq!(m.update(&map, &press(&["cross", "square"]), DT), []);
    assert_eq!(m.update(&map, &idle(), DT), [a_key(false)]);
    assert_eq!(m.update(&map, &idle(), DT), []);
    assert_eq!(m.update(&map, &press(&["cross"]), DT), [a_key(true)]);
}

#[test]
fn default_bindings() {
    let mut m = Mapper::default();
    let map = MouseMap {
        enabled: true,
        ..MouseMap::default()
    };
    let right = |down| OutEvent::Button {
        button: MouseButton::Right,
        down,
    };
    assert_eq!(m.update(&map, &press(&["l1"]), DT), [right(true)]);
    assert_eq!(m.update(&map, &idle(), DT), [right(false)]);
    assert_eq!(m.update(&map, &press(&["touchpad"]), DT), [button(true)]);
}

#[test]
fn wheel_only_on_press() {
    for n in [1i8, -1] {
        let mut m = Mapper::default();
        let map = bound(&[("up", Action::Wheel(n))]);
        let want = OutEvent::Wheel(i32::from(n) * 120);
        assert_eq!(
            m.update(&map, &press(&["up"]), DT),
            std::slice::from_ref(&want)
        );
        assert_eq!(m.update(&map, &press(&["up"]), DT), []);
        assert_eq!(m.update(&map, &idle(), DT), []);
        assert_eq!(m.update(&map, &press(&["up"]), DT), [want]);
        assert_eq!(m.release_all(), []);
    }
}

#[test]
fn shared_target_released_when_all_up() {
    for (action, event) in [(LEFT, button as fn(bool) -> OutEvent), (key("a"), a_key)] {
        let mut m = Mapper::default();
        let map = bound(&[("r1", action.clone()), ("cross", action)]);
        assert_eq!(m.update(&map, &press(&["r1"]), DT), [event(true)]);
        assert_eq!(m.update(&map, &press(&["r1", "cross"]), DT), []);
        assert_eq!(m.update(&map, &press(&["cross"]), DT), []);
        assert_eq!(m.update(&map, &idle(), DT), [event(false)]);
    }
}

#[test]
fn changed_bindings_release_stuck() {
    let mut m = Mapper::default();
    let old = bound(&[("cross", key("a"))]);
    m.update(&old, &press(&["cross"]), DT);
    assert_eq!(m.update(&on(), &press(&["cross"]), DT), [a_key(false)]);
    assert_eq!(m.release_all(), []);

    m.update(&old, &idle(), DT);
    m.update(&old, &press(&["cross"]), DT);
    let new = bound(&[("cross", key("b"))]);
    assert!(m
        .update(&new, &press(&["cross"]), DT)
        .contains(&a_key(false)));
}

#[test]
fn changed_bindings_keep_still_held_target() {
    let mut m = Mapper::default();
    let both = bound(&[("cross", key("a")), ("square", key("a"))]);
    m.update(&both, &press(&["cross", "square"]), DT);
    let one = bound(&[("square", key("a"))]);
    assert_eq!(m.update(&one, &press(&["cross", "square"]), DT), []);
    assert_eq!(m.update(&one, &press(&["cross"]), DT), [a_key(false)]);
}

#[test]
fn release_all_releases_everything_once() {
    let mut m = Mapper::default();
    let map = bound(&[("r1", LEFT), ("cross", key("a")), ("l1", LEFT)]);
    m.update(&map, &press(&["r1", "cross", "l1"]), DT);
    let up = m.release_all();
    assert_eq!(up.len(), 2, "{up:?}");
    assert!(
        up.contains(&button(false)) && up.contains(&a_key(false)),
        "{up:?}"
    );
    assert_eq!(m.release_all(), []);
}

#[test]
fn disabled_releases_and_ignores() {
    let mut m = Mapper::default();
    let map = bound(&[("cross", key("a"))]);
    m.update(&map, &press(&["cross"]), DT);
    let off = MouseMap {
        enabled: false,
        stick: StickMouse::Left,
        ..map
    };
    assert_eq!(m.update(&off, &press(&["cross"]), DT), [a_key(false)]);
    let busy = InputView {
        lx: 255,
        touch: vec![[500, 500]],
        ..press(&["cross"])
    };
    assert_eq!(m.update(&off, &busy, DT), []);
    assert!(m.active());
}

#[test]
fn combo_pauses_and_resumes_once() {
    let mut m = Mapper::default();
    let map = MouseMap {
        stick: StickMouse::Left,
        ..bound(&[("cross", key("a"))])
    };
    assert_eq!(m.update(&map, &press(&["cross"]), DT), [a_key(true)]);
    assert_eq!(m.update(&map, &press(&["cross", "ps"]), DT), []);
    assert!(m.active());
    let combo = press(&["cross", "ps", "options"]);
    assert_eq!(m.update(&map, &combo, DT), [a_key(false)]);
    assert!(!m.active());
    // удержание комбинации не переключает снова
    for _ in 0..5 {
        assert_eq!(m.update(&map, &press(&["ps", "options"]), DT), []);
        assert!(!m.active());
    }
    // на паузе не проходит ничего
    m.update(&map, &idle(), DT);
    let busy = InputView {
        lx: 255,
        ..press(&["cross"])
    };
    assert_eq!(m.update(&map, &busy, DT), []);
    m.update(&map, &idle(), DT);
    assert_eq!(m.update(&map, &touch(100, 100), DT), []);
    assert_eq!(m.update(&map, &touch(200, 200), DT), []);
    // порядок нажатия обратный
    m.update(&map, &press(&["options"]), DT);
    assert!(!m.active());
    m.update(&map, &press(&["options", "ps"]), DT);
    assert!(m.active());
    m.update(&map, &idle(), DT);
    assert_eq!(m.update(&map, &press(&["cross"]), DT), [a_key(true)]);
}

#[test]
fn disabled_resets_pause() {
    let mut m = Mapper::default();
    m.update(&on(), &press(&["ps", "options"]), DT);
    assert!(!m.active());
    let off = MouseMap {
        enabled: false,
        ..on()
    };
    m.update(&off, &idle(), DT);
    assert!(m.active());
}

#[test]
fn ps_blocks_ps_and_options_bindings() {
    let mut m = Mapper::default();
    let map = bound(&[("ps", key("a")), ("options", key("b"))]);
    assert_eq!(m.update(&map, &press(&["ps"]), DT), []);
    assert_eq!(m.update(&map, &idle(), DT), []);
    let b = |down| OutEvent::Key { vk: 0x42, down };
    assert_eq!(m.update(&map, &press(&["options"]), DT), [b(true)]);
    assert_eq!(m.update(&map, &press(&["options", "ps"]), DT), [b(false)]);
}

#[test]
fn touch_moves_by_delta() {
    let mut m = Mapper::default();
    assert_eq!(m.update(&on(), &touch(500, 500), DT), []);
    near(moved(&m.update(&on(), &touch(600, 450), DT)), (60.0, -30.0));
    assert_eq!(m.update(&on(), &touch(600, 450), DT), []);
    let fast = MouseMap {
        touch_speed: 5.0,
        ..on()
    };
    near(
        moved(&m.update(&fast, &touch(500, 550), DT)),
        (-300.0, 300.0),
    );
}

#[test]
fn touch_accumulates_fractions() {
    let mut m = Mapper::default();
    let mut all = Vec::new();
    for x in 0..=100u16 {
        all.extend(m.update(&on(), &touch(500 + x, 500), DT));
    }
    near(moved(&all), (60.0, 0.0));
}

#[test]
fn touch_new_finger_does_not_jump() {
    let mut m = Mapper::default();
    m.update(&on(), &touch(100, 100), DT);
    assert_eq!(m.update(&on(), &idle(), DT), []);
    assert_eq!(m.update(&on(), &touch(300, 300), DT), []);
    assert_eq!(m.update(&on(), &touch(701, 300), DT), []);
    assert_eq!(m.update(&on(), &touch(701, 701), DT), []);
    // ровно 400 это ещё тот же палец
    near(moved(&m.update(&on(), &touch(1101, 701), DT)), (240.0, 0.0));
}

#[test]
fn touch_uses_first_finger_and_can_be_off() {
    let mut m = Mapper::default();
    let two = |a, b| InputView {
        touch: vec![a, b],
        ..idle()
    };
    m.update(&on(), &two([100, 100], [900, 900]), DT);
    assert_eq!(m.update(&on(), &two([100, 100], [950, 950]), DT), []);
    let off = MouseMap {
        touchpad: false,
        ..on()
    };
    m.update(&off, &touch(100, 100), DT);
    assert_eq!(m.update(&off, &touch(300, 300), DT), []);
}

#[test]
fn release_all_forgets_touch_and_fractions() {
    let mut m = Mapper::default();
    m.update(&on(), &touch(100, 100), DT);
    m.release_all();
    assert_eq!(m.update(&on(), &touch(300, 300), DT), []);
    // остаток 0.42 пикселя не доживает до следующего касания
    let slow = MouseMap {
        touch_speed: 0.7,
        ..on()
    };
    for _ in 0..5 {
        m.release_all();
        m.update(&slow, &touch(100, 100), DT);
        assert_eq!(m.update(&slow, &touch(101, 100), DT), []);
    }
}

#[test]
fn gyro_formula_and_signs() {
    let map = MouseMap {
        gyro: GyroMode::Always,
        ..on()
    };
    let mut m = Mapper::default();
    near(
        run(&mut m, &map, &gyro(0.0, 10.0, 0.0), 100, DT),
        (-120.0, 0.0),
    );
    let mut m = Mapper::default();
    near(
        run(&mut m, &map, &gyro(-20.0, 0.0, 0.0), 50, DT),
        (0.0, 120.0),
    );
    let fast = MouseMap {
        gyro_speed: 2.0,
        ..map
    };
    let mut m = Mapper::default();
    near(
        run(&mut m, &fast, &gyro(10.0, -10.0, 0.0), 100, DT),
        (240.0, -240.0),
    );
}

#[test]
fn gyro_deadzone_roll_and_absent() {
    let map = MouseMap {
        gyro: GyroMode::Always,
        ..on()
    };
    let mut m = Mapper::default();
    assert_eq!(run(&mut m, &map, &gyro(1.0, 1.0, 500.0), 100, DT), (0, 0));
    assert_eq!(run(&mut m, &map, &idle(), 10, DT), (0, 0));
    // модуль пары 2.12 выше зоны, хотя каждая ось ниже
    near(
        run(&mut m, &map, &gyro(1.5, 1.5, 0.0), 100, DT),
        (-18.0, -18.0),
    );
    assert_eq!(run(&mut m, &on(), &gyro(100.0, 100.0, 0.0), 10, DT), (0, 0));
}

#[test]
fn gyro_while_held() {
    let map = MouseMap {
        gyro: GyroMode::WhileHeld,
        gyro_button: "r3".into(),
        ..on()
    };
    let mut m = Mapper::default();
    assert_eq!(run(&mut m, &map, &gyro(0.0, 100.0, 0.0), 10, DT), (0, 0));
    let held = InputView {
        buttons: vec!["r3".into()],
        ..gyro(0.0, 100.0, 0.0)
    };
    near(run(&mut m, &map, &held, 10, DT), (-120.0, 0.0));
}

#[test]
fn dt_is_limited() {
    let map = MouseMap {
        gyro: GyroMode::Always,
        ..on()
    };
    let mut m = Mapper::default();
    let input = gyro(0.0, 100.0, 0.0);
    near(
        run(&mut m, &map, &input, 1, Duration::from_secs(60)),
        (-60.0, 0.0),
    );
    let mut m = Mapper::default();
    assert_eq!(run(&mut m, &map, &input, 5, Duration::ZERO), (0, 0));
}

#[test]
fn stick_deadzone_and_scale() {
    let map = MouseMap {
        stick: StickMouse::Left,
        ..on()
    };
    let mut m = Mapper::default();
    // 0.145 < 0.15
    assert_eq!(run(&mut m, &map, &left_stick(146, 128), 100, LONG), (0, 0));
    let n = |v: u8| (f32::from(v) - 127.5) / 127.5;
    let fast = MouseMap {
        stick_speed: 2.0,
        ..map
    };
    for (x, y) in [
        (255u8, 128u8),
        (191, 128),
        (64, 128),
        (128, 200),
        (255, 255),
        (0, 0),
        (200, 60),
    ] {
        let len = n(x).hypot(n(y));
        let scaled = ((len - 0.15) / 0.85).min(1.0);
        // 10 вызовов по 0.05 с
        let k = scaled / len * 900.0 * 2.0 * 0.05 * 10.0;
        let mut m = Mapper::default();
        near(
            run(&mut m, &fast, &left_stick(x, y), 10, LONG),
            (n(x) * k, n(y) * k),
        );
    }
}

#[test]
fn stick_selection() {
    let input = InputView { rx: 255, ..idle() };
    let mut m = Mapper::default();
    for stick in [StickMouse::Off, StickMouse::Left] {
        let map = MouseMap { stick, ..on() };
        assert_eq!(run(&mut m, &map, &input, 10, LONG), (0, 0), "{stick:?}");
    }
    let map = MouseMap {
        stick: StickMouse::Right,
        ..on()
    };
    assert!(run(&mut m, &map, &input, 10, LONG).0 > 400);
    assert_eq!(run(&mut m, &map, &left_stick(255, 128), 10, LONG), (0, 0));
}

#[test]
fn sources_add_up() {
    let map = MouseMap {
        stick: StickMouse::Left,
        gyro: GyroMode::Always,
        ..on()
    };
    let mut m = Mapper::default();
    let at = |x| InputView {
        lx: 255,
        gyro: Some([0.0, -50.0, 0.0]),
        touch: vec![[x, 500]],
        ..idle()
    };
    m.update(&map, &at(500), Duration::ZERO);
    // стик 45, гироскоп 30, тачпад 60
    near(moved(&m.update(&map, &at(600), LONG)), (135.0, 0.0));
}

#[test]
fn garbage_never_panics_and_releases_all() {
    fn track(down: &mut HashSet<String>, events: Vec<OutEvent>) {
        for e in events {
            let (what, is_down) = match e {
                OutEvent::Button { button, down } => (format!("{button:?}"), down),
                OutEvent::Key { vk, down } => (format!("{vk}"), down),
                _ => continue,
            };
            let changed = if is_down {
                down.insert(what.clone())
            } else {
                down.remove(&what)
            };
            assert!(changed, "повторное событие {what} {is_down}");
        }
    }
    let mut rng = Rng(11);
    let mut m = Mapper::default();
    let mut down = HashSet::new();
    let names = ["cross", "r1", "ps", "options", "up"];
    for i in 0..3000 {
        let b = rng.bytes(16);
        let mut map = bound(&[("cross", key("a")), ("r1", LEFT), ("up", Action::Wheel(1))]);
        map.enabled = i % 97 != 0;
        map.gyro = GyroMode::Always;
        map.stick = StickMouse::Left;
        if b[0] & 1 == 0 {
            map.bindings.truncate(usize::from(b[1] % 4));
        }
        let wild = |v: u8| match v % 4 {
            0 => f32::NAN,
            1 => f32::INFINITY,
            2 => -1e30,
            _ => f32::from(v),
        };
        let input = InputView {
            lx: b[2],
            ly: b[3],
            gyro: Some([wild(b[4]), wild(b[5]), 0.0]),
            touch: vec![[
                u16::from_le_bytes([b[6], b[7]]),
                u16::from_le_bytes([b[8], b[9]]),
            ]],
            buttons: names
                .iter()
                .enumerate()
                .filter(|(n, _)| b[10] & (1 << n) != 0)
                .map(|(_, s)| s.to_string())
                .collect(),
            ..idle()
        };
        let dt = Duration::from_millis(u64::from(b[11]));
        track(&mut down, m.update(&map, &input, dt));
    }
    track(&mut down, m.release_all());
    assert!(down.is_empty(), "залипли: {down:?}");
}

/// Геймпад на столе (настоящий дамп): нажатий нет, стик и тачпад молчат, гироскоп в мёртвой
/// зоне 30 град/с; комбинация после этого переключает.
#[test]
fn real_idle_dumps_produce_no_events() {
    for (file, bus) in [("usb-idle.txt", Bus::Usb), ("bt-idle.txt", Bus::Bluetooth)] {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/real")
            .join(file);
        let text = std::fs::read_to_string(path).expect(file);
        let mut calibration = Calibration::default();
        let map = MouseMap {
            gyro: GyroMode::Always,
            gyro_deadzone: 30.0,
            stick: StickMouse::Left,
            ..bound(&[("cross", key("a")), ("r1", LEFT)])
        };
        let mut m = Mapper::default();
        let mut reports = 0;
        for line in text.lines().filter(|l| !l.starts_with('#')) {
            let f: Vec<&str> = line.split(' ').collect();
            if f.len() != 4 {
                continue;
            }
            let bytes: Vec<u8> = (0..f[3].len() / 2)
                .map(|i| u8::from_str_radix(&f[3][i * 2..i * 2 + 2], 16).unwrap())
                .collect();
            if f[1] == "05" {
                calibration = Calibration::from_feature(&bytes, bus).expect(file);
                continue;
            }
            let view = InputView::new(&parse_input(&bytes, bus).unwrap(), &calibration);
            let events = m.update(&map, &view, Duration::from_millis(4));
            assert_eq!(events, [], "{file}");
            reports += 1;
        }
        assert!(reports > 0, "{file}");
        m.update(&map, &press(&["ps", "options"]), DT);
        assert!(!m.active(), "{file}");
    }
}

#[test]
fn update_state_matches_update() {
    let empty_buttons = || Buttons {
        dpad: Dpad::None,
        square: false,
        cross: false,
        circle: false,
        triangle: false,
        l1: false,
        r1: false,
        l2: false,
        r2: false,
        create: false,
        options: false,
        l3: false,
        r3: false,
        ps: false,
        touchpad: false,
        mic: false,
        fn1: false,
        fn2: false,
        back_left: false,
        back_right: false,
    };
    let no_touch = Touch {
        active: false,
        id: 0,
        x: 0,
        y: 0,
    };
    let base = || InputState {
        kind: ReportKind::Usb,
        left_stick: Stick { x: 128, y: 128 },
        right_stick: Stick { x: 128, y: 128 },
        l2: 0,
        r2: 0,
        buttons: empty_buttons(),
        sensors: None,
        touch: None,
        battery: None,
    };
    let map = MouseMap {
        touchpad: true,
        gyro: GyroMode::Always,
        gyro_deadzone: 1.0,
        stick: StickMouse::Left,
        ..bound(&[
            ("cross", key("a")),
            ("r1", LEFT),
            ("up", Action::Wheel(1)),
            ("l1", Action::Mouse(MouseButton::Right)),
        ])
    };
    let cal = Calibration::default();
    let frames = [
        InputState {
            left_stick: Stick { x: 240, y: 128 },
            buttons: Buttons {
                cross: true,
                dpad: Dpad::Up,
                ..empty_buttons()
            },
            touch: Some([
                Touch {
                    active: true,
                    id: 1,
                    x: 400,
                    y: 300,
                },
                no_touch.clone(),
            ]),
            sensors: Some(RawSensors {
                gyro: [500, -400, 300],
                accel: [0, 8192, 0],
                timestamp: 100,
            }),
            ..base()
        },
        InputState {
            left_stick: Stick { x: 255, y: 60 },
            buttons: Buttons {
                r1: true,
                dpad: Dpad::Up,
                ..empty_buttons()
            },
            touch: Some([
                Touch {
                    active: true,
                    id: 1,
                    x: 460,
                    y: 340,
                },
                no_touch,
            ]),
            sensors: Some(RawSensors {
                gyro: [-600, 200, 100],
                accel: [0, 8192, 0],
                timestamp: 200,
            }),
            ..base()
        },
        InputState {
            buttons: Buttons {
                ps: true,
                options: true,
                ..empty_buttons()
            },
            ..base()
        },
        InputState {
            left_stick: Stick { x: 255, y: 128 },
            buttons: Buttons {
                cross: true,
                ..empty_buttons()
            },
            ..base()
        },
    ];
    let mut via_view = Mapper::default();
    let mut via_state = Mapper::default();
    for (i, st) in frames.iter().enumerate() {
        let view = InputView::new(st, &cal);
        let a = via_view.update(&map, &view, DT);
        let b = via_state.update_state(&map, st, &cal, DT);
        assert_eq!(a, b, "frame {i}");
        assert_eq!(via_view.active(), via_state.active(), "active frame {i}");
    }
    assert_eq!(via_view.release_all(), via_state.release_all());
}
