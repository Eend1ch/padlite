//! synthetic: эталонные выходные отчёты посчитаны вручную по docs/protocol.md §4 и
//! docs/SPEC.md «Интерфейсы волны 2». Настоящих выходных дампов нет: тесты не
//! доказывают, что геймпад эти байты принимает.
mod common;

use common::*;
use padlite_core::*;
use std::time::Duration;

/// 47-байтовый блок из пар (смещение в блоке, значение).
fn block(set: &[(usize, u8)]) -> [u8; 47] {
    let mut b = [0u8; 47];
    for &(at, v) in set {
        b[at] = v;
    }
    b
}

fn usb(b: &[u8; 47]) -> Vec<u8> {
    let mut r = vec![0x02];
    r.extend_from_slice(b);
    assert_eq!(r.len(), 48);
    r
}

fn bt(b: &[u8; 47], seq_byte: u8) -> Vec<u8> {
    let mut r = vec![0u8; 78];
    r[0] = 0x31;
    r[1] = seq_byte;
    r[2] = 0x10;
    r[3..50].copy_from_slice(b);
    seal(&mut r, PREFIX_OUTPUT, 74);
    r
}

/// Проверяет отчёт целиком на обеих шинах.
#[track_caller]
fn check(cmd: &OutputCommand, set: &[(usize, u8)]) {
    let b = block(set);
    assert_eq!(build_output(cmd, Bus::Usb, 0), Ok(usb(&b)), "USB {cmd:?}");
    assert_eq!(
        build_output(cmd, Bus::Bluetooth, 5),
        Ok(bt(&b, 0x50)),
        "BT {cmd:?}"
    );
}

#[test]
fn empty_command_sets_no_flags() {
    check(&OutputCommand::default(), &[]);
}

#[test]
fn rumble_mode_without_rumble_sets_nothing() {
    let cmd = OutputCommand {
        rumble_mode: RumbleMode::V2,
        ..Default::default()
    };
    check(&cmd, &[]);
}

#[test]
fn rumble_legacy() {
    assert_eq!(RumbleMode::default(), RumbleMode::Legacy);
    let cmd = OutputCommand {
        rumble: Some(Rumble {
            left: 0xFF,
            right: 0x01,
        }),
        ..Default::default()
    };
    // flag0 = 0x03, правый мотор в 2, левый в 3, без масштаба.
    check(&cmd, &[(0, 0x03), (2, 0x01), (3, 0xFF)]);
}

#[test]
fn rumble_v2() {
    let cmd = OutputCommand {
        rumble: Some(Rumble {
            left: 0x11,
            right: 0xEE,
        }),
        rumble_mode: RumbleMode::V2,
        ..Default::default()
    };
    check(&cmd, &[(0, 0x02), (2, 0xEE), (3, 0x11), (38, 0x04)]);
}

#[test]
fn rumble_stop_still_sets_flags() {
    let mut cmd = OutputCommand {
        rumble: Some(Rumble::default()),
        ..Default::default()
    };
    check(&cmd, &[(0, 0x03)]);
    cmd.rumble_mode = RumbleMode::V2;
    check(&cmd, &[(0, 0x02), (38, 0x04)]);
}

#[test]
fn right_trigger_only() {
    let cmd = OutputCommand {
        right_trigger: Some(TriggerEffect::Weapon {
            start: 2,
            end: 8,
            strength: 5,
        }),
        ..Default::default()
    };
    check(
        &cmd,
        &[(0, 0x04), (10, 0x25), (11, 0x04), (12, 0x01), (13, 0x04)],
    );
}

#[test]
fn left_trigger_only() {
    let cmd = OutputCommand {
        left_trigger: Some(TriggerEffect::Vibration {
            position: 8,
            amplitude: 8,
            frequency: 255,
        }),
        ..Default::default()
    };
    // Левый триггер 21..32, p9 это байт 30.
    check(
        &cmd,
        &[(0, 0x08), (21, 0x26), (23, 0x03), (27, 0x3F), (30, 0xFF)],
    );
}

#[test]
fn trigger_off_is_sent_with_flag() {
    let cmd = OutputCommand {
        right_trigger: Some(TriggerEffect::Off),
        left_trigger: Some(TriggerEffect::Off),
        ..Default::default()
    };
    check(&cmd, &[(0, 0x0C), (10, 0x05), (21, 0x05)]);
}

#[test]
fn mic_led_values() {
    for (led, v) in [(MicLed::Off, 0u8), (MicLed::On, 1), (MicLed::Pulse, 2)] {
        assert_eq!(led as u8, v);
        let cmd = OutputCommand {
            mic_led: Some(led),
            ..Default::default()
        };
        check(&cmd, &[(1, 0x01), (8, v)]);
    }
}

#[test]
fn lightbar_only() {
    let cmd = OutputCommand {
        lightbar: Some([0x12, 0x34, 0x56]),
        ..Default::default()
    };
    check(&cmd, &[(1, 0x04), (44, 0x12), (45, 0x34), (46, 0x56)]);
    let black = OutputCommand {
        lightbar: Some([0, 0, 0]),
        ..Default::default()
    };
    check(&black, &[(1, 0x04)]);
}

#[test]
fn player_leds_keep_five_bits() {
    for (given, sent) in [
        (0x00u8, 0x00u8),
        (0x04, 0x04),
        (0x1F, 0x1F),
        (0x20, 0x00),
        (0xFF, 0x1F),
        (0xEA, 0x0A),
    ] {
        let cmd = OutputCommand {
            player_leds: Some(given),
            ..Default::default()
        };
        check(&cmd, &[(1, 0x10), (43, sent)]);
    }
}

#[test]
fn lightbar_reset_variants() {
    let setup = OutputCommand {
        lightbar_reset: Some(LightbarReset::Setup),
        ..Default::default()
    };
    check(&setup, &[(38, 0x02), (41, 0x02)]);
    let release = OutputCommand {
        lightbar_reset: Some(LightbarReset::ReleaseLeds),
        ..Default::default()
    };
    check(&release, &[(1, 0x08)]);
}

#[test]
fn all_fields_together() {
    let cmd = OutputCommand {
        rumble: Some(Rumble {
            left: 10,
            right: 20,
        }),
        rumble_mode: RumbleMode::V2,
        right_trigger: Some(TriggerEffect::Feedback {
            position: 0,
            strength: 8,
        }),
        left_trigger: Some(TriggerEffect::Galloping {
            start: 1,
            end: 6,
            first: 2,
            second: 5,
            frequency: 20,
        }),
        mic_led: Some(MicLed::Pulse),
        lightbar: Some([1, 2, 3]),
        player_leds: Some(0x15),
        lightbar_reset: Some(LightbarReset::Setup),
    };
    check(
        &cmd,
        &[
            (0, 0x0E),
            (1, 0x15),
            (2, 20),
            (3, 10),
            (8, 2),
            (10, 0x21),
            (11, 0xFF),
            (12, 0x03),
            (13, 0xFF),
            (14, 0xFF),
            (15, 0xFF),
            (16, 0x3F),
            (21, 0x23),
            (22, 0x42),
            (24, 0x15),
            (25, 20),
            (38, 0x06),
            (41, 0x02),
            (43, 0x15),
            (44, 1),
            (45, 2),
            (46, 3),
        ],
    );
}

#[test]
fn bt_seq_uses_low_nibble_and_usb_ignores_it() {
    let cmd = OutputCommand {
        lightbar: Some([9, 8, 7]),
        ..Default::default()
    };
    let b = block(&[(1, 0x04), (44, 9), (45, 8), (46, 7)]);
    for seq in 0..=255u8 {
        assert_eq!(build_output(&cmd, Bus::Usb, seq), Ok(usb(&b)), "seq {seq}");
        assert_eq!(
            build_output(&cmd, Bus::Bluetooth, seq),
            Ok(bt(&b, (seq & 0x0F) << 4)),
            "seq {seq}"
        );
    }
}

#[test]
fn bt_crc_covers_output_prefix_and_first_74_bytes() {
    let r = build_output(&OutputCommand::default(), Bus::Bluetooth, 1).unwrap();
    assert_eq!(r.len(), 78);
    assert_eq!(r[74..78], crc(0xA2, &r[..74]).to_le_bytes());
}

#[test]
fn invalid_trigger_rejects_whole_command() {
    let bad = TriggerEffect::Feedback {
        position: 10,
        strength: 1,
    };
    for bus in [Bus::Usb, Bus::Bluetooth] {
        for (right, left) in [
            (Some(bad.clone()), None),
            (None, Some(bad.clone())),
            (Some(TriggerEffect::Off), Some(bad.clone())),
        ] {
            let cmd = OutputCommand {
                lightbar: Some([1, 1, 1]),
                right_trigger: right,
                left_trigger: left,
                ..Default::default()
            };
            assert_eq!(build_output(&cmd, bus, 0), Err(TriggerError));
        }
    }
}

#[test]
fn reset_command_fields() {
    for mode in [RumbleMode::Legacy, RumbleMode::V2] {
        assert_eq!(
            reset_command(mode),
            OutputCommand {
                rumble: Some(Rumble { left: 0, right: 0 }),
                rumble_mode: mode,
                right_trigger: Some(TriggerEffect::Off),
                left_trigger: Some(TriggerEffect::Off),
                mic_led: Some(MicLed::Off),
                lightbar: None,
                player_leds: Some(0),
                lightbar_reset: Some(LightbarReset::ReleaseLeds),
            }
        );
    }
}

#[test]
fn reset_command_bytes() {
    // flag1: mic 0x01 | release 0x08 | players 0x10; флаг цвета 0x04 не ставится.
    check(
        &reset_command(RumbleMode::Legacy),
        &[(0, 0x0F), (1, 0x19), (10, 0x05), (21, 0x05)],
    );
    check(
        &reset_command(RumbleMode::V2),
        &[(0, 0x0E), (1, 0x19), (10, 0x05), (21, 0x05), (38, 0x04)],
    );
}

/// synthetic feature 0x20 с заданной версией обновления.
fn firmware(len: usize, version: u16) -> Vec<u8> {
    let mut r = vec![0u8; len.max(46)];
    r[0] = 0x20;
    r[44..46].copy_from_slice(&version.to_le_bytes());
    r.truncate(len);
    r
}

#[test]
fn rumble_mode_threshold() {
    use RumbleMode::{Legacy, V2};
    for (version, mode) in [
        (0x0000u16, Legacy),
        (0x0215, Legacy),
        (0x0223, Legacy),
        (0x0224, V2),
        (0x0225, V2),
        // порядок байтов: 0x2402 больше порога, 0x0124 меньше
        (0x2402, V2),
        (0x0124, Legacy),
        (0xFFFF, V2),
    ] {
        for len in [46, 64, 100] {
            let f = firmware(len, version);
            assert_eq!(
                rumble_mode(Model::DualSense, Some(&f)),
                mode,
                "версия {version:#06x}, длина {len}"
            );
        }
    }
}

#[test]
fn rumble_mode_truncated_or_foreign_firmware_is_legacy() {
    assert_eq!(rumble_mode(Model::DualSense, None), RumbleMode::Legacy);
    for len in 0..46 {
        let f = firmware(len, 0xFFFF);
        assert_eq!(
            rumble_mode(Model::DualSense, Some(&f)),
            RumbleMode::Legacy,
            "длина {len}"
        );
    }
    for id in [0x00u8, 0x05, 0x09, 0x31, 0xFF] {
        let mut f = firmware(64, 0xFFFF);
        f[0] = id;
        assert_eq!(
            rumble_mode(Model::DualSense, Some(&f)),
            RumbleMode::Legacy,
            "ID {id}"
        );
    }
}

#[test]
fn rumble_mode_edge_is_always_v2() {
    let old = firmware(64, 0);
    for f in [None, Some(&old[..]), Some(&[][..]), Some(&[0xFF; 3][..])] {
        assert_eq!(rumble_mode(Model::DualSenseEdge, f), RumbleMode::V2);
    }
}

#[test]
fn rumble_mode_garbage_does_not_panic() {
    let mut rng = Rng(0xF1F1_2024);
    for _ in 0..5000 {
        let len = (rng.next() % 90) as usize;
        let mut f = rng.bytes(len);
        if len > 0 && rng.next().is_multiple_of(2) {
            f[0] = 0x20;
        }
        let v2 = f.len() >= 46 && f[0] == 0x20 && u16::from_le_bytes([f[44], f[45]]) >= 0x0224;
        let expected = if v2 {
            RumbleMode::V2
        } else {
            RumbleMode::Legacy
        };
        assert_eq!(rumble_mode(Model::DualSense, Some(&f)), expected);
    }
}

#[test]
fn player_patterns() {
    let expected = [0x00u8, 0x04, 0x0A, 0x15, 0x1B, 0x1F];
    for n in 0..=255u8 {
        assert_eq!(
            player_pattern(n),
            expected.get(usize::from(n)).copied(),
            "n {n}"
        );
    }
}

#[test]
fn rumble_duration_is_capped() {
    let max = Duration::from_secs(5);
    assert_eq!(MAX_RUMBLE, max);
    for d in [
        Duration::ZERO,
        Duration::from_millis(1),
        Duration::from_secs(1),
        max - Duration::from_nanos(1),
        max,
    ] {
        assert_eq!(rumble_duration(d), d);
    }
    for d in [
        max + Duration::from_nanos(1),
        Duration::from_secs(3600),
        Duration::MAX,
    ] {
        assert_eq!(rumble_duration(d), max);
    }
}

#[test]
fn write_allowed_truth_table() {
    for requested in [false, true] {
        for seen in [false, true] {
            assert!(write_allowed(Bus::Usb, requested, seen));
            assert_eq!(
                write_allowed(Bus::Bluetooth, requested, seen),
                requested || seen,
                "requested {requested}, seen {seen}"
            );
        }
    }
}
