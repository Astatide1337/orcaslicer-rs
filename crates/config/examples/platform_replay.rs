use std::io::{self, Read};

fn main() -> io::Result<()> {
    let flags = std::env::args().nth(1).unwrap_or_default();
    let mut version = Vec::new();
    io::stdin().read_to_end(&mut version)?;
    let platform = orca_config::platform::linux_flavor(&version, flags.contains('d'), flags.contains('i'));
    println!("{} {} {}", orca_config::platform::os_type(), orca_config::platform::architecture(), platform.name());
    Ok(())
}
