//! Мышь и клавиатура: отчёты одного соединения превращаются в `SendInput` прямо в
//! потоке чтения, главный поток из-за них не просыпается.
//!
//! Всё нажатое отпускается при смене соединения ([`Mouse::assign`]), конце чтения
//! ([`Feed`]), выключении и выходе ([`Mouse::release`]). Расчёт и отправка идут под
//! одним замком: нажатие не может уйти после отпускания.

use std::mem::{size_of, MaybeUninit};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use padlite_core::{
    key_code, parse_input, Bus, Calibration, EdgeButtonAction, EdgeRemap, GyroFilter,
    GyroOutputMode, GyroTuning, InputState, Mapper, MouseButton, MouseMap, OutEvent,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE,
    MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEINPUT,
};

/// Отправляет события одним вызовом и говорит, сколько принято.
type Sink = Box<dyn FnMut(&[OutEvent]) -> usize + Send>;

/// Номер соединения, которого не бывает: мышью никто не управляет.
const NOBODY: u32 = 0;
/// Если геймпад замолчал (например, вышел из зоны Bluetooth без события отключения),
/// через столько времени все удерживаемые клавиши и кнопки мыши отпускаются.
const STALE_LIMIT: Duration = Duration::from_secs(2);

struct Inner {
    map: MouseMap,
    gyro_tuning: GyroTuning,
    gyro_filter: GyroFilter,
    edge_remap: EdgeRemap,
    edge_held: [Option<u16>; 4],
    calibration: Calibration,
    mapper: Mapper,
    /// Время прошлого отчёта этого соединения.
    last: Option<Instant>,
    /// Отпускания, которые Windows не приняла (например, активно окно с правами
    /// администратора). Отправляются перед следующими событиями.
    stuck: Vec<OutEvent>,
    sink: Sink,
    /// Появились непринятые отпускания: их пора повторять по таймеру.
    wake: Box<dyn Fn() + Send>,
}

impl Inner {
    fn emit(&mut self, events: Vec<OutEvent>) {
        let waiting = !self.stuck.is_empty();
        let mut batch = std::mem::take(&mut self.stuck);
        batch.extend(events);
        if batch.is_empty() {
            return;
        }
        let sent = (self.sink)(&batch);
        for event in batch.into_iter().skip(sent) {
            let up = matches!(
                event,
                OutEvent::Button { down: false, .. } | OutEvent::Key { down: false, .. }
            );
            if up && !self.stuck.contains(&event) {
                self.stuck.push(event);
            }
        }
        if !waiting && !self.stuck.is_empty() {
            (self.wake)();
        }
    }

    fn release_edge_keys(&mut self) -> Vec<OutEvent> {
        let mut out = Vec::new();
        for slot in &mut self.edge_held {
            if let Some(vk) = slot.take() {
                out.push(OutEvent::Key { vk, down: false });
            }
        }
        out
    }

    fn has_any_held(&self) -> bool {
        self.mapper.has_held() || self.edge_held.iter().any(Option::is_some)
    }

    fn release(&mut self) {
        self.last = None;
        let mut events = self.mapper.release_all();
        events.extend(self.release_edge_keys());
        self.emit(events);
    }
}

pub struct Mouse {
    /// Соединение, чьи отчёты управляют мышью. Меняется только под замком; читается
    /// и без него, чтобы выключенная мышь ничего не стоила.
    owner: AtomicU32,
    /// `true`: управление приостановлено комбинацией PS + Options.
    paused: AtomicBool,
    inner: Mutex<Inner>,
}

impl Mouse {
    /// Мышь и клавиатура Windows. `wake` вызывается из любого потока, когда
    /// появляются непринятые отпускания или меняется пауза; обращаться из него к
    /// `Mouse` нельзя.
    pub fn system(wake: impl Fn() + Send + 'static) -> Mouse {
        let mouse = Mouse::new(Box::new(send_input));
        mouse.lock().wake = Box::new(wake);
        mouse
    }

    fn new(sink: Sink) -> Mouse {
        Mouse {
            owner: AtomicU32::new(NOBODY),
            paused: AtomicBool::new(false),
            inner: Mutex::new(Inner {
                map: MouseMap::default(),
                gyro_tuning: GyroTuning::default(),
                gyro_filter: GyroFilter::default(),
                edge_remap: EdgeRemap::default(),
                edge_held: [None; 4],
                calibration: Calibration::default(),
                mapper: Mapper::default(),
                last: None,
                stuck: Vec::new(),
                sink,
                wake: Box::new(|| {}),
            }),
        }
    }

    /// Замок берётся и после паники: отпустить нажатое всё равно нужно.
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `true`, если управление временно на паузе (`PS + Options`).
    pub fn paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    /// Кто и по каким настройкам управляет мышью. Без `map.enabled` (и при выключенном
    /// `GyroOutputMode::Mouse`) никто. Смена соединения или настроек отпускает всё нажатое.
    /// Новое соединение (и после переподключения) начинает без паузы.
    #[cfg(test)]
    pub fn assign(&self, source: Option<u32>, map: &MouseMap, calibration: Calibration) {
        self.assign_with_tuning(
            source,
            map,
            &GyroTuning::default(),
            &EdgeRemap::default(),
            calibration,
        );
    }

    pub fn assign_with_tuning(
        &self,
        source: Option<u32>,
        map: &MouseMap,
        gyro_tuning: &GyroTuning,
        edge_remap: &EdgeRemap,
        calibration: Calibration,
    ) {
        let has_edge_keys = [
            &edge_remap.back_left,
            &edge_remap.back_right,
            &edge_remap.fn1,
            &edge_remap.fn2,
        ]
        .iter()
        .any(|a| matches!(a, EdgeButtonAction::Key { .. }));
        let active = map.enabled || gyro_tuning.mode == GyroOutputMode::Mouse || has_edge_keys;
        let owner = source.filter(|_| active).unwrap_or(NOBODY);
        let mut inner = self.lock();
        let changed = self.owner.swap(owner, Ordering::Relaxed) != owner;
        if changed || inner.map != *map {
            inner.release();
            inner.map.clone_from(map);
        }
        if changed || inner.gyro_tuning != *gyro_tuning {
            inner.gyro_tuning.clone_from(gyro_tuning);
            inner.gyro_filter.reset();
        }
        if changed || inner.edge_remap != *edge_remap {
            let released = inner.release_edge_keys();
            inner.emit(released);
            inner.edge_remap.clone_from(edge_remap);
        }
        // выключение и другое соединение снимают паузу, заданную комбинацией кнопок
        if changed || !active {
            inner.mapper = Mapper::default();
            self.paused.store(false, Ordering::Relaxed);
        }
        inner.calibration = calibration;
        // повторить непринятые отпускания
        inner.emit(Vec::new());
    }

    /// Отпускает всё; дальше отчёты не действуют до [`Mouse::assign`].
    pub fn release(&self) {
        let mut inner = self.lock();
        self.owner.store(NOBODY, Ordering::Relaxed);
        self.paused.store(false, Ordering::Relaxed);
        inner.release();
    }

    /// Отпускает всё и снимает паузу: пользователь сохранил настройки мыши.
    pub fn resume(&self) {
        let mut inner = self.lock();
        inner.release();
        inner.mapper = Mapper::default();
        self.paused.store(false, Ordering::Relaxed);
    }

    /// Есть отпускания, которые Windows ещё не приняла.
    pub fn pending(&self) -> bool {
        !self.lock().stuck.is_empty()
    }

    /// Повторяет непринятые отпускания.
    pub fn flush(&self) {
        self.lock().emit(Vec::new());
    }

    /// Когда нужно проверить зависание удержанных клавиш (при молчании Bluetooth).
    /// `None`, если ничего не удерживается — главный поток спит без таймера.
    pub fn stale_at(&self) -> Option<Instant> {
        if self.owner.load(Ordering::Relaxed) == NOBODY {
            return None;
        }
        let inner = self.lock();
        if !inner.has_any_held() {
            return None;
        }
        inner.last.map(|at| at + STALE_LIMIT)
    }

    /// Отпускает удержанные клавиши/кнопки, если с последнего отчёта прошло ≥ [`STALE_LIMIT`].
    pub fn release_if_stale(&self, now: Instant) -> bool {
        if self.owner.load(Ordering::Relaxed) == NOBODY {
            return false;
        }
        let mut inner = self.lock();
        let stale = inner.has_any_held()
            && inner
                .last
                .is_some_and(|at| now.saturating_duration_since(at) >= STALE_LIMIT);
        if stale {
            inner.release();
        }
        stale
    }

    #[cfg_attr(not(test), allow(dead_code))]
    fn report(&self, source: u32, bus: Bus, at: Instant, data: &[u8]) {
        if self.owner.load(Ordering::Relaxed) != source {
            return;
        }
        let Ok(state) = parse_input(data, bus) else {
            return;
        };
        self.report_state(source, at, &state);
    }

    fn report_state(&self, source: u32, at: Instant, state: &InputState) {
        if self.owner.load(Ordering::Relaxed) != source {
            return;
        }
        let mut inner = self.lock();
        // пока ждали замок, управление могли отобрать
        if self.owner.load(Ordering::Relaxed) != source {
            return;
        }
        let inner = &mut *inner;
        let was_held = inner.has_any_held();
        let dt = inner
            .last
            .replace(at)
            .map_or(Duration::ZERO, |last| at.saturating_duration_since(last));
        let mut events = if inner.map.enabled {
            inner
                .mapper
                .update_state(&inner.map, state, &inner.calibration, dt)
        } else {
            Vec::new()
        };
        if inner.gyro_tuning.mode == GyroOutputMode::Mouse && inner.mapper.active() {
            let (dx, dy) =
                inner
                    .gyro_filter
                    .update_mouse(&inner.gyro_tuning, state, &inner.calibration, dt);
            if dx != 0 || dy != 0 {
                events.push(OutEvent::Move { dx, dy });
            }
        }
        // DualSense Edge: переназначение лепестков / Fn1 / Fn2 на клавиши Windows.
        let edge_slots = [
            (state.buttons.back_left, &inner.edge_remap.back_left),
            (state.buttons.back_right, &inner.edge_remap.back_right),
            (state.buttons.fn1, &inner.edge_remap.fn1),
            (state.buttons.fn2, &inner.edge_remap.fn2),
        ];
        for (idx, (pressed, action)) in edge_slots.into_iter().enumerate() {
            let desired_vk = if pressed {
                match action {
                    EdgeButtonAction::Key { key } => key_code(key),
                    _ => None,
                }
            } else {
                None
            };
            if inner.edge_held[idx] != desired_vk {
                if let Some(old_vk) = inner.edge_held[idx].take() {
                    events.push(OutEvent::Key {
                        vk: old_vk,
                        down: false,
                    });
                }
                if let Some(new_vk) = desired_vk {
                    events.push(OutEvent::Key {
                        vk: new_vk,
                        down: true,
                    });
                    inner.edge_held[idx] = Some(new_vk);
                }
            }
        }
        let now_paused = !inner.mapper.active();
        let pause_changed = self.paused.swap(now_paused, Ordering::Relaxed) != now_paused;
        let started_holding = !was_held && inner.has_any_held();
        inner.emit(events);
        if pause_changed || started_holding {
            (inner.wake)();
        }
    }

    /// Чтение соединения кончилось.
    fn lost(&self, source: u32) {
        let mut inner = self.lock();
        if self.owner.load(Ordering::Relaxed) == source {
            self.owner.store(NOBODY, Ordering::Relaxed);
            self.paused.store(false, Ordering::Relaxed);
            inner.release();
        }
    }
}

/// Отчёты одного соединения. Живёт в потоке чтения и удаляется вместе с ним: тогда
/// нажатое отпускается, даже если главный поток занят.
pub struct Feed {
    mouse: Arc<Mouse>,
    source: u32,
    #[cfg_attr(not(test), allow(dead_code))]
    bus: Bus,
}

impl Feed {
    pub fn new(mouse: Arc<Mouse>, source: u32, bus: Bus) -> Feed {
        Feed { mouse, source, bus }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn report(&self, at: Instant, data: &[u8]) {
        self.mouse.report(self.source, self.bus, at, data);
    }

    pub fn report_state(&self, at: Instant, state: &InputState) {
        self.mouse.report_state(self.source, at, state);
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.mouse.lost(self.source);
    }
}

/// Клавиши, которым Windows нужен признак расширенной: стрелки и блок над ними,
/// Win, громкость и управление проигрыванием.
fn extended(vk: u16) -> bool {
    matches!(vk, 0x21..=0x28 | 0x2E | 0x5B | 0xAD..=0xB3)
}

fn mouse_input(dx: i32, dy: i32, data: i32, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                // колесо вниз передаётся тем же набором бит отрицательного числа
                mouseData: data as u32,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn input(event: &OutEvent) -> INPUT {
    match *event {
        OutEvent::Move { dx, dy } => mouse_input(dx, dy, 0, MOUSEEVENTF_MOVE),
        OutEvent::Wheel(delta) => mouse_input(0, 0, delta, MOUSEEVENTF_WHEEL),
        OutEvent::Button { button, down } => {
            let (press, release) = match button {
                MouseButton::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
                MouseButton::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
                MouseButton::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
            };
            mouse_input(0, 0, 0, if down { press } else { release })
        }
        OutEvent::Key { vk, down } => {
            // SAFETY: вызов без указателей.
            let scan = unsafe { MapVirtualKeyW(vk.into(), MAPVK_VK_TO_VSC) };
            let mut flags = if down { 0 } else { KEYEVENTF_KEYUP };
            if extended(vk) {
                flags |= KEYEVENTF_EXTENDEDKEY;
            }
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: vk,
                        // для игр, читающих скан-коды
                        wScan: scan as u16,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            }
        }
    }
}

fn send_input(events: &[OutEvent]) -> usize {
    const STACK: usize = 16;
    if events.len() <= STACK {
        let mut buf: [MaybeUninit<INPUT>; STACK] = [const { MaybeUninit::uninit() }; STACK];
        for (slot, event) in buf.iter_mut().zip(events) {
            slot.write(input(event));
        }
        // SAFETY: первые `events.len()` элементов инициализированы, размер элемента точен.
        let sent = unsafe {
            SendInput(
                events.len() as u32,
                buf.as_ptr().cast::<INPUT>(),
                size_of::<INPUT>() as i32,
            )
        };
        return sent as usize;
    }
    let inputs: Vec<INPUT> = events.iter().map(input).collect();
    // SAFETY: массив указанной длины и верный размер элемента.
    let sent = unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    };
    sent as usize
}

/// Настоящий `SendInput` здесь не вызывается: вместо него запись в список.
#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use padlite_core::{Action, Binding};

    use super::*;

    struct Fake {
        mouse: Arc<Mouse>,
        sent: Arc<Mutex<Vec<OutEvent>>>,
        blocked: Arc<AtomicBool>,
    }

    impl Fake {
        fn new() -> Fake {
            let sent = Arc::new(Mutex::new(Vec::new()));
            let blocked = Arc::new(AtomicBool::new(false));
            let (list, refuse) = (sent.clone(), blocked.clone());
            let mouse = Arc::new(Mouse::new(Box::new(move |events| {
                if refuse.load(Ordering::Relaxed) {
                    return 0;
                }
                list.lock().unwrap().extend_from_slice(events);
                events.len()
            })));
            Fake {
                mouse,
                sent,
                blocked,
            }
        }

        fn take(&self) -> Vec<OutEvent> {
            std::mem::take(&mut self.sent.lock().unwrap())
        }

        fn assign(&self, source: Option<u32>, map: &MouseMap) {
            self.mouse.assign(source, map, Calibration::default());
        }
    }

    fn map() -> MouseMap {
        MouseMap {
            enabled: true,
            bindings: vec![Binding {
                button: "cross".into(),
                action: Action::Key("a".into()),
            }],
            ..MouseMap::default()
        }
    }

    /// USB-отчёт: крестовина не нажата, при `cross` нажат крест.
    fn report(cross: bool) -> [u8; 64] {
        let mut report = [0x80; 64];
        report[0] = 0x01;
        report[8] = if cross { 0x28 } else { 0x08 };
        report[9] = 0;
        report[10] = 0;
        report
    }

    const DOWN: OutEvent = OutEvent::Key {
        vk: 0x41,
        down: true,
    };
    const UP: OutEvent = OutEvent::Key {
        vk: 0x41,
        down: false,
    };

    fn held() -> (Fake, Feed) {
        let fake = Fake::new();
        let feed = Feed::new(fake.mouse.clone(), 1, Bus::Usb);
        fake.assign(Some(1), &map());
        feed.report(Instant::now(), &report(true));
        assert_eq!(fake.take(), [DOWN]);
        (fake, feed)
    }

    #[test]
    fn released_once_on_every_way_out() {
        let off = MouseMap {
            enabled: false,
            ..map()
        };
        let changed = MouseMap {
            touchpad: false,
            ..map()
        };
        let ways: [&dyn Fn(&Fake); 5] = [
            &|f| f.assign(Some(2), &map()),
            &|f| f.assign(None, &map()),
            &|f| f.assign(Some(1), &off),
            &|f| f.assign(Some(1), &changed),
            &|f| f.mouse.release(),
        ];
        for way in ways {
            let (fake, feed) = held();
            way(&fake);
            assert_eq!(fake.take(), [UP]);
            drop(feed);
            assert_eq!(fake.take(), []);
        }
        let (fake, feed) = held();
        drop(feed);
        assert_eq!(fake.take(), [UP]);
    }

    #[test]
    fn same_assignment_keeps_keys() {
        let (fake, _feed) = held();
        fake.assign(Some(1), &map());
        assert_eq!(fake.take(), []);
    }

    #[test]
    fn others_are_ignored() {
        let (fake, feed) = held();
        let other = Feed::new(fake.mouse.clone(), 2, Bus::Usb);
        other.report(Instant::now(), &report(false));
        drop(other);
        assert_eq!(fake.take(), []);
        fake.mouse.release();
        fake.take();
        feed.report(Instant::now(), &report(true));
        assert_eq!(fake.take(), []);
    }

    #[test]
    fn refused_release_is_repeated() {
        let (fake, feed) = held();
        fake.blocked.store(true, Ordering::Relaxed);
        feed.report(Instant::now(), &report(false));
        feed.report(Instant::now(), &report(true));
        feed.report(Instant::now(), &report(false));
        fake.blocked.store(false, Ordering::Relaxed);
        fake.mouse.flush();
        assert_eq!(fake.take(), [UP]);
        fake.mouse.flush();
        assert_eq!(fake.take(), []);
    }

    #[test]
    fn refused_release_wakes_once_and_stays_pending() {
        let (fake, feed) = held();
        let woken = Arc::new(AtomicU32::new(0));
        let count = woken.clone();
        fake.mouse.lock().wake = Box::new(move || {
            count.fetch_add(1, Ordering::Relaxed);
        });
        fake.blocked.store(true, Ordering::Relaxed);
        // геймпад пропал, а отпускание не принято
        drop(feed);
        fake.mouse.flush();
        assert!(fake.mouse.pending());
        assert_eq!(woken.load(Ordering::Relaxed), 1);
        fake.blocked.store(false, Ordering::Relaxed);
        fake.mouse.flush();
        assert!(!fake.mouse.pending());
        assert_eq!(fake.take(), [UP]);
    }

    #[test]
    fn pause_ends_on_save_and_reconnect() {
        let mut combo = report(false);
        (combo[9], combo[10]) = (0x20, 0x01);
        for reconnect in [false, true] {
            let (fake, mut feed) = held();
            feed.report(Instant::now(), &combo);
            assert_eq!(fake.take(), [UP]);
            // повторное назначение без изменений паузу не снимает
            fake.assign(Some(1), &map());
            feed.report(Instant::now(), &report(false));
            feed.report(Instant::now(), &report(true));
            assert_eq!(fake.take(), []);
            if reconnect {
                drop(feed);
                feed = Feed::new(fake.mouse.clone(), 2, Bus::Usb);
                fake.assign(Some(2), &map());
            } else {
                fake.mouse.resume();
                fake.assign(Some(1), &map());
            }
            feed.report(Instant::now(), &report(true));
            assert_eq!(fake.take(), [DOWN]);
        }
    }

    #[test]
    fn stale_bt_silence_releases_held_keys() {
        let fake = Fake::new();
        let feed = Feed::new(fake.mouse.clone(), 1, Bus::Bluetooth);
        fake.assign(Some(1), &map());
        let t0 = Instant::now();
        // Простой BT-отчёт 0x01: крестовина не нажата (8), нажат крест (0x20).
        let bt_press = [0x01, 128, 128, 128, 128, 0x28, 0, 0, 0, 0];
        // В покое таймера нет.
        assert_eq!(fake.mouse.stale_at(), None);
        feed.report(t0, &bt_press);
        assert_eq!(fake.take(), [DOWN]);
        assert_eq!(fake.mouse.stale_at(), Some(t0 + STALE_LIMIT));

        // До истечения 2 с ничего не отпускается.
        assert!(!fake.mouse.release_if_stale(t0 + Duration::from_secs(1)));
        assert_eq!(fake.take(), []);

        // Через 2 с тишины всё зажатое отпускается и таймер исчезает.
        assert!(fake.mouse.release_if_stale(t0 + STALE_LIMIT));
        assert_eq!(fake.take(), [UP]);
        assert_eq!(fake.mouse.stale_at(), None);
        assert!(!fake.mouse.release_if_stale(t0 + Duration::from_secs(5)));
    }
}
