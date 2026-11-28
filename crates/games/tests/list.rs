//! Волна 5А: `GameList`. synthetic: пути придуманы, файлы только во временной папке.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::*;
use padlite_games::{GameList, MAX_GAMES};

fn list(paths: &[&str]) -> GameList {
    GameList {
        games: paths.iter().map(PathBuf::from).collect(),
    }
}

#[test]
fn default_is_empty_and_limit() {
    assert!(GameList::default().games.is_empty());
    assert_eq!(MAX_GAMES, 100);
}

#[test]
fn add_ignores_case() {
    let mut l = GameList::default();
    assert!(l.add(PathBuf::from(r"C:\Games\One\one.exe")));
    assert!(!l.add(PathBuf::from(r"C:\Games\One\one.exe")));
    assert!(!l.add(PathBuf::from(r"c:\games\ONE\One.EXE")));
    assert!(l.add(PathBuf::from(r"C:\Игры\Два\два.exe")));
    assert!(!l.add(PathBuf::from(r"C:\ИГРЫ\ДВА\Два.exe")));
    assert!(l.add(PathBuf::from(r"D:\Games\One\one.exe")));
    assert_eq!(l.games.len(), 3);
    assert!(l.games.contains(&PathBuf::from(r"C:\Games\One\one.exe")));
}

#[test]
fn add_stops_at_limit() {
    let mut l = GameList::default();
    for i in 0..MAX_GAMES {
        assert!(l.add(PathBuf::from(format!(r"C:\g\{i}.exe"))), "{i}");
    }
    assert!(!l.add(PathBuf::from(r"C:\g\extra.exe")));
    assert_eq!(l.games.len(), MAX_GAMES);
    assert!(l.remove(Path::new(r"C:\g\0.exe")));
    assert!(l.add(PathBuf::from(r"C:\g\extra.exe")));
}

#[test]
fn remove_ignores_case() {
    let mut l = list(&[r"C:\g\a.exe", r"C:\Игры\б.exe"]);
    assert!(!l.remove(Path::new(r"C:\g\c.exe")));
    assert!(l.remove(Path::new(r"c:\G\A.EXE")));
    assert!(!l.remove(Path::new(r"C:\g\a.exe")));
    assert!(l.remove(Path::new(r"c:\игры\Б.exe")));
    assert!(l.games.is_empty());
}

#[test]
fn load_missing_file_is_empty() {
    let sb = Sandbox::new();
    for p in ["games.json", "no/such/dir/games.json"] {
        assert_eq!(GameList::load(&sb.root.join(p)), Ok(GameList::default()));
    }
    assert!(snapshot(&sb.root).is_empty(), "load ничего не создаёт");
}

#[test]
fn save_creates_folders_and_round_trips() {
    let sb = Sandbox::new();
    let file = sb.root.join("PadLite/deep/games.json");
    let l = list(&[
        r"C:\Program Files (x86)\Old Game\game.exe",
        r"D:\Игры\Моя игра\запуск.exe",
        r"E:\a b\'quoted' [x] {y}, z; #1 & 100%\g.exe",
        r"\\server\share\g.exe",
        "C:\\emoji \u{1F3AE}\\g.exe",
        r"C:\u0041\n\t\g.exe",
    ]);
    l.save(&file).unwrap();
    assert_eq!(GameList::load(&file), Ok(l));
}

#[test]
fn save_overwrites_and_leaves_no_temp_files() {
    let sb = Sandbox::new();
    let dir = sb.dir("cfg");
    let file = dir.join("games.json");
    list(&[r"C:\a\a.exe", r"C:\b\b.exe", r"C:\c\c.exe"])
        .save(&file)
        .unwrap();
    for l in [list(&[r"C:\d.exe"]), GameList::default()] {
        l.save(&file).unwrap();
        assert_eq!(GameList::load(&file), Ok(l));
        let names: Vec<String> = snapshot(&dir).into_keys().collect();
        assert_eq!(names, ["games.json"]);
    }
}

#[test]
fn save_error_is_reported() {
    let sb = Sandbox::new();
    let blocker = sb.file("blocker", b"file, not a folder");
    assert!(list(&[r"C:\a.exe"])
        .save(&blocker.join("games.json"))
        .is_err());
    assert_eq!(fs::read(blocker).unwrap(), b"file, not a folder");
}

#[test]
fn damaged_file_is_error_and_stays() {
    let sb = Sandbox::new();
    let file = sb.root.join("games.json");
    list(&[r"C:\Games\a.exe", r"C:\Games\b.exe"])
        .save(&file)
        .unwrap();
    let good = fs::read(&file).unwrap();
    let cut = &good[..good.len() / 2];
    let deep = vec![b'['; 200_000];
    let cases: [&[u8]; 6] = [
        cut,
        b"\xFF\xFE\x00\x81garbage",
        b"{not json",
        b"\0\0\0\0\0\0\0\0",
        b"\"unterminated",
        &deep,
    ];
    for bytes in cases {
        fs::write(&file, bytes).unwrap();
        let r = GameList::load(&file);
        assert!(r.is_err(), "{:?}", &bytes[..bytes.len().min(40)]);
        assert_eq!(fs::read(&file).unwrap(), bytes, "load не меняет файл");
    }
}

#[test]
fn random_garbage_never_panics() {
    let sb = Sandbox::new();
    let good_file = sb.root.join("good.json");
    list(&[r"C:\Games\a.exe", r"C:\Игры\б.exe"])
        .save(&good_file)
        .unwrap();
    let good = fs::read(&good_file).unwrap();
    let file = sb.root.join("games.json");
    let mut rng = Rng(5);
    for i in 0..600 {
        let bytes = if i % 2 == 0 {
            let len = rng.next() as usize % 200;
            rng.bytes(len)
        } else {
            let mut b = good.clone();
            let at = rng.next() as usize % b.len();
            b[at] = rng.next() as u8;
            b.truncate(1 + rng.next() as usize % b.len());
            b
        };
        fs::write(&file, bytes).unwrap();
        let _ = GameList::load(&file);
    }
}
