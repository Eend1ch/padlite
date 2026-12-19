//! Функции с необязательными драйверами (SPEC, «Волна 6»):
//! - виртуальный проводной USB DualSense по Bluetooth (`usbip-win2`),
//! - скрытие физического Bluetooth-геймпада от игр (`HidHide`).
//!
//! Без включения в настройках к драйверам не обращаются.

use padlite_core::{write_allowed, Bus};
use padlite_device::Device;

use crate::vds5::BtTarget;

use super::Engine;

/// Скрытие настоящего геймпада: что просили в последний раз и чем закончилось.
#[derive(Default)]
pub struct Hiding {
    devices: Vec<String>,
    /// Код для окна; `None`: получилось.
    error: Option<&'static str>,
}

impl Engine {
    /// Приводит виртуальный проводной USB DualSense и скрытие к настройкам и геймпадам.
    /// `retry`: пользователь просит попробовать снова после неудачи.
    pub(super) fn sync_virtual(&mut self, retry: bool) {
        let was_active = self.virtual_ds5.is_active();
        let mut usb_real_present = false;
        let mut bt_needs_full = false;
        let mut target: Option<BtTarget> = None;

        if self.config.virtual_pad {
            let mut pads = self.registry.pads();
            pads.sort_by_key(|p| p.id.0);
            for pad in pads {
                let Some(&id) = self.active.get(&pad.id) else {
                    continue;
                };
                let Some(source) = self.sources.get(&id) else {
                    continue;
                };
                if !source.device.model.is_dualsense_family() {
                    continue;
                }
                if source.device.bus == Bus::Usb {
                    usb_real_present = true;
                    break;
                }
                if write_allowed(Bus::Bluetooth, self.config.full_bluetooth, source.full_seen) {
                    if target.is_none() {
                        target = Some(BtTarget {
                            pad: pad.id,
                            source: id,
                            device: source.device.clone(),
                        });
                    }
                } else {
                    bt_needs_full = true;
                }
            }
        }

        self.virtual_ds5.sync(
            self.config.virtual_pad,
            usb_real_present,
            bt_needs_full,
            target,
            retry,
            self.commands.clone(),
            self.events.clone(),
        );

        let now_active = self.virtual_ds5.is_active();
        if was_active != now_active {
            self.sources.values_mut().for_each(|s| s.dirty = true);
            self.sync_haptics();
        }

        self.sync_hiding(retry);
        self.publish_virtual();
    }

    /// Прячет только физический Bluetooth-геймпад, для которого виртуальный проводной
    /// USB DualSense уже подключён — иначе игра увидела бы два контроллера или ни одного.
    fn sync_hiding(&mut self, retry: bool) {
        let mut devices: Vec<Device> = Vec::new();
        if self.config.hide_pad && self.config.virtual_pad {
            if let Some(pad) = self.virtual_ds5.active_pad() {
                devices = self
                    .sources
                    .values()
                    .filter(|source| source.pad == pad && source.device.bus == Bus::Bluetooth)
                    .map(|source| source.device.clone())
                    .collect();
            }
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
        } else {
            self.virtual_ds5.status()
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
}
