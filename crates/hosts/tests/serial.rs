#![cfg(target_os = "linux")]

use std::{os::fd::AsRawFd, path::PathBuf};

use nix::{
    pty::openpty,
    sys::termios::{BaudRate, LocalFlags, cfgetispeed, cfgetospeed, tcgetattr},
};
use orca_hosts::serial::open_serial_port;

#[test]
fn configures_a_pseudoterminal_at_the_requested_baud_rate() {
    let terminal = openpty(None, None).unwrap();
    let path = PathBuf::from(format!("/proc/self/fd/{}", terminal.slave.as_raw_fd()));
    let port = open_serial_port(&path, BaudRate::B115200).unwrap();
    let settings = tcgetattr(&port).unwrap();
    assert_eq!(cfgetispeed(&settings), BaudRate::B115200);
    assert_eq!(cfgetospeed(&settings), BaudRate::B115200);
    assert!(!settings.local_flags.contains(LocalFlags::ICANON));
}

#[test]
fn preserves_the_exact_nonstandard_firmware_rate() {
    use orca_hosts::serial::set_custom_baud_rate;
    use rustix::termios::{SpecialCodeIndex, tcgetattr};
    let terminal = openpty(None, None).unwrap();
    let path = PathBuf::from(format!("/proc/self/fd/{}", terminal.slave.as_raw_fd()));
    let port = open_serial_port(&path, BaudRate::B115200).unwrap();
    set_custom_baud_rate(&port, 250_000).unwrap();
    if let Some(binary) = std::env::var_os("ORCA_HOST_SERIAL_REFERENCE") {
        let reference_pty = openpty(None, None).unwrap();
        let path = std::fs::read_link(format!("/proc/self/fd/{}", reference_pty.slave.as_raw_fd())).unwrap();
        let original = std::process::Command::new(binary).arg(path).arg("250000").output().unwrap();
        assert!(original.status.success(), "{}", String::from_utf8_lossy(&original.stderr));
        let expected: serde_json::Value = serde_json::from_slice(&original.stdout).unwrap();
        let observed = tcgetattr(&port).unwrap();
        assert_eq!(
            expected,
            serde_json::json!({
                "in": observed.input_speed(),
                "out": observed.output_speed(),
                "vmin": observed.special_codes[SpecialCodeIndex::VMIN],
                "vtime": observed.special_codes[SpecialCodeIndex::VTIME],
            })
        );
    }
    let settings = tcgetattr(&port).unwrap();
    assert_eq!(settings.input_speed(), 250_000);
    assert_eq!(settings.output_speed(), 250_000);
    assert_eq!(settings.special_codes[SpecialCodeIndex::VMIN], 1);
    assert_eq!(settings.special_codes[SpecialCodeIndex::VTIME], 1);
}
