//! Необязательные драйверы: каталог, итог установки и списки HidHide.

use padlite_core::{
    driver, from_multi_sz, hid_instance_id, install_outcome, install_outcome_for, plan_hide,
    plan_release, to_multi_sz, ForeignDevices, HideLists, HideRecord, InstallOutcome,
    InstallerKind, DRIVERS,
};

const PAD: &str = r"HID\VID_054C&PID_0CE6&MI_03\7&1A2B&0&0000";
const OTHER: &str = r"HID\VID_044F&PID_B108\6&99&0&0000";
const APP: &str = r"\Device\HarddiskVolume3\PadLite\padlite-daemon.exe";
const THEIRS: &str = r"\Device\HarddiskVolume3\JoystickGremlin\gremlin.exe";

fn list(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn lists(apps: &[&str], devices: &[&str], active: bool) -> HideLists {
    HideLists {
        apps: list(apps),
        devices: list(devices),
        active,
    }
}

#[test]
fn catalogue_is_pinned_to_official_releases() {
    for d in DRIVERS {
        assert_eq!(driver(d.id), DRIVERS.iter().find(|x| x.id == d.id));
        assert!(d.page.starts_with("https://github.com/"));
        for pkg in d.all_packages() {
            assert!(pkg.path.starts_with('/') && pkg.path.ends_with(pkg.file));
            assert!(pkg.path.contains(d.version));
            assert_eq!(pkg.sha256.len(), 64);
            assert!(pkg
                .sha256
                .bytes()
                .all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')));
            assert!(pkg.size > 1_000_000);
        }
    }
    assert_eq!(driver("../evil"), None);
    assert!(driver("usbip").unwrap().package(true).is_some());
    assert!(driver("hidhide").unwrap().package(true).is_none());
}

#[test]
fn installer_codes() {
    assert_eq!(install_outcome(0), InstallOutcome::Done);
    assert_eq!(install_outcome(3010), InstallOutcome::Reboot);
    assert_eq!(install_outcome(1641), InstallOutcome::Reboot);
    assert_eq!(install_outcome(1602), InstallOutcome::Cancelled);
    assert_eq!(install_outcome(1618), InstallOutcome::Busy);
    assert_eq!(install_outcome(1603), InstallOutcome::Failed(1603));

    assert_eq!(
        install_outcome_for(InstallerKind::InnoSetup, 0),
        InstallOutcome::Done
    );
    assert_eq!(
        install_outcome_for(InstallerKind::InnoSetup, 2),
        InstallOutcome::Cancelled
    );
    assert_eq!(
        install_outcome_for(InstallerKind::InnoSetup, 5),
        InstallOutcome::Cancelled
    );
    assert_eq!(
        install_outcome_for(InstallerKind::InnoSetup, 3010),
        InstallOutcome::Reboot
    );
    assert_eq!(
        install_outcome_for(InstallerKind::InnoSetup, 1),
        InstallOutcome::Failed(1)
    );
}

#[test]
fn instance_ids() {
    let guid = "{4d1e55b2-f16f-11cf-88cb-001111000030}";
    assert_eq!(
        hid_instance_id(&format!(
            r"\\?\hid#vid_054c&pid_0ce6&mi_03#7&1a2b&0&0000#{guid}"
        ))
        .as_deref(),
        Some(PAD)
    );
    // по Bluetooth GUID есть и в середине
    assert_eq!(
        hid_instance_id(&format!(
            r"\\?\HID#{{00001124-0000-1000-8000-00805f9b34fb}}_VID&0002054c_PID&0ce6#8&5&0&0000#{guid}"
        ))
        .as_deref(),
        Some(r"HID\{00001124-0000-1000-8000-00805F9B34FB}_VID&0002054C_PID&0CE6\8&5&0&0000")
    );
    for bad in [
        "",
        "HID#a#b#{x}",
        r"\\?\HID#a#{x}",
        r"\\?\USB#a#b#{x}",
        r"\\?\HID#a#b#c",
    ] {
        assert_eq!(hid_instance_id(bad), None, "{bad}");
    }
}

#[test]
fn multi_sz() {
    assert_eq!(to_multi_sz(&[]), [0, 0]);
    let items = list(&["ab", "Ж"]);
    assert_eq!(to_multi_sz(&items), [97, 98, 0, 0x416, 0, 0]);
    assert_eq!(from_multi_sz(&to_multi_sz(&items)), items);
    assert_eq!(from_multi_sz(&[0, 0]), Vec::<String>::new());
    assert_eq!(from_multi_sz(&[]), Vec::<String>::new());
}

#[test]
fn hide_then_release_restores_everything() {
    for before in [
        lists(&[], &[], false),
        lists(&[THEIRS], &[], false),
        lists(&[THEIRS], &[OTHER], true),
        // геймпад скрыт самим пользователем: таким и останется
        lists(&[APP], &[PAD], true),
    ] {
        let (hidden, record) =
            plan_hide(&before, &HideRecord::default(), &list(&[PAD]), APP).unwrap();
        assert!(hidden.active);
        assert!(hidden.apps.iter().any(|a| a == APP));
        assert!(hidden.devices.iter().any(|d| d == PAD));
        // запись переживает файл
        let record = HideRecord::from_json(&record.to_json()).unwrap();
        assert_eq!(plan_release(&hidden, &record).0, before);
    }
}

#[test]
fn second_hide_replaces_the_first() {
    let before = lists(&[], &[], false);
    let (one, record) = plan_hide(&before, &HideRecord::default(), &list(&[PAD]), APP).unwrap();
    let bt = r"HID\BT\1";
    let (two, record) = plan_hide(&one, &record, &list(&[bt]), APP).unwrap();
    assert_eq!(two.devices, [bt]);
    assert_eq!(plan_release(&two, &record), (before.clone(), true));
    let (none, record) = plan_hide(&two, &record, &[], APP).unwrap();
    assert_eq!(none, before);
    assert!(record.is_empty());
}

#[test]
fn never_switches_on_hiding_of_foreign_devices() {
    let before = lists(&[], &[OTHER], false);
    assert_eq!(
        plan_hide(&before, &HideRecord::default(), &list(&[PAD]), APP),
        Err(ForeignDevices)
    );
}

#[test]
fn devices_added_meanwhile_stay_hidden() {
    let before = lists(&[], &[], false);
    let (mut now, record) = plan_hide(&before, &HideRecord::default(), &list(&[PAD]), APP).unwrap();
    now.devices.push(OTHER.into());
    let (after, _) = plan_release(&now, &record);
    assert_eq!(after, lists(&[], &[OTHER], true));
    // другой регистр той же записи
    let upper = lists(&[&APP.to_uppercase()], &[&PAD.to_lowercase()], true);
    assert_eq!(plan_release(&upper, &record).0, before);
}

#[test]
fn damaged_record_is_ignored() {
    assert_eq!(HideRecord::from_json("{"), None);
    assert_eq!(HideRecord::from_json("{}"), Some(HideRecord::default()));
}
