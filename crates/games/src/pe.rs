//! Разбор заголовков PE: разрядность и импортируемые DLL XInput.
//! Данные любые: все чтения проверяют границы, обходы ограничены.

use std::io::{self, Cursor, Read, Seek, SeekFrom};

use crate::{Arch, ExeInfo, PeError, XInputDll};

const MACHINE_X86: u16 = 0x014C;
const MACHINE_X64: u16 = 0x8664;
const IMPORT_DIRECTORY: u32 = 1;
const DELAY_DIRECTORY: u32 = 13;
const CLR_DIRECTORY: u32 = 14;
/// Начало `IMAGE_COR20_HEADER` вместе с полем флагов.
const CLR_RECORD: u32 = 20;
const CLR_ILONLY: u32 = 1;
const CLR_32BITREQUIRED: u32 = 2;
const IMPORT_RECORD: u32 = 20;
const DELAY_RECORD: u32 = 32;
/// Записей в одной таблице: у настоящих программ их не больше нескольких сотен.
const MAX_RECORDS: u32 = 2048;
/// Имя DLL вместе с нулём.
const MAX_NAME: usize = 512;

/// Файл, из которого читаются только нужные части.
struct Bytes<R> {
    reader: R,
    len: u64,
    /// Ошибка чтения (не выход за конец файла).
    failed: Option<io::Error>,
}

impl<R: Read + Seek> Bytes<R> {
    fn get(&mut self, at: u64, len: usize) -> Result<Vec<u8>, PeError> {
        if at.checked_add(len as u64).is_none_or(|end| end > self.len) {
            return Err(PeError::Truncated);
        }
        let mut bytes = vec![0; len];
        let read = self
            .reader
            .seek(SeekFrom::Start(at))
            .and_then(|_| self.reader.read_exact(&mut bytes));
        match read {
            Ok(()) => Ok(bytes),
            Err(error) => {
                self.failed = Some(error);
                Err(PeError::Truncated)
            }
        }
    }

    fn u16(&mut self, at: u64) -> Result<u16, PeError> {
        let b = self.get(at, 2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self, at: u64) -> Result<u32, PeError> {
        Ok(field32(&self.get(at, 4)?, 0))
    }
}

/// Вызывающий гарантирует `record.len() >= at + 4`.
fn field32(record: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([record[at], record[at + 1], record[at + 2], record[at + 3]])
}

struct Section {
    rva: u32,
    /// Сколько байт секции лежит в файле.
    len: u32,
    raw: u32,
}

struct Image<'a, R> {
    file: &'a mut Bytes<R>,
    sections: Vec<Section>,
}

impl<R: Read + Seek> Image<'_, R> {
    /// Место в файле и сколько байт секции доступно начиная с него.
    fn locate(&self, rva: u32) -> Result<(u64, u32), PeError> {
        self.sections
            .iter()
            .find_map(|s| {
                let inside = rva.checked_sub(s.rva).filter(|&inside| inside < s.len)?;
                let at = s.raw.checked_add(inside)?;
                Some((u64::from(at), s.len - inside))
            })
            .ok_or(PeError::Truncated)
    }

    fn record(&mut self, rva: u32, len: u32) -> Result<Vec<u8>, PeError> {
        let (at, available) = self.locate(rva)?;
        if available < len {
            return Err(PeError::Truncated);
        }
        self.file.get(at, len as usize)
    }

    fn name(&mut self, rva: u32) -> Result<Vec<u8>, PeError> {
        let (at, available) = self.locate(rva)?;
        let rest = self.file.len.checked_sub(at).ok_or(PeError::Truncated)?;
        let len = rest.min(u64::from(available)).min(MAX_NAME as u64);
        let mut name = self.file.get(at, len as usize)?;
        let end = name.iter().position(|&b| b == 0);
        name.truncate(end.ok_or(PeError::Truncated)?);
        Ok(name)
    }

    /// Имена DLL из таблицы записей по `size` байт; адрес имени в поле `name_at`,
    /// пустое поле заканчивает таблицу. `base`: что вычесть из адреса имени.
    fn table(
        &mut self,
        mut rva: u32,
        size: u32,
        name_at: usize,
        base: impl Fn(&[u8]) -> u32,
        found: &mut Vec<XInputDll>,
    ) -> Result<(), PeError> {
        for _ in 0..MAX_RECORDS {
            let record = self.record(rva, size)?;
            let field = field32(&record, name_at);
            if field == 0 {
                return Ok(());
            }
            let name_rva = field.checked_sub(base(&record)).ok_or(PeError::Truncated)?;
            let name = self.name(name_rva)?;
            found.extend(
                XInputDll::ALL
                    .into_iter()
                    .filter(|dll| name.eq_ignore_ascii_case(dll.file_name().as_bytes())),
            );
            rva = rva.checked_add(size).ok_or(PeError::Truncated)?;
        }
        Err(PeError::Truncated)
    }
}

/// Разрядность и имена DLL XInput из таблиц импорта и отложенного импорта.
pub fn inspect_exe(bytes: &[u8]) -> Result<ExeInfo, PeError> {
    parse(&mut Bytes {
        reader: Cursor::new(bytes),
        len: bytes.len() as u64,
        failed: None,
    })
}

/// То же по файлу длиной `len`, без чтения его целиком. Внешняя ошибка: файл не
/// прочитался.
pub(crate) fn inspect_reader(
    reader: impl Read + Seek,
    len: u64,
) -> io::Result<Result<ExeInfo, PeError>> {
    let mut file = Bytes {
        reader,
        len,
        failed: None,
    };
    let info = parse(&mut file);
    match file.failed {
        Some(error) => Err(error),
        None => Ok(info),
    }
}

fn parse<R: Read + Seek>(file: &mut Bytes<R>) -> Result<ExeInfo, PeError> {
    if file.get(0, 2).map_err(|_| PeError::NotPe)? != b"MZ" {
        return Err(PeError::NotPe);
    }
    let pe = u64::from(file.u32(0x3C)?);
    if file.get(pe, 4)? != b"PE\0\0" {
        return Err(PeError::NotPe);
    }
    // смещения ниже не переполняются: `pe` не дальше конца файла
    let coff = pe + 4;
    let mut arch = match file.u16(coff)? {
        MACHINE_X86 => Arch::X86,
        MACHINE_X64 => Arch::X64,
        other => return Err(PeError::UnsupportedArch(other)),
    };
    let section_count = usize::from(file.u16(coff + 2)?);
    let optional_len = u64::from(file.u16(coff + 16)?);
    let optional = coff + 20;
    // смещение data directories и ImageBase (нужен только 32-битным)
    let (directories, image_base, pe32) = match file.u16(optional)? {
        0x10B => (optional + 96, file.u32(optional + 28)?, true),
        0x20B => (optional + 112, 0, false),
        _ => return Err(PeError::NotPe),
    };
    let directory_count = file.u32(directories - 4)?;
    let mut directory = |index: u32| -> Result<u32, PeError> {
        if index < directory_count {
            file.u32(directories + u64::from(index) * 8)
        } else {
            Ok(0)
        }
    };
    let imports = directory(IMPORT_DIRECTORY)?;
    let delay = directory(DELAY_DIRECTORY)?;
    let clr = directory(CLR_DIRECTORY)?;

    let sections = file
        .get(optional + optional_len, section_count * 40)?
        .as_chunks::<40>()
        .0
        .iter()
        .map(|header| Section {
            rva: field32(header, 12),
            len: field32(header, 16),
            raw: field32(header, 20),
        })
        .collect();
    let mut image = Image { file, sections };

    // .NET AnyCPU записан как x86, но на 64-битной Windows работает в 64 битах
    if pe32 && arch == Arch::X86 && clr != 0 {
        let flags = field32(&image.record(clr, CLR_RECORD)?, 16);
        if flags & (CLR_ILONLY | CLR_32BITREQUIRED) == CLR_ILONLY {
            arch = Arch::X64;
        }
    }

    let mut found = Vec::new();
    if imports != 0 {
        image.table(imports, IMPORT_RECORD, 12, |_| 0, &mut found)?;
    }
    if delay != 0 {
        // без бита 0 в атрибутах (старые компоновщики) в таблице не RVA, а адреса
        let base = |record: &[u8]| match field32(record, 0) & 1 {
            0 => image_base,
            _ => 0,
        };
        image.table(delay, DELAY_RECORD, 4, base, &mut found)?;
    }
    found.sort();
    found.dedup();
    Ok(ExeInfo {
        arch,
        imports: found,
    })
}
