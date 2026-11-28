//! «Доктор» (SPEC, «Интерфейсы волны 5», 5.3): только подсказки по собранным фактам.

use std::cmp::Reverse;

use crate::PadState;

/// Заряд, при котором пора подключать кабель.
const LOW_PERCENT: u8 = 15;

#[derive(Debug, Clone, PartialEq)]
pub struct DoctorFacts {
    pub daemon: bool,
    pub pads: Vec<PadState>,
    pub full_bluetooth: bool,
    pub problems: Vec<String>,
    pub processes: Vec<String>,
    pub hidhide: bool,
}

/// Порядок объявления: возрастание.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Ok,
    Info,
    Warning,
    Problem,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub code: String,
    pub severity: Severity,
    pub title: String,
    pub advice: String,
}

fn finding(code: &str, severity: Severity, title: &str, advice: impl Into<String>) -> Finding {
    Finding {
        code: code.into(),
        severity,
        title: title.into(),
        advice: advice.into(),
    }
}

/// Находки по убыванию важности, при равной в порядке таблицы SPEC.
pub fn diagnose(facts: &DoctorFacts) -> Vec<Finding> {
    use Severity::{Info, Problem, Warning};
    let running = |names: &[&str]| {
        facts
            .processes
            .iter()
            .any(|p| names.iter().any(|name| p.eq_ignore_ascii_case(name)))
    };
    let mut found = Vec::new();
    // без фоновой программы о геймпадах и ошибках записи ничего не известно
    if !facts.daemon {
        found.push(finding(
            "no_daemon",
            Problem,
            "Фоновая программа не отвечает",
            "Нажмите «Запустить», а если она уже запущена, «Повторить подключение».",
        ));
    } else if facts.pads.is_empty() {
        found.push(finding(
            "no_pad",
            Problem,
            "Геймпад не найден",
            "Подключите геймпад кабелем USB или нажмите на нём кнопку PS, если он уже \
             сопряжён по Bluetooth. Проверьте, что кабель передаёт данные.",
        ));
    }
    if facts.daemon && !facts.problems.is_empty() {
        found.push(finding(
            "write_errors",
            Problem,
            "Ошибки при работе с геймпадом",
            format!(
                "Закройте программы, которые используют геймпад, и подключите его заново. \
                 Ошибки: {}",
                facts.problems.join("; ")
            ),
        ));
    }
    if facts.daemon && facts.pads.iter().any(|p| p.bus == "bt" && !p.full) {
        let advice = if facts.full_bluetooth {
            "Полный режим уже включён: выключите геймпад (удерживайте кнопку PS) и включите \
             снова или подключите кабель USB."
        } else {
            "Откройте «Настройки» и отметьте «Полный режим Bluetooth» (прочитайте \
             предупреждение рядом) или подключите кабель USB."
        };
        found.push(finding(
            "bt_compat",
            Warning,
            "Bluetooth в режиме совместимости: доступны не все функции",
            advice,
        ));
    }
    if running(&["ds4windows.exe"]) {
        found.push(finding(
            "ds4windows",
            Warning,
            "Запущена программа DS4Windows",
            "Выйдите из DS4Windows через её значок в трее: две программы мешают друг другу.",
        ));
    }
    if running(&["dsx.exe", "dualsensex.exe"]) {
        found.push(finding(
            "dsx",
            Warning,
            "Запущена программа DSX (DualSenseX)",
            "Выйдите из DSX через её значок в трее: обе программы управляют эффектами.",
        ));
    }
    if facts.hidhide {
        found.push(finding(
            "hidhide",
            Warning,
            "Установлен HidHide",
            "Если геймпад не виден, откройте настройки HidHide и разрешите ему PadLite или \
             уберите геймпад из списка скрытых устройств.",
        ));
    }
    if running(&["steam.exe"]) {
        found.push(finding(
            "steam",
            Info,
            "Запущен Steam",
            "При двойном вводе отключите Steam Input в свойствах игры (раздел «Контроллер»). \
             Steam Input может перезаписывать подсветку и триггеры.",
        ));
    }
    if running(&["gamebar.exe", "gamebarftserver.exe"]) {
        found.push(finding(
            "game_bar",
            Info,
            "Запущена Xbox Game Bar",
            "Если кнопка PS открывает лишнее окно, отключите открытие Game Bar с геймпада \
             в параметрах Windows: «Игры», «Xbox Game Bar».",
        ));
    }
    let low = |p: &PadState| {
        p.charging == "discharging" && p.battery_percent.is_some_and(|n| n <= LOW_PERCENT)
    };
    if facts.daemon && facts.pads.iter().any(low) {
        found.push(finding(
            "low_battery",
            Info,
            "Низкий заряд геймпада",
            "Подключите геймпад кабелем USB, чтобы зарядить.",
        ));
    }
    if found.iter().all(|f| f.severity < Warning) {
        found.push(finding(
            "all_good",
            Severity::Ok,
            "Проблем не найдено",
            "Ничего нажимать не нужно. Кнопки и стики можно посмотреть в разделе «Проверка».",
        ));
    }
    // сортировка устойчивая: порядок таблицы сохраняется
    found.sort_by_key(|f| Reverse(f.severity));
    found
}
