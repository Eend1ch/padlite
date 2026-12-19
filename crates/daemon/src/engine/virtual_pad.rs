//! Функции с необязательными драйверами: Xbox-геймпад для всех игр и скрытие
//! настоящего (SPEC, «Волна 6»). Без включения в настройках к драйверам не обращаются.

use std::time::{Duration, Instant};

use padlite_core::{Calibration, Model, PadId};
use padlite_device::Device;

use crate::vpad::{self, MAX_PADS};

use super::Engine;

/// Игра просит вибрацию один раз и ждёт, что она продлится. Если игра завершилась, не
/// выключив моторы, они остановятся сами.
const RUMBLE_LIMIT: Duration = Duration::from_secs(30);

/// Скрытие настоящего геймпада: что просили в последний раз и чем закончилось.
#[derive(Default)]
pub struct Hiding {
    devices: Vec<String>,
    /// Код для окна; `None`: получилось.
    error: Option<&'static str>,
}

impl Engine {
    /// Нативный режим отдаёт геймпад игре напрямую: двойник и скрытие ей помешали бы.
    fn virtual_wanted(&self) -> bool {
        self.config.virtual_pad && self.effective.native_passthrough != Some(true)
    }

    /// Приводит двойников и скрытие к настройкам и подключённым геймпадам. `retry`:
    /// пользователь просит попробовать снова после неудачи.
    pub(super) fn sync_virtual(&mut self, retry: bool) {
        let mut pads: Vec<(PadId, u32, Calibration)> = Vec::new();
        if self.virtual_wanted() {
            pads = self
                .active
                .iter()
                .filter_map(|(&pad, &id)| {
                    let source = self.sources.get(&id)?;
                    // раскладка неизвестных геймпадов угадана: двойник мог бы врать
                    (source.device.model != Model::GenericHid).then(|| {
                        let calibration = source.calibration.clone().unwrap_or_default();
                        (pad, id, calibration)
                    })
                })
                .collect();
            pads.sort_by_key(|pad| pad.0 .0);
            pads.truncate(MAX_PADS);
        }
        let tuning = self
            .effective
            .tuning
            .as_ref()
            .filter(|_| self.virtual_wanted());
        let (start, removed) = self.virtual_pads.assign(pads, tuning, retry);
        for (pad, token) in start {
            vpad::start(
                &self.virtual_pads,
                pad,
                token,
                self.commands.clone(),
                self.events.clone(),
            );
        }
        // игра уже не остановит моторы через пропавшего двойника
        let mut vibrating = false;
        for pad in &removed {
            if let Some(motor) = self.rumble.get_mut(pad) {
                motor.until = None;
                vibrating = true;
            }
        }
        if vibrating {
            self.stop_now();
        }
        self.sync_hiding(retry);
        self.publish_virtual();
    }

    /// Прячет только те геймпады, чей двойник уже работает: иначе игра осталась бы
    /// совсем без геймпада.
    fn sync_hiding(&mut self, retry: bool) {
        let mut devices: Vec<Device> = Vec::new();
        if self.config.hide_pad && self.virtual_wanted() {
            let ready = self.virtual_pads.ready();
            devices = self
                .sources
                .values()
                .filter(|source| ready.contains(&source.pad))
                .map(|source| source.device.clone())
                .collect();
        }
        let mut names: Vec<String> = devices.iter().filter_map(Device::instance_id).collect();
        names.sort();
        names.dedup();
        let again = (retry && self.hiding.error.is_some())
            // в прошлый раз своё убрать не удалось
            || (names.is_empty() && self.hider.pending());
        if names == self.hiding.devices && !again {
            return;
        }
        self.hiding = Hiding {
            error: None,
            devices: names.clone(),
        };
        if names.is_empty() {
            self.show_pads();
            return;
        }
        if let Err(error) = self.hider.hide(&names) {
            log!("Геймпад не скрыт от игр: {error}.");
            // могла измениться только часть настроек
            self.show_pads();
            self.hiding.error = Some(error.code());
            return;
        }
        // если сам daemon больше не может открыть геймпад, скрывать нельзя
        let lost = devices.iter().any(|device| self.hid.denied(device));
        if lost {
            log!("HidHide закрыл геймпад и для PadLite: скрытие отменено.");
            self.show_pads();
            self.hiding.error = Some("denied");
        }
    }

    /// Убирает из HidHide своё, в том числе оставшееся после сбоя.
    pub(super) fn show_pads(&mut self) {
        self.hiding.error = match self.hider.release() {
            Ok(()) => None,
            Err(error) => {
                log!("Настройки HidHide не возвращены: {error}. Повторю при следующем изменении.");
                Some(error.code())
            }
        };
    }

    fn publish_virtual(&mut self) {
        let status = (self.virtual_status(), self.hide_status());
        if status != self.seen_virtual {
            self.seen_virtual = status;
            self.changed = true;
        }
    }

    pub(super) fn virtual_status(&self) -> &'static str {
        if !self.config.virtual_pad {
            "off"
        } else if !self.virtual_wanted() {
            "paused"
        } else {
            self.virtual_pads.status().unwrap_or("no_pad")
        }
    }

    pub(super) fn hide_status(&self) -> &'static str {
        if let Some(error) = self.hiding.error {
            error
        } else if !self.config.hide_pad {
            "off"
        } else if self.hiding.devices.is_empty() {
            "waiting"
        } else {
            "active"
        }
    }

    /// Передаёт геймпадам просьбы игр о вибрации.
    pub(super) fn virtual_rumble(&mut self) {
        for (pad, [left, right]) in self.virtual_pads.take_rumble() {
            // в режиме совместимости Bluetooth писать нельзя: вибрации просто нет
            let _ = self.rumble(0, left, right, u32::MAX, Some(pad.0));
            if let Some(motor) = self.rumble.get_mut(&pad) {
                if motor.until.is_some() {
                    motor.until = Some(Instant::now() + RUMBLE_LIMIT);
                }
            }
        }
    }
}
