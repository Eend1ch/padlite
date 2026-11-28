//! Волна 5А: `inspect_exe`, `dll_names`, `XInputDll`, `is_ours`.
//! synthetic: PE-файлы построены в тесте, настоящие exe не проверялись.

mod common;

use common::*;
use padlite_games::XInputDll::*;
use padlite_games::*;

const BOTH: [(u16, Arch); 2] = [(X86, Arch::X86), (X64, Arch::X64)];

#[test]
fn dll_file_names_and_order() {
    assert_eq!(XInputDll::ALL, [V1_1, V1_2, V1_3, V1_4, V9_1_0]);
    assert_eq!(
        XInputDll::ALL.map(XInputDll::file_name),
        [
            "xinput1_1.dll",
            "xinput1_2.dll",
            "xinput1_3.dll",
            "xinput1_4.dll",
            "xinput9_1_0.dll"
        ]
    );
}

#[test]
fn arch_without_tables() {
    for (machine, arch) in BOTH {
        let info = inspect_exe(&Pe::new(machine).build()).unwrap();
        assert_eq!(
            info,
            ExeInfo {
                arch,
                imports: vec![]
            }
        );
    }
}

#[test]
fn import_table() {
    for (machine, arch) in BOTH {
        for dll in XInputDll::ALL {
            let pe = Pe::new(machine).import(&["KERNEL32.dll", dll.file_name(), "user32.dll"]);
            let info = inspect_exe(&pe.build()).unwrap();
            assert_eq!(
                info,
                ExeInfo {
                    arch,
                    imports: vec![dll]
                }
            );
        }
    }
}

#[test]
fn delay_import_table() {
    for (machine, arch) in BOTH {
        let pe = Pe::new(machine).delay(&["d3d11.dll", "xinput1_3.dll"]);
        let info = inspect_exe(&pe.build()).unwrap();
        assert_eq!(
            info,
            ExeInfo {
                arch,
                imports: vec![V1_3]
            }
        );
    }
}

#[test]
fn both_tables_sorted_without_repeats() {
    for (machine, _) in BOTH {
        let pe = Pe::new(machine)
            .import(&["xinput9_1_0.dll", "xinput1_4.dll", "XINPUT1_4.DLL"])
            .delay(&["xinput1_4.dll", "xinput1_2.dll", "xinput1_1.dll"]);
        let info = inspect_exe(&pe.build()).unwrap();
        assert_eq!(info.imports, [V1_1, V1_2, V1_4, V9_1_0]);
    }
}

#[test]
fn names_ignore_case() {
    let pe = Pe::new(X64)
        .import(&["XINPUT1_3.DLL"])
        .delay(&["XInput9_1_0.dll"]);
    assert_eq!(inspect_exe(&pe.build()).unwrap().imports, [V1_3, V9_1_0]);
}

#[test]
fn similar_names_are_ignored() {
    let mut pe = Pe::new(X86).import(&[
        "xinput1_5.dll",
        "xinput1_3.dll.bak",
        "myxinput1_3.dll",
        "xinput1_3",
        "xinput.dll",
        "",
    ]);
    pe.imports.push(vec![0xFF, 0xFE, 0xC0, b'.', b'd']);
    assert_eq!(inspect_exe(&pe.build()).unwrap().imports, []);
}

#[test]
fn fewer_directories_means_no_table() {
    for (machine, _) in BOTH {
        let mut pe = Pe::new(machine).import(&["xinput1_3.dll"]);
        pe.directories = 2;
        assert_eq!(inspect_exe(&pe.build()).unwrap().imports, [V1_3]);
        let mut empty = Pe::new(machine);
        empty.directories = 0;
        assert_eq!(inspect_exe(&empty.build()).unwrap().imports, []);
    }
}

#[test]
fn not_pe() {
    for bytes in [
        &b""[..],
        b"M",
        b"ZM",
        b"\x7FELF\x02\x01\x01\0",
        b"just some text",
    ] {
        assert_eq!(inspect_exe(bytes), Err(PeError::NotPe), "{bytes:?}");
    }
    let good = Pe::new(X64).build();
    let mut no_mz = good.clone();
    no_mz[0] = b'X';
    assert_eq!(inspect_exe(&no_mz), Err(PeError::NotPe));
    let mut no_pe = good.clone();
    no_pe[PE_OFFSET + 2] = 1;
    assert_eq!(inspect_exe(&no_pe), Err(PeError::NotPe));
    assert_eq!(inspect_exe(&[0u8; 4096]), Err(PeError::NotPe));
}

#[test]
fn pe_offset_outside_file() {
    for offset in [0x10_0000, 0x7FFF_FFFF, 0xFFFF_FFFC, u32::MAX] {
        let mut b = Pe::new(X86).build();
        put32(&mut b, 0x3C, offset);
        assert!(
            matches!(inspect_exe(&b), Err(PeError::NotPe | PeError::Truncated)),
            "{offset:#x}"
        );
    }
}

#[test]
fn unsupported_arch() {
    for machine in [0u16, 0x01C0, 0x01C4, 0xAA64, 0x0200, 0xFFFF] {
        let mut b = Pe::new(X64).build();
        put16(&mut b, PE_OFFSET + 4, machine);
        assert_eq!(inspect_exe(&b), Err(PeError::UnsupportedArch(machine)));
    }
}

#[test]
fn every_truncation_is_an_error() {
    for (machine, _) in BOTH {
        let pe = Pe::new(machine)
            .import(&["kernel32.dll", "xinput1_3.dll"])
            .delay(&["xinput1_4.dll"]);
        let full = pe.build();
        assert_eq!(inspect_exe(&full).unwrap().imports, [V1_3, V1_4]);
        for len in 0..full.len() {
            let r = inspect_exe(&full[..len]);
            if len < 2 {
                assert_eq!(r, Err(PeError::NotPe), "len={len}");
            } else if len < PE_OFFSET + 4 {
                assert!(
                    matches!(r, Err(PeError::NotPe | PeError::Truncated)),
                    "len={len}: {r:?}"
                );
            } else {
                assert_eq!(r, Err(PeError::Truncated), "len={len}");
            }
        }
    }
}

#[test]
fn extra_bytes_at_end_are_fine() {
    let mut b = Pe::new(X86).import(&["xinput1_3.dll"]).build();
    b.extend_from_slice(&[0xAB; 1000]);
    assert_eq!(inspect_exe(&b).unwrap().imports, [V1_3]);
}

#[test]
fn bad_rva_in_tables() {
    for (machine, _) in BOTH {
        let pe = Pe::new(machine)
            .import(&["xinput1_3.dll"])
            .delay(&["xinput1_4.dll"]);
        let places = [
            ("import directory", pe.directory_at(1)),
            ("delay directory", pe.directory_at(13)),
            ("import name", TABLES_RAW + 12),
            ("delay name", pe.delay_table_raw() + 4),
        ];
        for (what, at) in places {
            for rva in [0x0010_0010u32, 0x7FFF_FFF0, u32::MAX] {
                let mut b = pe.build();
                put32(&mut b, at, rva);
                assert_eq!(inspect_exe(&b), Err(PeError::Truncated), "{what} {rva:#x}");
            }
        }
    }
}

#[test]
fn section_pointing_outside_file() {
    let pe = Pe::new(X64).import(&["xinput1_3.dll"]);
    for raw in [0x0010_0000, u32::MAX - 4, u32::MAX] {
        let mut b = pe.build();
        put32(&mut b, pe.section_table_at() + 20, raw);
        assert_eq!(inspect_exe(&b), Err(PeError::Truncated), "{raw:#x}");
    }
}

#[test]
fn huge_header_values_never_panic() {
    let pe = Pe::new(X86)
        .import(&["xinput1_3.dll"])
        .delay(&["xinput1_4.dll"]);
    let s = pe.section_table_at();
    let fields32 = [
        0x3C,
        pe.directory_at(0) - 4,
        pe.directory_at(1),
        pe.directory_at(1) + 4,
        pe.directory_at(13),
        pe.directory_at(13) + 4,
        s + 8,
        s + 12,
        s + 16,
        s + 20,
        s + 52,
        s + 60,
        TABLES_RAW + 12,
    ];
    for at in fields32 {
        for v in [0, 1, 0x7FFF_FFFF, 0x8000_0000, u32::MAX - 1, u32::MAX] {
            let mut b = pe.build();
            put32(&mut b, at, v);
            let _ = inspect_exe(&b);
        }
    }
    // число секций и размер optional header
    for at in [PE_OFFSET + 6, PE_OFFSET + 20] {
        for v in [0, 1, 0x7FFF, u16::MAX] {
            let mut b = pe.build();
            put16(&mut b, at, v);
            let _ = inspect_exe(&b);
        }
    }
    // неизвестный magic
    let mut b = pe.build();
    put16(&mut b, pe.optional_at(), 0x0107);
    let _ = inspect_exe(&b);
}

/// Таблица импорта без нулевой записи до самого конца файла: обход заканчивается ошибкой.
#[test]
fn table_without_terminator_ends() {
    let pe = Pe::new(X64).import(&["xinput1_3.dll"]);
    let mut b = pe.build();
    let end = TABLES_RAW + 20 * 3000;
    b.resize(end, 0);
    let s = pe.section_table_at();
    put32(&mut b, s + 8, (end - TABLES_RAW) as u32);
    put32(&mut b, s + 16, (end - TABLES_RAW) as u32);
    put32(&mut b, pe.directory_at(1) + 4, u32::MAX);
    // вторая секция больше не нужна и не должна пересекаться по адресам
    put32(&mut b, s + 40 + 12, 0x0100_0000);
    // каждая запись целиком: имя это строка внутри той же секции
    let record: Vec<u8> = [TABLES_RVA; 5]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    for chunk in b[TABLES_RAW..end].chunks_mut(20) {
        chunk.copy_from_slice(&record);
    }
    assert_eq!(inspect_exe(&b), Err(PeError::Truncated));
}

#[test]
fn name_without_zero_at_end_of_file() {
    let mut b = Pe::new(X86).import(&["xinput1_3.dll"]).build();
    *b.last_mut().unwrap() = b'x';
    assert_eq!(inspect_exe(&b), Err(PeError::Truncated));
}

#[test]
fn mutated_files_never_panic() {
    let base = Pe::new(X64)
        .import(&["kernel32.dll", "xinput1_3.dll"])
        .delay(&["xinput1_4.dll"])
        .build();
    let mut rng = Rng(0xDEAD_BEEF_0001);
    for _ in 0..30_000 {
        let mut b = base.clone();
        for _ in 0..1 + rng.next() % 8 {
            let at = rng.next() as usize % b.len();
            b[at] = match rng.next() % 3 {
                0 => 0xFF,
                1 => 0,
                _ => rng.next() as u8,
            };
        }
        if let Ok(info) = inspect_exe(&b) {
            assert!(info.imports.windows(2).all(|w| w[0] < w[1]));
        }
    }
}

#[test]
fn random_garbage_never_panics() {
    let mut rng = Rng(77);
    for i in 0..3000 {
        let len = rng.next() as usize % 2048;
        let mut b = rng.bytes(len);
        if i % 2 == 0 && b.len() > 0x100 {
            b[..2].copy_from_slice(b"MZ");
            put32(&mut b, 0x3C, 0x40);
            b[0x40..0x44].copy_from_slice(b"PE\0\0");
            put16(&mut b, 0x44, if i % 4 == 0 { X86 } else { X64 });
        }
        let _ = inspect_exe(&b);
    }
}

#[test]
fn dll_names_from_imports_or_default() {
    for arch in [Arch::X86, Arch::X64] {
        let empty = ExeInfo {
            arch,
            imports: vec![],
        };
        assert_eq!(dll_names(&empty), [V1_3, V1_4, V9_1_0]);
        for imports in [vec![V1_1], vec![V1_2, V9_1_0], XInputDll::ALL.to_vec()] {
            let info = ExeInfo {
                arch,
                imports: imports.clone(),
            };
            assert_eq!(dll_names(&info), imports);
        }
    }
}

#[test]
fn marker_detection() {
    assert_eq!(MARKER, b"PadLite-XInput-Proxy-v1");
    assert!(is_ours(MARKER));
    assert!(is_ours(&[b"before ", MARKER].concat()));
    assert!(is_ours(&[MARKER, b" after"].concat()));
    assert!(is_ours(
        &[&[0u8; 100_000][..], MARKER, &[0xFF; 100]].concat()
    ));
    // ложное начало маркера перед настоящим
    assert!(is_ours(&[b"PadLite-XInput-", MARKER].concat()));
    assert!(!is_ours(b""));
    assert!(!is_ours(b"MZ"));
    assert!(!is_ours(&MARKER[..MARKER.len() - 1]));
    assert!(!is_ours(&MARKER[1..]));
    assert!(!is_ours(b"padlite-xinput-proxy-v1"));
    assert!(!is_ours(b"PadLite-XInput-Proxy-v2"));
}
