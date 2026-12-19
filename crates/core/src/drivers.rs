//! Необязательные драйверы (SPEC, «Волна 6»): что ставится, как понять итог
//! установки и как менять списки HidHide, не трогая чужих записей. Только расчёты,
//! без Windows API.

use serde::{Deserialize, Serialize};

/// Тип установщика: определяет ключи тихой установки и коды возврата.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallerKind {
    /// Advanced Installer / Windows Installer (HidHide).
    AdvancedInstaller,
    /// Inno Setup (`usbip-win2`).
    InnoSetup,
}

impl InstallerKind {
    /// Аргументы тихой установки без перезагрузки.
    pub const fn silent_args(self) -> &'static str {
        match self {
            Self::AdvancedInstaller => "/exenoui /qn /norestart",
            Self::InnoSetup => "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART",
        }
    }
}

/// Архитектурный пакет установщика на `github.com`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DriverPackage {
    /// Путь на `github.com` без имени сервера.
    pub path: &'static str,
    pub file: &'static str,
    pub size: u64,
    /// SHA-256 файла: файл с другой суммой не запускается.
    pub sha256: &'static str,
}

/// Драйвер, который пользователь может поставить по желанию.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Driver {
    pub id: &'static str,
    pub name: &'static str,
    pub version: &'static str,
    pub publisher: &'static str,
    pub license: &'static str,
    /// Страница проекта: открывается по кнопке.
    pub page: &'static str,
    /// Сборка для Windows x64.
    pub x64: DriverPackage,
    /// Отдельная сборка для Windows на ARM64, если есть.
    pub arm64: Option<DriverPackage>,
    /// Тип установщика.
    pub installer: InstallerKind,
    /// Имя службы: по нему видно, что драйвер установлен.
    pub service: &'static str,
    /// Фильтр подключается к устройствам только после перезагрузки.
    pub needs_reboot: bool,
}

impl Driver {
    /// Выбирает подходящий пакет под архитектуру Windows.
    pub const fn package(&self, is_arm64: bool) -> Option<&DriverPackage> {
        if is_arm64 {
            self.arm64.as_ref()
        } else {
            Some(&self.x64)
        }
    }

    /// Удобный перебор всех пакетов (для тестов целостности каталога).
    pub fn all_packages(&self) -> Vec<&DriverPackage> {
        let mut out = vec![&self.x64];
        if let Some(arm) = &self.arm64 {
            out.push(arm);
        }
        out
    }
}

/// Суммы сверены с официальными релизами GitHub и манифестами winget.
pub const DRIVERS: [Driver; 2] = [
    Driver {
        id: "usbip",
        name: "usbip-win2",
        version: "0.9.8.1",
        publisher: "Vadim Grinko",
        license: "BSD-2-Clause",
        page: "https://github.com/vadimgrn/usbip-win2",
        x64: DriverPackage {
            path: "/vadimgrn/usbip-win2/releases/download/v.0.9.8.1/USBip-0.9.8.1-x64.exe",
            file: "USBip-0.9.8.1-x64.exe",
            size: 26_083_632,
            sha256: "38cad6d4432b52d5bb9409d9ad03b72fdffc4ada4cd3a48fbeca1a2752a8518a",
        },
        arm64: Some(DriverPackage {
            path: "/vadimgrn/usbip-win2/releases/download/v.0.9.8.1/USBip-0.9.8.1-arm64.exe",
            file: "USBip-0.9.8.1-arm64.exe",
            size: 19_060_408,
            sha256: "cab7ff97f79275eeb5c5b8bb2eb3111ff6b6c4eead07d9bec9be5bd1e3a35800",
        }),
        installer: InstallerKind::InnoSetup,
        service: "usbip2_ude",
        needs_reboot: false,
    },
    Driver {
        id: "hidhide",
        name: "HidHide",
        version: "1.5.230",
        publisher: "Nefarius Software Solutions e.U.",
        license: "MIT",
        page: "https://github.com/nefarius/HidHide",
        x64: DriverPackage {
            path: "/nefarius/HidHide/releases/download/v1.5.230.0/HidHide_1.5.230_x64.exe",
            file: "HidHide_1.5.230_x64.exe",
            size: 8_078_016,
            sha256: "f4bbbcb82e6258641b887c74bc81c4c5f66e4aa811808dfc304347687b7605f6",
        },
        arm64: None,
        installer: InstallerKind::AdvancedInstaller,
        service: "HidHide",
        needs_reboot: true,
    },
];

pub fn driver(id: &str) -> Option<&'static Driver> {
    DRIVERS.iter().find(|d| d.id == id)
}

/// Чем закончился установщик.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallOutcome {
    Done,
    Reboot,
    Cancelled,
    /// Уже идёт другая установка Windows Installer.
    Busy,
    Failed(u32),
}

/// Коды Windows Installer (Advanced Installer).
pub fn install_outcome(code: u32) -> InstallOutcome {
    install_outcome_for(InstallerKind::AdvancedInstaller, code)
}

/// Коды завершения установщика с учётом его типа.
pub fn install_outcome_for(kind: InstallerKind, code: u32) -> InstallOutcome {
    match kind {
        InstallerKind::AdvancedInstaller => match code {
            0 => InstallOutcome::Done,
            1641 | 3010 => InstallOutcome::Reboot,
            1602 => InstallOutcome::Cancelled,
            1618 => InstallOutcome::Busy,
            code => InstallOutcome::Failed(code),
        },
        InstallerKind::InnoSetup => match code {
            0 => InstallOutcome::Done,
            3010 => InstallOutcome::Reboot,
            // Inno Setup: 2 = отменено до начала, 5 = отменено пользователем в процессе
            2 | 5 => InstallOutcome::Cancelled,
            code => InstallOutcome::Failed(code),
        },
    }
}

/// `\\?\HID#VID_054C&PID_0CE6&MI_03#7&1#{guid}` -> `HID\VID_054C&PID_0CE6&MI_03\7&1`:
/// так устройства называет HidHide.
pub fn hid_instance_id(path: &str) -> Option<String> {
    let rest = path
        .strip_prefix(r"\\?\")
        .or_else(|| path.strip_prefix(r"\\.\"))?;
    // последняя часть: GUID интерфейса; в имени устройства по Bluetooth GUID тоже есть
    let (device, interface) = rest.rsplit_once('#')?;
    let parts: Vec<&str> = device.split('#').collect();
    let hid = parts.len() == 3
        && parts[0].eq_ignore_ascii_case("hid")
        && parts.iter().all(|p| !p.is_empty())
        && interface.starts_with('{');
    hid.then(|| parts.join("\\").to_uppercase())
}

/// Список строк в формате Windows `MULTI_SZ`.
pub fn to_multi_sz(items: &[String]) -> Vec<u16> {
    let mut out: Vec<u16> = items
        .iter()
        .filter(|item| !item.is_empty())
        .flat_map(|item| item.encode_utf16().chain([0]))
        .collect();
    // и пустой список заканчивается двумя нулями
    if out.is_empty() {
        out.push(0);
    }
    out.push(0);
    out
}

pub fn from_multi_sz(data: &[u16]) -> Vec<String> {
    data.split(|&c| c == 0)
        .take_while(|item| !item.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

/// Настройки HidHide, которые меняет PadLite.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HideLists {
    /// Программы, которым скрытые устройства видны.
    pub apps: Vec<String>,
    /// Скрытые устройства.
    pub devices: Vec<String>,
    pub active: bool,
}

/// Что из настроек HidHide добавил PadLite. Хранится в файле: после сбоя по нему
/// убирается ровно своё.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct HideRecord {
    pub devices: Vec<String>,
    pub app: Option<String>,
    pub activated: bool,
}

impl HideRecord {
    pub fn is_empty(&self) -> bool {
        *self == HideRecord::default()
    }

    pub fn to_json(&self) -> String {
        // строки и флаг записываются всегда
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    pub fn from_json(text: &str) -> Option<HideRecord> {
        serde_json::from_str(text).ok()
    }
}

/// HidHide выключен, но в его списке есть чужие устройства: включение скрыло бы и их.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ForeignDevices;

fn has(list: &[String], item: &str) -> bool {
    list.iter().any(|own| same(own, item))
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// Скрыть ровно `want` и сделать их видимыми для `app`. Записи, которые были до
/// PadLite, остаются и в [`HideRecord`] не попадают.
pub fn plan_hide(
    now: &HideLists,
    record: &HideRecord,
    want: &[String],
    app: &str,
) -> Result<(HideLists, HideRecord), ForeignDevices> {
    let (base, _) = plan_release(now, record);
    if want.is_empty() {
        return Ok((base, HideRecord::default()));
    }
    if !base.active && base.devices.iter().any(|d| !has(want, d)) {
        return Err(ForeignDevices);
    }
    let mut next = base.clone();
    let mut mine = HideRecord {
        activated: !base.active,
        ..HideRecord::default()
    };
    next.active = true;
    if !has(&next.apps, app) {
        next.apps.push(app.into());
        mine.app = Some(app.into());
    }
    for device in want {
        if !has(&next.devices, device) {
            next.devices.push(device.clone());
            mine.devices.push(device.clone());
        }
    }
    Ok((next, mine))
}

/// Убрать только своё. Второе значение: `true`, если что-то изменится.
pub fn plan_release(now: &HideLists, record: &HideRecord) -> (HideLists, bool) {
    let mut next = now.clone();
    next.devices.retain(|d| !has(&record.devices, d));
    if let Some(app) = &record.app {
        next.apps.retain(|a| !same(a, app));
    }
    // устройство, скрытое пользователем за это время, останется скрытым
    if record.activated && next.devices.is_empty() {
        next.active = false;
    }
    let changed = next != *now;
    (next, changed)
}
