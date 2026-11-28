//! Волна 5А: `check`, `enable`, `disable`, тексты ошибок.
//! synthetic: «игры» и DLL придуманы; запуск настоящей игры проверяется вручную.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use common::*;
use padlite_games::XInputDll::*;
use padlite_games::*;

const NOTHING: [&str; 0] = [];

#[test]
fn check_clean_game() {
    for (machine, arch) in [(X86, Arch::X86), (X64, Arch::X64)] {
        let sb = Sandbox::new();
        let exe = sb.game(&Pe::new(machine).import(&["xinput1_3.dll"]));
        let before = snapshot(&sb.game_dir());
        let c = check(&exe, &sb.windows()).unwrap();
        assert_eq!(
            c,
            GameCheck {
                arch,
                dlls: vec![V1_3],
                enabled: false,
                anticheat: vec![],
                foreign: vec![],
            }
        );
        assert_eq!(snapshot(&sb.game_dir()), before);
    }
}

#[test]
fn check_default_names_and_upper_extension() {
    let sb = Sandbox::new();
    let exe = sb.file("l1/l2/l3/MyGame/GAME.EXE", &Pe::new(X64).build());
    let c = check(&exe, &sb.windows()).unwrap();
    assert_eq!(c.dlls, [V1_3, V1_4, V9_1_0]);
}

#[test]
fn check_reports_own_foreign_and_anticheat() {
    let sb = Sandbox::new();
    let exe = sb.game(&Pe::new(X64).import(&["xinput1_3.dll"]));
    sb.file("l1/l2/l3/MyGame/XInput1_4.dll", FOREIGN);
    sb.file("l1/l2/l3/MyGame/xinput9_1_0.dll", &own_dll("x64"));
    sb.file("l1/l2/l3/MyGame/dxgi.dll", FOREIGN);
    sb.dir("l1/l2/l3/MyGame/BattlEye");
    let c = check(&exe, &sb.windows()).unwrap();
    assert!(c.enabled, "свой файл под любым именем из ALL");
    assert_eq!(c.anticheat, ["BattlEye"]);
    assert_eq!(lower_sorted(&c.foreign), ["xinput1_4.dll"]);
}

#[test]
fn foreign_only_is_not_enabled() {
    let sb = Sandbox::new();
    let exe = sb.game(&Pe::new(X86).import(&["xinput1_3.dll"]));
    sb.file("l1/l2/l3/MyGame/xinput1_3.dll", FOREIGN);
    sb.file("l1/l2/l3/MyGame/xinput1_1.dll", b"");
    // маркер под посторонним именем не считается
    sb.file("l1/l2/l3/MyGame/padlite_xinput.dll", &own_dll("x86"));
    let c = check(&exe, &sb.windows()).unwrap();
    assert!(!c.enabled);
    assert_eq!(lower_sorted(&c.foreign), ["xinput1_1.dll", "xinput1_3.dll"]);
}

/// Плохая «игра» отклоняется и check, и enable; ничего не пишется.
fn assert_rejected(sb: &Sandbox, exe: &Path, windows: &Path, want: GameError) {
    let sources = sb.sources();
    let dir = exe.parent().unwrap();
    let before = snapshot(dir);
    assert_eq!(check(exe, windows), Err(want.clone()), "check {exe:?}");
    assert_eq!(enable(exe, &sources, windows), Err(want), "enable {exe:?}");
    assert_eq!(snapshot(dir), before);
}

#[test]
fn not_exe() {
    let sb = Sandbox::new();
    let good = Pe::new(X64).build();
    let win = sb.windows();
    let missing = sb.game_dir().join("missing.exe");
    assert_rejected(&sb, &missing, &win, GameError::NotExe);
    for name in ["game.dll", "game.txt", "game", "game.exe.bak"] {
        let p = sb.file(&format!("l1/l2/l3/MyGame/{name}"), &good);
        assert_rejected(&sb, &p, &win, GameError::NotExe);
    }
    let folder = sb.dir("l1/l2/l3/MyGame/folder.exe");
    assert_rejected(&sb, &folder, &win, GameError::NotExe);
}

#[test]
fn broken_exe() {
    let good = Pe::new(X64).import(&["xinput1_3.dll"]).build();
    let mut arm = good.clone();
    put16(&mut arm, PE_OFFSET + 4, 0xAA64);
    let cases = [
        (Vec::new(), PeError::NotPe),
        (b"garbage".to_vec(), PeError::NotPe),
        (good[..good.len() - 3].to_vec(), PeError::Truncated),
        (arm, PeError::UnsupportedArch(0xAA64)),
    ];
    for (bytes, error) in cases {
        let sb = Sandbox::new();
        let exe = sb.file("l1/l2/l3/MyGame/game.exe", &bytes);
        let win = sb.windows();
        assert_rejected(&sb, &exe, &win, GameError::Pe(error));
    }
}

#[test]
fn system_folder() {
    for rel in [
        "l1/l2/l3/FakeWin/a.exe",
        "l1/l2/l3/FakeWin/System32/x/a.exe",
    ] {
        let sb = Sandbox::new();
        let win = sb.dir("l1/l2/l3/FakeWin");
        let exe = sb.file(rel, &Pe::new(X64).build());
        assert_rejected(&sb, &exe, &win, GameError::SystemFolder);
        // регистр не важен
        for other in ["l1/l2/l3/FAKEWIN", "l1/l2/l3/fakewin"] {
            assert_rejected(&sb, &exe, &sb.root.join(other), GameError::SystemFolder);
        }
    }
}

#[test]
fn folder_with_similar_prefix_is_not_system() {
    let sb = Sandbox::new();
    let win = sb.dir("l1/l2/l3/FakeWin");
    let exe = sb.file("l1/l2/l3/FakeWinGames/a.exe", &Pe::new(X64).build());
    assert!(check(&exe, &win).is_ok());
}

#[test]
fn enable_copies_right_arch_under_every_name() {
    for (machine, arch, tag) in [(X86, Arch::X86, "x86"), (X64, Arch::X64, "x64")] {
        let sb = Sandbox::new();
        let pe = Pe::new(machine)
            .import(&["xinput9_1_0.dll"])
            .delay(&["xinput1_3.dll"]);
        let exe = sb.game(&pe);
        let sources = sb.sources();
        let c = enable(&exe, &sources, &sb.windows()).unwrap();
        assert_eq!(
            c,
            GameCheck {
                arch,
                dlls: vec![V1_3, V9_1_0],
                enabled: true,
                anticheat: vec![],
                foreign: vec![],
            }
        );
        let want: BTreeMap<String, Option<Vec<u8>>> = [
            ("game.exe", pe.build()),
            ("xinput1_3.dll", own_dll(tag)),
            ("xinput9_1_0.dll", own_dll(tag)),
        ]
        .into_iter()
        .map(|(name, bytes)| (name.to_string(), Some(bytes)))
        .collect();
        assert_eq!(snapshot(&sb.game_dir()), want);
        assert_eq!(check(&exe, &sb.windows()).unwrap(), c);
        assert_eq!(fs::read(&sources.x86).unwrap(), own_dll("x86"));
        assert_eq!(fs::read(&sources.x64).unwrap(), own_dll("x64"));
    }
}

#[test]
fn enable_without_imports_uses_default_names() {
    let sb = Sandbox::new();
    let exe = sb.game(&Pe::new(X64));
    enable(&exe, &sb.sources(), &sb.windows()).unwrap();
    for n in ["xinput1_3.dll", "xinput1_4.dll", "xinput9_1_0.dll"] {
        assert_eq!(
            fs::read(sb.game_dir().join(n)).unwrap(),
            own_dll("x64"),
            "{n}"
        );
    }
    assert_eq!(snapshot(&sb.game_dir()).len(), 4);
}

#[test]
fn enable_overwrites_own_files() {
    let sb = Sandbox::new();
    let exe = sb.game(&Pe::new(X64).import(&["xinput1_3.dll"]));
    let old = sb.file(
        "l1/l2/l3/MyGame/xinput1_3.dll",
        &[&own_dll("old")[..], &[0u8; 500]].concat(),
    );
    let sources = sb.sources();
    for _ in 0..2 {
        assert!(enable(&exe, &sources, &sb.windows()).unwrap().enabled);
        assert_eq!(fs::read(&old).unwrap(), own_dll("x64"));
    }
}

#[test]
fn enable_refuses_anticheat() {
    for place in ["l1/l2/l3/MyGame", "l1/l2"] {
        let sb = Sandbox::new();
        let exe = sb.game(&Pe::new(X64));
        sb.dir(&format!("{place}/EasyAntiCheat"));
        let sources = sb.sources();
        let before = snapshot(&sb.game_dir());
        assert_eq!(
            enable(&exe, &sources, &sb.windows()),
            Err(GameError::AntiCheat(vec!["EasyAntiCheat".into()])),
            "{place}"
        );
        assert_eq!(snapshot(&sb.game_dir()), before);
    }
}

#[test]
fn enable_does_not_touch_foreign_file() {
    // чужой под первым или вторым именем: ни один файл не должен измениться
    for foreign in ["xinput1_3.dll", "xinput1_4.dll", "XINPUT1_4.DLL"] {
        let sb = Sandbox::new();
        let exe = sb.game(&Pe::new(X64).import(&["xinput1_3.dll", "xinput1_4.dll"]));
        sb.file(&format!("l1/l2/l3/MyGame/{foreign}"), FOREIGN);
        let sources = sb.sources();
        let before = snapshot(&sb.game_dir());
        match enable(&exe, &sources, &sb.windows()) {
            Err(GameError::Foreign(found)) => {
                assert_eq!(lower_sorted(&found), [foreign.to_lowercase()]);
            }
            other => panic!("{foreign}: {other:?}"),
        }
        assert_eq!(snapshot(&sb.game_dir()), before);
    }
}

#[test]
fn foreign_under_other_name_does_not_block() {
    let sb = Sandbox::new();
    let exe = sb.game(&Pe::new(X86).import(&["xinput1_3.dll"]));
    let other = sb.file("l1/l2/l3/MyGame/xinput1_4.dll", FOREIGN);
    let c = enable(&exe, &sb.sources(), &sb.windows()).unwrap();
    assert!(c.enabled);
    assert_eq!(lower_sorted(&c.foreign), ["xinput1_4.dll"]);
    assert_eq!(fs::read(other).unwrap(), FOREIGN);
}

#[test]
fn enable_needs_source_with_marker() {
    for (machine, is64) in [(X86, false), (X64, true)] {
        for broken in [None, Some(&b""[..]), Some(FOREIGN)] {
            let sb = Sandbox::new();
            let exe = sb.game(&Pe::new(machine));
            let sources = sb.sources();
            let needed = if is64 { &sources.x64 } else { &sources.x86 };
            match broken {
                None => fs::remove_file(needed).unwrap(),
                Some(bytes) => fs::write(needed, bytes).unwrap(),
            }
            let before = snapshot(&sb.game_dir());
            assert_eq!(
                enable(&exe, &sources, &sb.windows()),
                Err(GameError::SourceMissing),
                "x64={is64} {broken:?}"
            );
            assert_eq!(snapshot(&sb.game_dir()), before);
        }
    }
}

#[test]
fn other_arch_source_is_not_needed() {
    let sb = Sandbox::new();
    let exe = sb.game(&Pe::new(X64));
    let sources = sb.sources();
    fs::remove_file(&sources.x86).unwrap();
    assert!(enable(&exe, &sources, &sb.windows()).is_ok());
}

/// Один свой файл занят и не пишется: ошибка Io, созданное этим вызовом удалено.
#[cfg(windows)]
#[test]
fn write_error_removes_created_files() {
    use std::os::windows::fs::OpenOptionsExt;
    const SHARE_READ: u32 = 1;

    for locked_name in ["xinput1_3.dll", "xinput1_4.dll", "xinput9_1_0.dll"] {
        let sb = Sandbox::new();
        let exe = sb.game(&Pe::new(X64));
        let locked = sb.file(&format!("l1/l2/l3/MyGame/{locked_name}"), &own_dll("old"));
        let sources = sb.sources();
        let before = snapshot(&sb.game_dir());
        // объявлен после песочницы: закроется раньше её удаления
        let _lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(SHARE_READ)
            .open(&locked)
            .unwrap();
        let r = enable(&exe, &sources, &sb.windows());
        assert!(matches!(r, Err(GameError::Io(_))), "{locked_name}: {r:?}");
        // новые файлы удалены, занятый и exe на месте и не изменены
        assert_eq!(snapshot(&sb.game_dir()), before, "{locked_name}");
    }
}

#[test]
fn disable_removes_only_own_files() {
    let sb = Sandbox::new();
    let exe = sb.game(&Pe::new(X64));
    let dir = "l1/l2/l3/MyGame";
    sb.file(&format!("{dir}/xinput1_1.dll"), &own_dll("a"));
    sb.file(&format!("{dir}/XINPUT9_1_0.DLL"), &own_dll("b"));
    sb.file(&format!("{dir}/xinput1_3.dll"), FOREIGN);
    sb.file(&format!("{dir}/padlite_xinput.dll"), &own_dll("c"));
    sb.file(&format!("{dir}/dxgi.dll"), &own_dll("d"));
    let sub = sb.file(&format!("{dir}/bin/xinput1_4.dll"), &own_dll("e"));
    let up = sb.file("l1/l2/l3/xinput1_4.dll", &own_dll("f"));
    let mut want = snapshot(&sb.game_dir());
    want.remove("xinput1_1.dll");
    want.remove("XINPUT9_1_0.DLL");

    let removed = disable(&exe).unwrap();
    assert_eq!(lower_sorted(&removed), ["xinput1_1.dll", "xinput9_1_0.dll"]);
    assert_eq!(snapshot(&sb.game_dir()), want);
    assert!(sub.exists() && up.exists());
    assert_eq!(disable(&exe).unwrap(), NOTHING);
}

#[test]
fn enable_then_disable_restores_folder() {
    let sb = Sandbox::new();
    let exe = sb.game(&Pe::new(X86));
    let before = snapshot(&sb.game_dir());
    enable(&exe, &sb.sources(), &sb.windows()).unwrap();
    assert_eq!(disable(&exe).unwrap().len(), 3);
    assert_eq!(snapshot(&sb.game_dir()), before);
    assert!(!check(&exe, &sb.windows()).unwrap().enabled);
}

#[test]
fn disable_works_without_exe() {
    let sb = Sandbox::new();
    let own = sb.file("l1/l2/l3/MyGame/xinput1_3.dll", &own_dll("a"));
    let removed = disable(&sb.game_dir().join("gone.exe")).unwrap();
    assert_eq!(lower_sorted(&removed), ["xinput1_3.dll"]);
    assert!(!own.exists());
}

#[test]
fn disable_missing_folder_does_not_panic() {
    let sb = Sandbox::new();
    if let Ok(removed) = disable(&sb.root.join("l1/l2/l3/no/game.exe")) {
        assert!(removed.is_empty());
    }
}

#[test]
fn error_texts_are_russian() {
    let errors = [
        GameError::NotExe,
        GameError::Pe(PeError::NotPe),
        GameError::Pe(PeError::UnsupportedArch(0xAA64)),
        GameError::Pe(PeError::Truncated),
        GameError::SystemFolder,
        GameError::AntiCheat(vec!["BattlEye".into()]),
        GameError::Foreign(vec!["xinput1_3.dll".into()]),
        GameError::SourceMissing,
        GameError::Io("synthetic".into()),
    ];
    for e in errors {
        let text = e.to_string();
        let cyrillic = text.chars().filter(|c| ('а'..='я').contains(c)).count();
        assert!(cyrillic >= 10, "{e:?}: {text}");
    }
}

#[test]
fn enable_uses_dedicated_xinput9_1_0_when_present() {
    let sb = Sandbox::new();
    let exe = sb.game(&Pe::new(X64));
    let sources = sb.sources();
    let v9 = own_dll("x64-v9_1_0");
    fs::write(sources.x64.with_file_name("padlite_xinput9_1_0.dll"), &v9).unwrap();

    let c = enable(&exe, &sources, &sb.windows()).unwrap();
    assert!(c.enabled);
    assert_eq!(
        fs::read(sb.game_dir().join("xinput1_3.dll")).unwrap(),
        fs::read(&sources.x64).unwrap()
    );
    assert_eq!(
        fs::read(sb.game_dir().join("xinput1_4.dll")).unwrap(),
        fs::read(&sources.x64).unwrap()
    );
    assert_eq!(fs::read(sb.game_dir().join("xinput9_1_0.dll")).unwrap(), v9);
}
