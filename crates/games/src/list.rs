//! Список игр: файл JSON, массив строк с путями. Разбор свой, чтобы обойтись `std`.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::str::Chars;

use crate::{GameList, MAX_GAMES};

/// Сотня самых длинных путей Windows заметно меньше.
const MAX_FILE: u64 = 16 * 1024 * 1024;

fn same(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

impl GameList {
    /// Нет файла: пустой список. Повреждённый файл не меняется.
    pub fn load(file: &Path) -> Result<GameList, String> {
        let mut bytes = Vec::new();
        let read = fs::File::open(file).and_then(|f| f.take(MAX_FILE + 1).read_to_end(&mut bytes));
        match read {
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(GameList::default()),
            Err(e) => return Err(format!("список игр не прочитан: {e}")),
        }
        let damaged = || "список игр повреждён".to_string();
        if bytes.len() as u64 > MAX_FILE {
            return Err(damaged());
        }
        let text = String::from_utf8(bytes).map_err(|_| damaged())?;
        let paths = parse(&text).ok_or_else(damaged)?;
        let mut list = GameList::default();
        for path in paths {
            list.add(PathBuf::from(path));
        }
        Ok(list)
    }

    /// Создаёт папку; прежний файл заменяется только целиком записанным новым.
    pub fn save(&self, file: &Path) -> io::Result<()> {
        let mut text = String::from("[");
        for (i, game) in self.games.iter().enumerate() {
            let path = game.to_str().ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "путь игры не в Юникоде")
            })?;
            text.push_str(if i == 0 { "\n  " } else { ",\n  " });
            quote(path, &mut text);
        }
        text.push_str("\n]\n");
        if let Some(dir) = file.parent().filter(|d| !d.as_os_str().is_empty()) {
            fs::create_dir_all(dir)?;
        }
        let mut temp = file.as_os_str().to_owned();
        temp.push(format!(".{}.tmp", std::process::id()));
        let temp = PathBuf::from(temp);
        let result = fs::write(&temp, text).and_then(|()| fs::rename(&temp, file));
        if result.is_err() {
            // временного файла могло и не появиться
            let _ = fs::remove_file(&temp);
        }
        result
    }

    /// `false`: такая игра уже есть (без учёта регистра) или список полон.
    pub fn add(&mut self, exe: PathBuf) -> bool {
        if self.games.len() >= MAX_GAMES || self.games.iter().any(|g| same(g, &exe)) {
            return false;
        }
        self.games.push(exe);
        true
    }

    /// Без учёта регистра. `false`: такой игры не было.
    pub fn remove(&mut self, exe: &Path) -> bool {
        let before = self.games.len();
        self.games.retain(|g| !same(g, exe));
        self.games.len() != before
    }
}

fn quote(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Только массив строк.
fn parse(text: &str) -> Option<Vec<String>> {
    let mut chars = text.chars();
    let mut items = Vec::new();
    if next_token(&mut chars)? != '[' {
        return None;
    }
    let mut token = next_token(&mut chars)?;
    while token != ']' {
        if token != '"' {
            return None;
        }
        items.push(string(&mut chars)?);
        token = match next_token(&mut chars)? {
            // после запятой обязательна следующая строка
            ',' => next_token(&mut chars).filter(|&c| c == '"')?,
            ']' => ']',
            _ => return None,
        };
    }
    next_token(&mut chars).is_none().then_some(items)
}

/// Следующий непробельный символ.
fn next_token(chars: &mut Chars) -> Option<char> {
    chars.find(|c| !matches!(c, ' ' | '\t' | '\r' | '\n'))
}

/// Остаток строки после открывающей кавычки.
fn string(chars: &mut Chars) -> Option<String> {
    let mut out = String::new();
    loop {
        match chars.next()? {
            '"' => return Some(out),
            '\\' => out.push(match chars.next()? {
                c @ ('"' | '\\' | '/') => c,
                'b' => '\u{8}',
                'f' => '\u{c}',
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                'u' => unicode(chars)?,
                _ => return None,
            }),
            c if c < ' ' => return None,
            c => out.push(c),
        }
    }
}

/// После `\u`; символы вне основной плоскости записаны парой.
fn unicode(chars: &mut Chars) -> Option<char> {
    let first = hex(chars)?;
    if !(0xD800..0xDC00).contains(&first) {
        return char::from_u32(first);
    }
    if chars.next()? != '\\' || chars.next()? != 'u' {
        return None;
    }
    let second = hex(chars)?;
    if !(0xDC00..0xE000).contains(&second) {
        return None;
    }
    char::from_u32(0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00))
}

fn hex(chars: &mut Chars) -> Option<u32> {
    (0..4).try_fold(0, |value, _| Some(value * 16 + chars.next()?.to_digit(16)?))
}
