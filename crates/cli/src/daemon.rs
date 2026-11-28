//! `padlite daemon ...`: запросы к запущенному daemon через named pipe.

use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::thread;
use std::time::{Duration, Instant};

use padlite_core::{PadState, Request, RequestBody, ServerMessage, PIPE_NAME, PROTOCOL_VERSION};

use crate::CliResult;

/// `ERROR_PIPE_BUSY`: все экземпляры канала заняты.
const PIPE_BUSY: i32 = 231;
/// `SECURITY_IDENTIFICATION`: сервер канала не может действовать от нашего имени.
const IDENTIFICATION_ONLY: u32 = 0x0001_0000;
const CONNECT_LIMIT: Duration = Duration::from_secs(2);
const STOP_LIMIT: Duration = Duration::from_secs(10);
const PAUSE: Duration = Duration::from_millis(50);
const NOT_RUNNING: &str = "daemon не запущен (padlite-daemon)";
const OTHER_SESSION: &str = "нет доступа к каналу: daemon, вероятно, запущен в другом сеансе \
Windows (другой пользователь), управлять им можно только оттуда";

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DaemonCommand {
    Status,
    Stop,
    PowerOff(u32),
}

/// Аргументы после слова `daemon`.
pub fn parse(args: &[String]) -> Result<DaemonCommand, String> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words[..] {
        ["status"] => Ok(DaemonCommand::Status),
        ["stop"] => Ok(DaemonCommand::Stop),
        ["power-off", number] => number
            .parse()
            .map(DaemonCommand::PowerOff)
            .map_err(|_| format!("нужен номер геймпада, а не «{number}»")),
        _ => Err("нужно: daemon status | daemon stop | daemon power-off <номер>".into()),
    }
}

fn connect() -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .security_qos_flags(IDENTIFICATION_ONLY)
        .open(PIPE_NAME)
}

/// Работает ли daemon этого сеанса: его канал открывается или все места в нём
/// заняты. Канал другого сеанса Windows не открывается.
pub fn running() -> bool {
    connect().map_or_else(|e| e.raw_os_error() == Some(PIPE_BUSY), |_| true)
}

fn open() -> io::Result<File> {
    let give_up = Instant::now() + CONNECT_LIMIT;
    loop {
        match connect() {
            Err(e) if e.raw_os_error() == Some(PIPE_BUSY) && Instant::now() < give_up => {
                thread::sleep(PAUSE)
            }
            other => return other,
        }
    }
}

fn ask(body: RequestBody) -> Result<ServerMessage, Box<dyn std::error::Error>> {
    let mut pipe = open().map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => NOT_RUNNING.to_string(),
        io::ErrorKind::PermissionDenied => OTHER_SESSION.to_string(),
        _ => format!("не удалось подключиться к daemon: {error}"),
    })?;
    let request = Request {
        v: PROTOCOL_VERSION,
        id: 1,
        body,
    };
    let mut line = serde_json::to_string(&request)?;
    line.push('\n');
    pipe.write_all(line.as_bytes())?;
    let mut answer = String::new();
    if BufReader::new(pipe).read_line(&mut answer)? == 0 {
        return Err("daemon закрыл соединение без ответа".into());
    }
    match serde_json::from_str(&answer)? {
        ServerMessage::Error { code, message, .. } => Err(format!("{message} ({code})").into()),
        message => Ok(message),
    }
}

pub fn run(command: DaemonCommand) -> CliResult {
    match command {
        DaemonCommand::Status => status(),
        DaemonCommand::Stop => stop(),
        DaemonCommand::PowerOff(pad) => {
            ask(RequestBody::PowerOff { pad })?;
            say!("#{pad}: геймпад отключился.");
            Ok(())
        }
    }
}

fn status() -> CliResult {
    let ServerMessage::State {
        pads,
        config,
        autostart,
        mic_muted,
        ..
    } = ask(RequestBody::GetState)?
    else {
        return Err("неожиданный ответ daemon".into());
    };
    say!("daemon работает.");
    if pads.is_empty() {
        say!("Геймпады не подключены.");
    }
    for pad in &pads {
        say!("{}", describe(pad));
    }
    let on = |value| if value { "да" } else { "нет" };
    say!("Полный режим Bluetooth: {}.", on(config.full_bluetooth));
    say!(
        "Порог уведомления о заряде: {}%.",
        config.low_battery_percent
    );
    say!("Кнопка микрофона: {}.", on(config.mic_button));
    say!("Автозапуск: {}.", on(autostart));
    if let Some(muted) = mic_muted {
        say!(
            "Микрофон: {}.",
            if muted {
                "выключен"
            } else {
                "включён"
            }
        );
    }
    Ok(())
}

fn describe(pad: &PadState) -> String {
    let model = match pad.model.as_str() {
        "dualsense-edge" => "DualSense Edge",
        _ => "DualSense",
    };
    let bus = match pad.bus.as_str() {
        "usb" => "USB",
        _ => "Bluetooth",
    };
    let status = match pad.charging.as_str() {
        "discharging" => "разряжается",
        "charging" => "заряжается",
        "full" => "заряжен",
        "not_charging" => "не заряжается",
        "error" => "ошибка зарядки",
        _ => "состояние неизвестно",
    };
    let charge = match pad.battery_percent {
        Some(percent) => format!("заряд {percent}% ({status})"),
        None if !pad.full => "заряд недоступен в режиме «совместимость»".into(),
        None => format!("заряд неизвестен ({status})"),
    };
    format!("#{} {model}, {bus}: {charge}", pad.id)
}

/// Просит выйти и ждёт, пока канал пропадёт.
fn stop() -> CliResult {
    ask(RequestBody::Shutdown)?;
    let give_up = Instant::now() + STOP_LIMIT;
    while Instant::now() < give_up {
        if open().is_err_and(|e| e.kind() == io::ErrorKind::NotFound) {
            say!("daemon остановлен.");
            return Ok(());
        }
        thread::sleep(PAUSE);
    }
    Err("daemon принял команду, но всё ещё работает".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments() {
        let parse = |line: &str| {
            let words: Vec<String> = line.split_whitespace().map(String::from).collect();
            parse(&words)
        };
        assert_eq!(parse("status"), Ok(DaemonCommand::Status));
        assert_eq!(parse("stop"), Ok(DaemonCommand::Stop));
        assert_eq!(parse("power-off 2"), Ok(DaemonCommand::PowerOff(2)));
        for line in [
            "",
            "start",
            "status x",
            "power-off",
            "power-off -1",
            "power-off a",
        ] {
            assert!(parse(line).is_err(), "{line}");
        }
    }
}
