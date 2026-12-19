//! Обработка команд pipe, профили, автопереключение окон, выключение и публикация состояния.

use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;
use std::time::Instant;

use padlite_core::{
    starter_profiles, write_allowed, Bus, Config, DsuSlotMeta, HapticsStatus, MouseMap, PadId,
    PadState, Profile, Request, RequestBody, ServerMessage, SettingField, Settings, DSU_MAX_SLOTS,
    PROTOCOL_VERSION,
};
use padlite_device::{bluetooth_disconnect, AudioHaptics, DeviceKey, HapticsTarget};

use crate::dsu::DsuSlotAssignment;
use crate::foreground::Foreground;
use crate::monitor::read_battery;
use crate::store;
use crate::udp::UdpListener;

use super::{
    battery_view, failure, ok, tip, Changes, Engine, PowerOff, HOLD_PS, POWER_OFF_WAIT,
    PROBLEM_LIMIT,
};

impl Engine {
    /// Следит за активным окном, только пока это нужно профилям.
    pub(super) fn sync_foreground(&mut self) {
        if !self.config.needs_foreground() {
            self.foreground = None;
            self.foreground_app = None;
        } else if self.foreground.is_none() {
            match Foreground::start(self.commands.clone(), self.events.clone()) {
                Ok(watcher) => self.foreground = Some(watcher),
                Err(error) => log!("Автопереключение профилей не работает: {error}."),
            }
        }
    }

    pub(super) fn foreground_changed(&mut self, app: Option<String>) {
        // сообщения остановленного слежения пропускаются
        if self.foreground.is_none() {
            return;
        }
        // окно с правами администратора могло уйти: отпускания теперь пройдут
        self.mouse.flush();
        self.foreground_app = app;
        if self.refresh_effective() {
            self.sources.values_mut().for_each(|s| s.dirty = true);
        }
    }

    /// Запускает или останавливает локальный UDP Telemetry API (Tier 2).
    pub(super) fn sync_udp(&mut self) {
        if !self.config.udp_enabled {
            self.udp = None;
            if self.udp_override.take().is_some() {
                self.sources.values_mut().for_each(|s| s.dirty = true);
            }
            return;
        }
        let port = self.config.udp_port;
        if self.udp.as_ref().is_some_and(|u| u.port() == port) {
            return;
        }
        self.udp = None;
        match UdpListener::start(port, self.commands.clone(), self.events.clone()) {
            Ok(listener) => self.udp = Some(listener),
            Err(error) => log!("UDP API на порту {port} не запустился: {error}."),
        }
    }

    /// Запускает или останавливает локальный сервер Cemuhook / DSU.
    pub(super) fn sync_dsu(&mut self) {
        if let Err(error) = self.dsu.configure(
            self.config.dsu_enabled,
            self.config.dsu_port,
            self.commands.clone(),
            self.events.clone(),
        ) {
            log!(
                "DSU-сервер на порту {} не запустился: {error}.",
                self.config.dsu_port
            );
        }
        self.sync_dsu_slots();
    }

    /// Передаёт в DSU-сервер список до 4 активных геймпадов с калибровкой и MAC.
    pub(super) fn sync_dsu_slots(&self) {
        let mut pads = self.registry.pads();
        pads.sort_by_key(|p| p.id.0);
        let mut assignments = Vec::new();
        for (idx, pad) in pads.into_iter().take(DSU_MAX_SLOTS).enumerate() {
            let Some(&source_id) = self.active.get(&pad.id) else {
                continue;
            };
            let Some(source) = self.sources.get(&source_id) else {
                continue;
            };
            let slot = idx as u8;
            let caps = source.device.model.capabilities();
            let full = source.device.bus == Bus::Usb || source.full_seen;
            assignments.push(DsuSlotAssignment {
                slot,
                pad: pad.id,
                source: source_id,
                meta: DsuSlotMeta {
                    slot,
                    connected: true,
                    has_gyro: caps.gyro && full,
                    bus: source.device.bus,
                    mac: DsuSlotMeta::mac_bytes(pad.active.mac, slot),
                    battery: read_battery(&source.battery),
                },
                calibration: source.calibration.clone().unwrap_or_default(),
                can_rumble: caps.rumble
                    && write_allowed(
                        source.device.bus,
                        self.config.full_bluetooth,
                        source.full_seen,
                    ),
            });
        }
        self.dsu.assign_slots(assignments);
    }

    /// Передаёт геймпадам запросы вибрации от DSU-клиентов (таймаут 5 с по спецификации).
    pub(super) fn dsu_rumble(&mut self) {
        for (pad, [left, right]) in self.dsu.take_rumble() {
            let _ = self.rumble(0, left, right, 5_000, Some(pad.0));
        }
    }

    /// Синхронизирует живой тюнинг стиков/гироскопа/Edge с `Mouse`, `SmartReload` и `live_tuning.json`.
    pub(super) fn sync_tuning(&mut self) {
        let passthrough = self.effective.native_passthrough == Some(true);
        let live_tuning = (!passthrough)
            .then_some(self.effective.tuning.as_ref())
            .flatten();
        self.store.save_live_tuning(live_tuning);
        if let Ok(mut guard) = self.smart_reload_cfg.lock() {
            *guard = if passthrough {
                None
            } else {
                self.effective.smart_reload.clone()
            };
        }
        if let Ok(mut guard) = self.edge_remap_cfg.lock() {
            *guard = live_tuning
                .map(|t| t.edge_remap.clone())
                .unwrap_or_default();
        }
        self.sync_mouse();
        self.sync_haptics();
        self.sync_virtual(false);
    }

    /// Синхронизирует движок Audio Haptics (WASAPI Loopback → USB 4-ch или BT `0x33`/`0x32`)
    /// с настройками и активными геймпадами.
    pub(super) fn sync_haptics(&mut self) {
        let cfg = self.effective.audio_haptics.clone().unwrap_or_default();
        let passthrough =
            self.effective.native_passthrough == Some(true) || self.virtual_status() == "active";
        let pads = self.registry.pads();
        let has_supported_pad = pads
            .iter()
            .any(|p| p.active.model.capabilities().audio_haptics);
        let usb_connected = pads
            .iter()
            .any(|p| p.active.model.capabilities().audio_haptics && p.active.bus == Bus::Usb);

        let mut bt_device = None;
        let mut bt_needs_full = false;
        if !usb_connected {
            for pad in &pads {
                if !pad.active.model.capabilities().audio_haptics
                    || pad.active.bus != Bus::Bluetooth
                {
                    continue;
                }
                let Some(&source_id) = self.active.get(&pad.id) else {
                    continue;
                };
                let Some(source) = self.sources.get(&source_id) else {
                    continue;
                };
                if write_allowed(Bus::Bluetooth, self.config.full_bluetooth, source.full_seen) {
                    bt_device = Some(source.device.clone());
                    break;
                } else {
                    bt_needs_full = true;
                }
            }
        }

        if !cfg.enabled {
            if self.haptics.take().is_some() {
                self.changed = true;
            }
            return;
        }

        if self.haptics.is_none() {
            match AudioHaptics::start(self.events.clone()) {
                Ok(engine) => self.haptics = Some(engine),
                Err(error) => {
                    log!("Audio Haptics не запустился: {error}.");
                    return;
                }
            }
        }
        if let Some(engine) = &self.haptics {
            engine.update(HapticsTarget {
                config: cfg,
                has_supported_pad,
                usb_connected,
                bt_device,
                bt_needs_full,
                passthrough,
            });
        }
    }

    pub(super) fn current_haptics_status(&self) -> HapticsStatus {
        let enabled = self
            .effective
            .audio_haptics
            .as_ref()
            .is_some_and(|c| c.enabled);
        if !enabled {
            return HapticsStatus::Off;
        }
        if let Some(engine) = &self.haptics {
            return engine.status();
        }
        HapticsStatus::Off
    }

    /// Переключает на следующий профиль по кругу (для DualSense Edge Fn/лепестков).
    pub(super) fn cycle_next_profile(&mut self) {
        if self.config.profiles.is_empty() {
            return;
        }
        let next_name = match self.config.active_profile.as_deref() {
            None => self.config.profiles[0].name.clone(),
            Some(cur) => {
                let idx = self
                    .config
                    .profiles
                    .iter()
                    .position(|p| p.name.eq_ignore_ascii_case(cur))
                    .map(|i| (i + 1) % self.config.profiles.len())
                    .unwrap_or(0);
                self.config.profiles[idx].name.clone()
            }
        };
        let _ = self.activate_profile(0, Some(&next_name));
    }

    /// Пересчитывает профиль активного окна и действующие настройки. `true`: они
    /// изменились и их надо записать в геймпады.
    pub(super) fn refresh_effective(&mut self) -> bool {
        let auto = self
            .foreground_app
            .as_deref()
            .filter(|_| self.config.auto_switch)
            .and_then(|app| self.config.profile_for_app(app))
            .map(String::from);
        if auto != self.auto_profile {
            self.auto_profile = auto;
            self.changed = true;
        }
        let effective = self.config.settings_for(self.auto_profile.as_deref());
        if effective == self.effective {
            return false;
        }
        if effective.light != self.effective.light {
            self.animation_start = Instant::now();
        }
        self.effective = effective;
        self.udp_override = None;
        self.smart_reload_until = None;
        self.sync_tuning();
        self.changed = true;
        true
    }

    fn apply(&mut self, id: u64, patch: &Settings) -> ServerMessage {
        if let Err(reason) = patch.validate() {
            return failure(id, "bad_value", reason);
        }
        if patch.light.is_some() {
            self.animation_start = Instant::now();
        }
        // Если был активен профиль, сохраняем все его остальные настройки в базе,
        // чтобы изменение одного параметра не сбрасывало остальную конфигурацию пресета.
        if self.config.active_profile.is_some() || self.auto_profile.is_some() {
            self.config.settings = self.effective.clone();
        }
        self.config.settings.merge(patch);
        self.config.active_profile = None;
        self.reconfigure(id, true)
    }

    fn clear_settings(&mut self, id: u64, fields: &[SettingField]) -> ServerMessage {
        if self.config.active_profile.is_some() || self.auto_profile.is_some() {
            self.config.settings = self.effective.clone();
        }
        self.config.settings.clear(fields);
        self.config.active_profile = None;
        self.reconfigure(id, true)
    }

    /// Полностью сбрасывает все настройки и профили к заводским значениям по умолчанию
    /// (восстанавливая 4 встроенных стартовых пресета и очищая эффекты на геймпаде).
    fn reset_all(&mut self, id: u64) -> ServerMessage {
        self.config = Config::default();
        self.store.seed_starter_profiles(&mut self.config);
        self.udp_override = None;
        self.smart_reload_until = None;
        self.auto_profile = None;
        self.set_mic(self.config.mic_button);
        self.sync_udp();
        self.sync_dsu();
        self.mouse.resume();
        self.sync_virtual(false);
        self.reconfigure(id, true)
    }

    fn save_profile(&mut self, id: u64, profile: Profile) -> ServerMessage {
        match self.config.save_profile(profile) {
            Ok(()) => self.reconfigure(id, false),
            Err(reason) => failure(id, "bad_value", reason),
        }
    }

    fn delete_profile(&mut self, id: u64, name: &str) -> ServerMessage {
        if self.config.delete_profile(name) {
            self.reconfigure(id, false)
        } else {
            failure(id, "bad_value", "такого профиля нет")
        }
    }

    fn rename_profile(&mut self, id: u64, old_name: &str, new_name: &str) -> ServerMessage {
        match self.config.rename_profile(old_name, new_name) {
            Ok(()) => self.reconfigure(id, false),
            Err(reason) => failure(id, "bad_value", reason),
        }
    }

    fn duplicate_profile(&mut self, id: u64, name: &str) -> ServerMessage {
        match self.config.duplicate_profile(name) {
            Ok(_) => self.reconfigure(id, false),
            Err(reason) => failure(id, "bad_value", reason),
        }
    }

    fn load_starter_profiles(&mut self, id: u64) -> ServerMessage {
        match self.config.import_profiles(starter_profiles()) {
            Ok(()) => self.reconfigure(id, false),
            Err(reason) => failure(id, "bad_value", reason),
        }
    }

    fn import_profiles(&mut self, id: u64, profiles: Vec<Profile>) -> ServerMessage {
        match self.config.import_profiles(profiles) {
            Ok(()) => self.reconfigure(id, false),
            Err(reason) => failure(id, "bad_value", reason),
        }
    }

    /// Повторный выбор того же профиля записывает его заново.
    pub(super) fn activate_profile(&mut self, id: u64, name: Option<&str>) -> ServerMessage {
        match self.config.activate_profile(name) {
            Ok(()) => self.reconfigure(id, true),
            Err(reason) => failure(id, "bad_value", reason),
        }
    }

    /// После изменения настроек или профилей: сохраняет файл и записывает в
    /// геймпады, если действующие настройки изменились или задан `rewrite`.
    fn reconfigure(&mut self, id: u64, rewrite: bool) -> ServerMessage {
        self.sync_foreground();
        let rewrite = self.refresh_effective() || rewrite;
        self.changed = true;
        let saved = self.store.save(&self.config);
        let mut failed = None;
        if rewrite {
            // и тем, в которые пока нельзя писать: получат позже
            self.sources.values_mut().for_each(|s| s.dirty = true);
            for (_, source) in self.writable_active() {
                if let Err(error) = self.apply_settings(source) {
                    failed = Some(error);
                }
            }
        }
        match (failed, saved) {
            (Some(error), _) => failure(id, "write_failed", error.to_string()),
            (None, Err(error)) => failure(id, "save_failed", error.to_string()),
            (None, Ok(())) => ok(id),
        }
    }

    fn configure(&mut self, id: u64, changes: Changes) -> ServerMessage {
        let Changes {
            full_bluetooth,
            low_battery_percent,
            mic_button,
            autostart,
            auto_switch,
            mouse,
            minimize_to_tray,
            udp_enabled,
            udp_port,
            dsu_enabled,
            dsu_port,
            virtual_pad,
            hide_pad,
        } = changes;
        if low_battery_percent.is_some_and(|p| p > 100) {
            return failure(id, "bad_value", "порог заряда: от 0 до 100");
        }
        if udp_port.is_some_and(|p| p < 1024) {
            return failure(id, "bad_value", "UDP-порт: от 1024 до 65535");
        }
        if dsu_port.is_some_and(|p| p < 1024) {
            return failure(id, "bad_value", "DSU-порт: от 1024 до 65535");
        }
        if let Some(Err(reason)) = mouse.as_ref().map(MouseMap::validate) {
            return failure(id, "bad_value", reason);
        }
        if let Some(on) = autostart {
            if let Err(error) = store::set_autostart(on) {
                return failure(id, "autostart_failed", error);
            }
        }
        self.changed = true;
        if let Some(percent) = low_battery_percent {
            self.config.low_battery_percent = percent;
        }
        if let Some(on) = mic_button {
            self.config.mic_button = on;
            self.set_mic(on);
        }
        if let Some(on) = minimize_to_tray {
            self.config.minimize_to_tray = on;
        }
        let udp_changed = udp_enabled.is_some() || udp_port.is_some();
        if let Some(on) = udp_enabled {
            self.config.udp_enabled = on;
        }
        if let Some(port) = udp_port {
            self.config.udp_port = port;
        }
        if udp_changed {
            self.sync_udp();
        }
        let dsu_changed = dsu_enabled.is_some() || dsu_port.is_some();
        if let Some(on) = dsu_enabled {
            self.config.dsu_enabled = on;
        }
        if let Some(port) = dsu_port {
            self.config.dsu_port = port;
        }
        if dsu_changed {
            self.sync_dsu();
        }
        if let Some(on) = virtual_pad {
            self.config.virtual_pad = on;
        }
        if let Some(on) = hide_pad {
            self.config.hide_pad = on;
        }
        if virtual_pad.is_some() || hide_pad.is_some() {
            // драйвер могли только что установить: пробуем снова
            self.sync_virtual(true);
        }
        if let Some(map) = mouse {
            self.config.mouse = map;
            // сохранение снимает паузу, даже если настройки не изменились
            self.mouse.resume();
            self.sync_mouse();
        }
        if let Some(on) = auto_switch {
            self.config.auto_switch = on;
            self.sync_foreground();
            if self.refresh_effective() {
                self.sources.values_mut().for_each(|s| s.dirty = true);
            }
        }
        let switched_on = full_bluetooth == Some(true) && !self.config.full_bluetooth;
        if let Some(on) = full_bluetooth {
            self.config.full_bluetooth = on;
        }
        if switched_on {
            self.sources.values_mut().for_each(|s| s.dirty = true);
            let bluetooth: Vec<u32> = self
                .sources
                .iter()
                .filter(|(_, s)| s.device.bus == Bus::Bluetooth && !s.full_seen)
                .map(|(&source, _)| source)
                .collect();
            for source in bluetooth {
                self.stop_rumble();
                self.calibrate(source);
            }
        }
        if full_bluetooth.is_some() {
            self.sync_haptics();
            self.sync_dsu_slots();
            self.sync_virtual(false);
        }
        match self.store.save(&self.config) {
            Ok(()) => ok(id),
            Err(error) => failure(id, "save_failed", error.to_string()),
        }
    }

    pub(super) fn request(&mut self, request: Request, reply: Sender<ServerMessage>) {
        let id = request.id;
        let response = match request.body {
            RequestBody::GetState => self.state(Some(id)),
            RequestBody::Subscribe { input } => {
                if input {
                    self.input_requested = Instant::now();
                    self.input_wanted.store(true, Ordering::Relaxed);
                }
                self.state(Some(id))
            }
            RequestBody::Apply { settings } => self.apply(id, &settings),
            RequestBody::ClearSettings { fields } => self.clear_settings(id, &fields),
            RequestBody::Rumble {
                left,
                right,
                ms,
                pad,
            } => self.rumble(id, left, right, ms, pad),
            RequestBody::Configure {
                full_bluetooth,
                low_battery_percent,
                mic_button,
                autostart,
                auto_switch,
                mouse,
                minimize_to_tray,
                udp_enabled,
                udp_port,
                dsu_enabled,
                dsu_port,
                virtual_pad,
                hide_pad,
            } => self.configure(
                id,
                Changes {
                    full_bluetooth,
                    low_battery_percent,
                    mic_button,
                    autostart,
                    auto_switch,
                    mouse,
                    minimize_to_tray,
                    udp_enabled,
                    udp_port,
                    dsu_enabled,
                    dsu_port,
                    virtual_pad,
                    hide_pad,
                },
            ),
            RequestBody::PowerOff { pad } => return self.start_power_off(id, PadId(pad), reply),
            // обрабатывается в `run`
            RequestBody::Shutdown => ok(id),
            RequestBody::SaveProfile { profile } => self.save_profile(id, profile),
            RequestBody::DeleteProfile { name } => self.delete_profile(id, &name),
            RequestBody::RenameProfile { old_name, new_name } => {
                self.rename_profile(id, &old_name, &new_name)
            }
            RequestBody::DuplicateProfile { name } => self.duplicate_profile(id, &name),
            RequestBody::LoadStarterProfiles => self.load_starter_profiles(id),
            RequestBody::ActivateProfile { name } => self.activate_profile(id, name.as_deref()),
            RequestBody::ImportProfiles { profiles } => self.import_profiles(id, profiles),
            RequestBody::ResetAll => self.reset_all(id),
        };
        // клиент мог уже уйти
        let _ = reply.send(response);
    }

    /// Начинает выключение; ответ уходит, когда геймпад отключится или не получится.
    fn start_power_off(&mut self, id: u64, pad: PadId, reply: Sender<ServerMessage>) {
        let refuse = |code: &str, message: &str| {
            // клиент мог уже уйти
            let _ = reply.send(failure(id, code, message));
        };
        if self.power_off.is_some() {
            return refuse("busy", "уже выключается другой геймпад");
        }
        let found = self.registry.pads().into_iter().find(|p| p.id == pad);
        let source = self.active.get(&pad).copied();
        let (Some(found), Some(source)) = (found, source) else {
            return refuse("no_pad", "геймпад с таким номером не подключён");
        };
        let Some(device) = self.sources.get(&source).map(|s| s.device.clone()) else {
            return refuse("no_pad", "геймпад с таким номером не подключён");
        };
        if device.bus == Bus::Usb {
            return refuse(
                "power_off_usb",
                "по USB выключить геймпад нельзя: отключите кабель",
            );
        }
        self.stop_rumble();
        // feature 0x08 переводит геймпад в полный режим: только если запись разрешена
        let feature = self
            .sources
            .get(&source)
            .is_some_and(|s| write_allowed(device.bus, self.config.full_bluetooth, s.full_seen));
        if feature {
            if let Err(error) = self.hid.bt_power_off(&device) {
                log!("Команда выключения не отправлена: {error}.");
            }
        }
        self.power_off = Some(PowerOff {
            key: device.key(),
            mac: found.active.mac,
            id,
            reply,
            deadline: Instant::now() + POWER_OFF_WAIT,
            disconnecting: false,
        });
        if !feature {
            // ждать нечего: сразу средства Windows, режим они не меняют
            self.power_off_expired();
        }
    }

    pub(super) fn confirm_power_off(&mut self, key: &DeviceKey) {
        if let Some(pending) = self.power_off.take_if(|p| p.key == *key) {
            let _ = pending.reply.send(ok(pending.id));
        }
    }

    /// Геймпад не отключился: следующий способ или честная ошибка.
    pub(super) fn power_off_expired(&mut self) {
        let Some(mut pending) = self.power_off.take() else {
            return;
        };
        let reason = match pending.mac {
            _ if pending.disconnecting => "геймпад не отключился".to_string(),
            None => "адрес геймпада неизвестен".to_string(),
            Some(mac) => match bluetooth_disconnect(mac) {
                Ok(()) => {
                    pending.disconnecting = true;
                    pending.deadline = Instant::now() + POWER_OFF_WAIT;
                    self.power_off = Some(pending);
                    return;
                }
                Err(error) => error.to_string(),
            },
        };
        let message = format!("Выключить не удалось: {reason}. {HOLD_PS}");
        let _ = pending
            .reply
            .send(failure(pending.id, "power_off_failed", message));
    }

    pub(super) fn state(&self, id: Option<u64>) -> ServerMessage {
        let pads = self
            .registry
            .pads()
            .into_iter()
            .map(|pad| {
                let source = self.active.get(&pad.id).and_then(|s| self.sources.get(s));
                let battery = source.and_then(|s| read_battery(&s.battery));
                let (percent, status) = battery_view(battery.as_ref());
                PadState {
                    id: pad.id.0,
                    model: pad.active.model.slug().into(),
                    bus: match pad.active.bus {
                        Bus::Usb => "usb",
                        Bus::Bluetooth => "bt",
                    }
                    .into(),
                    full: pad.active.bus == Bus::Usb || source.is_some_and(|s| s.full_seen),
                    battery_percent: percent,
                    charging: status.into(),
                    verified: pad.active.model.is_verified(),
                    capabilities: pad.active.model.capabilities(),
                }
            })
            .collect();
        ServerMessage::State {
            v: PROTOCOL_VERSION,
            id,
            pads,
            config: self.config.clone(),
            autostart: store::autostart_enabled(),
            mic_muted: self.mic_state.flatten(),
            auto_profile: self.auto_profile.clone(),
            problems: self.problem_lines(),
            mouse_paused: self.mouse.paused(),
            haptics_status: self.current_haptics_status().as_str().into(),
            virtual_status: self.virtual_status().into(),
            hide_status: self.hide_status().into(),
        }
    }

    /// Без повторов: у двух геймпадов тексты могут совпадать.
    fn problem_lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        for failure in &self.problems {
            if lines.len() < PROBLEM_LIMIT && !lines.contains(&failure.text) {
                lines.push(failure.text.clone());
            }
        }
        lines
    }

    /// Уведомления о заряде, подписчики, меню профилей и подсказка значка.
    pub(super) fn update(&mut self) {
        for (&pad, id) in &self.active {
            let battery = self.sources.get(id).and_then(|s| read_battery(&s.battery));
            if let Some(battery) = battery {
                if self
                    .low_battery
                    .update(pad, &battery, self.config.low_battery_percent)
                {
                    self.tray.notify(format!(
                        "Геймпад #{}: низкий заряд, {}%.",
                        pad.0,
                        battery.percent.unwrap_or(0)
                    ));
                }
            }
        }
        let state = self.state(None);
        if self.published.as_ref() == Some(&state) {
            return;
        }
        if let Some(pipe) = &self.pipe {
            pipe.publish(&state);
        }
        if let ServerMessage::State {
            pads,
            config,
            auto_profile,
            ..
        } = &state
        {
            let active_name = auto_profile.as_deref().or(config.active_profile.as_deref());
            self.tray.set_tip(tip(pads, active_name));
            self.tray.set_profiles(
                config.profiles.iter().map(|p| p.name.clone()).collect(),
                config.active_profile.clone(),
            );
        }
        self.published = Some(state);
    }
}
