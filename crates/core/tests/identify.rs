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
}

#[test]
fn foreign_devices() {
    // DualShock 4, нули, переставленные VID/PID, чужой производитель с тем же PID
    for (vid, pid) in [
        (0x054C, 0x05C4),
        (0x054C, 0x09CC),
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
