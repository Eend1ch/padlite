//! Протокол USB/IP v1.1.1 (сериализация и разбор без сети и Windows API).
//!
//! Спецификация: Linux kernel `docs/usb/usbip_protocol.html`.
//! Все поля протокола USB/IP передаются в сетевом порядке байтов (big-endian),
//! кроме 8-байтного USB `setup`-пакета внутри URB (он остаётся USB little-endian).

pub const USBIP_VERSION: u16 = 0x0111;
pub const USBIP_PORT: u16 = 3240;

pub const OP_REQ_DEVLIST: u16 = 0x8005;
pub const OP_REP_DEVLIST: u16 = 0x0005;
pub const OP_REQ_IMPORT: u16 = 0x8003;
pub const OP_REP_IMPORT: u16 = 0x0003;

pub const USBIP_CMD_SUBMIT: u32 = 1;
pub const USBIP_CMD_UNLINK: u32 = 2;
pub const USBIP_RET_SUBMIT: u32 = 3;
pub const USBIP_RET_UNLINK: u32 = 4;

pub const USBIP_DIR_OUT: u32 = 0;
pub const USBIP_DIR_IN: u32 = 1;

/// USB STALL / EPIPE.
pub const USBIP_EPIPE: i32 = -32;
/// Отменённый URB (`CMD_UNLINK`).
pub const USBIP_ECONNRESET: i32 = -104;
/// Значение `number_of_packets` для неизохронных URB.
pub const USBIP_ISO_NONE: i32 = -1;
/// USB 2.0 High-Speed.
pub const USBIP_SPEED_HIGH: u32 = 3;

/// Описание экспортируемого USB-устройства в ответах `DEVLIST` и `IMPORT`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsbIpDeviceInfo {
    pub path: &'static str,
    pub busid: &'static str,
    pub busnum: u32,
    pub devnum: u32,
    pub speed: u32,
    pub vid: u16,
    pub pid: u16,
    pub bcd_device: u16,
    pub dev_class: u8,
    pub dev_subclass: u8,
    pub dev_protocol: u8,
    pub configuration_value: u8,
    pub num_configurations: u8,
    pub interfaces: &'static [(u8, u8, u8)],
}

impl UsbIpDeviceInfo {
    /// Упаковывает фиксированную 312-байтную структуру `usbip_usb_device` (плюс интерфейсы для `DEVLIST`).
    pub fn pack(&self, with_interfaces: bool) -> Vec<u8> {
        let extra = if with_interfaces {
            self.interfaces.len() * 4
        } else {
            0
        };
        let mut out = Vec::with_capacity(312 + extra);
        let mut path_buf = [0u8; 256];
        let pb = self.path.as_bytes();
        let pn = pb.len().min(path_buf.len());
        path_buf[..pn].copy_from_slice(&pb[..pn]);
        out.extend_from_slice(&path_buf);

        let mut bus_buf = [0u8; 32];
        let bb = self.busid.as_bytes();
        let bn = bb.len().min(bus_buf.len());
        bus_buf[..bn].copy_from_slice(&bb[..bn]);
        out.extend_from_slice(&bus_buf);

        out.extend_from_slice(&self.busnum.to_be_bytes());
        out.extend_from_slice(&self.devnum.to_be_bytes());
        out.extend_from_slice(&self.speed.to_be_bytes());
        out.extend_from_slice(&self.vid.to_be_bytes());
        out.extend_from_slice(&self.pid.to_be_bytes());
        out.extend_from_slice(&self.bcd_device.to_be_bytes());
        out.push(self.dev_class);
        out.push(self.dev_subclass);
        out.push(self.dev_protocol);
        out.push(self.configuration_value);
        out.push(self.num_configurations);
        out.push(self.interfaces.len() as u8);

        if with_interfaces {
            for &(cls, sub, proto) in self.interfaces {
                out.extend_from_slice(&[cls, sub, proto, 0]);
            }
        }
        out
    }

    pub fn encode_devlist_reply(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(12 + 312 + self.interfaces.len() * 4);
        out.extend_from_slice(&USBIP_VERSION.to_be_bytes());
        out.extend_from_slice(&OP_REP_DEVLIST.to_be_bytes());
        out.extend_from_slice(&0u32.to_be_bytes()); // status = OK
        out.extend_from_slice(&1u32.to_be_bytes()); // 1 device
        out.extend_from_slice(&self.pack(true));
        out
    }

    pub fn encode_import_reply(&self, ok: bool) -> Vec<u8> {
        let mut out = Vec::with_capacity(if ok { 8 + 312 } else { 8 });
        out.extend_from_slice(&USBIP_VERSION.to_be_bytes());
        out.extend_from_slice(&OP_REP_IMPORT.to_be_bytes());
        out.extend_from_slice(&(if ok { 0u32 } else { 1u32 }).to_be_bytes());
        if ok {
            out.extend_from_slice(&self.pack(false));
        }
        out
    }
}

/// Разбор 8-байтного заголовка этапа рукопожатия (`OP_REQ_*`).
pub fn parse_op_header(buf: &[u8; 8]) -> (u16, u16, u32) {
    let version = u16::from_be_bytes([buf[0], buf[1]]);
    let code = u16::from_be_bytes([buf[2], buf[3]]);
    let status = u32::from_be_bytes([buf[4], buf[5], buf[6], buf[7]]);
    (version, code, status)
}

/// Дескриптор одного изохронного пакета (16 байт в потоке USB/IP).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsbIpIsoPacket {
    pub offset: u32,
    pub length: u32,
    pub actual_length: u32,
    pub status: i32,
}

impl UsbIpIsoPacket {
    pub fn from_bytes(b: &[u8; 16]) -> Self {
        Self {
            offset: u32::from_be_bytes([b[0], b[1], b[2], b[3]]),
            length: u32::from_be_bytes([b[4], b[5], b[6], b[7]]),
            actual_length: u32::from_be_bytes([b[8], b[9], b[10], b[11]]),
            status: i32::from_be_bytes([b[12], b[13], b[14], b[15]]),
        }
    }

    pub fn write_to(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.offset.to_be_bytes());
        out.extend_from_slice(&self.length.to_be_bytes());
        out.extend_from_slice(&self.actual_length.to_be_bytes());
        out.extend_from_slice(&self.status.to_be_bytes());
    }
}

/// Разобранный 48-байтный заголовок URB.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsbIpHeader {
    Submit {
        seqnum: u32,
        devid: u32,
        direction: u32,
        ep: u32,
        transfer_flags: u32,
        buffer_length: u32,
        start_frame: i32,
        number_of_packets: i32,
        interval: u32,
        setup: [u8; 8],
    },
    Unlink {
        seqnum: u32,
        unlink_seqnum: u32,
    },
}

pub fn parse_urb_header(h: &[u8; 48]) -> Option<UsbIpHeader> {
    let u32_at = |o: usize| u32::from_be_bytes([h[o], h[o + 1], h[o + 2], h[o + 3]]);
    let i32_at = |o: usize| i32::from_be_bytes([h[o], h[o + 1], h[o + 2], h[o + 3]]);

    let command = u32_at(0);
    let seqnum = u32_at(4);
    match command {
        USBIP_CMD_SUBMIT => {
            let mut setup = [0u8; 8];
            setup.copy_from_slice(&h[40..48]);
            Some(UsbIpHeader::Submit {
                seqnum,
                devid: u32_at(8),
                direction: u32_at(12),
                ep: u32_at(16),
                transfer_flags: u32_at(20),
                buffer_length: u32_at(24),
                start_frame: i32_at(28),
                number_of_packets: i32_at(32),
                interval: u32_at(36),
                setup,
            })
        }
        USBIP_CMD_UNLINK => Some(UsbIpHeader::Unlink {
            seqnum,
            unlink_seqnum: u32_at(20),
        }),
        _ => None,
    }
}

/// Упаковывает ответ `USBIP_RET_SUBMIT`.
#[allow(clippy::too_many_arguments)]
pub fn encode_ret_submit(
    seqnum: u32,
    direction: u32,
    status: i32,
    actual_length: i32,
    start_frame: i32,
    error_count: i32,
    data: &[u8],
    iso: Option<&[UsbIpIsoPacket]>,
) -> Vec<u8> {
    let iso_count = iso.map_or(USBIP_ISO_NONE, |p| p.len() as i32);
    let payload_len = if direction == USBIP_DIR_IN {
        data.len()
    } else {
        0
    };
    let iso_bytes = iso.map_or(0, |p| p.len() * 16);
    let mut out = Vec::with_capacity(48 + payload_len + iso_bytes);
    out.extend_from_slice(&USBIP_RET_SUBMIT.to_be_bytes());
    out.extend_from_slice(&seqnum.to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes()); // devid
    out.extend_from_slice(&0u32.to_be_bytes()); // direction (0 в RET_SUBMIT)
    out.extend_from_slice(&0u32.to_be_bytes()); // ep
    out.extend_from_slice(&status.to_be_bytes());
    out.extend_from_slice(&actual_length.to_be_bytes());
    out.extend_from_slice(&start_frame.to_be_bytes());
    out.extend_from_slice(&iso_count.to_be_bytes());
    out.extend_from_slice(&error_count.to_be_bytes());
    out.extend_from_slice(&[0u8; 8]); // padding
    if direction == USBIP_DIR_IN && !data.is_empty() {
        out.extend_from_slice(data);
    }
    if let Some(packets) = iso {
        for p in packets {
            p.write_to(&mut out);
        }
    }
    out
}

/// Упаковывает ответ `USBIP_RET_UNLINK` (48 байт).
pub fn encode_ret_unlink(seqnum: u32, status: i32) -> [u8; 48] {
    let mut out = [0u8; 48];
    out[0..4].copy_from_slice(&USBIP_RET_UNLINK.to_be_bytes());
    out[4..8].copy_from_slice(&seqnum.to_be_bytes());
    out[20..24].copy_from_slice(&status.to_be_bytes());
    out
}

/// Разбирает номер порта из вывода `usbip.exe attach -r 127.0.0.1 -b 1-1`.
pub fn parse_usbip_port(output: &str) -> Option<u32> {
    output
        .split_whitespace()
        .find_map(|w| w.parse::<u32>().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_devlist_and_import_replies() {
        let info = UsbIpDeviceInfo {
            path: "/sys/devices/padlite/virtual-dualsense",
            busid: "1-1",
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
            interfaces: &[(1, 1, 0), (1, 2, 0), (1, 2, 0), (3, 0, 0)],
        };
        let devlist = info.encode_devlist_reply();
        assert_eq!(devlist.len(), 12 + 312 + 16);
        assert_eq!(u16::from_be_bytes([devlist[0], devlist[1]]), USBIP_VERSION);
        assert_eq!(u16::from_be_bytes([devlist[2], devlist[3]]), OP_REP_DEVLIST);
        assert_eq!(
            u32::from_be_bytes([devlist[8], devlist[9], devlist[10], devlist[11]]),
            1
        );

        let imp_ok = info.encode_import_reply(true);
        assert_eq!(imp_ok.len(), 8 + 312);
        let imp_err = info.encode_import_reply(false);
        assert_eq!(imp_err.len(), 8);
        assert_eq!(
            u32::from_be_bytes([imp_err[4], imp_err[5], imp_err[6], imp_err[7]]),
            1
        );
    }

    #[test]
    fn parses_urb_headers_and_builds_ret_submit() {
        let mut h = [0u8; 48];
        h[0..4].copy_from_slice(&USBIP_CMD_SUBMIT.to_be_bytes());
        h[4..8].copy_from_slice(&77u32.to_be_bytes());
        h[12..16].copy_from_slice(&USBIP_DIR_IN.to_be_bytes());
        h[16..20].copy_from_slice(&4u32.to_be_bytes());
        h[24..28].copy_from_slice(&64u32.to_be_bytes());
        h[32..36].copy_from_slice(&USBIP_ISO_NONE.to_be_bytes());
        h[40..48].copy_from_slice(&[0x80, 0x06, 0x00, 0x01, 0x00, 0x00, 0x12, 0x00]);
        let parsed = parse_urb_header(&h).unwrap();
        assert!(matches!(
            parsed,
            UsbIpHeader::Submit {
                seqnum: 77,
                direction: USBIP_DIR_IN,
                ep: 4,
                buffer_length: 64,
                number_of_packets: -1,
                ..
            }
        ));

        let ret = encode_ret_submit(77, USBIP_DIR_IN, 0, 4, 0, 0, &[1, 2, 3, 4], None);
        assert_eq!(ret.len(), 52);
        assert_eq!(&ret[48..52], &[1, 2, 3, 4]);

        let unl = encode_ret_unlink(88, USBIP_ECONNRESET);
        assert_eq!(
            i32::from_be_bytes([unl[20], unl[21], unl[22], unl[23]]),
            USBIP_ECONNRESET
        );
    }

    #[test]
    fn parses_usbip_attach_port() {
        assert_eq!(parse_usbip_port("successfully attached to port 2"), Some(2));
        assert_eq!(parse_usbip_port("port 0"), Some(0));
        assert_eq!(parse_usbip_port("error: connection refused"), None);
    }
}
