//! Мышь и клавиатура из ввода геймпада (SPEC, «Интерфейсы волны 5», 5.5). Здесь только
//! расчёт событий; отправляет их daemon.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::{Buttons, Calibration, Dpad, InputState, InputView};

/// Имена кнопок, какими их называет [`InputView::buttons`].
const BUTTON_NAMES: [&str; 27] = [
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

const MAX_BINDINGS: usize = 40;
/// Пикселей на единицу тачпада при скорости 1.
const TOUCH_SCALE: f64 = 0.6;
/// Скачок больше этого по любой оси: другой палец.
const TOUCH_JUMP: u16 = 400;
/// Пикселей на градус поворота при скорости 1.
const GYRO_SCALE: f64 = 12.0;
/// Пикселей в секунду при полном отклонении стика и скорости 1.
const STICK_SCALE: f64 = 900.0;
/// Долгая пауза между отчётами не даёт рывка курсора.
const MAX_STEP: Duration = Duration::from_millis(50);
/// Предел движения за один вызов: защита от бессмысленных значений датчиков.
const MAX_MOVE: f64 = 10_000.0;
/// Одно деление колеса мыши в Windows.
const WHEEL_STEP: i32 = 120;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MouseMap {
    pub enabled: bool,
    pub touchpad: bool,
    pub touch_speed: f32,
    pub gyro: GyroMode,
    pub gyro_button: String,
    pub gyro_speed: f32,
    /// Град/с.
    pub gyro_deadzone: f32,
    pub stick: StickMouse,
    pub stick_speed: f32,
    pub stick_deadzone: f32,
    pub bindings: Vec<Binding>,
}

impl Default for MouseMap {
    fn default() -> Self {
        let click = |button: &str, mouse| Binding {
            button: button.into(),
            action: Action::Mouse(mouse),
        };
        MouseMap {
            enabled: false,
            touchpad: true,
            touch_speed: 1.0,
            gyro: GyroMode::Off,
            gyro_button: "l2".into(),
            gyro_speed: 1.0,
            gyro_deadzone: 2.0,
            stick: StickMouse::Off,
            stick_speed: 1.0,
            stick_deadzone: 0.15,
            bindings: vec![
                click("touchpad", MouseButton::Left),
                click("r1", MouseButton::Left),
                click("l1", MouseButton::Right),
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GyroMode {
    #[default]
    Off,
    Always,
    WhileHeld,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StickMouse {
    #[default]
    Off,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    pub button: String,
    pub action: Action,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Action {
    Mouse(MouseButton),
    Wheel(i8),
    Key(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum OutEvent {
    Move { dx: i32, dy: i32 },
    Button { button: MouseButton, down: bool },
    Wheel(i32),
    Key { vk: u16, down: bool },
}

macro_rules! keys {
    ($($name:literal $vk:literal),* $(,)?) => {
        pub const KEY_NAMES: &[&str] = &[$($name),*];
        /// Коды в порядке [`KEY_NAMES`].
        const KEY_CODES: &[u16] = &[$($vk),*];
    };
}

keys!(
    "a" 0x41, "b" 0x42, "c" 0x43, "d" 0x44, "e" 0x45, "f" 0x46, "g" 0x47, "h" 0x48,
    "i" 0x49, "j" 0x4A, "k" 0x4B, "l" 0x4C, "m" 0x4D, "n" 0x4E, "o" 0x4F, "p" 0x50,
    "q" 0x51, "r" 0x52, "s" 0x53, "t" 0x54, "u" 0x55, "v" 0x56, "w" 0x57, "x" 0x58,
    "y" 0x59, "z" 0x5A,
    "0" 0x30, "1" 0x31, "2" 0x32, "3" 0x33, "4" 0x34, "5" 0x35, "6" 0x36, "7" 0x37,
    "8" 0x38, "9" 0x39,
    "f1" 0x70, "f2" 0x71, "f3" 0x72, "f4" 0x73, "f5" 0x74, "f6" 0x75, "f7" 0x76,
    "f8" 0x77, "f9" 0x78, "f10" 0x79, "f11" 0x7A, "f12" 0x7B,
    "enter" 0x0D, "escape" 0x1B, "space" 0x20, "tab" 0x09, "backspace" 0x08,
    "delete" 0x2E, "up" 0x26, "down" 0x28, "left" 0x25, "right" 0x27, "home" 0x24,
    "end" 0x23, "page_up" 0x21, "page_down" 0x22, "shift" 0x10, "ctrl" 0x11, "alt" 0x12,
    "win" 0x5B, "volume_up" 0xAF, "volume_down" 0xAE, "volume_mute" 0xAD,
    "media_play" 0xB3, "media_next" 0xB0, "media_prev" 0xB1,
);

/// Код виртуальной клавиши Windows по имени из [`KEY_NAMES`], регистр не важен.
pub fn key_code(name: &str) -> Option<u16> {
    let at = KEY_NAMES
        .iter()
        .position(|key| key.eq_ignore_ascii_case(name))?;
    KEY_CODES.get(at).copied()
}

impl MouseMap {
    pub fn validate(&self) -> Result<(), String> {
        let ranges = [
            ("скорость тачпада", self.touch_speed, 0.1, 5.0),
            ("скорость гироскопа", self.gyro_speed, 0.1, 5.0),
            ("мёртвая зона гироскопа", self.gyro_deadzone, 0.0, 30.0),
            ("скорость стика", self.stick_speed, 0.1, 5.0),
            ("мёртвая зона стика", self.stick_deadzone, 0.0, 0.9),
        ];
        for (what, value, min, max) in ranges {
            // NaN не входит ни в один диапазон
            if !(min..=max).contains(&value) {
                return Err(format!("мышь, {what}: от {min} до {max}"));
            }
        }
        if self.bindings.len() > MAX_BINDINGS {
            return Err(format!("мышь: привязок не больше {MAX_BINDINGS}"));
        }
        let buttons = self.bindings.iter().map(|b| &b.button);
        for button in buttons.chain([&self.gyro_button]) {
            if !BUTTON_NAMES.contains(&button.as_str()) {
                return Err("мышь: неизвестная кнопка геймпада".into());
            }
        }
        for binding in &self.bindings {
            match &binding.action {
                Action::Wheel(n) if !matches!(n, -1 | 1) => {
                    return Err("мышь: колесо принимает только -1 или 1".into());
                }
                Action::Key(name) if key_code(name).is_none() => {
                    return Err("мышь: неизвестная клавиша".into());
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// То, что можно держать нажатым.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Target {
    Mouse(MouseButton),
    Key(u16),
}

impl Target {
    fn of(action: &Action) -> Option<Target> {
        match action {
            Action::Mouse(button) => Some(Target::Mouse(*button)),
            Action::Key(name) => key_code(name).map(Target::Key),
            Action::Wheel(_) => None,
        }
    }

    fn event(self, down: bool) -> OutEvent {
        match self {
            Target::Mouse(button) => OutEvent::Button { button, down },
            Target::Key(vk) => OutEvent::Key { vk, down },
        }
    }
}

/// Битовый индекс кнопки из [`BUTTON_NAMES`].
fn button_bit(name: &str) -> Option<u32> {
    BUTTON_NAMES
        .iter()
        .position(|&b| b == name)
        .map(|i| 1u32 << i)
}

const BIT_OPTIONS: u32 = 1 << 17;
const BIT_PS: u32 = 1 << 20;

fn mask_from_names(buttons: &[String]) -> u32 {
    let mut mask = 0u32;
    for name in buttons {
        if let Some(bit) = button_bit(name) {
            mask |= bit;
        }
    }
    mask
}

fn mask_from_buttons(b: &Buttons) -> u32 {
    let mut mask = match b.dpad {
        Dpad::None => 0,
        Dpad::Up => 1 << 0,
        Dpad::UpRight => 1 << 1,
        Dpad::Right => 1 << 2,
        Dpad::DownRight => 1 << 3,
        Dpad::Down => 1 << 4,
        Dpad::DownLeft => 1 << 5,
        Dpad::Left => 1 << 6,
        Dpad::UpLeft => 1 << 7,
    };
    let flags = [
        b.square,
        b.cross,
        b.circle,
        b.triangle,
        b.l1,
        b.r1,
        b.l2,
        b.r2,
        b.create,
        b.options,
        b.l3,
        b.r3,
        b.ps,
        b.touchpad,
        b.mic,
        b.fn1,
        b.fn2,
        b.back_left,
        b.back_right,
    ];
    for (i, on) in flags.into_iter().enumerate() {
        if on {
            mask |= 1u32 << (8 + i);
        }
    }
    mask
}

/// Упрощённый снимок ввода без выделений памяти для горячего пути `Mapper`.
struct Frame {
    lx: u8,
    ly: u8,
    rx: u8,
    ry: u8,
    buttons: u32,
    gyro: Option<[f32; 3]>,
    first_touch: Option<[u16; 2]>,
    touch_count: usize,
}

/// Помнит, что нажато, чтобы отпустить ровно это.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Mapper {
    /// Нажатое, в порядке нажатия.
    held: Vec<Target>,
    /// Маска кнопок из прошлого вызова: для фронта колеса (без аллокаций).
    before: u32,
    /// Первое касание прошлого вызова и число касаний.
    touch: Option<([u16; 2], usize)>,
    /// Ещё не отданные доли пикселя.
    rest: [f64; 2],
    paused: bool,
    /// PS и Options были нажаты вместе в прошлом вызове.
    combo: bool,
    /// После комбинации PS и Options не действуют, пока не отпущены обе.
    combo_lock: bool,
}

impl Mapper {
    pub fn update(&mut self, map: &MouseMap, input: &InputView, dt: Duration) -> Vec<OutEvent> {
        let frame = Frame {
            lx: input.lx,
            ly: input.ly,
            rx: input.rx,
            ry: input.ry,
            buttons: mask_from_names(&input.buttons),
            gyro: input.gyro,
            first_touch: input.touch.first().copied(),
            touch_count: input.touch.len(),
        };
        self.step(map, &frame, dt)
    }

    /// Горячий путь напрямую из [`InputState`]: без аллокаций `InputView` и `Vec<String>`.
    pub fn update_state(
        &mut self,
        map: &MouseMap,
        input: &InputState,
        calibration: &Calibration,
        dt: Duration,
    ) -> Vec<OutEvent> {
        let gyro = if map.gyro != GyroMode::Off {
            input
                .sensors
                .as_ref()
                .map(|s| calibration.apply(s).gyro_dps)
        } else {
            None
        };
        let (first_touch, touch_count) = match &input.touch {
            Some([a, b]) => match (a.active, b.active) {
                (true, true) => (Some([a.x, a.y]), 2),
                (true, false) => (Some([a.x, a.y]), 1),
                (false, true) => (Some([b.x, b.y]), 1),
                (false, false) => (None, 0),
            },
            None => (None, 0),
        };
        let frame = Frame {
            lx: input.left_stick.x,
            ly: input.left_stick.y,
            rx: input.right_stick.x,
            ry: input.right_stick.y,
            buttons: mask_from_buttons(&input.buttons),
            gyro,
            first_touch,
            touch_count,
        };
        self.step(map, &frame, dt)
    }

    fn step(&mut self, map: &MouseMap, frame: &Frame, dt: Duration) -> Vec<OutEvent> {
        if !map.enabled {
            let events = self.release_all();
            *self = Mapper::default();
            return events;
        }
        let buttons = frame.buttons;
        let (ps, options) = (buttons & BIT_PS != 0, buttons & BIT_OPTIONS != 0);
        let mut events = Vec::new();
        let combo = ps && options;
        if combo && !self.combo {
            self.paused = !self.paused;
            self.combo_lock = true;
            if self.paused {
                events = self.release_all();
            }
        }
        self.combo = combo;
        self.combo_lock &= ps || options;
        if self.paused {
            self.before = buttons;
            return events;
        }

        let lock = ps || self.combo_lock;
        let effective_mask = if lock {
            buttons & !(BIT_PS | BIT_OPTIONS)
        } else {
            buttons
        };
        let mut wanted: Vec<Target> = Vec::new();
        for binding in &map.bindings {
            let Some(bit) = button_bit(&binding.button) else {
                continue;
            };
            if effective_mask & bit == 0 {
                continue;
            }
            if let Some(target) = Target::of(&binding.action) {
                if !wanted.contains(&target) {
                    wanted.push(target);
                }
            }
        }
        // сначала отпустить то, чего больше не держит ни одна привязка
        self.held.retain(|target| {
            let keep = wanted.contains(target);
            if !keep {
                events.push(target.event(false));
            }
            keep
        });
        for target in wanted {
            if !self.held.contains(&target) {
                self.held.push(target);
                events.push(target.event(true));
            }
        }
        for binding in &map.bindings {
            if let Action::Wheel(n) = binding.action {
                let Some(bit) = button_bit(&binding.button) else {
                    continue;
                };
                if effective_mask & bit != 0 && self.before & bit == 0 {
                    events.push(OutEvent::Wheel(i32::from(n) * WHEEL_STEP));
                }
            }
        }
        self.before = buttons;

        let gyro_on = match map.gyro {
            GyroMode::Off => false,
            GyroMode::Always => true,
            GyroMode::WhileHeld => button_bit(&map.gyro_button).is_some_and(|b| buttons & b != 0),
        };
        let seconds = dt.min(MAX_STEP).as_secs_f64();
        let touch = self.touch_step(map, frame);
        let gyro = if gyro_on {
            gyro_step(map, frame, seconds)
        } else {
            [0.0; 2]
        };
        let stick = stick_step(map, frame, seconds);
        let [dx, dy] = [0, 1].map(|axis| {
            let total = self.rest[axis] + touch[axis] + gyro[axis] + stick[axis];
            let total = if total.is_finite() {
                total.clamp(-MAX_MOVE, MAX_MOVE)
            } else {
                0.0
            };
            self.rest[axis] = total.fract();
            total.trunc() as i32
        });
        if dx != 0 || dy != 0 {
            events.push(OutEvent::Move { dx, dy });
        }
        events
    }

    /// Отпускает всё нажатое, забывает касания и дробные остатки. Пауза остаётся.
    pub fn release_all(&mut self) -> Vec<OutEvent> {
        self.touch = None;
        self.rest = [0.0; 2];
        // в обратном порядке: клавиши-модификаторы отпускаются последними
        std::iter::from_fn(|| self.held.pop())
            .map(|target| target.event(false))
            .collect()
    }

    /// `false`: приостановлено комбинацией PS + Options.
    pub fn active(&self) -> bool {
        !self.paused
    }

    /// `true`, если сейчас удерживается хотя бы одна кнопка мыши или клавиша.
    pub fn has_held(&self) -> bool {
        !self.held.is_empty()
    }

    fn touch_step(&mut self, map: &MouseMap, frame: &Frame) -> [f64; 2] {
        let now = frame
            .first_touch
            .filter(|_| map.touchpad)
            .map(|at| (at, frame.touch_count));
        let before = std::mem::replace(&mut self.touch, now);
        let (Some((from, count)), Some((to, new_count))) = (before, now) else {
            return [0.0; 2];
        };
        // другое число касаний или скачок: первым мог стать другой палец
        let jumped = [0, 1].iter().any(|&a| from[a].abs_diff(to[a]) > TOUCH_JUMP);
        if count != new_count || jumped {
            return [0.0; 2];
        }
        let scale = f64::from(map.touch_speed) * TOUCH_SCALE;
        [0, 1].map(|a| (f64::from(to[a]) - f64::from(from[a])) * scale)
    }
}

fn gyro_step(map: &MouseMap, frame: &Frame, seconds: f64) -> [f64; 2] {
    let Some([pitch, yaw, _]) = frame.gyro else {
        return [0.0; 2];
    };
    let (pitch, yaw) = (f64::from(pitch), f64::from(yaw));
    let length = pitch.hypot(yaw);
    if !length.is_finite() || length < f64::from(map.gyro_deadzone) {
        return [0.0; 2];
    }
    let scale = seconds * f64::from(map.gyro_speed) * GYRO_SCALE;
    [-yaw * scale, -pitch * scale]
}

fn stick_step(map: &MouseMap, frame: &Frame, seconds: f64) -> [f64; 2] {
    let (x, y) = match map.stick {
        StickMouse::Off => return [0.0; 2],
        StickMouse::Left => (frame.lx, frame.ly),
        StickMouse::Right => (frame.rx, frame.ry),
    };
    let axis = |v: u8| (f64::from(v) - 127.5) / 127.5;
    let (x, y) = (axis(x), axis(y));
    let length = x.hypot(y);
    let zone = f64::from(map.stick_deadzone);
    if length <= 0.0 || length < zone {
        return [0.0; 2];
    }
    let scaled = ((length - zone) / (1.0 - zone)).min(1.0);
    let scale = scaled / length * STICK_SCALE * f64::from(map.stick_speed) * seconds;
    [x * scale, y * scale]
}
