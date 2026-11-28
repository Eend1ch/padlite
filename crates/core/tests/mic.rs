//! synthetic: логика кнопки микрофона с поддельным аудиоустройством.
//! Настоящий Core Audio и индикатор проверяются только вручную.

use padlite_core::{mic_led, toggle_mic, MicButton, MicEndpoint, MicLed};

fn run(states: &[bool]) -> Vec<bool> {
    let mut b = MicButton::default();
    states.iter().map(|&down| b.update(down)).collect()
}

#[test]
fn fires_only_on_press_edge() {
    assert_eq!(
        run(&[false, true, true, true, false, false, true, false, true]),
        [false, true, false, false, false, false, true, false, true]
    );
}

#[test]
fn held_on_first_call_is_not_an_edge() {
    assert_eq!(
        run(&[true, true, false, true, true]),
        [false, false, false, true, false]
    );
}

#[test]
fn never_pressed_never_fires() {
    assert!(run(&[false; 100]).iter().all(|&f| !f));
}

#[derive(Debug, PartialEq)]
enum Fail {
    Read,
    Write,
}

struct Fake {
    muted: bool,
    fail_read: bool,
    fail_write: bool,
    writes: Vec<bool>,
}

fn fake(muted: bool) -> Fake {
    Fake {
        muted,
        fail_read: false,
        fail_write: false,
        writes: Vec::new(),
    }
}

impl MicEndpoint for Fake {
    type Error = Fail;

    fn is_muted(&self) -> Result<bool, Fail> {
        if self.fail_read {
            Err(Fail::Read)
        } else {
            Ok(self.muted)
        }
    }

    fn set_muted(&mut self, muted: bool) -> Result<(), Fail> {
        self.writes.push(muted);
        if self.fail_write {
            return Err(Fail::Write);
        }
        self.muted = muted;
        Ok(())
    }
}

#[test]
fn toggle_returns_new_state_and_writes_once() {
    for start in [false, true] {
        let mut m = fake(start);
        assert_eq!(toggle_mic(&mut m), Ok(!start));
        assert_eq!(m.muted, !start);
        assert_eq!(m.writes, [!start]);
        assert_eq!(toggle_mic(&mut m), Ok(start));
        assert_eq!(m.writes, [!start, start]);
    }
}

#[test]
fn toggle_follows_external_change() {
    let mut m = fake(false);
    assert_eq!(toggle_mic(&mut m), Ok(true));
    m.muted = false; // изменили из Windows
    assert_eq!(toggle_mic(&mut m), Ok(true));
}

#[test]
fn read_error_writes_nothing() {
    let mut m = fake(false);
    m.fail_read = true;
    assert_eq!(toggle_mic(&mut m), Err(Fail::Read));
    assert!(m.writes.is_empty());
}

#[test]
fn write_error_is_returned() {
    let mut m = fake(false);
    m.fail_write = true;
    assert_eq!(toggle_mic(&mut m), Err(Fail::Write));
    assert!(!m.muted);
}

#[test]
fn led_follows_mute_state() {
    assert_eq!(mic_led(Some(true)), MicLed::On);
    assert_eq!(mic_led(Some(false)), MicLed::Off);
    assert_eq!(mic_led(None), MicLed::Off);
}
