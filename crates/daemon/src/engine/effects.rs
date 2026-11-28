//! Запись настроек, анимация подсветки, индикатор микрофона и управление вибрацией.

use std::time::{Duration, Instant};

use padlite_core::{
    mic_led, player_pattern, rumble_duration, write_allowed, Bus, LightbarReset, MicLed,
    OutputCommand, PadId, Rumble, RumbleMode, ServerMessage, TriggerEffect,
};
use padlite_device::{DeviceError, Mic};

use super::{failure, name, ok, rumble_command, Applied, Engine, Motor};

/// Стандартный глубокий синий PlayStation на физических LED DualSense (без зелёной примеси).
const DEFAULT_LIGHTBAR: [u8; 3] = [0, 0, 255];

impl Engine {
    /// Записывает всё, что ещё не записано: остановку моторов, настройки, индикатор.
    pub(super) fn sync(&mut self) {
        self.flush_stops();
        for (_, id) in self.writable_active() {
            if self.sources.get(&id).is_some_and(|s| s.dirty && !s.failed) {
                // ошибка уже обработана в `send`
                let _ = self.apply_settings(id);
            }
            self.sync_led(id);
        }
    }

    /// Записывает действующие настройки и выключает то, что из них убрано.
    pub(super) fn apply_settings(&mut self, id: u32) -> Result<(), DeviceError> {
        let Some(source) = self.sources.get(&id) else {
            return Ok(());
        };
        let (pad, bus, ready) = (source.pad, source.device.bus, source.lightbar_ready);
        let settings = self.effective.clone();
        let before = self.applied.get(&pad).copied().unwrap_or_default();
        let after = Applied::by(&settings);
        // после неудачной записи состояние неизвестно: помнить и старое, и новое
        self.applied.insert(pad, before.or(after));
        let release = before.light && !after.light;
        if release {
            // отдельным отчётом до остального: освобождение может задеть другие огни
            self.send(
                id,
                &OutputCommand {
                    lightbar_reset: Some(LightbarReset::ReleaseLeds),
                    ..Default::default()
                },
            )?;
        }
        let color = settings
            .light
            .as_ref()
            .map(|light| light.effect().color_at(self.animation_start.elapsed()));
        // На Windows после ReleaseLeds консоль не присылает цвет сама, поэтому
        // при сбросе возвращаем стандартный синий [0, 0, 255] (настройка остаётся None).
        let lightbar = color.or(release.then_some(DEFAULT_LIGHTBAR));
        let off = |was: bool| was.then_some(TriggerEffect::Off);
        let command = OutputCommand {
            lightbar,
            player_leds: settings
                .player_leds
                .and_then(player_pattern)
                .or(before.leds.then_some(0)),
            left_trigger: settings.left_trigger.or(off(before.left)),
            right_trigger: settings.right_trigger.or(off(before.right)),
            ..Default::default()
        };
        // по Bluetooth подсветку перед первым цветом (или после ReleaseLeds) нужно освободить
        if lightbar.is_some() && bus == Bus::Bluetooth && (!ready || release) {
            self.send(
                id,
                &OutputCommand {
                    lightbar_reset: Some(LightbarReset::Setup),
                    ..Default::default()
                },
            )?;
        }
        // нечего записывать: геймпад не трогается
        if command != OutputCommand::default() {
            self.send(id, &command)?;
        }
        self.applied.insert(pad, after);
        if let Some(source) = self.sources.get_mut(&id) {
            source.dirty = false;
            source.color = lightbar;
            source.lightbar_ready = lightbar.is_some() || (ready && !release);
        }
        Ok(())
    }

    pub(super) fn animating(&self) -> bool {
        let animated = self.effective.light.as_ref();
        animated.is_some_and(|light| light.effect().is_animated())
            && self.active.values().any(|id| {
                self.sources
                    .get(id)
                    .is_some_and(|s| self.writable(s) && !s.failed && !s.dirty)
            })
    }

    pub(super) fn frame(&mut self, now: Instant) {
        let Some(light) = &self.effective.light else {
            return;
        };
        let color = light
            .effect()
            .color_at(now.saturating_duration_since(self.animation_start));
        for (_, id) in self.writable_active() {
            let Some(source) = self.sources.get(&id) else {
                continue;
            };
            if source.failed || source.dirty || source.color == Some(color) {
                continue;
            }
            let command = OutputCommand {
                lightbar: Some(color),
                ..Default::default()
            };
            if self.send(id, &command).is_ok() {
                if let Some(source) = self.sources.get_mut(&id) {
                    source.color = Some(color);
                }
            }
        }
    }

    pub(super) fn sync_led(&mut self, id: u32) {
        let (Some(_), Some(muted)) = (&self.mic, self.mic_state) else {
            return;
        };
        let led = mic_led(muted);
        let Some(source) = self.sources.get(&id) else {
            return;
        };
        if source.failed || source.mic_sent == Some(led) {
            return;
        }
        // ошибка уже обработана в `send`
        let _ = self.write_led(id, led);
    }

    fn write_led(&mut self, id: u32, led: MicLed) -> Result<(), DeviceError> {
        self.send(
            id,
            &OutputCommand {
                mic_led: Some(led),
                ..Default::default()
            },
        )?;
        if let Some(source) = self.sources.get_mut(&id) {
            source.mic_sent = Some(led);
            source.lit = led != MicLed::Off;
        }
        Ok(())
    }

    pub(super) fn set_mic(&mut self, on: bool) {
        if on == self.mic.is_some() {
            return;
        }
        if on {
            match Mic::start(self.events.clone()) {
                Ok(mic) => self.mic = Some(mic),
                Err(error) => log!("Слежение за микрофоном не запущено: {error}."),
            }
        } else {
            self.mic = None;
            self.mic_state = None;
            self.darken_leds();
        }
        self.changed = true;
    }

    /// Гасит индикаторы микрофона, зажжённые daemon.
    fn darken_leds(&mut self) {
        let lit: Vec<u32> = self
            .sources
            .iter()
            .filter(|(_, s)| s.lit)
            .map(|(&id, _)| id)
            .collect();
        for id in lit {
            if let Err(error) = self.write_led(id, MicLed::Off) {
                log!("Индикатор микрофона погасить не удалось: {error}.");
            }
        }
        // после повторного включения индикатор записывается заново
        self.sources.values_mut().for_each(|s| s.mic_sent = None);
    }

    /// Останавливает всё, что вибрирует.
    pub(super) fn stop_rumble(&mut self) {
        self.rumble
            .values_mut()
            .for_each(|motor| motor.until = None);
        self.stop_now();
    }

    /// Отправляет все нужные остановки, в том числе туда, откуда нет отчётов.
    pub(super) fn stop_now(&mut self) {
        self.flush_stops();
        self.stop_unread();
    }

    /// Отправляет остановку тем, кому она нужна и доступна. Неудавшаяся остаётся
    /// до повтора или возвращения геймпада.
    pub(super) fn flush_stops(&mut self) {
        for (pad, id) in self.writable_active() {
            let Some(Motor {
                until: None, mode, ..
            }) = self.rumble.get(&pad)
            else {
                continue;
            };
            let command = rumble_command(Rumble::default(), *mode);
            if self.send(id, &command).is_ok() {
                self.rumble.remove(&pad);
            }
        }
    }

    /// Остановка тому же интерфейсу через новый дескриптор, когда читаемого
    /// соединения нет (ошибка чтения).
    fn stop_unread(&mut self) {
        let readable: Vec<PadId> = self
            .writable_active()
            .into_iter()
            .map(|(pad, _)| pad)
            .collect();
        let full = self.config.full_bluetooth;
        let hid = &self.hid;
        self.rumble.retain(|pad, motor| {
            if motor.until.is_some()
                || readable.contains(pad)
                || !write_allowed(motor.device.bus, full, false)
            {
                return true;
            }
            let command = rumble_command(Rumble::default(), motor.mode);
            let sent = hid
                .writer(&motor.device)
                .and_then(|mut writer| writer.send(&command));
            if let Err(error) = &sent {
                log!(
                    "{}: моторы остановить не удалось: {error}.",
                    name(&motor.device)
                );
            }
            sent.is_err()
        });
    }

    fn mode(&self, pad: PadId) -> RumbleMode {
        self.rumble_modes.get(&pad).copied().unwrap_or_default()
    }

    /// Если `target` задан, вибрирует только указанный геймпад; иначе все доступные.
    pub(super) fn rumble(
        &mut self,
        id: u64,
        left: u8,
        right: u8,
        ms: u32,
        target: Option<u32>,
    ) -> ServerMessage {
        let mut targets = self.writable_active();
        if let Some(pad_id) = target {
            targets.retain(|(pad, _)| pad.0 == pad_id);
        }
        if targets.is_empty() {
            return failure(
                id,
                "no_pad",
                "нет геймпада, в который можно писать (по Bluetooth нужен полный режим)",
            );
        }
        // сначала все запросы версии прошивки: они долгие, срок отсчитывается позже
        for &(pad, source) in &targets {
            if self.rumble_modes.contains_key(&pad) {
                continue;
            }
            self.stop_rumble();
            let Some(device) = self.sources.get(&source).map(|s| s.device.clone()) else {
                continue;
            };
            let (mode, error) = self.hid.rumble_mode(&device);
            if let Some(error) = error {
                log!("Версия прошивки не прочитана: {error}. Вибрация в режиме v2.");
            }
            self.rumble_modes.insert(pad, mode);
        }
        let time = rumble_duration(Duration::from_millis(ms.into()));
        let stop = time.is_zero() || (left == 0 && right == 0);
        let motors = if stop {
            Rumble::default()
        } else {
            Rumble { left, right }
        };
        let mut failed = None;
        for (pad, source) in targets {
            let Some(device) = self.sources.get(&source).map(|s| s.device.clone()) else {
                continue;
            };
            let mode = self.mode(pad);
            let command = rumble_command(motors.clone(), mode);
            let until = Instant::now() + time;
            let motor = |until| Motor {
                until,
                device,
                mode,
            };
            match self.send(source, &command) {
                Ok(()) if stop => {
                    self.rumble.remove(&pad);
                }
                Ok(()) => {
                    self.rumble.insert(pad, motor(Some(until)));
                }
                Err(error) => {
                    // состояние моторов неизвестно: остановить при первой возможности
                    self.rumble.insert(pad, motor(None));
                    failed = Some(error);
                }
            }
        }
        match failed {
            Some(error) => failure(id, "write_failed", error.to_string()),
            None => ok(id),
        }
    }
}
