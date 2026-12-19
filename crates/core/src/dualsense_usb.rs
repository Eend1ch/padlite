//! Дескрипторы и трансляция отчётов виртуального проводного USB DualSense (PID `0x0CE6`).
//!
//! Чистая логика без сети и Windows API:
//! - реальные USB-дескрипторы DualSense (Audio Control + UAC1 4ch Out + UAC1 2ch In + HID),
//! - обработчик контрольной конечной точки EP0 (`GET_DESCRIPTOR`, `SET_INTERFACE`, HID, UAC1),
//! - трансляция Bluetooth `0x31` вход → USB `0x01` вход,
//! - трансляция USB `0x02` выход (родные триггеры/лайтбар/вибрация игр) → Bluetooth `0x31` выход,
//! - защита от опасных feature-команд по Bluetooth (`0x08` выключение, `0x0A` перепривязка).
//!
//! Источник реальных дескрипторов и feature fallback: `SURTUR-00/DS-HapticLink` (MIT).

use std::collections::HashMap;

use crate::usbip::{UsbIpDeviceInfo, USBIP_SPEED_HIGH};
use crate::{bt_crc, bt_crc_ok, BT_INPUT_CRC_AT, BT_INPUT_PREFIX};

const BT_OUTPUT_PREFIX: u8 = 0xA2;
const BT_SET_FEATURE_PREFIX: u8 = 0x53;

/// Идентификатор экспортируемого устройства в локальном USB/IP сервере.
pub const VIRTUAL_DS5_BUSID: &str = "1-1";

/// Дескриптор устройства USB 2.0 (Sony DualSense, VID `0x054C`, PID `0x0CE6`).
pub const DS5_DEVICE_DESC: [u8; 18] = [
    0x12, 0x01, 0x00, 0x02, 0x00, 0x00, 0x00, 0x40, 0x4C, 0x05, 0xE6, 0x0C, 0x00, 0x01, 0x01, 0x02,
    0x00, 0x01,
];

/// Дескриптор конфигурации (227 байт):
/// - IF0: Audio Control
/// - IF1: UAC1 Audio Streaming OUT (4 ch 48 kHz 16-bit, EP `0x01`: ch 1-2 speaker, ch 3-4 HD haptics)
/// - IF2: UAC1 Audio Streaming IN (2 ch 48 kHz 16-bit, EP `0x82`: mic)
/// - IF3: HID (EP `0x84` IN / `0x03` OUT)
pub const DS5_CONFIG_DESC: [u8; 227] = [
    0x09, 0x02, 0xE3, 0x00, 0x04, 0x01, 0x00, 0xC0, 0xFA, 0x09, 0x04, 0x00, 0x00, 0x00, 0x01, 0x01,
    0x00, 0x00, 0x0A, 0x24, 0x01, 0x00, 0x01, 0x49, 0x00, 0x02, 0x01, 0x02, 0x0C, 0x24, 0x02, 0x01,
    0x01, 0x01, 0x06, 0x04, 0x33, 0x00, 0x00, 0x00, 0x0C, 0x24, 0x06, 0x02, 0x01, 0x01, 0x03, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x09, 0x24, 0x03, 0x03, 0x01, 0x03, 0x04, 0x02, 0x00, 0x0C, 0x24, 0x02,
    0x04, 0x02, 0x04, 0x03, 0x02, 0x03, 0x00, 0x00, 0x00, 0x09, 0x24, 0x06, 0x05, 0x04, 0x01, 0x03,
    0x00, 0x00, 0x09, 0x24, 0x03, 0x06, 0x01, 0x01, 0x01, 0x05, 0x00, 0x09, 0x04, 0x01, 0x00, 0x00,
    0x01, 0x02, 0x00, 0x00, 0x09, 0x04, 0x01, 0x01, 0x01, 0x01, 0x02, 0x00, 0x00, 0x07, 0x24, 0x01,
    0x01, 0x01, 0x01, 0x00, 0x0B, 0x24, 0x02, 0x01, 0x04, 0x02, 0x10, 0x01, 0x80, 0xBB, 0x00, 0x09,
    0x05, 0x01, 0x09, 0x88, 0x01, 0x04, 0x00, 0x00, 0x07, 0x25, 0x01, 0x00, 0x00, 0x00, 0x00, 0x09,
    0x04, 0x02, 0x00, 0x00, 0x01, 0x02, 0x00, 0x00, 0x09, 0x04, 0x02, 0x01, 0x01, 0x01, 0x02, 0x00,
    0x00, 0x07, 0x24, 0x01, 0x06, 0x01, 0x01, 0x00, 0x0B, 0x24, 0x02, 0x01, 0x02, 0x02, 0x10, 0x01,
    0x80, 0xBB, 0x00, 0x09, 0x05, 0x82, 0x05, 0xC4, 0x00, 0x04, 0x00, 0x00, 0x07, 0x25, 0x01, 0x00,
    0x00, 0x00, 0x00, 0x09, 0x04, 0x03, 0x00, 0x02, 0x03, 0x00, 0x00, 0x00, 0x09, 0x21, 0x11, 0x01,
    0x00, 0x01, 0x22, 0x21, 0x01, 0x07, 0x05, 0x84, 0x03, 0x40, 0x00, 0x06, 0x07, 0x05, 0x03, 0x03,
    0x40, 0x00, 0x06,
];

/// Встроенный 9-байтный HID-дескриптор из `DS5_CONFIG_DESC`.
pub const DS5_HID_DESC: [u8; 9] = [0x09, 0x21, 0x11, 0x01, 0x00, 0x01, 0x22, 0x21, 0x01];

/// HID Report Descriptor DualSense (289 байт).
pub const DS5_HID_REPORT_DESC: [u8; 289] = [
    0x05, 0x01, 0x09, 0x05, 0xA1, 0x01, 0x85, 0x01, 0x09, 0x30, 0x09, 0x31, 0x09, 0x32, 0x09, 0x35,
    0x09, 0x33, 0x09, 0x34, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x06, 0x81, 0x02, 0x06,
    0x00, 0xFF, 0x09, 0x20, 0x95, 0x01, 0x81, 0x02, 0x05, 0x01, 0x09, 0x39, 0x15, 0x00, 0x25, 0x07,
    0x35, 0x00, 0x46, 0x3B, 0x01, 0x65, 0x14, 0x75, 0x04, 0x95, 0x01, 0x81, 0x42, 0x65, 0x00, 0x05,
    0x09, 0x19, 0x01, 0x29, 0x0F, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x0F, 0x81, 0x02, 0x06,
    0x00, 0xFF, 0x09, 0x21, 0x95, 0x0D, 0x81, 0x02, 0x06, 0x00, 0xFF, 0x09, 0x22, 0x15, 0x00, 0x26,
    0xFF, 0x00, 0x75, 0x08, 0x95, 0x34, 0x81, 0x02, 0x85, 0x02, 0x09, 0x23, 0x95, 0x2F, 0x91, 0x02,
    0x85, 0x05, 0x09, 0x33, 0x95, 0x28, 0xB1, 0x02, 0x85, 0x08, 0x09, 0x34, 0x95, 0x2F, 0xB1, 0x02,
    0x85, 0x09, 0x09, 0x24, 0x95, 0x13, 0xB1, 0x02, 0x85, 0x0A, 0x09, 0x25, 0x95, 0x1A, 0xB1, 0x02,
    0x85, 0x0B, 0x09, 0x41, 0x95, 0x29, 0xB1, 0x02, 0x85, 0x0C, 0x09, 0x42, 0x95, 0x29, 0xB1, 0x02,
    0x85, 0x20, 0x09, 0x26, 0x95, 0x3F, 0xB1, 0x02, 0x85, 0x21, 0x09, 0x27, 0x95, 0x04, 0xB1, 0x02,
    0x85, 0x22, 0x09, 0x40, 0x95, 0x3F, 0xB1, 0x02, 0x85, 0x80, 0x09, 0x28, 0x95, 0x3F, 0xB1, 0x02,
    0x85, 0x81, 0x09, 0x29, 0x95, 0x3F, 0xB1, 0x02, 0x85, 0x82, 0x09, 0x2A, 0x95, 0x09, 0xB1, 0x02,
    0x85, 0x83, 0x09, 0x2B, 0x95, 0x3F, 0xB1, 0x02, 0x85, 0x84, 0x09, 0x2C, 0x95, 0x3F, 0xB1, 0x02,
    0x85, 0x85, 0x09, 0x2D, 0x95, 0x02, 0xB1, 0x02, 0x85, 0xA0, 0x09, 0x2E, 0x95, 0x01, 0xB1, 0x02,
    0x85, 0xE0, 0x09, 0x2F, 0x95, 0x3F, 0xB1, 0x02, 0x85, 0xF0, 0x09, 0x30, 0x95, 0x3F, 0xB1, 0x02,
    0x85, 0xF1, 0x09, 0x31, 0x95, 0x3F, 0xB1, 0x02, 0x85, 0xF2, 0x09, 0x32, 0x95, 0x0F, 0xB1, 0x02,
    0x85, 0xF4, 0x09, 0x35, 0x95, 0x3F, 0xB1, 0x02, 0x85, 0xF5, 0x09, 0x36, 0x95, 0x03, 0xB1, 0x02,
    0xC0,
];

pub const DS5_DEVICE_QUALIFIER: [u8; 10] = [10, 6, 0x00, 0x02, 0, 0, 0, 64, 1, 0];

const DS5_INTERFACES: [(u8, u8, u8); 4] = [(1, 1, 0), (1, 2, 0), (1, 2, 0), (3, 0, 0)];

/// Описание виртуального DualSense для `OP_REP_DEVLIST` и `OP_REP_IMPORT`.
pub const VIRTUAL_DS5_INFO: UsbIpDeviceInfo = UsbIpDeviceInfo {
    path: "/sys/devices/padlite/virtual-dualsense",
    busid: VIRTUAL_DS5_BUSID,
    busnum: 1,
    devnum: 1,
    speed: USBIP_SPEED_HIGH,
    vid: 0x054C,
    pid: 0x0CE6,
    bcd_device: 0x0100,
    dev_class: 0,
    dev_subclass: 0,
    dev_protocol: 0,
    configuration_value: 1,
    num_configurations: 1,
    interfaces: &DS5_INTERFACES,
};

/// Feature-отчёты, которые читаются вживую с подключённого BT DualSense (`(report_id, size)`).
pub const DS5_LIVE_FEATURES: [(u8, usize); 3] = [(0x05, 41), (0x09, 20), (0x20, 64)];

/// `true`, если этот `SET_REPORT (feature)` опасно отправлять на реальный DualSense по Bluetooth:
/// - `0x08`: выключение питания по Bluetooth (иначе God of War Ragnarök сразу выключает геймпад),
/// - `0x0A`: запись сопряжения (отвяжет геймпад от ПК).
pub const fn is_blocked_bt_feature(report_id: u8) -> bool {
    matches!(report_id, 0x08 | 0x0A)
}

/// Нейтральный 64-байтный входной отчёт USB `0x01` (стики по центру, dpad отпущен).
pub fn neutral_usb_input(battery_byte: u8) -> [u8; 64] {
    let mut r = [0u8; 64];
    r[0] = 0x01;
    r[1] = 0x80; // LX
    r[2] = 0x80; // LY
    r[3] = 0x80; // RX
    r[4] = 0x80; // RY
    r[8] = 0x08; // D-pad neutral
    r[33] = 0x80; // touch 0 inactive
    r[37] = 0x80; // touch 1 inactive
    r[53] = battery_byte;
    r
}

/// Преобразует расширенный входной отчёт Bluetooth `0x31` в 64-байтный входной отчёт USB `0x01`.
/// Возвращает `None` для коротких/микрофонных/повреждённых (плохой CRC) отчётов.
pub fn bt_report_to_usb_input(bt_report: &[u8]) -> Option<[u8; 64]> {
    if bt_report.len() < 65 || bt_report[0] != 0x31 {
        return None;
    }
    // Бит 1 байта 1 помечает пакеты с микрофонным аудио без данных ввода.
    if (bt_report[1] & 0x02) != 0 {
        return None;
    }
    if bt_report.len() >= BT_INPUT_CRC_AT + 4
        && !bt_crc_ok(BT_INPUT_PREFIX, bt_report, BT_INPUT_CRC_AT)
    {
        return None;
    }
    let mut usb = [0u8; 64];
    usb[0] = 0x01;
    usb[1..64].copy_from_slice(&bt_report[2..65]);
    Some(usb)
}

/// Преобразует выходной отчёт игры USB `0x02` (48..63 байта) в 78-байтный Bluetooth `0x31`.
pub fn usb_output_to_bt_31(usb_report: &[u8], seq: u8) -> Option<[u8; 78]> {
    if usb_report.len() < 48 || usb_report[0] != 0x02 {
        return None;
    }
    let mut bt = [0u8; 78];
    bt[0] = 0x31;
    bt[1] = (seq & 0x0F) << 4;
    bt[2] = 0x10;
    bt[3..50].copy_from_slice(&usb_report[1..48]);
    let crc = bt_crc(BT_OUTPUT_PREFIX, &bt[..74]);
    bt[74..78].copy_from_slice(&crc);
    Some(bt)
}

/// Подготавливает живой feature-отчёт, прочитанный по Bluetooth, для выдачи по USB
/// (последние 4 байта BT CRC зануляются, как в реальном USB-ответе DualSense).
pub fn bt_feature_to_usb(report_id: u8, raw: &[u8], expected_len: usize) -> Option<Vec<u8>> {
    if raw.len() < expected_len || raw.first() != Some(&report_id) || expected_len < 4 {
        return None;
    }
    let mut out = raw[..expected_len].to_vec();
    let tail = out.len() - 4;
    out[tail..].fill(0);
    Some(out)
}

/// Подготавливает feature-отчёт из USB `SET_REPORT` к отправке по Bluetooth (добавляет CRC32 с префиксом `0x53`).
pub fn usb_feature_to_bt(report_id: u8, usb_data: &[u8]) -> Vec<u8> {
    let mut out = if usb_data.first() == Some(&report_id) {
        usb_data.to_vec()
    } else {
        let mut v = Vec::with_capacity(usb_data.len() + 1);
        v.push(report_id);
        v.extend_from_slice(usb_data);
        v
    };
    if out.len() >= 5 {
        let split = out.len() - 4;
        let crc = bt_crc(BT_SET_FEATURE_PREFIX, &out[..split]);
        out[split..].copy_from_slice(&crc);
    }
    out
}

/// Запасные feature-отчёты USB (калибровка, MAC и прошивка перекрываются живыми данными при подключении).
pub fn default_feature_map() -> HashMap<u8, Vec<u8>> {
    let mut m = HashMap::new();
    m.insert(
        0x05,
        vec![
            0x05, 0xFD, 0xFF, 0x00, 0x00, 0x00, 0x00, 0xB9, 0x22, 0x3F, 0xDD, 0x8D, 0x22, 0x68,
            0xDD, 0xC1, 0x22, 0x42, 0xDD, 0x1C, 0x02, 0x1C, 0x02, 0xEC, 0x1F, 0x16, 0xE0, 0xD4,
            0x1F, 0x3A, 0xE0, 0x4D, 0x20, 0x78, 0xE0, 0x0B, 0x00, 0x00, 0x00, 0x00, 0x00,
        ],
    );
    let mut f09 = vec![0u8; 20];
    f09[0] = 0x09;
    f09[7] = 0x08;
    f09[8] = 0x25;
    m.insert(0x09, f09);

    let mut f0b = vec![0u8; 42];
    f0b[0] = 0x0B;
    f0b[7] = 0x08;
    f0b[8] = 0x25;
    m.insert(0x0B, f0b);

    let mut f20 = vec![0u8; 64];
    f20[0] = 0x20;
    f20[1..20].copy_from_slice(b"Jul  4 202510:38:40");
    f20[20] = 0x02;
    f20[22] = 0x0B;
    f20[24] = 0x09;
    f20[25] = 0x11;
    f20[28] = 0x2A;
    f20[30] = 0x10;
    f20[31] = 0x01;
    f20[32] = 0x01;
    f20[33] = 0x28;
    f20[34] = 0x02;
    f20[44] = 0x30;
    f20[45] = 0x06;
    f20[48] = 0x01;
    f20[50] = 0x03;
    f20[52] = 0x10;
    f20[53] = 0x10;
    f20[54] = 0x03;
    f20[56] = 0x06;
    m.insert(0x20, f20);

    let mut f22 = vec![0u8; 64];
    f22[0] = 0x22;
    f22[1] = 0x02;
    f22[3] = 0x09;
    f22[4] = 0x11;
    f22[7] = 0x2A;
    f22[9] = 0x10;
    f22[10] = 0x01;
    f22[24] = 0x10;
    f22[25] = 0x10;
    f22[26] = 0x03;
    f22[28] = 0x06;
    m.insert(0x22, f22);

    for (rid, len) in [(0x81, 64), (0x83, 64), (0xE0, 64), (0xF1, 64)] {
        let mut v = vec![0u8; len];
        v[0] = rid;
        if rid == 0x83 {
            v[1..5].fill(0xFF);
        } else if rid == 0xE0 {
            v[12] = 0x06;
        }
        m.insert(rid, v);
    }
    m.insert(0x85, vec![0x85, 0x00, 0xFF]);
    let mut ff2 = vec![0u8; 16];
    ff2[0] = 0xF2;
    ff2[3] = 0x10;
    m.insert(0xF2, ff2);
    m.insert(0xF5, vec![0xF5, 0x00, 0x00, 0x00]);
    m
}

// UAC1 константы (Feature Units из DS5_CONFIG_DESC).
const FU_SPEAKER: u8 = 2;
const FU_MIC: u8 = 5;
const FU_MUTE: u8 = 1;
const FU_VOLUME: u8 = 2;
const UAC_SET_CUR: u8 = 0x01;
const UAC_GET_CUR: u8 = 0x81;
const UAC_GET_MIN: u8 = 0x82;
const UAC_GET_MAX: u8 = 0x83;
const UAC_GET_RES: u8 = 0x84;

/// Побочный эффект контрольного запроса EP0 для хоста.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlEffect {
    None,
    /// Изменилась альтернативная настройка аудиоинтерфейса (`itf`, `alt`).
    AudioAltChanged {
        itf: u8,
        alt: u8,
    },
    /// Хост прислал выходной отчёт `0x02` через контрольный канал (`SET_REPORT output`).
    OutputReport(Vec<u8>),
    /// Хост прислал безопасный `SET_REPORT feature` (готовый для BT с CRC).
    FeatureReport(Vec<u8>),
}

/// Результат обработки контрольного URB на EP0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlOutcome {
    /// Успех: для IN-запроса возвращается `data`, для OUT — пустой буфер.
    Ok {
        data: Vec<u8>,
        effect: ControlEffect,
    },
    /// Неподдерживаемый запрос → STALL (`USBIP_EPIPE`).
    Stall,
}

/// Состояние контрольной конечной точки EP0 виртуального DualSense.
pub struct Ds5ControlState {
    pub alt: [u8; 4],
    pub speaker_mute: u8,
    pub mic_mute: u8,
    pub speaker_volume: i16,
    pub mic_volume: i16,
    pub features: HashMap<u8, Vec<u8>>,
    pub latest_input: [u8; 64],
}

impl Default for Ds5ControlState {
    fn default() -> Self {
        Self {
            alt: [0; 4],
            speaker_mute: 0,
            mic_mute: 0,
            speaker_volume: 0,
            mic_volume: 48 * 256,
            features: default_feature_map(),
            latest_input: neutral_usb_input(0x2A),
        }
    }
}

impl Ds5ControlState {
    pub fn reset_streaming(&mut self) {
        self.alt = [0; 4];
    }

    pub fn set_live_feature(&mut self, rid: u8, data: Vec<u8>) {
        self.features.insert(rid, data);
    }

    pub fn handle_control(&mut self, setup: [u8; 8], out_data: &[u8]) -> ControlOutcome {
        let bm = setup[0];
        let req = setup[1];
        let value = u16::from_le_bytes([setup[2], setup[3]]);
        let index = u16::from_le_bytes([setup[4], setup[5]]);
        let length = usize::from(u16::from_le_bytes([setup[6], setup[7]]));

        let kind = (bm >> 5) & 3;
        let recipient = bm & 0x1F;
        let is_in = (bm & 0x80) != 0;

        let result = if kind == 0 {
            self.handle_standard(bm, req, value, index)
        } else if kind == 1 && recipient == 1 && (index & 0xFF) == 3 {
            self.handle_hid_class(req, value, out_data)
        } else if kind == 1 {
            self.handle_audio_class(recipient, req, value, index, out_data)
        } else {
            None
        };

        let Some((mut data, effect)) = result else {
            return ControlOutcome::Stall;
        };
        if is_in {
            data.truncate(length);
        } else {
            data.clear();
        }
        ControlOutcome::Ok { data, effect }
    }

    fn handle_standard(
        &mut self,
        bm: u8,
        req: u8,
        value: u16,
        index: u16,
    ) -> Option<(Vec<u8>, ControlEffect)> {
        match req {
            0x06 => {
                // GET_DESCRIPTOR
                let dtype = (value >> 8) as u8;
                let didx = (value & 0xFF) as u8;
                if bm == 0x80 {
                    match dtype {
                        1 => Some((DS5_DEVICE_DESC.to_vec(), ControlEffect::None)),
                        2 => Some((DS5_CONFIG_DESC.to_vec(), ControlEffect::None)),
                        3 => encode_string_desc(didx).map(|d| (d, ControlEffect::None)),
                        6 => Some((DS5_DEVICE_QUALIFIER.to_vec(), ControlEffect::None)),
                        _ => None,
                    }
                } else if bm == 0x81 && (index & 0xFF) == 3 {
                    match dtype {
                        0x22 => Some((DS5_HID_REPORT_DESC.to_vec(), ControlEffect::None)),
                        0x21 => Some((DS5_HID_DESC.to_vec(), ControlEffect::None)),
                        _ => None,
                    }
                } else {
                    None
                }
            }
            0x00 => Some((vec![0, 0], ControlEffect::None)), // GET_STATUS
            0x08 => Some((vec![1], ControlEffect::None)),    // GET_CONFIGURATION
            0x09 => Some((Vec::new(), ControlEffect::None)), // SET_CONFIGURATION
            0x0A => {
                let itf = (index & 0xFF) as usize;
                let alt = self.alt.get(itf).copied().unwrap_or(0);
                Some((vec![alt], ControlEffect::None))
            }
            0x0B => {
                // SET_INTERFACE
                let itf = (index & 0xFF) as u8;
                let alt = value as u8;
                if let Some(slot) = self.alt.get_mut(usize::from(itf)) {
                    *slot = alt;
                }
                Some((Vec::new(), ControlEffect::AudioAltChanged { itf, alt }))
            }
            0x01 | 0x03 => Some((Vec::new(), ControlEffect::None)), // CLEAR/SET_FEATURE
            _ => None,
        }
    }

    fn handle_hid_class(
        &mut self,
        req: u8,
        value: u16,
        out_data: &[u8],
    ) -> Option<(Vec<u8>, ControlEffect)> {
        let rtype = (value >> 8) as u8;
        let rid = (value & 0xFF) as u8;
        match (req, rtype) {
            (0x0A, _) => Some((Vec::new(), ControlEffect::None)), // SET_IDLE
            (0x01, 3) => self
                .features
                .get(&rid)
                .cloned()
                .map(|d| (d, ControlEffect::None)),
            (0x01, 1) => Some((self.latest_input.to_vec(), ControlEffect::None)),
            (0x09, 2) => Some((Vec::new(), ControlEffect::OutputReport(out_data.to_vec()))),
            (0x09, 3) => {
                if is_blocked_bt_feature(rid) {
                    Some((Vec::new(), ControlEffect::None))
                } else {
                    let bt_feat = usb_feature_to_bt(rid, out_data);
                    Some((Vec::new(), ControlEffect::FeatureReport(bt_feat)))
                }
            }
            _ => None,
        }
    }

    fn handle_audio_class(
        &mut self,
        recipient: u8,
        req: u8,
        value: u16,
        index: u16,
        out_data: &[u8],
    ) -> Option<(Vec<u8>, ControlEffect)> {
        if recipient == 2 {
            // Endpoint sampling frequency control (48000 Hz)
            return match req {
                UAC_SET_CUR => Some((Vec::new(), ControlEffect::None)),
                UAC_GET_CUR => Some((vec![0x80, 0xBB, 0x00], ControlEffect::None)),
                _ => None,
            };
        }
        let selector = (value >> 8) as u8;
        let entity = (index >> 8) as u8;
        if entity != FU_SPEAKER && entity != FU_MIC {
            return None;
        }
        match selector {
            FU_MUTE => match req {
                UAC_SET_CUR => {
                    let val = out_data.first().copied().unwrap_or(0);
                    if entity == FU_SPEAKER {
                        self.speaker_mute = val;
                    } else {
                        self.mic_mute = val;
                    }
                    Some((Vec::new(), ControlEffect::None))
                }
                UAC_GET_CUR => {
                    let val = if entity == FU_SPEAKER {
                        self.speaker_mute
                    } else {
                        self.mic_mute
                    };
                    Some((vec![val], ControlEffect::None))
                }
                _ => None,
            },
            FU_VOLUME => {
                let (min, max, res) = if entity == FU_SPEAKER {
                    (-100i16 * 256, 0i16, 256i16)
                } else {
                    (0i16, 48i16 * 256, 0x007Ai16)
                };
                match req {
                    UAC_SET_CUR => {
                        if out_data.len() >= 2 {
                            let v = i16::from_le_bytes([out_data[0], out_data[1]]);
                            if entity == FU_SPEAKER {
                                self.speaker_volume = v;
                            } else {
                                self.mic_volume = v;
                            }
                        }
                        Some((Vec::new(), ControlEffect::None))
                    }
                    UAC_GET_CUR => {
                        let v = if entity == FU_SPEAKER {
                            self.speaker_volume
                        } else {
                            self.mic_volume
                        };
                        Some((v.to_le_bytes().to_vec(), ControlEffect::None))
                    }
                    UAC_GET_MIN => Some((min.to_le_bytes().to_vec(), ControlEffect::None)),
                    UAC_GET_MAX => Some((max.to_le_bytes().to_vec(), ControlEffect::None)),
                    UAC_GET_RES => Some((res.to_le_bytes().to_vec(), ControlEffect::None)),
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

fn encode_string_desc(index: u8) -> Option<Vec<u8>> {
    if index == 0 {
        // LANGID English (US) = 0x0409
        return Some(vec![4, 3, 0x09, 0x04]);
    }
    let text = match index {
        1 => "Sony Interactive Entertainment",
        2 => "DualSense Wireless Controller",
        _ => return None,
    };
    let utf16: Vec<u16> = text.encode_utf16().collect();
    let len = 2 + utf16.len() * 2;
    let mut out = Vec::with_capacity(len);
    out.push(len as u8);
    out.push(3);
    for ch in utf16 {
        out.extend_from_slice(&ch.to_le_bytes());
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_bt_input_31_to_usb_01_and_checks_crc() {
        let mut bt = [0u8; 78];
        bt[0] = 0x31;
        bt[1] = 0x00;
        bt[2] = 0x42; // LX
        bt[3] = 0x99; // LY
        bt[9] = 0x10; // Square
        let crc = bt_crc(BT_INPUT_PREFIX, &bt[..BT_INPUT_CRC_AT]);
        bt[BT_INPUT_CRC_AT..BT_INPUT_CRC_AT + 4].copy_from_slice(&crc);

        let usb = bt_report_to_usb_input(&bt).expect("valid BT 0x31");
        assert_eq!(usb[0], 0x01);
        assert_eq!(usb[1], 0x42);
        assert_eq!(usb[2], 0x99);
        assert_eq!(usb[8], 0x10);

        // Повреждённый CRC отбрасывается
        let mut bad = bt;
        bad[74] ^= 0x01;
        assert!(bt_report_to_usb_input(&bad).is_none());

        // Микрофонный пакет (бит 1 байта 1) отбрасывается
        let mut mic = bt;
        mic[1] = 0x02;
        let mcrc = bt_crc(BT_INPUT_PREFIX, &mic[..BT_INPUT_CRC_AT]);
        mic[BT_INPUT_CRC_AT..BT_INPUT_CRC_AT + 4].copy_from_slice(&mcrc);
        assert!(bt_report_to_usb_input(&mic).is_none());
    }

    #[test]
    fn translates_usb_output_02_to_bt_31_with_crc() {
        let mut usb = [0u8; 48];
        usb[0] = 0x02;
        usb[1] = 0x0F; // flags0
        usb[45] = 0x10;
        usb[46] = 0x20;
        usb[47] = 0xFF; // RGB
        let bt = usb_output_to_bt_31(&usb, 5).expect("valid USB 0x02");
        assert_eq!(bt[0], 0x31);
        assert_eq!(bt[1], 0x50);
        assert_eq!(bt[2], 0x10);
        assert_eq!(&bt[3..50], &usb[1..48]);
        assert_eq!(&bt[74..78], &bt_crc(BT_OUTPUT_PREFIX, &bt[..74]));
    }

    #[test]
    fn control_ep0_serves_descriptors_and_blocks_power_off_feature() {
        let mut ctl = Ds5ControlState::default();
        // GET_DESCRIPTOR(Device)
        let res = ctl.handle_control([0x80, 0x06, 0x00, 0x01, 0x00, 0x00, 18, 0], &[]);
        assert_eq!(
            res,
            ControlOutcome::Ok {
                data: DS5_DEVICE_DESC.to_vec(),
                effect: ControlEffect::None,
            }
        );

        // GET_DESCRIPTOR(HID Report, IF3)
        let hid = ctl.handle_control([0x81, 0x06, 0x00, 0x22, 0x03, 0x00, 0xFF, 0x03], &[]);
        assert!(matches!(hid, ControlOutcome::Ok { data, .. } if data.len() == 289));

        // SET_REPORT(Feature 0x08 — BT power off) блокируется с ответом OK игре!
        let blk = ctl.handle_control([0x21, 0x09, 0x08, 0x03, 0x03, 0x00, 4, 0], &[8, 2, 0, 0]);
        assert_eq!(
            blk,
            ControlOutcome::Ok {
                data: Vec::new(),
                effect: ControlEffect::None,
            }
        );

        // SET_INTERFACE(IF1, alt 1) — игра открыла 4-канальный UAC1 поток HD-хаптики
        let alt = ctl.handle_control([0x01, 0x0B, 0x01, 0x00, 0x01, 0x00, 0, 0], &[]);
        assert_eq!(
            alt,
            ControlOutcome::Ok {
                data: Vec::new(),
                effect: ControlEffect::AudioAltChanged { itf: 1, alt: 1 },
            }
        );
        assert_eq!(ctl.alt[1], 1);
    }
}
