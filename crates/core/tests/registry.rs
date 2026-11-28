//! synthetic: автомат переподключения по docs/SPEC.md.
use padlite_core::*;
use Bus::{Bluetooth as Bt, Usb};

fn mac(n: u8) -> Option<Mac> {
    Some(Mac::new([n; 6]).unwrap())
}

fn conn(key: &str, bus: Bus, mac: Option<Mac>) -> Connection {
    Connection {
        key: key.into(),
        model: Model::DualSense,
        bus,
        mac,
    }
}

fn connected(c: Option<Change>) -> PadId {
    match c {
        Some(Change::Connected(id)) => id,
        other => panic!("ожидалось Connected, получено {other:?}"),
    }
}

#[test]
fn empty_registry() {
    let mut r = Registry::default();
    assert!(r.pads().is_empty());
    assert_eq!(r.remove("нет такого"), None);
    assert_eq!(r.remove(""), None);
}

#[test]
fn single_connect_and_disconnect() {
    let mut r = Registry::default();
    let c = conn("usb", Usb, mac(1));
    let id = connected(r.add(c.clone()));
    assert_eq!(
        r.pads(),
        vec![Pad {
            id,
            active: c,
            standby: vec![]
        }]
    );
    assert_eq!(r.remove("usb"), Some(Change::Disconnected(id)));
    assert!(r.pads().is_empty());
    assert_eq!(r.remove("usb"), None);
}

#[test]
fn usb_takes_over_from_bluetooth_and_back() {
    let mut r = Registry::default();
    let b = conn("bt", Bt, mac(1));
    let u = conn("usb", Usb, mac(1));
    let id = connected(r.add(b.clone()));
    assert_eq!(r.add(u.clone()), Some(Change::Switched { id, bus: Usb }));
    assert_eq!(
        r.pads(),
        vec![Pad {
            id,
            active: u,
            standby: vec![b.clone()]
        }]
    );
    assert_eq!(r.remove("usb"), Some(Change::Switched { id, bus: Bt }));
    assert_eq!(
        r.pads(),
        vec![Pad {
            id,
            active: b,
            standby: vec![]
        }]
    );
    assert_eq!(r.remove("bt"), Some(Change::Disconnected(id)));
}

#[test]
fn bluetooth_joins_usb_silently() {
    let mut r = Registry::default();
    let u = conn("usb", Usb, mac(1));
    let b = conn("bt", Bt, mac(1));
    let id = connected(r.add(u.clone()));
    assert_eq!(r.add(b.clone()), None);
    assert_eq!(
        r.pads(),
        vec![Pad {
            id,
            active: u.clone(),
            standby: vec![b]
        }]
    );
    assert_eq!(r.remove("bt"), None);
    assert_eq!(
        r.pads(),
        vec![Pad {
            id,
            active: u,
            standby: vec![]
        }]
    );
}

#[test]
fn removing_active_usb_after_bt_joined() {
    let mut r = Registry::default();
    let id = connected(r.add(conn("usb", Usb, mac(1))));
    r.add(conn("bt", Bt, mac(1)));
    assert_eq!(r.remove("usb"), Some(Change::Switched { id, bus: Bt }));
    assert_eq!(r.pads().len(), 1);
}

#[test]
fn second_connection_on_same_bus_is_standby() {
    let mut r = Registry::default();
    let id = connected(r.add(conn("a", Bt, mac(1))));
    assert_eq!(r.add(conn("b", Bt, mac(1))), None);
    let pads = r.pads();
    assert_eq!(pads.len(), 1);
    assert_eq!(pads[0].standby.len(), 1);
    let active = pads[0].active.key.clone();
    assert_eq!(r.remove(&active), Some(Change::Switched { id, bus: Bt }));
}

#[test]
fn unknown_mac_never_merges() {
    let mut r = Registry::default();
    let a = connected(r.add(conn("usb", Usb, None)));
    let b = connected(r.add(conn("bt", Bt, None)));
    let c = connected(r.add(conn("bt2", Bt, mac(1))));
    assert!(a != b && b != c && a != c);
    assert_eq!(r.pads().len(), 3);
    assert!(r.pads().iter().all(|p| p.standby.is_empty()));
    assert_eq!(r.remove("usb"), Some(Change::Disconnected(a)));
    assert_eq!(r.pads().len(), 2);
}

#[test]
fn different_macs_are_different_pads() {
    let mut r = Registry::default();
    let a = connected(r.add(conn("a", Usb, mac(1))));
    let b = connected(r.add(conn("b", Usb, mac(2))));
    assert_ne!(a, b);
    assert_eq!(r.pads().len(), 2);
}

#[test]
fn repeated_key_changes_nothing() {
    let mut r = Registry::default();
    r.add(conn("k", Bt, mac(1)));
    let before = r.pads();
    for c in [
        conn("k", Bt, mac(1)),
        conn("k", Usb, mac(1)),
        conn("k", Usb, mac(2)),
        conn("k", Usb, None),
    ] {
        assert_eq!(r.add(c), None);
        assert_eq!(r.pads(), before);
    }
}

#[test]
fn repeated_standby_key_changes_nothing() {
    let mut r = Registry::default();
    r.add(conn("usb", Usb, mac(1)));
    r.add(conn("bt", Bt, mac(1)));
    let before = r.pads();
    assert_eq!(r.add(conn("bt", Bt, mac(1))), None);
    assert_eq!(r.pads(), before);
}

#[test]
fn known_mac_keeps_id_across_reconnects() {
    let mut r = Registry::default();
    let first = connected(r.add(conn("usb", Usb, mac(1))));
    r.remove("usb");
    let other = connected(r.add(conn("x", Usb, mac(2))));
    assert_ne!(other, first);
    let anon = connected(r.add(conn("y", Usb, None)));
    assert!(anon != first && anon != other);
    // тот же геймпад по другой шине и с другим ключом
    assert_eq!(connected(r.add(conn("bt-new", Bt, mac(1)))), first);
}

#[test]
fn anonymous_ids_are_not_reused() {
    let mut r = Registry::default();
    let mut seen: Vec<PadId> = Vec::new();
    for _ in 0..100 {
        let id = connected(r.add(conn("same-key", Bt, None)));
        assert!(!seen.contains(&id));
        seen.push(id);
        assert_eq!(r.remove("same-key"), Some(Change::Disconnected(id)));
    }
}

#[test]
fn pads_sorted_by_id() {
    let mut r = Registry::default();
    let ids: Vec<PadId> = (1..=5u8)
        .map(|n| connected(r.add(conn(&format!("k{n}"), Usb, mac(n)))))
        .collect();
    for n in [2, 1, 4] {
        r.remove(&format!("k{n}"));
    }
    // возвращаются в другом порядке со старыми id
    for n in [4u8, 1, 2] {
        assert_eq!(
            connected(r.add(conn(&format!("r{n}"), Usb, mac(n)))),
            ids[usize::from(n) - 1]
        );
    }
    let got: Vec<u32> = r.pads().iter().map(|p| p.id.0).collect();
    let mut sorted: Vec<u32> = ids.iter().map(|i| i.0).collect();
    sorted.sort_unstable();
    assert_eq!(got, sorted);
}

#[test]
fn model_is_preserved() {
    let mut r = Registry::default();
    let mut c = conn("e", Usb, mac(1));
    c.model = Model::DualSenseEdge;
    r.add(c);
    assert_eq!(r.pads()[0].active.model, Model::DualSenseEdge);
}
