use padlite_core::*;
use std::fmt::Debug;

#[test]
fn vendor_id() {
    assert_eq!(VENDOR_ID, 0x054C);
}

#[test]
fn known_devices() {
    assert_eq!(identify(0x054C, 0x0CE6), Some(Model::DualSense));
    assert_eq!(identify(0x054C, 0x0DF2), Some(Model::DualSenseEdge));
    assert_eq!(identify(0x054C, 0x05C4), Some(Model::DualShock4));
    assert_eq!(identify(0x054C, 0x09CC), Some(Model::DualShock4));
    assert_eq!(identify(0x057E, 0x2009), Some(Model::SwitchPro));

    assert!(Model::DualSense.is_verified());
    assert!(!Model::DualSenseEdge.is_verified());
    assert!(!Model::DualShock4.is_verified());
    assert!(!Model::SwitchPro.is_verified());
    assert!(!Model::GenericHid.is_verified());

    assert!(Model::DualSenseEdge.capabilities().extra_buttons);
    assert!(!Model::DualShock4.capabilities().adaptive_triggers);
    assert!(!Model::DualShock4.capabilities().audio_haptics);
    assert!(Model::DualShock4.capabilities().lightbar);
    assert!(Model::SwitchPro.capabilities().gyro);

    // Сторонний HID-геймпад (Usage Page 0x01, Usage 0x05)
    assert_eq!(
        identify_hid(0x2DC8, 0x6001, 0x01, 0x05),
        Some(Model::GenericHid)
    );
    // Родные контроллеры Microsoft Xbox не перехватываются как Generic HID
    assert_eq!(identify_hid(0x045E, 0x02EA, 0x01, 0x05), None);
}

#[test]
fn foreign_devices() {
    // Нули, переставленные VID/PID, чужой производитель с тем же PID
    for (vid, pid) in [
        (0x054C, 0x0000),
        (0x054C, 0xFFFF),
        (0x0000, 0x0000),
        (0x0CE6, 0x054C),
        (0x045E, 0x0CE6),
        (0x045E, 0x0DF2),
    ] {
        assert_eq!(identify(vid, pid), None, "{vid:04x}:{pid:04x}");
    }
}

/// Проверка компиляцией: требуемые спецификацией derive.
#[test]
fn required_traits() {
    fn data<T: Debug + Clone + PartialEq>() {}
    fn small<T: Debug + Clone + PartialEq + Copy + Eq>() {}

    data::<InputState>();
    data::<Stick>();
    data::<RawSensors>();
    data::<Touch>();
    data::<Buttons>();
    data::<Battery>();
    data::<Motion>();
    data::<Connection>();
    data::<Pad>();

    small::<Model>();
    small::<Bus>();
    small::<ParseError>();
    small::<ReportKind>();
    small::<Dpad>();
    small::<ChargeStatus>();
    small::<Change>();
    small::<Mac>();
    small::<PadId>();
}
