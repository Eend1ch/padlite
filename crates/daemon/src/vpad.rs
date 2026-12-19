//! Xbox-геймпад для всех игр через ViGEmBus (SPEC, «Волна 6», 6.1). Отчёты идут в
//! драйвер прямо из потока чтения, минуя главный поток. Подключение к драйверу и
//! просьбы игр о вибрации живут в своих потоках.
//!
//! Драйвер сам убирает виртуальный геймпад, когда закрывается его дескриптор, поэтому
//! после сбоя daemon лишних геймпадов не остаётся.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use padlite_core::{
    to_xinput_tuned, Calibration, ControllerTuning, GyroFilter, InputState, PadId, XGamepad,
};
use padlite_device::Events;
use vigem_client::{Client, Error, TargetId, XButtons, XTarget};
use windows_sys::Win32::Foundation::ERROR_NO_MORE_ITEMS;

use crate::engine::Command;

/// Больше XInput не различает.
pub const MAX_PADS: usize = 4;
/// Сколько ждать Windows. Драйвер сам ждёт только секунду, а при первом включении
/// Windows настраивает новое устройство дольше.
const READY_LIMIT: Duration = Duration::from_secs(30);
const READY_PAUSE: Duration = Duration::from_millis(100);

/// Чем закончилась отправка состояния.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Submit {
    Done,
    /// Сейчас не принято: повторить со следующим отчётом.
    NotReady,
    Lost,
}

/// Виртуальный геймпад. Удаление отключает его.
pub trait Target: Send {
    fn submit(&mut self, gamepad: &XGamepad) -> Submit;
}

/// Ошибки драйвера, которые повторяются дольше, значат, что двойника больше нет.
const LOST_AFTER: Duration = Duration::from_secs(5);

/// Двойник в драйвере.
struct Plugged {
    target: XTarget,
    /// С какого момента драйвер только отказывает.
    failing: Option<Instant>,
}

/// Что значит ответ драйвера. `failing`: с какого момента подряд идут ошибки.
fn judge(result: Result<(), Error>, failing: &mut Option<Instant>, now: Instant) -> Submit {
    match result {
        Ok(()) => {
            *failing = None;
            Submit::Done
        }
        // Игра ещё не забрала прошлый отчёт. Это обычное дело: геймпад шлёт их чаще,
        // чем Windows опрашивает двойника.
        Err(Error::WinError(ERROR_NO_MORE_ITEMS)) => {
            *failing = None;
            Submit::NotReady
        }
        Err(_) if now.duration_since(*failing.get_or_insert(now)) < LOST_AFTER => Submit::NotReady,
        Err(_) => Submit::Lost,
    }
}

impl Target for Plugged {
    fn submit(&mut self, gamepad: &XGamepad) -> Submit {
        let report = vigem_client::XGamepad {
            buttons: XButtons::from(gamepad.buttons),
            left_trigger: gamepad.left_trigger,
            right_trigger: gamepad.right_trigger,
            thumb_lx: gamepad.lx,
            thumb_ly: gamepad.ly,
            thumb_rx: gamepad.rx,
            thumb_ry: gamepad.ry,
        };
        judge(
            self.target.update(&report),
            &mut self.failing,
            Instant::now(),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    NoDriver,
    Other,
}

enum Slot {
    Starting(u64),
    Ready {
        token: u64,
        target: Box<dyn Target>,
        last: Option<XGamepad>,
        gyro: GyroFilter,
    },
    Failed(Failure),
}

#[derive(Default)]
struct Inner {
    /// Активное соединение -> геймпад и калибровка.
    sources: HashMap<u32, (PadId, Calibration)>,
    slots: HashMap<PadId, Slot>,
    tuning: Option<ControllerTuning>,
    /// Последние просьбы игр о вибрации, которые главный поток ещё не забрал.
    rumble: HashMap<PadId, [u8; 2]>,
    last_token: u64,
}

/// Общее состояние потоков чтения, главного потока и потоков драйвера. Ввод-вывод под
/// замком только один: короткая передача отчёта драйверу.
#[derive(Default)]
pub struct Bridge {
    on: AtomicBool,
    inner: Mutex<Inner>,
}

impl Bridge {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Отчёт соединения `source`. `true`: виртуальный геймпад пропал, пора сообщить
    /// главному потоку.
    pub fn report(&self, source: u32, state: &InputState) -> bool {
        if !self.on.load(Ordering::Relaxed) {
            return false;
        }
        let mut inner = self.lock();
        let inner = &mut *inner;
        let Some((pad, calibration)) = inner.sources.get(&source) else {
            return false;
        };
        let Some(Slot::Ready {
            target, last, gyro, ..
        }) = inner.slots.get_mut(pad)
        else {
            return false;
        };
        let tuning = inner.tuning.as_ref();
        let aim = tuning.map_or((0.0, 0.0), |t| {
            gyro.update_stick(&t.gyro, state, calibration)
        });
        let gamepad = to_xinput_tuned(state, true, tuning, aim);
        if *last == Some(gamepad) {
            return false;
        }
        match target.submit(&gamepad) {
            Submit::Done => *last = Some(gamepad),
            Submit::NotReady => *last = None,
            Submit::Lost => {
                let pad = *pad;
                inner.slots.insert(pad, Slot::Failed(Failure::Other));
                return true;
            }
        }
        false
    }

    /// Каким геймпадам нужен виртуальный двойник. Лишние отключаются. Возвращает
    /// геймпады, которым двойника ещё надо подключить, и те, у кого он убран.
    pub fn assign(
        &self,
        pads: Vec<(PadId, u32, Calibration)>,
        tuning: Option<&ControllerTuning>,
        retry: bool,
    ) -> (Vec<(PadId, u64)>, Vec<PadId>) {
        let mut inner = self.lock();
        if inner.tuning.as_ref() != tuning {
            inner.tuning = tuning.cloned();
            for slot in inner.slots.values_mut() {
                if let Slot::Ready { gyro, .. } = slot {
                    gyro.reset();
                }
            }
        }
        let wanted: Vec<PadId> = pads.iter().map(|p| p.0).collect();
        inner.sources = pads
            .into_iter()
            .map(|(pad, source, calibration)| (source, (pad, calibration)))
            .collect();
        let gone: Vec<PadId> = inner
            .slots
            .keys()
            .filter(|pad| !wanted.contains(pad))
            .copied()
            .collect();
        let removed: Vec<(PadId, Slot)> = gone
            .iter()
            .filter_map(|pad| Some((*pad, inner.slots.remove(pad)?)))
            .collect();
        inner.rumble.retain(|pad, _| wanted.contains(pad));
        let mut start = Vec::new();
        for pad in wanted {
            let idle = match inner.slots.get(&pad) {
                None => true,
                Some(Slot::Failed(_)) => retry,
                Some(_) => false,
            };
            if idle {
                inner.last_token += 1;
                let token = inner.last_token;
                inner.slots.insert(pad, Slot::Starting(token));
                start.push((pad, token));
            }
        }
        self.on.store(!inner.slots.is_empty(), Ordering::Relaxed);
        drop(inner);
        // отключение ждёт драйвер: уже без замка
        let removed = removed
            .into_iter()
            .filter(|(_, slot)| matches!(slot, Slot::Ready { .. }))
            .map(|(pad, _)| pad)
            .collect();
        (start, removed)
    }

    /// Двойника с этим номером всё ещё ждут.
    fn awaits(&self, pad: PadId, token: u64) -> bool {
        matches!(self.lock().slots.get(&pad), Some(Slot::Starting(t)) if *t == token)
    }

    /// `false`: геймпад больше не нужен, `target` уже отключён.
    pub fn install(&self, pad: PadId, token: u64, target: Box<dyn Target>) -> bool {
        let mut inner = self.lock();
        let wanted = matches!(inner.slots.get(&pad), Some(Slot::Starting(t)) if *t == token);
        if wanted {
            let slot = Slot::Ready {
                token,
                target,
                last: None,
                gyro: GyroFilter::new(),
            };
            inner.slots.insert(pad, slot);
        }
        wanted
    }

    pub fn fail(&self, pad: PadId, token: u64, failure: Failure) {
        let mut inner = self.lock();
        if matches!(inner.slots.get(&pad), Some(Slot::Starting(t)) if *t == token) {
            inner.slots.insert(pad, Slot::Failed(failure));
        }
    }

    /// Просьба игры. `true`: главный поток надо разбудить; повторные склеиваются.
    pub fn ask_rumble(&self, pad: PadId, token: u64, motors: [u8; 2]) -> bool {
        let mut inner = self.lock();
        let ours =
            matches!(inner.slots.get(&pad), Some(Slot::Ready { token: t, .. }) if *t == token);
        ours && inner.rumble.insert(pad, motors).is_none()
    }

    pub fn take_rumble(&self) -> HashMap<PadId, [u8; 2]> {
        std::mem::take(&mut self.lock().rumble)
    }

    /// Геймпады, чей двойник уже виден играм.
    pub fn ready(&self) -> Vec<PadId> {
        let inner = self.lock();
        let ready = |slot: &Slot| matches!(slot, Slot::Ready { .. });
        let mut pads: Vec<PadId> = inner
            .slots
            .iter()
            .filter(|(_, slot)| ready(slot))
            .map(|(&pad, _)| pad)
            .collect();
        pads.sort_by_key(|pad| pad.0);
        pads
    }

    /// Состояние для окна; `None`: геймпадов нет.
    pub fn status(&self) -> Option<&'static str> {
        let inner = self.lock();
        let any = |test: fn(&Slot) -> bool| inner.slots.values().any(test);
        if inner.slots.is_empty() {
            None
        } else if any(|s| matches!(s, Slot::Failed(Failure::NoDriver))) {
            Some("no_driver")
        } else if any(|s| matches!(s, Slot::Failed(Failure::Other))) {
            Some("error")
        } else if any(|s| matches!(s, Slot::Starting(_))) {
            Some("starting")
        } else {
            Some("active")
        }
    }
}

/// Подключает двойника в своём потоке: Windows готовит устройство до нескольких секунд.
pub fn start(
    bridge: &Arc<Bridge>,
    pad: PadId,
    token: u64,
    commands: Sender<Command>,
    events: Events,
) {
    let shared = bridge.clone();
    let spawned = thread::Builder::new()
        .name("padlite-vpad".into())
        .spawn(move || {
            match plug_in(|| shared.awaits(pad, token)) {
                Ok((target, notifications)) => {
                    let target = Plugged {
                        target,
                        failing: None,
                    };
                    if shared.install(pad, token, Box::new(target)) {
                        let (commands, events) = (commands.clone(), events.clone());
                        // поток закончится сам, когда двойника отключат
                        notifications.spawn_thread(move |_, n| {
                            let motors = [n.large_motor, n.small_motor];
                            if shared.ask_rumble(pad, token, motors)
                                && commands.send(Command::VirtualRumble).is_ok()
                            {
                                events.wake();
                            }
                        });
                    }
                }
                Err(error) => {
                    log!("Виртуальный Xbox-геймпад не подключён: {error}.");
                    let failure = match error {
                        Error::BusNotFound => Failure::NoDriver,
                        _ => Failure::Other,
                    };
                    shared.fail(pad, token, failure);
                }
            }
            if commands.send(Command::VirtualPad).is_ok() {
                events.wake();
            }
        });
    if spawned.is_err() {
        bridge.fail(pad, token, Failure::Other);
    }
}

fn plug_in(
    wanted: impl Fn() -> bool,
) -> Result<(XTarget, vigem_client::XRequestNotification), Error> {
    let mut target = XTarget::new(Client::connect()?, TargetId::XBOX360_WIRED);
    target.plugin()?;
    let limit = Instant::now() + READY_LIMIT;
    // готовность драйвер сообщает один раз; если сообщение пропущено, о ней говорит
    // номер, который Windows выдала геймпаду
    while let Err(error) = target.wait_ready() {
        if target.get_user_index().is_ok() {
            break;
        }
        if Instant::now() >= limit || !wanted() {
            return Err(error);
        }
        thread::sleep(READY_PAUSE);
    }
    let notifications = target.request_notification()?;
    Ok((target, notifications))
}

#[cfg(test)]
mod tests {
    use padlite_core::{parse_input, Bus};

    use super::*;

    type Log = Arc<Mutex<Vec<XGamepad>>>;

    struct Fake {
        log: Log,
        answer: Submit,
        unplugged: Arc<AtomicBool>,
    }

    impl Target for Fake {
        fn submit(&mut self, gamepad: &XGamepad) -> Submit {
            self.log.lock().unwrap().push(*gamepad);
            self.answer
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            self.unplugged.store(true, Ordering::Relaxed);
        }
    }

    fn fake(answer: Submit) -> (Box<Fake>, Log, Arc<AtomicBool>) {
        let log = Log::default();
        let unplugged = Arc::new(AtomicBool::new(false));
        let target = Fake {
            log: log.clone(),
            answer,
            unplugged: unplugged.clone(),
        };
        (Box::new(target), log, unplugged)
    }

    /// synthetic отчёт USB: стики в центре.
    fn usb(buttons: [u8; 3]) -> InputState {
        let mut r = [0u8; 64];
        r[0] = 0x01;
        r[1..5].fill(128);
        r[8..11].copy_from_slice(&buttons);
        parse_input(&r, Bus::Usb).unwrap()
    }

    fn pads(list: &[(u32, u32)]) -> Vec<(PadId, u32, Calibration)> {
        list.iter()
            .map(|&(pad, source)| (PadId(pad), source, Calibration::default()))
            .collect()
    }

    #[test]
    fn feeds_only_changes_from_the_active_connection() {
        let bridge = Bridge::default();
        assert_eq!(bridge.status(), None);
        let (start, _) = bridge.assign(pads(&[(1, 7)]), None, false);
        assert_eq!(bridge.status(), Some("starting"));
        let (target, log, _) = fake(Submit::Done);
        assert!(bridge.install(PadId(1), start[0].1, target));
        assert_eq!(bridge.status(), Some("active"));
        assert!(!bridge.report(7, &usb([0x28, 0, 0x01])));
        bridge.report(7, &usb([0x28, 0, 0x01]));
        // запасное соединение того же геймпада ввод не подаёт
        bridge.report(8, &usb([0x08, 0, 0]));
        {
            let log = log.lock().unwrap();
            assert_eq!(log.len(), 1);
            // крест это A, PS это Guide
            assert_eq!(log[0].buttons, 0x1400);
        }
        // кабель вынули: тот же двойник, другое соединение
        let (start, removed) = bridge.assign(pads(&[(1, 8)]), None, false);
        assert!(start.is_empty() && removed.is_empty());
        bridge.report(8, &usb([0x08, 0, 0]));
        assert_eq!(log.lock().unwrap().len(), 2);
    }

    #[test]
    fn unplugs_when_not_wanted_even_if_late() {
        let bridge = Bridge::default();
        let (start, _) = bridge.assign(pads(&[(1, 1), (2, 2)]), None, false);
        assert!(bridge.awaits(PadId(2), start[1].1));
        let (target, _, unplugged) = fake(Submit::Done);
        assert!(bridge.install(PadId(1), start[0].1, target));
        let (_, removed) = bridge.assign(Vec::new(), None, false);
        assert_eq!(removed, [PadId(1)]);
        // ждать второго больше незачем
        assert!(!bridge.awaits(PadId(2), start[1].1));
        assert!(unplugged.load(Ordering::Relaxed));
        // второй подключился, когда функцию уже выключили
        let (target, _, unplugged) = fake(Submit::Done);
        assert!(!bridge.install(PadId(2), start[1].1, target));
        assert!(unplugged.load(Ordering::Relaxed));
        assert_eq!(bridge.status(), None);
    }

    #[test]
    fn failure_waits_for_the_user() {
        let bridge = Bridge::default();
        let (start, _) = bridge.assign(pads(&[(1, 1)]), None, false);
        bridge.fail(PadId(1), start[0].1, Failure::NoDriver);
        assert_eq!(bridge.status(), Some("no_driver"));
        assert!(bridge.assign(pads(&[(1, 1)]), None, false).0.is_empty());
        assert_eq!(bridge.assign(pads(&[(1, 1)]), None, true).0.len(), 1);
        // ответ прежней попытки уже ничего не меняет
        bridge.fail(PadId(1), start[0].1, Failure::Other);
        assert_eq!(bridge.status(), Some("starting"));
    }

    #[test]
    fn lost_target_is_reported_once_and_busy_one_is_retried() {
        let bridge = Bridge::default();
        let (start, _) = bridge.assign(pads(&[(1, 1), (2, 2)]), None, false);
        let (slow, log, _) = fake(Submit::NotReady);
        let (lost, _, _) = fake(Submit::Lost);
        bridge.install(PadId(1), start[0].1, slow);
        bridge.install(PadId(2), start[1].1, lost);
        bridge.report(1, &usb([0x08, 0, 0]));
        bridge.report(1, &usb([0x08, 0, 0]));
        assert_eq!(log.lock().unwrap().len(), 2);
        assert!(bridge.report(2, &usb([0x08, 0, 0])));
        assert!(!bridge.report(2, &usb([0x08, 0, 0])));
        assert_eq!(bridge.ready(), [PadId(1)]);
        assert_eq!(bridge.status(), Some("error"));
    }

    #[test]
    fn busy_driver_is_not_a_lost_controller() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let busy = || Err(Error::WinError(ERROR_NO_MORE_ITEMS));
        let mut failing = None;
        // отчёты идут чаще, чем игра их забирает, хоть целый час
        for ms in [0, 10, 3_600_000] {
            assert_eq!(judge(busy(), &mut failing, at(ms)), Submit::NotReady);
        }
        assert_eq!(judge(Ok(()), &mut failing, at(0)), Submit::Done);
        // драйвер удалили во время игры
        let gone = || Err(Error::TargetNotReady);
        assert_eq!(judge(gone(), &mut failing, at(0)), Submit::NotReady);
        assert_eq!(judge(gone(), &mut failing, at(4_900)), Submit::NotReady);
        assert_eq!(judge(gone(), &mut failing, at(5_100)), Submit::Lost);
        // один успех начинает отсчёт заново
        assert_eq!(judge(Ok(()), &mut failing, at(5_200)), Submit::Done);
        assert_eq!(judge(gone(), &mut failing, at(9_000)), Submit::NotReady);
    }

    #[test]
    fn rumble_requests_are_merged() {
        let bridge = Bridge::default();
        let (start, _) = bridge.assign(pads(&[(1, 1)]), None, false);
        let token = start[0].1;
        assert!(!bridge.ask_rumble(PadId(1), token, [1, 1]));
        bridge.install(PadId(1), token, fake(Submit::Done).0);
        assert!(bridge.ask_rumble(PadId(1), token, [255, 0]));
        assert!(!bridge.ask_rumble(PadId(1), token, [0, 0]));
        assert_eq!(bridge.take_rumble(), HashMap::from([(PadId(1), [0, 0])]));
        assert!(bridge.ask_rumble(PadId(1), token, [9, 9]));
    }
}
