//! Обнаружение, чтение, калибровка, запись и отслеживание ошибок устройств.

use std::sync::atomic::Ordering;
use std::time::Instant;

use padlite_core::{
    parse_input_for, write_allowed, Bus, Calibration, Connection, EdgeButtonAction, InputView,
    MicButton, OutputCommand, PadId, ReportKind, ServerMessage, Throttle, PROTOCOL_VERSION,
};
use padlite_device::{Device, DeviceError, Problem};

use crate::monitor::{read_battery, Monitor, SharedBattery, SharedHz, INPUT_INTERVAL};
use crate::mouse::Feed;

use super::{name, Command, Engine, Failure, Operation, Source, INPUT_GRACE};

impl Engine {
    /// Открывает всё новое. Уже открытые соединения не трогает.
    pub(super) fn rescan(&mut self) {
        self.retries.consume(Instant::now());
        let scan = match self.hid.scan() {
            Ok(scan) => scan,
            Err(error) => {
                if self.retries.fail(Problem::Scan, Instant::now()) {
                    log!("Не удалось получить список устройств: {error}. Буду повторять.");
                }
                return;
            }
        };
        self.retries.forget(&Problem::Scan);
        if scan.unknown_bus == 0 {
            self.retries.forget(&Problem::UnknownBus);
        } else if self.retries.fail(Problem::UnknownBus, Instant::now()) {
            log!("Есть устройства с неизвестным типом подключения. Буду проверять снова.");
        }
        let keys: Vec<_> = scan.devices.iter().map(Device::key).collect();
        self.retries.keep_devices(&keys);
        self.clear_problems(|failure| !keys.contains(&failure.key));
        for (device, key) in scan.devices.into_iter().zip(keys) {
            if self.virtual_ds5.is_ignored_device(&device) {
                continue;
            }
            if !self.sources.values().any(|s| s.device.key() == key) {
                self.open(device);
            }
        }
    }

    pub(super) fn open(&mut self, device: Device) {
        // запросы к новому устройству могут занять секунды: моторы не должны ждать
        self.stop_rumble();
        let id = self.last_source + 1;
        let battery = SharedBattery::default();
        let hz = SharedHz::default();
        let bus = device.bus;
        let model = device.model;
        let mut monitor = Monitor::new(bus, battery.clone(), hz.clone(), self.input_wanted.clone());
        let feed = Feed::new(self.mouse.clone(), id, bus);
        let smart_cfg = self.smart_reload_cfg.clone();
        let edge_cfg = self.edge_remap_cfg.clone();
        let smart_cmd = self.commands.clone();
        let smart_wake = self.events.clone();
        let virtual_ds5 = self.virtual_ds5.clone();
        let dsu = self.dsu.clone();
        let mut smart_was_down = false;
        let mut edge_was_down = [false; 4];
        let opened = self.hid.open(&device).and_then(|reader| {
            let mac = self.hid.mac(&device).unwrap_or_else(|error| {
                log!("{}: идентификатор не прочитан: {error}.", name(&device));
                None
            });
            // Парсим отчёт ровно один раз в потоке чтения (для мыши, Smart Reload, Edge и монитора).
            reader.spawn_filtered(id, self.events.clone(), move |at, data| {
                if bus == Bus::Bluetooth && model.is_dualsense_family() {
                    virtual_ds5.push_bt_report(id, data);
                }
                let Ok(state) = parse_input_for(model, data, bus) else {
                    return false;
                };
                if let Ok(guard) = smart_cfg.try_lock() {
                    if let Some(cfg) = guard.as_ref().filter(|c| c.enabled) {
                        let down = cfg.is_pressed(&state);
                        if down && !smart_was_down && smart_cmd.send(Command::SmartReload).is_ok() {
                            smart_wake.wake();
                        }
                        smart_was_down = down;
                    } else {
                        smart_was_down = false;
                    }
                }
                if model.capabilities().extra_buttons {
                    if let Ok(guard) = edge_cfg.try_lock() {
                        for (idx, (down, action)) in guard.slots(&state).into_iter().enumerate() {
                            if down && !edge_was_down[idx] {
                                match action {
                                    EdgeButtonAction::NextProfile
                                        if smart_cmd.send(Command::NextProfile).is_ok() =>
                                    {
                                        smart_wake.wake();
                                    }
                                    EdgeButtonAction::Profile { name }
                                        if smart_cmd
                                            .send(Command::ActivateProfile(Some(name.clone())))
                                            .is_ok() =>
                                    {
                                        smart_wake.wake();
                                    }
                                    _ => {}
                                }
                            }
                            edge_was_down[idx] = down;
                        }
                    }
                }
                dsu.report(id, at, &state);
                feed.report_state(at, &state);
                monitor.keep_state(at, &state)
            })?;
            Ok(mac)
        });
        let problem = Problem::Device(device.key());
        let mac = match opened {
            Ok(mac) => mac,
            Err(error) => {
                let text = format!("{}: не удалось открыть: {error}", name(&device));
                if self.retries.fail(problem, Instant::now()) {
                    log!("{text}. Буду повторять.");
                }
                self.fail(&device, Operation::Open, &error, text);
                return;
            }
        };
        // счётчик неудач сохраняется до первого отчёта
        self.retries.pause(&problem);
        self.last_source = id;
        let model = device.model;
        self.sources.insert(
            id,
            Source {
                device,
                // настоящий номер назначает `registry_changed`
                pad: PadId(0),
                battery,
                hz,
                seen_battery: None,
                calibration: None,
                reading: false,
                full_seen: false,
                mic_button: MicButton::default(),
                writer: None,
                dirty: true,
                failed: false,
                wrote: false,
                lightbar_ready: false,
                color: None,
                mic_sent: None,
                lit: false,
            },
        );
        self.registry.add(Connection {
            key: id.to_string(),
            model,
            bus,
            mac,
        });
        self.registry_changed();
        self.adopt_motor(id);
        // по Bluetooth этот запрос переводит DualSense в полный режим
        if model.is_dualsense_family() && (bus == Bus::Usb || self.config.full_bluetooth) {
            self.calibrate(id);
        }
    }

    pub(super) fn close(&mut self, id: u32, error: Option<DeviceError>) {
        // повторные и устаревшие события об уже закрытом соединении игнорируются
        let Some(source) = self.sources.remove(&id) else {
            return;
        };
        if matches!(error, Some(DeviceError::Disconnected)) {
            let key = source.device.key();
            self.confirm_power_off(&key);
            self.clear_problems(|failure| failure.key == key);
        }
        let broken = error.is_some();
        // после ошибки чтения события Windows может не быть: открываем снова по расписанию
        if let Some(error) = error {
            let text = format!("{}: чтение прекращено: {error}", name(&source.device));
            log!("{text}.");
            self.fail(&source.device, Operation::Open, &error, text);
            self.retries
                .fail(Problem::Device(source.device.key()), Instant::now());
        }
        self.registry.remove(&id.to_string());
        self.registry_changed();
        if !broken {
            return;
        }
        // устройство могло остаться на месте и вибрировать: остановить сразу
        let key = source.device.key();
        let mut vibrating = false;
        for motor in self.rumble.values_mut() {
            if motor.device.key() == key {
                motor.until = None;
                vibrating = true;
            }
        }
        if vibrating {
            self.stop_now();
        }
    }

    /// Без MAC открытый заново интерфейс получает новый номер: неотправленная
    /// остановка моторов переходит к нему.
    fn adopt_motor(&mut self, id: u32) {
        let Some(source) = self.sources.get(&id) else {
            return;
        };
        let (pad, key) = (source.pad, source.device.key());
        let old = self
            .rumble
            .iter()
            .find(|(old, motor)| !self.active.contains_key(old) && motor.device.key() == key)
            .map(|(&old, _)| old);
        if let Some(motor) = old.and_then(|old| self.rumble.remove(&old)) {
            self.rumble.insert(pad, motor);
        }
    }

    /// Обновляет активные соединения. После переключения USB/Bluetooth настройки и
    /// индикатор записываются заново.
    pub(super) fn registry_changed(&mut self) {
        let before = std::mem::take(&mut self.active);
        for pad in self.registry.pads() {
            for connection in std::iter::once(&pad.active).chain(&pad.standby) {
                let source = connection.key.parse::<u32>().ok();
                if let Some(source) = source.and_then(|id| self.sources.get_mut(&id)) {
                    source.pad = pad.id;
                }
            }
            if let Ok(id) = pad.active.key.parse::<u32>() {
                self.active.insert(pad.id, id);
                if before.get(&pad.id) != Some(&id) {
                    if let Some(source) = self.sources.get_mut(&id) {
                        source.dirty = true;
                        source.mic_sent = None;
                        source.lightbar_ready = false;
                    }
                }
            }
        }
        self.changed = true;
        self.sync_mouse();
        self.sync_haptics();
        self.sync_virtual(false);
        self.sync_dsu_slots();
    }

    /// Мышью (и Gyro-to-Mouse / Edge-клавишами из Tuning) управляет активное соединение геймпада с наименьшим номером.
    pub(super) fn sync_mouse(&self) {
        let first = self.active.iter().min_by_key(|(pad, _)| pad.0);
        let first = first.map(|(_, &id)| id);
        let calibration = first
            .and_then(|id| self.sources.get(&id))
            .and_then(|source| source.calibration.clone())
            .unwrap_or_default();
        let active_tuning = self
            .effective
            .tuning
            .as_ref()
            .filter(|_| self.effective.native_passthrough != Some(true));
        let gyro_tuning = active_tuning.map(|t| t.gyro.clone()).unwrap_or_default();
        let edge_remap = active_tuning
            .map(|t| t.edge_remap.clone())
            .unwrap_or_default();
        self.mouse.assign_with_tuning(
            first,
            &self.config.mouse,
            &gyro_tuning,
            &edge_remap,
            calibration,
        );
    }

    /// Запоминает ошибку для окна. Отключение ошибкой не считается.
    pub(super) fn fail(
        &mut self,
        device: &Device,
        operation: Operation,
        error: &DeviceError,
        text: String,
    ) {
        if matches!(error, DeviceError::Disconnected) {
            return;
        }
        let key = device.key();
        let known = self
            .problems
            .iter_mut()
            .find(|f| f.key == key && f.operation == operation);
        match known {
            Some(failure) if failure.text == text => return,
            Some(failure) => failure.text = text,
            None => self.problems.push(Failure {
                key,
                operation,
                text,
            }),
        }
        self.changed = true;
    }

    pub(super) fn clear_problems(&mut self, gone: impl Fn(&Failure) -> bool) {
        let before = self.problems.len();
        self.problems.retain(|failure| !gone(failure));
        self.changed |= self.problems.len() != before;
    }

    pub(super) fn calibrate(&mut self, id: u32) {
        let Some(source) = self.sources.get_mut(&id) else {
            return;
        };
        if !source.device.model.is_dualsense_family() {
            return;
        }
        let bus = source.device.bus;
        let result = self.hid.calibration_report(&source.device);
        match result.map(|report| Calibration::from_feature(&report, bus)) {
            Ok(Ok(calibration)) => {
                source.calibration = Some(calibration);
                self.sync_mouse();
                self.sync_virtual(false);
                self.sync_dsu_slots();
            }
            Ok(Err(_)) => log!("Калибровка неверна, датчики по запасным коэффициентам."),
            Err(error) => log!("Калибровка не прочитана: {error}."),
        }
    }

    /// Отчёт, отобранный [`Monitor`].
    pub(super) fn report(&mut self, id: u32, at: Instant, data: &[u8]) {
        let Some(source) = self.sources.get_mut(&id) else {
            return;
        };
        let Ok(state) = parse_input_for(source.device.model, data, source.device.bus) else {
            return;
        };
        let first = !source.reading;
        if first {
            source.reading = true;
            self.changed = true;
            let key = source.device.key();
            self.retries.forget(&Problem::Device(key.clone()));
            self.clear_problems(|f| f.key == key && f.operation == Operation::Open);
        }
        let Some(source) = self.sources.get_mut(&id) else {
            return;
        };
        let active = self.active.get(&source.pad) == Some(&id);
        // состояние кнопки запоминается и у запасного соединения, чтобы переключение
        // на него не выглядело нажатием; действует только активное
        if source.mic_button.update(state.buttons.mic) && active {
            if let Some(mic) = &self.mic {
                mic.toggle();
            }
        }
        if self.follow_mode(id, state.kind, first) {
            self.stop_rumble();
            self.calibrate(id);
        }
        let Some(source) = self.sources.get_mut(&id) else {
            return;
        };
        let battery = read_battery(&source.battery);
        if source.seen_battery != battery {
            source.seen_battery = battery;
            self.changed = true;
        }
        if active && self.input_wanted.load(Ordering::Relaxed) {
            match &self.pipe {
                Some(pipe) if pipe.has_input_subscribers() => {
                    // кроме отчётов по расписанию сюда доходят и отчёты с изменениями
                    let ready = self
                        .input_throttle
                        .entry(source.pad)
                        .or_insert_with(|| Throttle::new(INPUT_INTERVAL))
                        .ready(at.saturating_duration_since(self.started));
                    if ready {
                        let calibration = source.calibration.clone().unwrap_or_default();
                        let measured = source.hz.load(Ordering::Relaxed);
                        pipe.publish(&ServerMessage::Input {
                            v: PROTOCOL_VERSION,
                            pad: source.pad.0,
                            input: InputView::new(&state, &calibration),
                            hz: (measured > 0).then_some(measured),
                        });
                    }
                }
                // подписчик появляется чуть позже ответа на его запрос
                _ if self.input_requested.elapsed() > INPUT_GRACE => {
                    self.input_wanted.store(false, Ordering::Relaxed);
                }
                _ => {}
            }
        }
    }

    /// Режим соединения следует ID приходящих отчётов; после каждой его смены всё
    /// записывается заново. `true`: пора читать калибровку.
    fn follow_mode(&mut self, id: u32, kind: ReportKind, first: bool) -> bool {
        let full_wanted = self.config.full_bluetooth;
        let Some(source) = self.sources.get_mut(&id) else {
            return false;
        };
        let full = match kind {
            ReportKind::BtFull => true,
            ReportKind::BtSimple => false,
            ReportKind::Usb => return false,
        };
        let switched = source.full_seen != full;
        if switched {
            source.full_seen = full;
            source.dirty = true;
            source.mic_sent = None;
            source.lightbar_ready = false;
            self.changed = true;
        }
        let need_cal = if full {
            switched && source.calibration.is_none()
        } else {
            // простые отчёты на активном соединении: записанного прежде в геймпаде нет
            if (switched || first) && self.active.get(&source.pad) == Some(&id) {
                self.applied.remove(&source.pad);
            }
            if switched {
                // Снова 0x01: геймпад включён заново. Эффектов прежней сессии в нём
                // нет, сбрасывать при выходе нечего.
                source.wrote = false;
                source.lit = false;
                source.writer = None;
            }
            // этот запрос и переводит геймпад в полный режим
            full_wanted && (switched || (first && source.calibration.is_none()))
        };
        if switched {
            self.sync_dsu_slots();
            self.sync_haptics();
            self.sync_virtual(false);
        }
        need_cal
    }

    pub(super) fn writable(&self, source: &Source) -> bool {
        source.reading
            && write_allowed(
                source.device.bus,
                self.config.full_bluetooth,
                source.full_seen,
            )
    }

    /// Активные соединения, в которые можно писать.
    pub(super) fn writable_active(&self) -> Vec<(PadId, u32)> {
        self.active
            .iter()
            .filter(|(_, id)| self.sources.get(id).is_some_and(|s| self.writable(s)))
            .map(|(&pad, &id)| (pad, id))
            .collect()
    }

    /// Пишет команду. После ошибки соединение ждёт повтора по расписанию, а всё
    /// нужное будет записано заново.
    pub(super) fn send(&mut self, id: u32, command: &OutputCommand) -> Result<(), DeviceError> {
        let Some(source) = self.sources.get_mut(&id) else {
            return Err(DeviceError::Disconnected);
        };
        let writer = match source.writer.take() {
            Some(writer) => Ok(writer),
            None => self.hid.writer(&source.device),
        };
        // после неудачной отправки дескриптор не возвращается: так требует `Writer`
        let result = writer.and_then(|mut writer| {
            writer.send(command)?;
            Ok(writer)
        });
        let key = source.device.key();
        let problem = Problem::Write(key.clone());
        match result {
            Ok(writer) => {
                source.writer = Some(writer);
                source.wrote = true;
                source.failed = false;
                self.retries.forget(&problem);
                self.clear_problems(|f| f.key == key && f.operation == Operation::Write);
                Ok(())
            }
            Err(error) => {
                source.failed = true;
                source.dirty = true;
                source.mic_sent = None;
                source.lightbar_ready = false;
                let text = format!("{}: запись не удалась: {error}", name(&source.device));
                if self.retries.fail(problem, Instant::now()) {
                    log!("{text}.");
                }
                let device = source.device.clone();
                self.fail(&device, Operation::Write, &error, text);
                Err(error)
            }
        }
    }
}
