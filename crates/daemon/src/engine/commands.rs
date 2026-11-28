//! Обработка команд pipe, профили, автопереключение окон, выключение и публикация состояния.

use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;
use std::time::Instant;

use padlite_core::{
    write_allowed, Bus, Model, MouseMap, PadId, PadState, Profile, Request, RequestBody,
    ServerMessage, SettingField, Settings, PROTOCOL_VERSION,
};
use padlite_device::{bluetooth_disconnect, DeviceKey};

use crate::foreground::Foreground;
use crate::monitor::read_battery;
use crate::store;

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
        self.config.settings.merge(patch);
        self.config.active_profile = None;
        self.reconfigure(id, true)
    }

    fn clear_settings(&mut self, id: u64, fields: &[SettingField]) -> ServerMessage {
        self.config.settings.clear(fields);
        self.config.active_profile = None;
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
        } = changes;
        if low_battery_percent.is_some_and(|p| p > 100) {
            return failure(id, "bad_value", "порог заряда: от 0 до 100");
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
            } => self.configure(
                id,
                Changes {
                    full_bluetooth,
                    low_battery_percent,
                    mic_button,
                    autostart,
                    auto_switch,
                    mouse,
                },
            ),
            RequestBody::PowerOff { pad } => return self.start_power_off(id, PadId(pad), reply),
            // обрабатывается в `run`
            RequestBody::Shutdown => ok(id),
            RequestBody::SaveProfile { profile } => self.save_profile(id, profile),
            RequestBody::DeleteProfile { name } => self.delete_profile(id, &name),
            RequestBody::ActivateProfile { name } => self.activate_profile(id, name.as_deref()),
            RequestBody::ImportProfiles { profiles } => self.import_profiles(id, profiles),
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
                    model: match pad.active.model {
                        Model::DualSense => "dualsense",
                        Model::DualSenseEdge => "dualsense-edge",
                    }
                    .into(),
                    bus: match pad.active.bus {
                        Bus::Usb => "usb",
                        Bus::Bluetooth => "bt",
                    }
                    .into(),
                    full: pad.active.bus == Bus::Usb || source.is_some_and(|s| s.full_seen),
                    battery_percent: percent,
                    charging: status.into(),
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
        if let ServerMessage::State { pads, config, .. } = &state {
            self.tray.set_tip(tip(pads));
            self.tray.set_profiles(
                config.profiles.iter().map(|p| p.name.clone()).collect(),
                config.active_profile.clone(),
            );
        }
        self.published = Some(state);
    }
}
