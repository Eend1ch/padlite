//! Протокол Cemuhook / DSU (UDP) для передачи ввода и гироскопа в эмуляторы
//! (Cemu, Ryujinx, Dolphin, RPCS3 и др.) без драйверов ядра.
//!
//! Спецификация: `v1993/cemuhook-protocol` (версия 1001, little-endian, IEEE CRC32).

use crate::{Battery, Bus, Calibration, ChargeStatus, Dpad, InputState, Mac};

/// Стандартный локальный порт протокола Cemuhook / DSU.
pub const DSU_DEFAULT_PORT: u16 = 26_760;
/// Версия протокола DSU (`1001`).
pub const DSU_VERSION: u16 = 1001;
/// Максимальное число слотов контроллеров в протоколе DSU.
pub const DSU_MAX_SLOTS: usize = 4;

pub const DSU_MAGIC_SERVER: [u8; 4] = *b"DSUS";
pub const DSU_MAGIC_CLIENT: [u8; 4] = *b"DSUC";

pub const DSU_MSG_VERSION: u32 = 0x0010_0000;
pub const DSU_MSG_PORTS_INFO: u32 = 0x0010_0001;
pub const DSU_MSG_PAD_DATA: u32 = 0x0010_0002;
pub const DSU_MSG_MOTOR_COUNT: u32 = 0x0011_0001;
pub const DSU_MSG_RUMBLE: u32 = 0x0011_0002;

const HEADER_LEN: usize = 16;

/// Разобранный входящий пакет от DSU-клиента (эмулятора).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DsuRequest {
    Version,
    PortsInfo {
        slots: Vec<u8>,
    },
    PadData {
        /// `0` = все слоты, бит 0 = по номеру слота, бит 1 = по MAC.
        flags: u8,
        slot: u8,
        mac: [u8; 6],
    },
    MotorCount {
        flags: u8,
        slot: u8,
        mac: [u8; 6],
    },
    Rumble {
        flags: u8,
        slot: u8,
        mac: [u8; 6],
        motor: u8,
        strength: u8,
    },
}

/// Метаданные слота для заголовков ответов `0x100001`, `0x100002`, `0x110001`.
#[derive(Debug, Clone, PartialEq)]
pub struct DsuSlotMeta {
    pub slot: u8,
    pub connected: bool,
    pub has_gyro: bool,
    pub bus: Bus,
    pub mac: [u8; 6],
    pub battery: Option<Battery>,
}

impl DsuSlotMeta {
    pub fn disconnected(slot: u8) -> Self {
        Self {
            slot,
            connected: false,
            has_gyro: false,
            bus: Bus::Usb,
            mac: [0; 6],
            battery: None,
        }
    }

    /// Детерминированный локальный MAC, если настоящий адрес контроллера не прочитан.
    pub fn fallback_mac(slot: u8) -> [u8; 6] {
        [0x02, 0x50, 0x4C, 0x00, 0x00, slot.saturating_add(1)]
    }

    pub fn mac_bytes(mac: Option<Mac>, slot: u8) -> [u8; 6] {
        mac.map(|m| m.bytes())
            .unwrap_or_else(|| Self::fallback_mac(slot))
    }

    /// Проверяет, подходит ли слот под фильтр регистрации (`flags`, `slot`, `mac`).
    pub fn matches(&self, flags: u8, slot: u8, mac: [u8; 6]) -> bool {
        if !self.connected {
            return false;
        }
        if flags == 0 {
            return true;
        }
        let by_slot = (flags & 0x01) != 0 && self.slot == slot;
        let by_mac = (flags & 0x02) != 0 && self.mac == mac;
        by_slot || by_mac
    }
}

/// Разбирает входящий UDP-пакет клиента `DSUC` с проверкой версии и CRC32.
pub fn parse_dsu_request(packet: &[u8]) -> Option<DsuRequest> {
    if packet.len() < HEADER_LEN + 4 {
        return None;
    }
    if packet[0..4] != DSU_MAGIC_CLIENT {
        return None;
    }
    let version = u16::from_le_bytes([packet[4], packet[5]]);
    if version != DSU_VERSION {
        return None;
    }
    let payload_len = usize::from(u16::from_le_bytes([packet[6], packet[7]]));
    let total_len = HEADER_LEN.checked_add(payload_len)?;
    if payload_len < 4 || total_len > packet.len() {
        return None;
    }
    let slice = &packet[..total_len];
    let expected_crc = u32::from_le_bytes([slice[8], slice[9], slice[10], slice[11]]);
    if dsu_crc(slice) != expected_crc {
        return None;
    }
    let msg_type = u32::from_le_bytes([slice[16], slice[17], slice[18], slice[19]]);
    let body = &slice[20..];

    match msg_type {
        DSU_MSG_VERSION => Some(DsuRequest::Version),
        DSU_MSG_PORTS_INFO => {
            if body.len() < 4 {
                return None;
            }
            let count = u32::from_le_bytes([body[0], body[1], body[2], body[3]]) as usize;
            let count = count.min(DSU_MAX_SLOTS);
            if body.len() < 4 + count {
                return None;
            }
            let slots = body[4..4 + count].to_vec();
            Some(DsuRequest::PortsInfo { slots })
        }
        DSU_MSG_PAD_DATA => {
            if body.len() < 8 {
                return None;
            }
            let mut mac = [0u8; 6];
            mac.copy_from_slice(&body[2..8]);
            Some(DsuRequest::PadData {
                flags: body[0],
                slot: body[1],
                mac,
            })
        }
        DSU_MSG_MOTOR_COUNT => {
            if body.len() < 8 {
                return None;
            }
            let mut mac = [0u8; 6];
            mac.copy_from_slice(&body[2..8]);
            Some(DsuRequest::MotorCount {
                flags: body[0],
                slot: body[1],
                mac,
            })
        }
        DSU_MSG_RUMBLE => {
            if body.len() < 10 {
                return None;
            }
            let mut mac = [0u8; 6];
            mac.copy_from_slice(&body[2..8]);
            Some(DsuRequest::Rumble {
                flags: body[0],
                slot: body[1],
                mac,
                motor: body[8],
                strength: body[9],
            })
        }
        _ => None,
    }
}

/// Ответ `0x100000` (версия протокола, 22 байта).
pub fn encode_dsu_version(server_id: u32) -> [u8; 22] {
    let mut buf = [0u8; 22];
    write_header(&mut buf, server_id, DSU_MSG_VERSION);
    buf[20..22].copy_from_slice(&DSU_VERSION.to_le_bytes());
    finish_crc(&mut buf);
    buf
}

/// Ответ `0x100001` (сведения о слоте, 32 байта).
pub fn encode_dsu_port_info(server_id: u32, meta: &DsuSlotMeta) -> [u8; 32] {
    let mut buf = [0u8; 32];
    write_header(&mut buf, server_id, DSU_MSG_PORTS_INFO);
    write_slot_header(&mut buf[20..31], meta);
    buf[31] = 0;
    finish_crc(&mut buf);
    buf
}

/// Ответ `0x110001` (количество вибромоторов, 32 байта).
pub fn encode_dsu_motor_count(server_id: u32, meta: &DsuSlotMeta, motors: u8) -> [u8; 32] {
    let mut buf = [0u8; 32];
    write_header(&mut buf, server_id, DSU_MSG_MOTOR_COUNT);
    write_slot_header(&mut buf[20..31], meta);
    buf[31] = if meta.connected { motors } else { 0 };
    finish_crc(&mut buf);
    buf
}

/// Ответ `0x100002` (данные контроллера, тачпада и IMU, ровно 100 байт).
pub fn encode_dsu_pad_data(
    server_id: u32,
    meta: &DsuSlotMeta,
    state: &InputState,
    calibration: &Calibration,
    packet_num: u32,
    timestamp_us: u64,
) -> [u8; 100] {
    let mut buf = [0u8; 100];
    write_header(&mut buf, server_id, DSU_MSG_PAD_DATA);
    write_slot_header(&mut buf[20..31], meta);

    buf[31] = u8::from(meta.connected);
    buf[32..36].copy_from_slice(&packet_num.to_le_bytes());

    let b = &state.buttons;
    let dpad_up = matches!(b.dpad, Dpad::Up | Dpad::UpLeft | Dpad::UpRight);
    let dpad_down = matches!(b.dpad, Dpad::Down | Dpad::DownLeft | Dpad::DownRight);
    let dpad_left = matches!(b.dpad, Dpad::Left | Dpad::UpLeft | Dpad::DownLeft);
    let dpad_right = matches!(b.dpad, Dpad::Right | Dpad::UpRight | Dpad::DownRight);

    // Byte 36 (offset 16): D-Pad Left(7), Down(6), Right(5), Up(4), Options(3), R3(2), L3(1), Share(0)
    let mut mask1 = 0u8;
    if dpad_left {
        mask1 |= 0x80;
    }
    if dpad_down {
        mask1 |= 0x40;
    }
    if dpad_right {
        mask1 |= 0x20;
    }
    if dpad_up {
        mask1 |= 0x10;
    }
    if b.options {
        mask1 |= 0x08;
    }
    if b.r3 {
        mask1 |= 0x04;
    }
    if b.l3 {
        mask1 |= 0x02;
    }
    if b.create {
        mask1 |= 0x01;
    }
    buf[36] = mask1;

    // Byte 37 (offset 17): Square/Y(7), Cross/B(6), Circle/A(5), Triangle/X(4), R1(3), L1(2), R2(1), L2(0)
    let mut mask2 = 0u8;
    if b.square {
        mask2 |= 0x80;
    }
    if b.cross {
        mask2 |= 0x40;
    }
    if b.circle {
        mask2 |= 0x20;
    }
    if b.triangle {
        mask2 |= 0x10;
    }
    if b.r1 {
        mask2 |= 0x08;
    }
    if b.l1 {
        mask2 |= 0x04;
    }
    if b.r2 || state.r2 > 0 {
        mask2 |= 0x02;
    }
    if b.l2 || state.l2 > 0 {
        mask2 |= 0x01;
    }
    buf[37] = mask2;

    buf[38] = u8::from(b.ps);
    buf[39] = u8::from(b.touchpad);

    // Стики: в DSU ось Y направлена вверх (255 - y).
    buf[40] = state.left_stick.x;
    buf[41] = 255u8.saturating_sub(state.left_stick.y);
    buf[42] = state.right_stick.x;
    buf[43] = 255u8.saturating_sub(state.right_stick.y);

    // Аналоговые кнопки [44..56]
    let btn = |pressed: bool| if pressed { 255u8 } else { 0u8 };
    buf[44] = btn(dpad_left);
    buf[45] = btn(dpad_down);
    buf[46] = btn(dpad_right);
    buf[47] = btn(dpad_up);
    buf[48] = btn(b.square);
    buf[49] = btn(b.cross);
    buf[50] = btn(b.circle);
    buf[51] = btn(b.triangle);
    buf[52] = btn(b.r1);
    buf[53] = btn(b.l1);
    buf[54] = state.r2;
    buf[55] = state.l2;

    // 2 касания тачпада [56..68]
    if let Some(touches) = &state.touch {
        for (idx, touch) in touches.iter().enumerate() {
            let base = 56 + idx * 6;
            buf[base] = u8::from(touch.active);
            buf[base + 1] = touch.id;
            buf[base + 2..base + 4].copy_from_slice(&touch.x.to_le_bytes());
            buf[base + 4..base + 6].copy_from_slice(&touch.y.to_le_bytes());
        }
    }

    // Метка времени движения (мкс) и датчики [68..100]
    buf[68..76].copy_from_slice(&timestamp_us.to_le_bytes());
    if let Some(raw) = &state.sensors {
        let motion = calibration.apply(raw);
        // Конвенция Cemuhook / PadTest для DualSense/DS4:
        // Accel: X = -ax, Y = -ay (на столе = -1g), Z = az
        // Gyro:  Pitch = gx, Yaw = -gy, Roll = -gz
        let accel = [-motion.accel_g[0], -motion.accel_g[1], motion.accel_g[2]];
        let gyro = [motion.gyro_dps[0], -motion.gyro_dps[1], -motion.gyro_dps[2]];
        buf[76..80].copy_from_slice(&accel[0].to_le_bytes());
        buf[80..84].copy_from_slice(&accel[1].to_le_bytes());
        buf[84..88].copy_from_slice(&accel[2].to_le_bytes());
        buf[88..92].copy_from_slice(&gyro[0].to_le_bytes());
        buf[92..96].copy_from_slice(&gyro[1].to_le_bytes());
        buf[96..100].copy_from_slice(&gyro[2].to_le_bytes());
    }

    finish_crc(&mut buf);
    buf
}

fn write_header(buf: &mut [u8], server_id: u32, msg_type: u32) {
    let payload_len = (buf.len() - HEADER_LEN) as u16;
    buf[0..4].copy_from_slice(&DSU_MAGIC_SERVER);
    buf[4..6].copy_from_slice(&DSU_VERSION.to_le_bytes());
    buf[6..8].copy_from_slice(&payload_len.to_le_bytes());
    buf[8..12].fill(0);
    buf[12..16].copy_from_slice(&server_id.to_le_bytes());
    buf[16..20].copy_from_slice(&msg_type.to_le_bytes());
}

fn write_slot_header(out: &mut [u8], meta: &DsuSlotMeta) {
    out[0] = meta.slot;
    if !meta.connected {
        out[1..11].fill(0);
        return;
    }
    out[1] = 2; // Connected
    out[2] = if meta.has_gyro { 2 } else { 1 };
    out[3] = match meta.bus {
        Bus::Usb => 1,
        Bus::Bluetooth => 2,
    };
    out[4..10].copy_from_slice(&meta.mac);
    out[10] = encode_battery(meta.battery.as_ref());
}

fn encode_battery(battery: Option<&Battery>) -> u8 {
    let Some(bat) = battery else {
        return 0x00;
    };
    match bat.status {
        ChargeStatus::Full => 0xEF,
        ChargeStatus::Charging => 0xEE,
        _ => match bat.percent {
            Some(0..=10) => 0x01,
            Some(11..=35) => 0x02,
            Some(36..=65) => 0x03,
            Some(66..=89) => 0x04,
            Some(90..=100) => 0x05,
            _ => 0x00,
        },
    }
}

fn dsu_crc(packet: &[u8]) -> u32 {
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(&packet[0..8]);
    hasher.update(&[0u8; 4]);
    hasher.update(&packet[12..]);
    hasher.finalize()
}

fn finish_crc(packet: &mut [u8]) {
    let crc = dsu_crc(packet);
    packet[8..12].copy_from_slice(&crc.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Buttons, RawSensors, ReportKind, Stick, Touch};

    fn make_client_packet(msg_type: u32, body: &[u8]) -> Vec<u8> {
        let mut pkt = vec![0u8; HEADER_LEN + 4 + body.len()];
        pkt[0..4].copy_from_slice(&DSU_MAGIC_CLIENT);
        pkt[4..6].copy_from_slice(&DSU_VERSION.to_le_bytes());
        pkt[6..8].copy_from_slice(&((4 + body.len()) as u16).to_le_bytes());
        pkt[12..16].copy_from_slice(&0x1234_5678u32.to_le_bytes());
        pkt[16..20].copy_from_slice(&msg_type.to_le_bytes());
        pkt[20..].copy_from_slice(body);
        finish_crc(&mut pkt);
        pkt
    }

    fn sample_meta() -> DsuSlotMeta {
        DsuSlotMeta {
            slot: 0,
            connected: true,
            has_gyro: true,
            bus: Bus::Bluetooth,
            mac: [0x11, 0x22, 0x33, 0x44, 0x55, 0x66],
            battery: Some(Battery {
                percent: Some(75),
                status: ChargeStatus::Discharging,
            }),
        }
    }

    #[test]
    fn parses_valid_client_packets_and_rejects_bad_crc() {
        let ver = make_client_packet(DSU_MSG_VERSION, &[]);
        assert_eq!(parse_dsu_request(&ver), Some(DsuRequest::Version));

        let mut bad = ver.clone();
        bad[8] ^= 0xFF;
        assert_eq!(parse_dsu_request(&bad), None);

        let info = make_client_packet(DSU_MSG_PORTS_INFO, &[2, 0, 0, 0, 0, 1]);
        assert_eq!(
            parse_dsu_request(&info),
            Some(DsuRequest::PortsInfo { slots: vec![0, 1] })
        );

        let sub = make_client_packet(DSU_MSG_PAD_DATA, &[1, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(
            parse_dsu_request(&sub),
            Some(DsuRequest::PadData {
                flags: 1,
                slot: 0,
                mac: [0; 6]
            })
        );

        let rumble = make_client_packet(DSU_MSG_RUMBLE, &[1, 0, 0, 0, 0, 0, 0, 0, 0, 200]);
        assert_eq!(
            parse_dsu_request(&rumble),
            Some(DsuRequest::Rumble {
                flags: 1,
                slot: 0,
                mac: [0; 6],
                motor: 0,
                strength: 200,
            })
        );
    }

    #[test]
    fn encodes_version_port_info_and_motor_count_with_valid_crc() {
        let v = encode_dsu_version(42);
        assert_eq!(&v[0..4], b"DSUS");
        assert_eq!(u16::from_le_bytes([v[6], v[7]]), 6);
        assert_eq!(u32::from_le_bytes([v[8], v[9], v[10], v[11]]), dsu_crc(&v));

        let meta = sample_meta();
        let p = encode_dsu_port_info(42, &meta);
        assert_eq!(p.len(), 32);
        assert_eq!(p[20], 0);
        assert_eq!(p[21], 2); // connected
        assert_eq!(p[22], 2); // full gyro
        assert_eq!(p[23], 2); // BT
        assert_eq!(&p[24..30], &meta.mac);
        assert_eq!(p[30], 0x04); // 75% -> High
        assert_eq!(u32::from_le_bytes([p[8], p[9], p[10], p[11]]), dsu_crc(&p));

        let m = encode_dsu_motor_count(42, &meta, 2);
        assert_eq!(m[31], 2);
        assert_eq!(u32::from_le_bytes([m[8], m[9], m[10], m[11]]), dsu_crc(&m));
    }

    #[test]
    fn encodes_pad_data_sticks_y_inverted_and_motion_axes() {
        let meta = sample_meta();
        let state = InputState {
            kind: ReportKind::BtFull,
            left_stick: Stick { x: 10, y: 20 },
            right_stick: Stick { x: 200, y: 250 },
            l2: 120,
            r2: 240,
            buttons: Buttons {
                dpad: Dpad::UpLeft,
                square: true,
                cross: false,
                circle: true,
                triangle: false,
                l1: true,
                r1: false,
                l2: true,
                r2: true,
                create: true,
                options: false,
                l3: false,
                r3: true,
                ps: true,
                touchpad: true,
                mic: false,
                fn1: false,
                fn2: false,
                back_left: false,
                back_right: false,
            },
            sensors: Some(RawSensors {
                gyro: [160, 320, -480],
                accel: [0, 8192, 0],
                timestamp: 1000,
            }),
            touch: Some([
                Touch {
                    active: true,
                    id: 7,
                    x: 960,
                    y: 540,
                },
                Touch {
                    active: false,
                    id: 0,
                    x: 0,
                    y: 0,
                },
            ]),
            battery: meta.battery.clone(),
        };
        let pkt = encode_dsu_pad_data(99, &meta, &state, &Calibration::default(), 12, 500_000);
        assert_eq!(pkt.len(), 100);
        assert_eq!(u16::from_le_bytes([pkt[6], pkt[7]]), 84);
        assert_eq!(
            u32::from_le_bytes([pkt[8], pkt[9], pkt[10], pkt[11]]),
            dsu_crc(&pkt)
        );
        // Up + Left + R3 + Share
        assert_eq!(pkt[36], 0x80 | 0x10 | 0x04 | 0x01);
        // Square + Circle + L1 + R2 + L2
        assert_eq!(pkt[37], 0x80 | 0x20 | 0x04 | 0x02 | 0x01);
        assert_eq!(pkt[38], 1);
        assert_eq!(pkt[39], 1);
        assert_eq!(pkt[40], 10);
        assert_eq!(pkt[41], 235); // 255 - 20
        assert_eq!(pkt[42], 200);
        assert_eq!(pkt[43], 5); // 255 - 250
        assert_eq!(pkt[54], 240); // R2
        assert_eq!(pkt[55], 120); // L2
        assert_eq!(pkt[56], 1); // touch 0 active
        assert_eq!(pkt[57], 7); // touch 0 id
        assert_eq!(u16::from_le_bytes([pkt[58], pkt[59]]), 960);
        assert_eq!(u16::from_le_bytes([pkt[60], pkt[61]]), 540);
        // On flat table DualSense accel Y = +1g -> DSU accel Y = -1g
        let accel_y = f32::from_le_bytes([pkt[80], pkt[81], pkt[82], pkt[83]]);
        assert!(
            (accel_y + 1.0).abs() < 0.01,
            "expected -1.0g, got {accel_y}"
        );
        let gyro_pitch = f32::from_le_bytes([pkt[88], pkt[89], pkt[90], pkt[91]]);
        let gyro_yaw = f32::from_le_bytes([pkt[92], pkt[93], pkt[94], pkt[95]]);
        assert!((gyro_pitch - 10.0).abs() < 0.01);
        assert!((gyro_yaw + 20.0).abs() < 0.01);
    }
}
