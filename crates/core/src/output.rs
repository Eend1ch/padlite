//! Выходной отчёт (protocol.md §4; SPEC, «Интерфейсы волны 2»).

use std::time::Duration;

use crate::{bt_crc, Bus, MicLed, Model, TriggerEffect, TriggerError};

const BLOCK_LEN: usize = 47;
const USB_ID: u8 = 0x02;
const USB_LEN: usize = 1 + BLOCK_LEN;
const BT_ID: u8 = 0x31;
const BT_LEN: usize = 78;
const BT_TAG: u8 = 0x10;
const BT_BLOCK_AT: usize = 3;
const BT_CRC_AT: usize = 74;
const BT_OUTPUT_PREFIX: u8 = 0xA2;
/// Версия обновления прошивки, с которой используется вибрация v2.
const RUMBLE_V2_FIRMWARE: u16 = 0x0224;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Rumble {
    pub left: u8,
    pub right: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RumbleMode {
    #[default]
    Legacy,
    V2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightbarReset {
    Setup,
    ReleaseLeds,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct OutputCommand {
    pub rumble: Option<Rumble>,
    pub rumble_mode: RumbleMode,
    pub right_trigger: Option<TriggerEffect>,
    pub left_trigger: Option<TriggerEffect>,
    pub mic_led: Option<MicLed>,
    pub lightbar: Option<[u8; 3]>,
    pub player_leds: Option<u8>,
    pub lightbar_reset: Option<LightbarReset>,
}

/// Выходной отчёт с учётом модели контроллера.
/// Возвращает `Ok(None)`, если контроллер не поддерживает запрашиваемые эффекты
/// или для Generic HID (безопасный режим без слепой записи).
pub fn build_output_for(
    model: Model,
    cmd: &OutputCommand,
    bus: Bus,
    seq: u8,
) -> Result<Option<Vec<u8>>, TriggerError> {
    match model {
        Model::DualSense | Model::DualSenseEdge => build_output(cmd, bus, seq).map(Some),
        Model::DualShock4 => Ok(build_ds4_output(cmd, bus)),
        Model::SwitchPro => Ok(build_switch_pro_output(cmd, seq)),
        Model::GenericHid => Ok(None),
    }
}

fn build_ds4_output(cmd: &OutputCommand, bus: Bus) -> Option<Vec<u8>> {
    if cmd.rumble.is_none() && cmd.lightbar.is_none() && cmd.lightbar_reset.is_none() {
        return None;
    }
    let mut flags = 0u8;
    let (mut right, mut left) = (0u8, 0u8);
    if let Some(r) = &cmd.rumble {
        flags |= 0x01;
        right = r.right;
        left = r.left;
    }
    let rgb = match (cmd.lightbar, cmd.lightbar_reset) {
        (Some(c), _) => {
            flags |= 0x02;
            c
        }
        (None, Some(LightbarReset::ReleaseLeds)) => {
            flags |= 0x02;
            [0, 0, 255]
        }
        _ => [0, 0, 0],
    };
    if flags == 0 {
        return None;
    }
    Some(match bus {
        Bus::Usb => {
            let mut report = vec![0u8; 32];
            report[0] = 0x05;
            report[1] = flags;
            report[4] = right;
            report[5] = left;
            report[6] = rgb[0];
            report[7] = rgb[1];
            report[8] = rgb[2];
            report
        }
        Bus::Bluetooth => {
            let mut report = vec![0u8; 78];
            report[0] = 0x11;
            report[1] = 0xC0;
            report[3] = flags;
            report[6] = right;
            report[7] = left;
            report[8] = rgb[0];
            report[9] = rgb[1];
            report[10] = rgb[2];
            let crc = bt_crc(BT_OUTPUT_PREFIX, &report[..74]);
            report[74..78].copy_from_slice(&crc);
            report
        }
    })
}

fn build_switch_pro_output(cmd: &OutputCommand, seq: u8) -> Option<Vec<u8>> {
    let rumble = cmd.rumble.as_ref()?;
    // Базовый пакет вибрации Switch Pro (Report ID 0x10).
    let mut report = vec![0u8; 10];
    report[0] = 0x10;
    report[1] = seq & 0x0F;
    let encode_side = |amp: u8| -> [u8; 4] {
        if amp == 0 {
            return [0x00, 0x01, 0x40, 0x40];
        }
        let hf_amp = (amp >> 1).min(0x64) << 1;
        let lf_amp = (amp >> 2).min(0x3F) | 0x40;
        [0x80, hf_amp, 0x20, lf_amp]
    };
    report[2..6].copy_from_slice(&encode_side(rumble.left));
    report[6..10].copy_from_slice(&encode_side(rumble.right));
    Some(report)
}

/// Отчёт с флагами только для заполненных полей. `seq` нужен только по Bluetooth.
pub fn build_output(cmd: &OutputCommand, bus: Bus, seq: u8) -> Result<Vec<u8>, TriggerError> {
    let block = output_block(cmd)?;
    Ok(match bus {
        Bus::Usb => {
            let mut report = vec![0; USB_LEN];
            report[0] = USB_ID;
            report[1..].copy_from_slice(&block);
            report
        }
        Bus::Bluetooth => {
            let mut report = vec![0; BT_LEN];
            report[0] = BT_ID;
            report[1] = (seq & 0x0F) << 4;
            report[2] = BT_TAG;
            report[BT_BLOCK_AT..BT_BLOCK_AT + BLOCK_LEN].copy_from_slice(&block);
            let crc = bt_crc(BT_OUTPUT_PREFIX, &report[..BT_CRC_AT]);
            report[BT_CRC_AT..].copy_from_slice(&crc);
            report
        }
    })
}

/// Общий для USB и Bluetooth блок.
fn output_block(cmd: &OutputCommand) -> Result<[u8; BLOCK_LEN], TriggerError> {
    let (mut flag0, mut flag1, mut flag2) = (0u8, 0u8, 0u8);
    let mut b = [0u8; BLOCK_LEN];
    if let Some(rumble) = &cmd.rumble {
        match cmd.rumble_mode {
            RumbleMode::Legacy => flag0 |= 0x03,
            RumbleMode::V2 => {
                flag0 |= 0x02;
                flag2 |= 0x04;
            }
        }
        b[2] = rumble.right;
        b[3] = rumble.left;
    }
    if let Some(effect) = &cmd.right_trigger {
        flag0 |= 0x04;
        b[10..21].copy_from_slice(&effect.encode()?);
    }
    if let Some(effect) = &cmd.left_trigger {
        flag0 |= 0x08;
        b[21..32].copy_from_slice(&effect.encode()?);
    }
    if let Some(led) = cmd.mic_led {
        flag1 |= 0x01;
        b[8] = led as u8;
    }
    if let Some(rgb) = cmd.lightbar {
        flag1 |= 0x04;
        b[44..47].copy_from_slice(&rgb);
    }
    if let Some(leds) = cmd.player_leds {
        flag1 |= 0x10;
        b[43] = leds & 0x1F;
    }
    match cmd.lightbar_reset {
        Some(LightbarReset::Setup) => {
            flag2 |= 0x02;
            b[41] = 0x02;
        }
        Some(LightbarReset::ReleaseLeds) => flag1 |= 0x08,
        None => {}
    }
    b[0] = flag0;
    b[1] = flag1;
    b[38] = flag2;
    Ok(b)
}

/// Всё выключить и вернуть подсветку геймпаду.
pub fn reset_command(mode: RumbleMode) -> OutputCommand {
    OutputCommand {
        rumble: Some(Rumble::default()),
        rumble_mode: mode,
        right_trigger: Some(TriggerEffect::Off),
        left_trigger: Some(TriggerEffect::Off),
        mic_led: Some(MicLed::Off),
        lightbar: None,
        player_leds: Some(0),
        lightbar_reset: Some(LightbarReset::ReleaseLeds),
    }
}

/// `firmware`: feature `0x20` вместе с ID отчёта, если прочитан.
pub fn rumble_mode(model: Model, firmware: Option<&[u8]>) -> RumbleMode {
    if model == Model::DualSenseEdge {
        return RumbleMode::V2;
    }
    match firmware {
        Some(r)
            if r.len() >= 46
                && r[0] == 0x20
                && u16::from_le_bytes([r[44], r[45]]) >= RUMBLE_V2_FIRMWARE =>
        {
            RumbleMode::V2
        }
        _ => RumbleMode::Legacy,
    }
}

/// Узор индикаторов для игрока 1..=5; 0 гасит.
pub fn player_pattern(n: u8) -> Option<u8> {
    [0x00, 0x04, 0x0A, 0x15, 0x1B, 0x1F]
        .get(usize::from(n))
        .copied()
}

pub const MAX_RUMBLE: Duration = Duration::from_secs(5);

pub fn rumble_duration(requested: Duration) -> Duration {
    requested.min(MAX_RUMBLE)
}

/// По Bluetooth писать можно, только если полный режим запрошен или уже включён.
pub fn write_allowed(bus: Bus, full_requested: bool, full_seen: bool) -> bool {
    bus == Bus::Usb || full_requested || full_seen
}
