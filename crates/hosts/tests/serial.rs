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
