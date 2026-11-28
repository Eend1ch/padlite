//! `padlite`: диагностика и управление DualSense.

use std::process::ExitCode;
use std::sync::atomic::AtomicBool;

/// Вывод закрыт (оборван конвейер, закрыта консоль): долгим командам пора выходить.
pub static OUTPUT_CLOSED: AtomicBool = AtomicBool::new(false);

/// Печать строки. Не паникует и не завершает процесс: иначе остались бы
/// несброшенные эффекты.
macro_rules! say {
    ($($arg:tt)*) => {{
        use std::io::Write;
        if writeln!(std::io::stdout(), $($arg)*).is_err() {
            $crate::OUTPUT_CLOSED.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }};
}

mod control;
mod daemon;
mod dump;
mod list;
mod options;
mod printer;
mod show;
mod watch;

const HELP: &str = "\
padlite: диагностика и управление DualSense

Чтение:
  padlite list                    подключённые геймпады
  padlite watch [--full] [--no-mic]
                                  кнопки, стики, заряд и датчики вживую (Ctrl+C для выхода);
                                  кнопка микрофона выключает и включает микрофон Windows
                                  (если запущен daemon, это делает только он)
  padlite dump <файл> [--seconds N] [--full] [--allow-unscrubbed]
                                  записать сырые отчёты (по умолчанию 10 с)

Управление (все геймпады):
  padlite light <rrggbb>          цвет подсветки, остаётся после выхода
  padlite light breathe <rrggbb> [--period С] [--seconds С]
  padlite light rainbow [--period С] [--seconds С]
                                  эффекты; период не меньше 0.5 с
  padlite players <0..5>          индикаторы игрока, 0 выключает
  padlite rumble [--left N] [--right N] [--seconds С] [--rumble v1|v2]
                                  вибрация: сила 0..255 (по умолчанию 128), 1 с, не больше 5 с
  padlite trigger <left|right|both> <пресет | режим и числа> [--seconds С]
                                  адаптивные триггеры
  padlite reset                   выключить вибрацию, триггеры и индикаторы,
                                  вернуть обычную подсветку

Фоновая программа (padlite-daemon должна быть запущена):
  padlite daemon status           геймпады, заряд и настройки
  padlite daemon stop             остановить
  padlite daemon power-off <номер>
                                  выключить геймпад по Bluetooth

Эффекты, вибрация и триггеры держатся до --seconds или Ctrl+C и затем сбрасываются.

Примеры:
  padlite dump usb-idle.txt
  padlite light ff8000
  padlite light breathe 0000ff --period 2 --seconds 10
  padlite players 1
  padlite rumble --left 200 --right 0 --seconds 2
  padlite trigger right weapon
  padlite trigger both feedback 4 8 --seconds 15
  padlite watch --no-mic

--full включает полный режим Bluetooth. По USB он не нужен. Без него по Bluetooth
запись идёт, только если полный режим уже включён.
--lightbar-reset setup|leds способ освободить подсветку по Bluetooth перед первым
цветом (по умолчанию setup).
--allow-unscrubbed записывает дамп, даже если MAC не определён и не будет вычищен;
такой файл нельзя публиковать.";

const FULL_WARNING: &str = "ВНИМАНИЕ: полный режим Bluetooth. DirectInput в других программах \
может перестать работать до выключения геймпада.";

pub type CliResult = Result<(), Box<dyn std::error::Error>>;

#[derive(Debug, PartialEq)]
enum Command {
    Help,
    List,
    Watch {
        full: bool,
    },
    /// `watch --no-mic`.
    WatchNoMic {
        full: bool,
    },
    Dump {
        file: String,
        seconds: u32,
        full: bool,
        allow_unscrubbed: bool,
    },
    Control(options::Control),
    Daemon(daemon::DaemonCommand),
}

fn parse_args(args: &[String]) -> Result<Command, String> {
    let Some((name, rest)) = args.split_first() else {
        return Ok(Command::Help);
    };
    if args.iter().any(|a| a == "--help" || a == "-h") {
        return Ok(Command::Help);
    }
    if name == "daemon" {
        return daemon::parse(rest).map(Command::Daemon);
    }
    if options::COMMANDS.contains(&name.as_str()) {
        return options::parse(name, rest).map(Command::Control);
    }
    let mut full = false;
    let mut no_mic = false;
    let mut allow_unscrubbed = false;
    let mut seconds = None;
    let mut file = None;
    let mut rest = rest.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--full" if name != "list" => full = true,
            "--no-mic" if name == "watch" => no_mic = true,
            "--allow-unscrubbed" if name == "dump" => allow_unscrubbed = true,
            "--seconds" if name == "dump" => {
                let value = rest.next().and_then(|v| v.parse::<u32>().ok());
                seconds = Some(
                    value
                        .filter(|&v| v > 0)
                        .ok_or("после --seconds нужно целое число секунд больше 0")?,
                );
            }
            other if name == "dump" && file.is_none() && !other.starts_with('-') => {
                file = Some(other.to_string());
            }
            other => return Err(format!("лишний аргумент: {other}")),
        }
    }
    match name.as_str() {
        "list" => Ok(Command::List),
        "watch" if no_mic => Ok(Command::WatchNoMic { full }),
        "watch" => Ok(Command::Watch { full }),
        "dump" => Ok(Command::Dump {
            file: file.ok_or("не задан файл, пример: padlite dump usb-idle.txt")?,
            seconds: seconds.unwrap_or(10),
            full,
            allow_unscrubbed,
        }),
        "help" => Ok(Command::Help),
        other => Err(format!("неизвестная команда: {other}")),
    }
}

fn main() -> ExitCode {
    // не `args()`: тот паникует на аргументе не в Юникоде
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let command = match parse_args(&args) {
        Ok(command) => command,
        Err(text) => {
            eprintln!("{text}\n\nСправка: padlite --help");
            return ExitCode::from(2);
        }
    };
    let result = match command {
        Command::Help => {
            say!("{HELP}\n\n{}", options::TRIGGER_HELP);
            say!("Пресеты: {}.", padlite_core::TRIGGER_PRESETS.join(", "));
            Ok(())
        }
        Command::List => list::run(),
        Command::Watch { full } => watch::run(full, true),
        Command::WatchNoMic { full } => watch::run(full, false),
        Command::Dump {
            file,
            seconds,
            full,
            allow_unscrubbed,
        } => dump::run(&file, seconds, full, allow_unscrubbed),
        Command::Control(control) => control::run(control),
        Command::Daemon(command) => daemon::run(command),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Ошибка: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<Command, String> {
        let args: Vec<String> = line.split_whitespace().map(String::from).collect();
        parse_args(&args)
    }

    #[test]
    fn commands() {
        assert_eq!(parse(""), Ok(Command::Help));
        assert_eq!(parse("list"), Ok(Command::List));
        assert_eq!(parse("watch"), Ok(Command::Watch { full: false }));
        assert_eq!(parse("watch --full"), Ok(Command::Watch { full: true }));
        assert_eq!(
            parse("dump a.txt"),
            Ok(Command::Dump {
                file: "a.txt".into(),
                seconds: 10,
                full: false,
                allow_unscrubbed: false
            })
        );
        assert_eq!(
            parse("dump --seconds 3 a.txt --full --allow-unscrubbed"),
            Ok(Command::Dump {
                file: "a.txt".into(),
                seconds: 3,
                full: true,
                allow_unscrubbed: true
            })
        );
    }

    #[test]
    fn bad_arguments() {
        for line in [
            "list --full",
            "watch --allow-unscrubbed",
            "watch a.txt",
            "dump",
            "dump a b",
            "dump a --seconds",
            "dump a --seconds 0",
            "dump a --seconds -1",
            "dump a --fulll",
            "nope",
        ] {
            assert!(parse(line).is_err(), "{line}");
        }
    }

    #[test]
    fn control_and_mic_arguments() {
        assert_eq!(
            parse("watch --no-mic --full"),
            Ok(Command::WatchNoMic { full: true })
        );
        assert!(matches!(parse("reset"), Ok(Command::Control(_))));
        assert_eq!(parse("trigger --help"), Ok(Command::Help));
        assert!(parse("dump a --no-mic").is_err());
    }
}
