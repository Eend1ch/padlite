//! `padlite dump`: сырые отчёты одного геймпада в текстовый файл.

use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use padlite_core::{
    dump_header, dump_line, parse_input, Bus, Connection, Mac, Registry, ReportKind,
};
use padlite_device::{channel, Device, DeviceError, Event, Hid, Reader};

use crate::{show, CliResult, FULL_WARNING};

const EXISTS: &str = "файл уже существует, выберите другое имя";
const NO_MAC: &str = "MAC геймпада не определён, вычистить его из дампа нельзя, поэтому файл \
не записан. Закройте программы, занимающие геймпад, и переподключите его. Записать без вычистки \
можно с --allow-unscrubbed, но такой файл нельзя публиковать.";
const UNSCRUBBED_WARNING: &str =
    "ВНИМАНИЕ: MAC не определён и не вычищается. Не публикуйте этот файл.";

pub fn run(path: &str, seconds: u32, full: bool, allow_unscrubbed: bool) -> CliResult {
    // до любых обращений к геймпаду
    if Path::new(path).exists() {
        return Err(EXISTS.into());
    }
    let mut hid = Hid::new()?;
    let Choice {
        device,
        secrets,
        unscrubbed,
    } = choose(&mut hid)?;
    if unscrubbed {
        if !allow_unscrubbed {
            return Err(NO_MAC.into());
        }
        say!("{UNSCRUBBED_WARNING}");
    }
    let reader = hid.open(&device)?;
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("не удалось создать файл: {e}"))?;
    let mut out = Output {
        file: BufWriter::new(file),
        bus: device.bus,
        secrets,
        reports: 0,
        calibrated: false,
    };

    let result = out.record(&hid, &device, reader, seconds, full);
    let (reports, calibrated) = (out.reports, out.calibrated);
    // закрыть файл до удаления
    drop(out);
    if reports == 0 {
        // файл создан этим запуском (`create_new`)
        let removed = match fs::remove_file(path) {
            Ok(()) => "Файл не сохранён.".to_string(),
            Err(e) => format!("Пустой файл удалить не удалось: {e}."),
        };
        let reason = match result {
            Err(error) => error.to_string(),
            Ok(Some(error)) => error.to_string(),
            Ok(None) => format!("за {seconds} с геймпад ничего не прислал"),
        };
        return Err(format!(
            "не получено ни одного входного отчёта: {reason}. {removed} \
             Проверьте, что геймпад включён, и переподключите его."
        )
        .into());
    }
    let failure = result?;

    say!(
        "Входных отчётов: {reports}. Калибровка: {}.",
        if calibrated {
            "записана"
        } else {
            "не записана"
        }
    );
    if unscrubbed {
        say!("Файл: {path}. {UNSCRUBBED_WARNING}");
    } else {
        say!("Файл: {path}. Перед коммитом просмотрите его: в нём не должно быть серийных номеров и MAC.");
    }
    match failure {
        Some(error) => Err(format!("запись прервана: {error}; файл неполный").into()),
        None => Ok(()),
    }
}

struct Choice {
    device: Device,
    /// MAC всех геймпадов для вычистки из дампа.
    secrets: Vec<Mac>,
    /// Хотя бы один MAC не определён: вычистить его нельзя.
    unscrubbed: bool,
}

/// Первый геймпад (по USB, если подключён обоими способами).
fn choose(hid: &mut Hid) -> Result<Choice, Box<dyn std::error::Error>> {
    let devices = hid.scan()?.devices;
    let mut registry = Registry::default();
    let mut secrets = Vec::new();
    let mut unscrubbed = false;
    for (index, device) in devices.iter().enumerate() {
        let mac = hid.mac(device).unwrap_or_else(|error| {
            say!(
                "{}: идентификатор не прочитан: {error}.",
                show::bus(device.bus)
            );
            None
        });
        if mac.is_none() && device.serial_mac().is_none() {
            say!("{}: MAC не определён.", show::bus(device.bus));
            unscrubbed = true;
        }
        secrets.extend(mac);
        secrets.extend(device.serial_mac());
        registry.add(Connection {
            key: index.to_string(),
            model: device.model,
            bus: device.bus,
            mac,
        });
    }
    let pads = registry.pads();
    if pads.len() > 1 {
        say!("Геймпадов несколько, записывается только первый.");
    }
    let device = pads
        .first()
        .and_then(|pad| pad.active.key.parse::<usize>().ok())
        .and_then(|index| devices.get(index))
        .ok_or("геймпад DualSense не найден")?;
    Ok(Choice {
        device: device.clone(),
        secrets,
        unscrubbed,
    })
}

struct Output {
    file: BufWriter<File>,
    bus: Bus,
    secrets: Vec<Mac>,
    /// Записанные входные отчёты.
    reports: u64,
    calibrated: bool,
}

impl Output {
    /// Пишет заголовок и отчёты до конца срока. `Some`, если чтение оборвалось.
    fn record(
        &mut self,
        hid: &Hid,
        device: &Device,
        reader: Reader,
        seconds: u32,
        full: bool,
    ) -> Result<Option<DeviceError>, Box<dyn std::error::Error>> {
        writeln!(self.file, "{}", dump_header(device.bus, device.model))?;
        say!(
            "Записываю {}, {}, {seconds} с.",
            show::model(device.model),
            show::bus(device.bus)
        );
        if full && device.bus == Bus::Bluetooth {
            say!("{FULL_WARNING}");
        }

        let (events, incoming) = channel();
        let started = Instant::now();
        let deadline = started + Duration::from_secs(seconds.into());
        reader.spawn(0, events)?;

        // по Bluetooth без --full калибровка читается, только если уже идут отчёты 0x31
        if device.bus == Bus::Usb || full {
            self.calibration(hid, device, started)?;
        }
        let mut full_seen = false;
        let mut failure = None;
        loop {
            let wait = deadline.saturating_duration_since(Instant::now());
            match incoming.recv(Some(wait)) {
                Ok(Event::Report { at, data, .. }) if at <= deadline => {
                    if self.line(at.saturating_duration_since(started), &data)? {
                        self.reports += 1;
                    }
                    if !full_seen
                        && parse_input(&data, device.bus)
                            .is_ok_and(|s| s.kind == ReportKind::BtFull)
                    {
                        full_seen = true;
                        // первое чтение или единственный повтор после неудачного
                        if !self.calibrated {
                            self.calibration(hid, device, started)?;
                        }
                    }
                }
                Ok(Event::Closed { error, .. }) => {
                    failure = Some(error);
                    break;
                }
                // время вышло
                Ok(_) | Err(_) => break,
            }
        }
        self.file.flush()?;
        Ok(failure)
    }

    /// `false`, если отчёт такого вида в дамп не пишется.
    fn line(&mut self, elapsed: Duration, report: &[u8]) -> std::io::Result<bool> {
        match dump_line(elapsed, report, self.bus, &self.secrets) {
            Some(line) => writeln!(self.file, "{line}").map(|()| true),
            None => Ok(false),
        }
    }

    /// Ошибка чтения калибровки не прерывает запись; ошибка файла прерывает.
    fn calibration(&mut self, hid: &Hid, device: &Device, started: Instant) -> std::io::Result<()> {
        match hid.calibration_report(device) {
            Ok(report) => self.calibrated = self.line(started.elapsed(), &report)?,
            Err(error) => say!("Калибровка не прочитана: {error}."),
        }
        Ok(())
    }
}
