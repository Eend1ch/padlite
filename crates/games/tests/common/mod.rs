//! synthetic: все PE-файлы и «игры» здесь придуманы по docs/SPEC.md.
//! Они не доказывают, что это работает с настоящими играми.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use padlite_games::{Sources, MARKER};

pub const X86: u16 = 0x014C;
pub const X64: u16 = 0x8664;

pub const PE_OFFSET: usize = 0x80;
/// Адрес и место в файле первой секции (таблицы) и второй (имена) нарочно различаются.
pub const TABLES_RVA: u32 = 0x2000;
pub const TABLES_RAW: usize = 0x400;
pub const NAMES_RVA: u32 = 0x7000;
pub const NAMES_RAW: usize = 0x800;

pub fn put16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

pub fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// synthetic PE. Если есть имена, файл заканчивается ровно на нуле последнего.
#[derive(Clone)]
pub struct Pe {
    pub machine: u16,
    pub imports: Vec<Vec<u8>>,
    pub delay: Vec<Vec<u8>>,
    pub directories: u32,
}

impl Pe {
    pub fn new(machine: u16) -> Pe {
        Pe {
            machine,
            imports: Vec::new(),
            delay: Vec::new(),
            directories: 16,
        }
    }

    pub fn import(mut self, names: &[&str]) -> Pe {
        self.imports
            .extend(names.iter().map(|n| n.as_bytes().to_vec()));
        self
    }

    pub fn delay(mut self, names: &[&str]) -> Pe {
        self.delay
            .extend(names.iter().map(|n| n.as_bytes().to_vec()));
        self
    }

    pub fn is64(&self) -> bool {
        self.machine == X64
    }

    /// Начало optional header в файле.
    pub fn optional_at(&self) -> usize {
        PE_OFFSET + 24
    }

    /// Место записи data directory `index` в файле.
    pub fn directory_at(&self, index: usize) -> usize {
        self.optional_at() + if self.is64() { 112 } else { 96 } + index * 8
    }

    pub fn section_table_at(&self) -> usize {
        self.directory_at(self.directories as usize)
    }

    pub fn delay_table_raw(&self) -> usize {
        TABLES_RAW + (self.imports.len() + 1) * 20
    }

    pub fn build(&self) -> Vec<u8> {
        let mut b = vec![0u8; NAMES_RAW];
        b[0..2].copy_from_slice(b"MZ");
        put32(&mut b, 0x3C, PE_OFFSET as u32);
        b[PE_OFFSET..PE_OFFSET + 4].copy_from_slice(b"PE\0\0");
        let coff = PE_OFFSET + 4;
        put16(&mut b, coff, self.machine);
        put16(&mut b, coff + 2, 2); // секций
        let opt = self.optional_at();
        put16(&mut b, coff + 16, (self.section_table_at() - opt) as u16);
        put16(&mut b, coff + 18, 0x0002);
        put16(&mut b, opt, if self.is64() { 0x20B } else { 0x10B });
        put32(&mut b, self.directory_at(0) - 4, self.directories);

        // имена во второй секции
        let mut name_rvas = Vec::new();
        for name in self.imports.iter().chain(&self.delay) {
            name_rvas.push(NAMES_RVA + (b.len() - NAMES_RAW) as u32);
            b.extend_from_slice(name);
            b.push(0);
        }

        let thunks = TABLES_RVA + 0x300;
        let delay_raw = self.delay_table_raw();
        assert!(delay_raw + (self.delay.len() + 1) * 32 <= TABLES_RAW + 0x300);
        if !self.imports.is_empty() {
            assert!(self.directories > 1);
            let dir = self.directory_at(1);
            put32(&mut b, dir, TABLES_RVA);
            put32(&mut b, dir + 4, ((self.imports.len() + 1) * 20) as u32);
            for (i, &rva) in name_rvas[..self.imports.len()].iter().enumerate() {
                let at = TABLES_RAW + i * 20;
                put32(&mut b, at, thunks);
                put32(&mut b, at + 12, rva);
                put32(&mut b, at + 16, thunks);
            }
        }
        if !self.delay.is_empty() {
            assert!(self.directories > 13);
            let dir = self.directory_at(13);
            put32(&mut b, dir, TABLES_RVA + (delay_raw - TABLES_RAW) as u32);
            put32(&mut b, dir + 4, ((self.delay.len() + 1) * 32) as u32);
            for (i, &rva) in name_rvas[self.imports.len()..].iter().enumerate() {
                let at = delay_raw + i * 32;
                put32(&mut b, at, 1); // адреса это RVA
                put32(&mut b, at + 4, rva);
                put32(&mut b, at + 12, thunks);
                put32(&mut b, at + 16, thunks);
            }
        }

        let names_len = (b.len() - NAMES_RAW) as u32;
        let table = self.section_table_at();
        assert!(table + 80 <= TABLES_RAW);
        let sections = [
            (b".rdata\0\0", TABLES_RVA, TABLES_RAW as u32, 0x400),
            (b".names\0\0", NAMES_RVA, NAMES_RAW as u32, names_len),
        ];
        for (i, (name, rva, raw, len)) in sections.into_iter().enumerate() {
            let at = table + i * 40;
            b[at..at + 8].copy_from_slice(name);
            put32(&mut b, at + 8, len);
            put32(&mut b, at + 12, rva);
            put32(&mut b, at + 16, len);
            put32(&mut b, at + 20, raw);
        }
        b
    }
}

/// Своя уникальная временная папка; удаляется при выходе из теста.
pub struct Sandbox {
    pub root: PathBuf,
}

impl Sandbox {
    pub fn new() -> Sandbox {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "padlite-games-test-{}-{nanos}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        Sandbox { root }
    }

    pub fn dir(&self, rel: &str) -> PathBuf {
        let p = self.root.join(rel);
        fs::create_dir_all(&p).unwrap();
        p
    }

    pub fn file(&self, rel: &str, bytes: &[u8]) -> PathBuf {
        let p = self.root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, bytes).unwrap();
        p
    }

    /// Папка игры на глубине 4: подъём на 3 родителя остаётся внутри песочницы.
    pub fn game_dir(&self) -> PathBuf {
        self.dir("l1/l2/l3/MyGame")
    }

    pub fn game(&self, pe: &Pe) -> PathBuf {
        let exe = self.game_dir().join("game.exe");
        fs::write(&exe, pe.build()).unwrap();
        exe
    }

    /// Поддельная папка Windows рядом, игры в неё не входят.
    pub fn windows(&self) -> PathBuf {
        self.dir("l1/l2/l3/Windows")
    }

    /// synthetic источники DLL с маркером, разные для разрядностей.
    pub fn sources(&self) -> Sources {
        Sources {
            x86: self.file("src/x86/padlite_xinput.dll", &own_dll("x86")),
            x64: self.file("src/x64/padlite_xinput.dll", &own_dll("x64")),
        }
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

pub fn own_dll(tag: &str) -> Vec<u8> {
    [b"MZ synthetic ", tag.as_bytes(), b" ", MARKER, b" end"].concat()
}

pub const FOREIGN: &[u8] = b"MZ synthetic foreign dll";

/// Содержимое папки: имя -> байты (у папок None).
pub fn snapshot(dir: &Path) -> BTreeMap<String, Option<Vec<u8>>> {
    fs::read_dir(dir)
        .unwrap()
        .map(|e| {
            let e = e.unwrap();
            let name = e.file_name().to_string_lossy().into_owned();
            (name, fs::read(e.path()).ok())
        })
        .collect()
}

pub fn lower_sorted(names: &[String]) -> Vec<String> {
    let mut v: Vec<String> = names.iter().map(|n| n.to_lowercase()).collect();
    v.sort();
    v
}

/// Детерминированный генератор мусора (xorshift64).
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn bytes(&mut self, len: usize) -> Vec<u8> {
        (0..len).map(|_| (self.next() >> 24) as u8).collect()
    }
}
