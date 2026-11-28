use padlite_core::{Connection, Registry};
use padlite_device::Hid;

use crate::{show, CliResult};

pub fn run() -> CliResult {
    let mut hid = Hid::new()?;
    let scan = hid.scan()?;
    if scan.unknown_bus > 0 {
        say!(
            "Пропущено устройств с неизвестным типом подключения: {}.",
            scan.unknown_bus
        );
    }
    if scan.devices.is_empty() {
        say!("Геймпады DualSense не найдены. Подключите кабелем или по Bluetooth.");
        return Ok(());
    }
    let mut registry = Registry::default();
    for (index, device) in scan.devices.iter().enumerate() {
        let mac = hid.mac(device).unwrap_or_else(|error| {
            say!(
                "{}, {}: {error}.",
                show::model(device.model),
                show::bus(device.bus)
            );
            None
        });
        if mac.is_none() {
            say!(
                "{}, {}: идентификатор не определён, один геймпад может показаться дважды.",
                show::model(device.model),
                show::bus(device.bus)
            );
        }
        registry.add(Connection {
            key: index.to_string(),
            model: device.model,
            bus: device.bus,
            mac,
        });
    }
    for pad in registry.pads() {
        let mut line = format!(
            "#{} {}, {}",
            pad.id.0,
            show::model(pad.active.model),
            show::bus(pad.active.bus)
        );
        for other in &pad.standby {
            line += &format!(" (также {})", show::bus(other.bus));
        }
        say!("{line}");
    }
    Ok(())
}
