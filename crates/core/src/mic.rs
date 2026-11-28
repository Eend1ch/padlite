//! Кнопка и индикатор микрофона (SPEC, «Интерфейсы волны 2»).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MicLed {
    Off = 0,
    On = 1,
    Pulse = 2,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct MicButton {
    /// `None` до первого отчёта: уже зажатая кнопка не считается нажатием.
    was_down: Option<bool>,
}

impl MicButton {
    /// `true` на фронте нажатия.
    pub fn update(&mut self, down: bool) -> bool {
        self.was_down.replace(down) == Some(false) && down
    }
}

pub trait MicEndpoint {
    type Error;
    fn is_muted(&self) -> Result<bool, Self::Error>;
    fn set_muted(&mut self, muted: bool) -> Result<(), Self::Error>;
}

/// Переключает микрофон и возвращает новое состояние.
pub fn toggle_mic<M: MicEndpoint>(mic: &mut M) -> Result<bool, M::Error> {
    let muted = !mic.is_muted()?;
    mic.set_muted(muted)?;
    Ok(muted)
}

/// Индикатор горит, когда микрофон выключен. `None`: микрофона нет.
pub fn mic_led(muted: Option<bool>) -> MicLed {
    if muted == Some(true) {
        MicLed::On
    } else {
        MicLed::Off
    }
}
