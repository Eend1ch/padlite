//! synthetic: все отчёты здесь придуманы по docs/protocol.md §3 и docs/SPEC.md.
//! Они не доказывают, что разбор работает на настоящем геймпаде.
#![allow(dead_code)]

use padlite_core::{Buttons, Dpad};

pub const PREFIX_INPUT: u8 = 0xA1;
pub const PREFIX_OUTPUT: u8 = 0xA2;
pub const PREFIX_FEATURE: u8 = 0xA3;

pub fn crc(prefix: u8, data: &[u8]) -> u32 {
    let mut h = crc32fast::Hasher::new();
    h.update(&[prefix]);
    h.update(data);
    h.finalize()
}

/// Записывает CRC (LE) в `r[at..at+4]` по байтам `r[..at]`.
pub fn seal(r: &mut [u8], prefix: u8, at: usize) {
    let c = crc(prefix, &r[..at]);
    r[at..at + 4].copy_from_slice(&c.to_le_bytes());
}

/// synthetic USB 0x01: нули, крестовина отпущена, касаний нет.
pub fn usb_report() -> Vec<u8> {
    let mut r = vec![0u8; 64];
    r[0] = 0x01;
    idle_block(&mut r[1..]);
    r
}

/// synthetic BT 0x31. CRC НЕ записан: после правок вызвать `seal_bt`.
pub fn bt_full_unsealed() -> Vec<u8> {
    let mut r = vec![0u8; 78];
    r[0] = 0x31;
    idle_block(&mut r[2..]);
    r
}

pub fn seal_bt(r: &mut [u8]) {
    seal(r, PREFIX_INPUT, 74);
}

/// synthetic BT простой 0x01 из 10 байт.
pub fn bt_simple() -> Vec<u8> {
    vec![0x01, 0x80, 0x80, 0x80, 0x80, 0x08, 0, 0, 0, 0]
}

fn idle_block(b: &mut [u8]) {
    b[0..4].fill(0x80);
    b[7] = 0x08;
    b[32] = 0x80;
    b[36] = 0x80;
}

pub fn no_buttons() -> Buttons {
    Buttons {
        dpad: Dpad::None,
        square: false,
        cross: false,
        circle: false,
        triangle: false,
        l1: false,
        r1: false,
        l2: false,
        r2: false,
        create: false,
        options: false,
        l3: false,
        r3: false,
        ps: false,
        touchpad: false,
        mic: false,
        fn1: false,
        fn2: false,
        back_left: false,
        back_right: false,
    }
}

/// Детерминированный генератор мусора (xorshift64).
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn bytes(&mut self, len: usize) -> Vec<u8> {
        (0..len).map(|_| (self.next() >> 24) as u8).collect()
    }
}
