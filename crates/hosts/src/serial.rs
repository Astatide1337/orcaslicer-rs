//! Linux serial discovery and port settings from upstream `slic3r/Utils/Serial.cpp`.

use std::{
    fs::{self, File, OpenOptions},
    io,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use nix::{
    libc::O_NOCTTY,
    sys::termios::{BaudRate, ControlFlags, SetArg, cfmakeraw, cfsetspeed, tcgetattr, tcsetattr},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SerialPortInfo {
    pub path: PathBuf,
    pub product: Option<(u16, u16)>,
    pub friendly_name: String,
    pub is_printer: bool,
}

pub fn scan_serial_ports() -> io::Result<Vec<SerialPortInfo>> {
    scan_ports(Path::new("/dev"), Path::new("/sys/class/tty"))
}

fn scan_ports(devices: &Path, tty_class: &Path) -> io::Result<Vec<SerialPortInfo>> {
    let mut ports = Vec::new();
    for entry in fs::read_dir(devices)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if !["ttyUSB", "ttyACM", "tty.", "cu.", "rfcomm"].iter().any(|prefix| name.starts_with(prefix)) {
            continue;
        }
        let properties = tty_class.join(name).join("device/..");
        let property = |key| {
            let content = fs::read_to_string(properties.join(key)).ok()?;
            content.split_once('\n').map(|(value, _)| value.to_string())
        };
        let hex = |key| u16::from_str_radix(property(key)?.trim(), 16).ok();
        let path = entry.path();
        let product_name = property("product");
        let friendly_name = product_name
            .as_ref()
            .map_or_else(|| path.display().to_string(), |product| format!("{product} ({})", path.display()));
        ports.push(SerialPortInfo {
            is_printer: product_name.is_some_and(|p| p.contains("Original Prusa")),
            path,
            product: hex("idVendor").zip(hex("idProduct")),
            friendly_name,
        });
    }
    Ok(ports)
}

/// Open the device in raw, eight-bit, no-parity mode for the firmware reboot path.
pub fn open_serial_port(path: &Path, baud: BaudRate) -> io::Result<File> {
    let file = OpenOptions::new().read(true).write(true).custom_flags(O_NOCTTY).open(path)?;
    let mut settings = tcgetattr(&file)?;
    cfmakeraw(&mut settings);
    settings.control_flags.remove(ControlFlags::CSTOPB | ControlFlags::PARENB | ControlFlags::CRTSCTS);
    settings.control_flags.insert(ControlFlags::CLOCAL | ControlFlags::CREAD);
    cfsetspeed(&mut settings, baud)?;
    tcsetattr(&file, SetArg::TCSANOW, &settings)?;
    Ok(file)
}

/// Set the exact Linux baud rate, including firmware rates such as 250000.
pub fn set_custom_baud_rate(port: &File, baud: u32) -> io::Result<()> {
    use rustix::termios::{ControlModes, OptionalActions, SpecialCodeIndex, tcgetattr, tcsetattr};
    let mut settings = tcgetattr(port)?;
    settings.set_speed(baud)?;
    settings.control_modes.insert(ControlModes::CLOCAL | ControlModes::CREAD);
    settings.special_codes[SpecialCodeIndex::VMIN] = 1;
    settings.special_codes[SpecialCodeIndex::VTIME] = 1;
    tcsetattr(port, OptionalActions::Now, &settings)?;
    Ok(())
}
