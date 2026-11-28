//! Волна 5А: `anticheat`. synthetic: пустые файлы и папки с именами из SPEC.
//! Все папки игр лежат не ближе 4 уровней к временной папке системы.

mod common;

use common::*;
use padlite_games::anticheat;

const NAMES: [&str; 15] = [
    "EasyAntiCheat",
    "EasyAntiCheat_EOS",
    "easyanticheat_x64.dll",
    "easyanticheat_x86.dll",
    "start_protected_game.exe",
    "BattlEye",
    "BEService.exe",
    "BEService_x64.exe",
    "BEClient.dll",
    "BEClient_x64.dll",
    "GameGuard",
    "xigncode",
    "x3.xem",
    "AntiCheatExpert",
    "vgk.sys",
];

const NOTHING: [&str; 0] = [];

#[test]
fn clean_game() {
    let sb = Sandbox::new();
    let exe = sb.game(&Pe::new(X64));
    sb.file("l1/l2/l3/MyGame/data.bin", b"x");
    assert_eq!(anticheat(&exe), NOTHING);
}

#[test]
fn every_name_as_file_and_folder() {
    for name in NAMES {
        for folder in [false, true] {
            let sb = Sandbox::new();
            let exe = sb.game(&Pe::new(X64));
            let p = sb.game_dir().join(name);
            if folder {
                std::fs::create_dir(p).unwrap();
            } else {
                std::fs::write(p, b"").unwrap();
            }
            assert_eq!(anticheat(&exe), [name], "{name} folder={folder}");
        }
    }
}

#[test]
fn case_is_ignored_and_name_is_as_on_disk() {
    let sb = Sandbox::new();
    let exe = sb.game(&Pe::new(X86));
    sb.dir("l1/l2/l3/MyGame/EASYANTICHEAT");
    sb.file("l1/l2/l3/MyGame/beservice.EXE", b"");
    let mut found = anticheat(&exe);
    found.sort();
    assert_eq!(found, ["EASYANTICHEAT", "beservice.EXE"]);
}

#[test]
fn similar_names_do_not_match() {
    let sb = Sandbox::new();
    let exe = sb.game(&Pe::new(X64));
    for name in [
        "EasyAntiCheat.txt",
        "EasyAntiCheat_",
        "BattlEyes",
        "MyBEClient.dll",
        "x3.xem.bak",
        "vgk.sy",
        "GameGuard2",
    ] {
        sb.file(&format!("l1/l2/l3/MyGame/{name}"), b"");
    }
    assert_eq!(anticheat(&exe), NOTHING);
}

#[test]
fn up_to_three_parents() {
    // exe в e; d, c, b это три родителя, a уже четвёртый
    for (place, found) in [
        ("r/a/b/c/d/e", true),
        ("r/a/b/c/d", true),
        ("r/a/b/c", true),
        ("r/a/b", true),
        ("r/a", false),
        ("r", false),
    ] {
        let sb = Sandbox::new();
        let exe = sb.file("r/a/b/c/d/e/game.exe", b"MZ");
        sb.dir(&format!("{place}/BattlEye"));
        assert_eq!(!anticheat(&exe).is_empty(), found, "{place}");
    }
}

#[test]
fn subfolders_and_siblings_are_not_searched() {
    let sb = Sandbox::new();
    let exe = sb.game(&Pe::new(X64));
    sb.dir("l1/l2/l3/MyGame/bin/EasyAntiCheat");
    sb.dir("l1/l2/l3/OtherGame/BattlEye");
    assert_eq!(anticheat(&exe), NOTHING);
}

#[test]
fn stops_before_shared_folders() {
    for stop in ["common", "Program Files", "Program Files (x86)", "Games"] {
        let sb = Sandbox::new();
        let exe = sb.file(&format!("l1/l2/{stop}/MyGame/bin/game.exe"), b"MZ");
        // сама общая папка и всё выше неё не смотрятся
        sb.dir(&format!("l1/l2/{stop}/EasyAntiCheat"));
        sb.dir("l1/l2/BattlEye");
        assert_eq!(anticheat(&exe), NOTHING, "{stop}");
        // а папка игры под ней смотрится
        sb.dir(&format!("l1/l2/{stop}/MyGame/GameGuard"));
        assert_eq!(anticheat(&exe), ["GameGuard"], "{stop}");
    }
}

#[test]
fn exe_folder_is_searched_even_with_shared_name() {
    let sb = Sandbox::new();
    let exe = sb.file("l1/l2/l3/Games/game.exe", b"MZ");
    sb.dir("l1/l2/l3/Games/BattlEye");
    assert_eq!(anticheat(&exe), ["BattlEye"]);
}

#[test]
fn no_repeats() {
    let sb = Sandbox::new();
    let exe = sb.game(&Pe::new(X64));
    sb.dir("l1/l2/l3/MyGame/EasyAntiCheat");
    sb.dir("l1/l2/l3/EasyAntiCheat");
    sb.dir("l1/l2/EasyAntiCheat");
    sb.dir("l1/BattlEye");
    let mut found = anticheat(&exe);
    found.sort();
    assert_eq!(found, ["BattlEye", "EasyAntiCheat"]);
}

#[test]
fn missing_folder_does_not_panic() {
    let sb = Sandbox::new();
    let exe = sb.root.join("l1/l2/l3/nothing/game.exe");
    assert_eq!(anticheat(&exe), NOTHING);
}
