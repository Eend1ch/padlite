//! Импорт и экспорт профилей (SPEC, «Интерфейсы волны 5», 5.4).

use std::collections::HashSet;

use serde_json::{json, Value};

use crate::{Profile, MAX_PROFILES};

pub const PROFILE_FILE_FORMAT: &str = "padlite-profiles";
pub const PROFILE_FILE_VERSION: u32 = 1;

pub fn export_profiles(profiles: &[Profile]) -> String {
    let file = json!({
        "format": PROFILE_FILE_FORMAT,
        "version": PROFILE_FILE_VERSION,
        "profiles": profiles,
    });
    // `Value` всегда записывается
    serde_json::to_string_pretty(&file).unwrap_or_default()
}

/// Экспортирует один профиль как отдельный читаемый JSON-файл.
pub fn export_profile(profile: &Profile) -> String {
    serde_json::to_string_pretty(profile).unwrap_or_default()
}

/// Профили из файла или причина отказа. Принимает как пакет `padlite-profiles`,
/// так и одиночный JSON-файл профиля `{ "name": "...", "settings": { ... } }`.
pub fn import_profiles(text: &str) -> Result<Vec<Profile>, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    // глубину вложенности ограничивает serde_json
    let mut file: Value =
        serde_json::from_str(text).map_err(|e| format!("файл не разобран как JSON: {e}"))?;
    // Поддержка одиночного файла профиля (из папки `profiles/*.json`)
    if file.is_object()
        && file.get("format").is_none()
        && file.get("name").and_then(Value::as_str).is_some()
        && file.get("settings").is_some_and(Value::is_object)
    {
        let mut profile: Profile =
            serde_json::from_value(file).map_err(|e| format!("профиль не разобран: {e}"))?;
        profile.validate()?;
        profile.name = profile.name.trim().to_string();
        return Ok(vec![profile]);
    }
    if file.get("format").and_then(Value::as_str) != Some(PROFILE_FILE_FORMAT) {
        return Err("это не файл профилей PadLite".into());
    }
    if file.get("version").and_then(Value::as_u64) != Some(PROFILE_FILE_VERSION.into()) {
        return Err("версия файла профилей не поддерживается".into());
    }
    let Some(Value::Array(items)) = file.get_mut("profiles").map(Value::take) else {
        return Err("в файле нет списка профилей".into());
    };
    if items.is_empty() {
        return Err("в файле нет ни одного профиля".into());
    }
    if items.len() > MAX_PROFILES {
        return Err(format!("в файле больше {MAX_PROFILES} профилей"));
    }
    let mut names = HashSet::new();
    let mut profiles = Vec::with_capacity(items.len());
    for (item, number) in items.into_iter().zip(1..) {
        // serde принял бы и массив значений по порядку полей
        if !item.is_object() {
            return Err(format!("профиль {number}: должен быть объектом"));
        }
        let mut profile: Profile = serde_json::from_value(item)
            .map_err(|e| format!("профиль {number} не разобран: {e}"))?;
        profile
            .validate()
            .map_err(|reason| format!("профиль {number}: {reason}"))?;
        profile.name = profile.name.trim().to_string();
        if !names.insert(profile.name.to_lowercase()) {
            return Err(format!("два профиля с именем «{}»", profile.name));
        }
        profiles.push(profile);
    }
    Ok(profiles)
}
