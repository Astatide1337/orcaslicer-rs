use std::{io, time::Duration};

use orca_hosts::bonjour::Bonjour;

fn main() -> io::Result<()> {
    let (socket, destination) = Bonjour::interface_v6(1)?;
    let mut dns = Bonjour::new("octoprint");
    dns.retries = 1;
    dns.timeout = Duration::from_millis(300);
    for address in dns.resolve(&socket, destination, "test-printer.local")? {
        println!("{address}");
    }
    Ok(())
}
