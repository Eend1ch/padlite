//! MAC геймпада: нужен только для склейки USB и BT и для вычистки дампов.

/// Порядок байтов как при печати. `Debug` не показывает значение.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Mac([u8; 6]);

impl std::fmt::Debug for Mac {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Mac(скрыт)")
    }
}

impl Mac {
    pub fn new(bytes: [u8; 6]) -> Option<Mac> {
        (bytes != [0; 6]).then_some(Mac(bytes))
    }

    pub fn from_serial(s: &str) -> Option<Mac> {
        let mut digits = s.chars().filter(|c| !matches!(c, ':' | '-'));
        let mut bytes = [0u8; 6];
        for byte in &mut bytes {
            let high = digits.next()?.to_digit(16)?;
            let low = digits.next()?.to_digit(16)?;
            *byte = (high * 16 + low) as u8;
        }
        if digits.next().is_some() {
            return None;
        }
        Mac::new(bytes)
    }

    /// Feature `0x09`: MAC в байтах 1..7 в обратном порядке.
    pub fn from_pairing_report(r: &[u8]) -> Option<Mac> {
        if r.first() != Some(&0x09) {
            return None;
        }
        let mut bytes: [u8; 6] = r.get(1..7)?.try_into().ok()?;
        bytes.reverse();
        Mac::new(bytes)
    }

    /// Адрес для вызовов Windows Bluetooth (`BTH_ADDR`). Не выводить и не сохранять.
    pub fn address(&self) -> u64 {
        self.0.iter().fold(0, |a, &b| a << 8 | u64::from(b))
    }

    pub(crate) fn bytes(&self) -> [u8; 6] {
        self.0
    }
}
