//! synthetic: «Доктор» (SPEC, «Интерфейсы волны 5», 5.3).
use padlite_core::*;

fn pad(bus: &str, full: bool, percent: Option<u8>, charging: &str) -> PadState {
    PadState {
        id: 1,
        model: "dualsense".into(),
        bus: bus.into(),
        full,
        battery_percent: percent,
        charging: charging.into(),
        verified: true,
        capabilities: Model::DualSense.capabilities(),
    }
}

fn usb() -> PadState {
    pad("usb", true, Some(80), "discharging")
}

fn healthy() -> DoctorFacts {
    DoctorFacts {
        daemon: true,
        pads: vec![usb()],
        full_bluetooth: false,
        problems: Vec::new(),
        processes: vec!["explorer.exe".into()],
        hidhide: false,
    }
}

fn with_processes(names: &[&str]) -> DoctorFacts {
    DoctorFacts {
        processes: names.iter().map(|n| n.to_string()).collect(),
        ..healthy()
    }
}

/// Коды в порядке выдачи; заодно проверяет тексты и порядок по severity.
fn run(facts: &DoctorFacts) -> Vec<(String, Severity)> {
    let found = diagnose(facts);
    for f in &found {
        for text in [&f.title, &f.advice] {
            assert!(
                text.chars().any(|c| ('а'..='я').contains(&c)),
                "{}: {text:?}",
                f.code
            );
        }
    }
    assert!(
        found.windows(2).all(|w| w[0].severity >= w[1].severity),
        "{found:?}"
    );
    found.into_iter().map(|f| (f.code, f.severity)).collect()
}

fn expect(facts: &DoctorFacts, want: &[(&str, Severity)]) {
    let want: Vec<(String, Severity)> = want.iter().map(|(c, s)| (c.to_string(), *s)).collect();
    assert_eq!(run(facts), want, "{facts:?}");
}

#[test]
fn severity_order() {
    assert!(Severity::Ok < Severity::Info);
    assert!(Severity::Info < Severity::Warning);
    assert!(Severity::Warning < Severity::Problem);
}

#[test]
fn all_good() {
    expect(&healthy(), &[("all_good", Severity::Ok)]);
}

#[test]
fn no_daemon_hides_dependent_checks() {
    let facts = DoctorFacts {
        daemon: false,
        pads: vec![pad("bt", false, Some(5), "discharging")],
        problems: vec!["ошибка записи".into()],
        ..healthy()
    };
    expect(&facts, &[("no_daemon", Severity::Problem)]);
    let empty = DoctorFacts {
        pads: Vec::new(),
        ..facts
    };
    expect(&empty, &[("no_daemon", Severity::Problem)]);
}

#[test]
fn no_pad() {
    let facts = DoctorFacts {
        pads: Vec::new(),
        ..healthy()
    };
    expect(&facts, &[("no_pad", Severity::Problem)]);
}

#[test]
fn write_errors_include_texts() {
    let facts = DoctorFacts {
        problems: vec!["первая беда".into(), "вторая беда".into()],
        ..healthy()
    };
    expect(&facts, &[("write_errors", Severity::Problem)]);
    let advice = &diagnose(&facts)[0].advice;
    assert!(
        advice.contains("первая беда") && advice.contains("вторая беда"),
        "{advice}"
    );
}

#[test]
fn bluetooth_compat() {
    let bt = |full| DoctorFacts {
        pads: vec![pad("bt", full, None, "unknown")],
        ..healthy()
    };
    expect(&bt(false), &[("bt_compat", Severity::Warning)]);
    expect(&bt(true), &[("all_good", Severity::Ok)]);
    let two = DoctorFacts {
        pads: vec![usb(), pad("bt", false, None, "unknown")],
        ..healthy()
    };
    expect(&two, &[("bt_compat", Severity::Warning)]);
}

#[test]
fn processes_ignore_case() {
    use Severity::{Info, Ok, Warning};
    for (name, code, severity) in [
        ("DS4Windows.exe", "ds4windows", Warning),
        ("DSX.EXE", "dsx", Warning),
        ("DualSenseX.exe", "dsx", Warning),
        ("Steam.exe", "steam", Info),
        ("GameBar.exe", "game_bar", Info),
        ("GameBarFTServer.exe", "game_bar", Info),
    ] {
        let mut want = vec![(code, severity)];
        if severity == Info {
            want.push(("all_good", Ok));
        }
        expect(&with_processes(&[name]), &want);
        expect(&with_processes(&[&name.to_uppercase(), name]), &want);
    }
}

#[test]
fn similar_process_names_ignored() {
    let facts = with_processes(&[
        "steamwebhelper.exe",
        "notsteam.exe",
        "dsx",
        "ds4windows.exe.bak",
        "",
        "hidhide",
    ]);
    expect(&facts, &[("all_good", Severity::Ok)]);
}

#[test]
fn hidhide() {
    let facts = DoctorFacts {
        hidhide: true,
        ..healthy()
    };
    expect(&facts, &[("hidhide", Severity::Warning)]);
}

#[test]
fn low_battery_boundary() {
    let with = |p, c| DoctorFacts {
        pads: vec![pad("usb", true, p, c)],
        ..healthy()
    };
    for p in [0, 5, 15] {
        expect(
            &with(Some(p), "discharging"),
            &[("low_battery", Severity::Info), ("all_good", Severity::Ok)],
        );
    }
    for (p, c) in [
        (Some(16), "discharging"),
        (Some(5), "charging"),
        (Some(5), "full"),
        (Some(5), "unknown"),
        (None, "discharging"),
    ] {
        expect(&with(p, c), &[("all_good", Severity::Ok)]);
    }
}

#[test]
fn everything_in_table_order() {
    use Severity::{Info, Problem, Warning};
    let facts = DoctorFacts {
        pads: vec![pad("bt", false, Some(10), "discharging")],
        problems: vec!["беда".into()],
        hidhide: true,
        ..with_processes(&["gamebar.exe", "steam.exe", "dsx.exe", "ds4windows.exe"])
    };
    expect(
        &facts,
        &[
            ("write_errors", Problem),
            ("bt_compat", Warning),
            ("ds4windows", Warning),
            ("dsx", Warning),
            ("hidhide", Warning),
            ("steam", Info),
            ("game_bar", Info),
            ("low_battery", Info),
        ],
    );
}
