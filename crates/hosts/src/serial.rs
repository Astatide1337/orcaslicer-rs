//! Serial discovery and port settings from upstream `slic3r/Utils/Serial.cpp`.

#[cfg(target_os = "windows")]
use std::process::Command;
#[cfg(unix)]
use std::{fs, os::unix::fs::OpenOptionsExt};
use std::{
    fs::{File, OpenOptions},
    io,
    path::{Path, PathBuf},
};

#[cfg(unix)]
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

#[cfg(target_os = "linux")]
pub fn scan_serial_ports() -> io::Result<Vec<SerialPortInfo>> {
    scan_ports(Path::new("/dev"), Path::new("/sys/class/tty"))
}

#[cfg(target_os = "linux")]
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
#[cfg(unix)]
pub fn open_serial_port(path: &Path, baud: BaudRate) -> io::Result<File> {
    let file = OpenOptions::new().read(true).write(true).custom_flags(O_NOCTTY).open(path)?;
    let mut settings = tcgetattr(&file)?;
    #[cfg(target_os = "linux")]
    let hardware_flow = ControlFlags::CRTSCTS;
    #[cfg(target_os = "macos")]
    let hardware_flow = ControlFlags::CCTS_OFLOW | ControlFlags::CRTS_IFLOW;
    cfmakeraw(&mut settings);
    settings.control_flags.remove(ControlFlags::CSTOPB | ControlFlags::PARENB | hardware_flow);
    settings.control_flags.insert(ControlFlags::CLOCAL | ControlFlags::CREAD);
    cfsetspeed(&mut settings, baud)?;
    tcsetattr(&file, SetArg::TCSANOW, &settings)?;
    Ok(file)
}

/// Set the exact Linux baud rate, including firmware rates such as 250000.
#[cfg(target_os = "linux")]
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

/// Enumerate macOS callout devices suitable for opening without carrier detect.
#[cfg(target_os = "macos")]
pub fn scan_serial_ports() -> io::Result<Vec<SerialPortInfo>> {
    let mut ports = Vec::new();
    for item in fs::read_dir("/dev")? {
        let item = item?;
        if let Some(name) = item.file_name().to_str().and_then(|name| name.strip_prefix("cu.")) {
            let path = item.path();
            ports.push(SerialPortInfo {
                friendly_name: format!("{name} ({})", path.display()),
                is_printer: name.contains("Original Prusa"),
                path,
                product: None,
            });
        }
    }
    Ok(ports)
}

/// Reads the local Windows ports class. Windows returns IDs and display names
/// together with the COM port, including USB serial adapters.
#[cfg(target_os = "windows")]
pub fn scan_serial_ports() -> io::Result<Vec<SerialPortInfo>> {
    let response = Command::new("powershell.exe")
        .args([
            "-NoLogo", "-NoProfile", "-NonInteractive", "-Command",
            "[Console]::OutputEncoding=[Text.UTF8Encoding]::new(); ConvertTo-Json -InputObject @(Get-CimInstance -ClassName Win32_SerialPort | Select-Object DeviceID,Name,PNPDeviceID) -Compress",
        ])
        .output()?;
    if !response.status.success() {
        return Err(io::Error::other("Could not enumerate Windows serial ports"));
    }
    let ports: Vec<serde_json::Value> = serde_json::from_slice(&response.stdout)?;
    Ok(ports
        .iter()
        .filter_map(|item| {
            let name = item["DeviceID"].as_str()?;
            let path = windows_com_path(Path::new(name)).ok()?;
            let label = item["Name"].as_str().unwrap_or(name);
            let hardware = item["PNPDeviceID"].as_str().unwrap_or_default().to_ascii_uppercase();
            let lookup = |key| {
                let (_, id) = hardware.split_once(key)?;
                u16::from_str_radix(id.get(..4)?, 16).ok()
            };
            Some(SerialPortInfo {
                product: lookup("VID_").zip(lookup("PID_")),
                friendly_name: label.into(),
                is_printer: label.contains("Original Prusa"),
                path,
            })
        })
        .collect())
}

#[cfg(target_os = "windows")]
fn windows_com_path(path: &Path) -> io::Result<PathBuf> {
    let name = path.to_str().unwrap_or_default().to_ascii_uppercase();
    let name = name.strip_prefix(r"\\.\").unwrap_or(&name);
    if name.strip_prefix("COM").and_then(|number| number.parse::<u16>().ok()).filter(|number| *number > 0).is_none()
        || !name[3..].bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Expected a COM port name"));
    }
    Ok(PathBuf::from(format!(r"\\.\{name}")))
}

/// Configures a Windows COM port through the OS serial settings command.
#[cfg(target_os = "windows")]
pub fn open_serial_port(path: &Path, baud: u32) -> io::Result<File> {
    let path = windows_com_path(path)?;
    let name = path
        .to_str()
        .and_then(|name| name.strip_prefix(r"\\.\"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Expected a COM port name"))?;
    let status = Command::new("mode.com")
        .args([name, &format!("BAUD={baud}"), "PARITY=N", "DATA=8", "STOP=1", "XON=OFF", "OCTS=OFF", "ODSR=OFF"])
        .output()?;
    if !status.status.success() {
        return Err(io::Error::other("Could not configure Windows serial port"));
    }
    OpenOptions::new().read(true).write(true).open(path)
}
