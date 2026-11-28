//! Текст для вывода в консоль.

use padlite_core::{
    Battery, Bus, Buttons, Calibration, ChargeStatus, Dpad, InputState, Model, ReportKind,
};

pub fn model(model: Model) -> &'static str {
    match model {
        Model::DualSense => "DualSense",
        Model::DualSenseEdge => "DualSense Edge",
    }
}

pub fn bus(bus: Bus) -> &'static str {
    match bus {
        Bus::Usb => "USB",
        Bus::Bluetooth => "Bluetooth",
    }
}

/// Пояснение к режиму Bluetooth; для USB не нужно.
pub fn mode(kind: ReportKind, full_requested: bool) -> Option<&'static str> {
    match kind {
        ReportKind::Usb => None,
        ReportKind::BtSimple => Some(
            "режим Bluetooth «совместимость»: заряд, датчики, тачпад, кнопка и индикатор \
             микрофона недоступны (для них нужен полный режим, --full)",
        ),
        ReportKind::BtFull if full_requested => Some("режим Bluetooth «полный»"),
        ReportKind::BtFull => Some("режим Bluetooth «полный» (его включили не в этом запуске)"),
    }
}

/// Одна строка состояния. Кнопки Edge показываются только для Edge.
pub fn state(
    state: &InputState,
    model: Model,
    battery: Option<&Battery>,
    calibration: &Calibration,
) -> String {
    let (l, r) = (&state.left_stick, &state.right_stick);
    let mut line = format!(
        "L {:3},{:3} R {:3},{:3} L2 {:3} R2 {:3} | {}",
        l.x,
        l.y,
        r.x,
        r.y,
        state.l2,
        state.r2,
        buttons(&state.buttons, model)
    );
    if let Some(b) = battery {
        line += &format!(" | заряд {}", charge(b));
    }
    if let Some(raw) = &state.sensors {
        let m = calibration.apply(raw);
        let [x, y, z] = m.accel_g;
        let total = (x * x + y * y + z * z).sqrt();
        let [pitch, yaw, roll] = m.gyro_dps;
        line += &format!(
            " | гиро {pitch:.1} {yaw:.1} {roll:.1} | уск {x:.2} {y:.2} {z:.2} (сумма {total:.2} g)"
        );
    }
    if let Some(touch) = &state.touch {
        for t in touch.iter().filter(|t| t.active) {
            line += &format!(" | касание {}: {},{}", t.id, t.x, t.y);
        }
    }
    line
}

fn charge(b: &Battery) -> String {
    let status = match b.status {
        ChargeStatus::Discharging => "разряжается",
        ChargeStatus::Charging => "заряжается",
        ChargeStatus::Full => "заряжен",
        ChargeStatus::NotCharging => "не заряжается",
        ChargeStatus::Error => "ошибка зарядки",
        ChargeStatus::Unknown => "неизвестно",
    };
    match b.percent {
        Some(percent) => format!("{percent}% ({status})"),
        None => status.to_string(),
    }
}

fn buttons(b: &Buttons, model: Model) -> String {
    let mut names = Vec::new();
    let dpad = match b.dpad {
        Dpad::None => None,
        Dpad::Up => Some("вверх"),
        Dpad::UpRight => Some("вверх-вправо"),
        Dpad::Right => Some("вправо"),
        Dpad::DownRight => Some("вниз-вправо"),
        Dpad::Down => Some("вниз"),
        Dpad::DownLeft => Some("вниз-влево"),
        Dpad::Left => Some("влево"),
        Dpad::UpLeft => Some("вверх-влево"),
    };
    names.extend(dpad);
    let edge = model == Model::DualSenseEdge;
    for (pressed, name) in [
        (b.square, "square"),
        (b.cross, "cross"),
        (b.circle, "circle"),
        (b.triangle, "triangle"),
        (b.l1, "L1"),
        (b.r1, "R1"),
        (b.l2, "L2"),
        (b.r2, "R2"),
        (b.create, "create"),
        (b.options, "options"),
        (b.l3, "L3"),
        (b.r3, "R3"),
        (b.ps, "PS"),
        (b.touchpad, "touchpad"),
        (b.mic, "mic"),
        (edge && b.fn1, "Fn1"),
        (edge && b.fn2, "Fn2"),
        (edge && b.back_left, "задняя левая"),
        (edge && b.back_right, "задняя правая"),
    ] {
        if pressed {
            names.push(name);
        }
    }
    if names.is_empty() {
        "-".to_string()
    } else {
        names.join(" ")
    }
}

/// График силы по зонам хода триггера (значения 0..=8).
pub fn trigger_graph(zones: [u8; 10]) -> String {
    let mut text = String::from("Сила по ходу триггера (зона 0: начало, 9: конец):\n");
    for level in (1..=8).rev() {
        text += &format!("{level} |");
        for strength in zones {
            text += if strength >= level { " #" } else { "  " };
        }
        text += "\n";
    }
    text += "  +--------------------\n";
    text += "    0 1 2 3 4 5 6 7 8 9";
    text
}
