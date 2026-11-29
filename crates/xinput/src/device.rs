//! Поток устройства: поиск и чтение DualSense, запись вибрации. Всё по событиям;
//! таймер есть, только пока есть что повторять или крутятся моторы.
//!
//! По Bluetooth нет feature-запросов, а пишется только после того, как полный режим
//! уже включил кто-то другой (`write_allowed`).

use std::collections::BTreeMap;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Mutex, MutexGuard, PoisonError, TryLockError};
use std::thread;
use std::time::{Duration, Instant};

use padlite_core::{
    parse_input_for, write_allowed, Bus, Change, Connection, OutputCommand, PadId, Registry,
    Rumble, RumbleMode,
};
use padlite_device::{
    channel, Device, DeviceError, Event, Events, Hid, Incoming, Problem, Retries, Watcher, Writer,
};

use crate::ffi::Vibration;
use crate::shared::{lock, Link, SCANNED};
use crate::system;

/// Сколько ждать MAC по USB: без него USB и Bluetooth одного геймпада не склеить.
const MAC_WAIT: Duration = Duration::from_millis(300);

/// Открытый на запись геймпад. Общий с выгрузкой процесса.
struct Motor {
    source: u32,
    writer: Writer,
    mode: RumbleMode,
    /// Последняя команда включала моторы.
    on: bool,
}

static MOTORS: Mutex<Vec<Motor>> = Mutex::new(Vec::new());

fn motors() -> MutexGuard<'static, Vec<Motor>> {
    MOTORS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn command(rumble: Rumble, mode: RumbleMode) -> OutputCommand {
    OutputCommand {
        rumble: Some(rumble),
        rumble_mode: mode,
        ..Default::default()
    }
}

/// Останавливает включённые моторы, не дожидаясь занятого замка: годится для
/// выгрузки процесса, где другие потоки уже завершены.
pub fn stop_motors() {
    let mut motors = match MOTORS.try_lock() {
        Ok(motors) => motors,
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(TryLockError::WouldBlock) => return,
    };
    for motor in motors.iter_mut().filter(|m| m.on) {
        // сообщить об ошибке уже некому
        let _ = motor.writer.send(&command(Rumble::default(), motor.mode));
        motor.on = false;
    }
}

struct Source {
    device: Device,
    /// Что записано в геймпад; `None`, если после ошибки неизвестно.
    written: Option<Rumble>,
    /// Способ вибрации уже выясняется.
    asked: bool,
    /// Запись не удалась: ждёт повтора по расписанию.
    failed: bool,
}

struct Worker {
    hid: Hid,
    events: Events,
    retries: Retries,
    registry: Registry,
    sources: BTreeMap<u32, Source>,
    last_source: u32,
}

/// Снимает ожидание первого поиска и отдаёт номера системной XInput, если поток
/// закончился, в том числе паникой.
struct Finished;

impl Drop for Finished {
    fn drop(&mut self) {
        stop_motors();
        let mut shared = lock();
        shared.slots.clear();
        shared.events = None;
        shared.scanned = true;
        SCANNED.notify_all();
    }
}

pub fn run() {
    let _finished = Finished;
    // загрузка системной XInput здесь, чтобы игра не ждала её сама
    system::get();
    let (events, incoming) = channel();
    // подписка до первого перечисления, чтобы не пропустить подключение
    let Ok(_watcher) = Watcher::new(events.clone()) else {
        return;
    };
    let Ok(hid) = Hid::new() else {
        return;
    };
    lock().events = Some(events.clone());
    let mut worker = Worker {
        hid,
        events,
        retries: Retries::default(),
        registry: Registry::default(),
        sources: BTreeMap::new(),
        last_source: 0,
    };
    worker.rescan();
    lock().scanned = true;
    SCANNED.notify_all();
    worker.serve(&incoming);
}

impl Worker {
    fn serve(&mut self, incoming: &Incoming) {
        loop {
            self.sync();
            let idle = lock().idle_at();
            let wait = [self.retries.next(), idle]
                .into_iter()
                .flatten()
                .min()
                .map(|at| at.saturating_duration_since(Instant::now()));
            match incoming.recv(wait) {
                Ok(Event::Arrived) => self.rescan(),
                Ok(Event::Removed(key)) => {
                    let gone: Vec<u32> = self
                        .sources
                        .iter()
                        .filter(|(_, s)| s.device.key() == key)
                        .map(|(&id, _)| id)
                        .collect();
                    for id in gone {
                        self.close(id);
                    }
                    self.retries.forget(&Problem::Device(key.clone()));
                    self.retries.forget(&Problem::Write(key));
                }
                Ok(Event::Closed { source, .. }) => self.failed_read(source),
                // отчёты разбираются в потоке чтения; `Wake` только будит
                Ok(_) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            // проверка и после событий: частые события не должны откладывать повтор
            if self.retries.next().is_some_and(|at| at <= Instant::now()) {
                self.rescan();
            }
        }
    }

    /// Открывает всё новое. Уже открытые соединения не трогает. Заодно разрешает
    /// повторить неудавшиеся записи.
    fn rescan(&mut self) {
        self.retries.consume(Instant::now());
        self.sources.values_mut().for_each(|s| s.failed = false);
        let Ok(scan) = self.hid.scan() else {
            self.retries.fail(Problem::Scan, Instant::now());
            return;
        };
        self.retries.forget(&Problem::Scan);
        if scan.unknown_bus == 0 {
            self.retries.forget(&Problem::UnknownBus);
        } else {
            self.retries.fail(Problem::UnknownBus, Instant::now());
        }
        let keys: Vec<_> = scan.devices.iter().map(Device::key).collect();
        self.retries.keep_devices(&keys);
        for (device, key) in scan.devices.into_iter().zip(keys) {
            if !self.sources.values().any(|s| s.device.key() == key) {
                self.open(device);
            }
        }
    }

    /// Занят другой программой или ещё не готов: повтор по расписанию.
    fn open(&mut self, device: Device) {
        self.last_source += 1;
        let id = self.last_source;
        let model = device.model;
        let bus = device.bus;
        let problem = Problem::Device(device.key());
        let opened = self.hid.open(&device).and_then(|reader| {
            // по Bluetooth берётся из серийной строки, без запроса к устройству
            let until = Instant::now() + MAC_WAIT;
            let mac = self.hid.mac_until(&device, Some(until)).unwrap_or(None);
            lock().links.insert(id, Link::new(bus));
            let events = self.events.clone();
            reader.spawn_filtered(id, self.events.clone(), move |_, data| {
                if let Ok(state) = parse_input_for(model, data, bus) {
                    let waker = {
                        let mut shared = lock();
                        let changed = shared.report(id, &state);
                        changed.then(|| shared.waker()).flatten()
                    };
                    if waker.is_some() {
                        // если получателя нет, будить некого
                        events.wake();
                    }
                }
                // состояние уже сохранено: поток устройства из-за отчётов не просыпается
                false
            })?;
            Ok(mac)
        });
        let Ok(mac) = opened else {
            lock().links.remove(&id);
            self.retries.fail(problem, Instant::now());
            return;
        };
        // счётчик неудач не сбрасывается: чтение может сразу оборваться
        self.retries.pause(&problem);
        let change = self.registry.add(Connection {
            key: id.to_string(),
            model: device.model,
            bus,
            mac,
        });
        self.sources.insert(
            id,
            Source {
                device,
                written: Some(Rumble::default()),
                asked: false,
                failed: false,
            },
        );
        self.number(change);
    }

    fn failed_read(&mut self, id: u32) {
        let Some(key) = self.sources.get(&id).map(|s| s.device.key()) else {
            return;
        };
        // остановить моторы, пока соединение ещё известно
        if let Some(motor) = motors().iter_mut().find(|m| m.source == id && m.on) {
            // геймпада может уже не быть
            let _ = motor.writer.send(&command(Rumble::default(), motor.mode));
        }
        self.close(id);
        // события Windows может не быть: открываем снова по расписанию
        self.retries.fail(Problem::Device(key), Instant::now());
    }

    fn close(&mut self, id: u32) {
        if self.sources.remove(&id).is_none() {
            return;
        }
        motors().retain(|m| m.source != id);
        lock().links.remove(&id);
        let change = self.registry.remove(&id.to_string());
        self.number(change);
    }

    /// Номера XInput по порядку геймпадов.
    fn number(&mut self, change: Option<Change>) {
        let slots: Vec<(PadId, u32)> = self
            .registry
            .pads()
            .iter()
            .filter_map(|pad| Some((pad.id, pad.active.key.parse().ok()?)))
            .collect();
        let system = {
            let mut shared = lock();
            // вернувшийся геймпад не должен завибрировать от старой просьбы
            if let Some(Change::Disconnected(pad)) = change {
                shared.rumble.remove(&pad.0);
            }
            shared.renumber(slots)
        };
        // вызов системной XInput без замка: это ввод-вывод
        if let Some(set_state) = system::get().and_then(|s| s.set_state) {
            for index in system {
                let mut off = Vibration { left: 0, right: 0 };
                // SAFETY: указатель на свою структуру XINPUT_VIBRATION.
                unsafe { set_state(index, &mut off) };
            }
        }
    }

    /// Приводит моторы к тому, что просит игра. Пишет только при изменении.
    fn sync(&mut self) {
        let pads = self.registry.pads();
        let mut work = Vec::new();
        {
            let mut shared = lock();
            shared.woken = false;
            if shared.idle_at().is_some_and(|at| at <= Instant::now()) {
                shared.rumble.clear();
            }
            for pad in &pads {
                for connection in std::iter::once(&pad.active).chain(&pad.standby) {
                    let Ok(id) = connection.key.parse::<u32>() else {
                        continue;
                    };
                    let target = shared.motors(pad.id, id);
                    let Some(link) = shared.links.get_mut(&id) else {
                        continue;
                    };
                    let restarted = std::mem::take(&mut link.restarted);
                    let writable = link.reading && write_allowed(link.bus, false, link.full_seen);
                    work.push((id, target, link.reading, writable, restarted, link.mode));
                }
            }
        }
        for (id, target, reading, writable, restarted, mode) in work {
            let Some(source) = self.sources.get_mut(&id) else {
                continue;
            };
            if reading {
                // чтение идёт: прошлые неудачи открытия можно забыть
                self.retries.forget(&Problem::Device(source.device.key()));
            }
            if restarted {
                source.written = Some(Rumble::default());
                motors().retain(|m| m.source != id);
            }
            if !writable || source.failed || source.written.as_ref() == Some(&target) {
                continue;
            }
            let Some(mode) = mode else {
                // ответ придёт позже и разбудит поток
                if !std::mem::replace(&mut source.asked, true) {
                    ask_mode(id, source.device.clone(), self.events.clone());
                }
                continue;
            };
            let problem = Problem::Write(source.device.key());
            match write(&self.hid, id, &source.device, mode, &target) {
                Ok(()) => {
                    source.written = Some(target);
                    self.retries.forget(&problem);
                }
                Err(_) => {
                    source.written = None;
                    source.failed = true;
                    self.retries.fail(problem, Instant::now());
                }
            }
        }
    }
}

/// Выясняет способ вибрации. Запрос версии прошивки долгий, поэтому идёт в своём
/// потоке: остановка моторов и отключения его не ждут.
fn ask_mode(id: u32, device: Device, events: Events) {
    // без запроса: v2, как у Edge и как запасной способ (`Hid::rumble_mode`)
    if device.bus == Bus::Bluetooth {
        return set_mode(id, RumbleMode::V2, &events);
    }
    let answer = events.clone();
    let spawned = thread::Builder::new()
        .name("padlite-firmware".into())
        .spawn(move || {
            let mode = Hid::new().map_or(RumbleMode::V2, |hid| hid.rumble_mode(&device).0);
            set_mode(id, mode, &answer);
        });
    if spawned.is_err() {
        set_mode(id, RumbleMode::V2, &events);
    }
}

/// Запоминает способ вибрации и будит поток устройства. Соединения уже может не быть:
/// номера `id` не повторяются.
fn set_mode(id: u32, mode: RumbleMode, events: &Events) {
    if let Some(link) = lock().links.get_mut(&id) {
        link.mode = Some(mode);
    }
    // получатель мог уже завершиться
    events.wake();
}

fn write(
    hid: &Hid,
    id: u32,
    device: &Device,
    mode: RumbleMode,
    target: &Rumble,
) -> Result<(), DeviceError> {
    let mut motors = motors();
    // после неудачной отправки дескриптор не возвращается: так требует `Writer`
    let mut motor = match motors.iter().position(|m| m.source == id) {
        Some(at) => motors.swap_remove(at),
        None => Motor {
            source: id,
            writer: hid.writer(device)?,
            mode,
            on: false,
        },
    };
    motor.writer.send(&command(target.clone(), mode))?;
    motor.on = *target != Rumble::default();
    motors.push(motor);
    Ok(())
}
