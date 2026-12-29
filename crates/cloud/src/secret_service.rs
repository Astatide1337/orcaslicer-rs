//! Linux Secret Service via the libsecret command-line client.

use std::{
    io::{self, Write},
    process::{Command, Stdio},
};

use crate::SessionStore;

/// Stores one Orca refresh session in the active Secret Service collection.
pub struct SecretService;

impl SecretService {
    fn command(operation: &str) -> Command {
        let mut command = Command::new("secret-tool");
        command.arg(operation).stderr(Stdio::null());
        if operation == "store" {
            command.arg("--label=OrcaSlicer/Auth");
        }
        command.args(["service", "OrcaSlicer/Auth", "user", "orca_refresh_token"]);
        command
    }
}

impl SessionStore for SecretService {
    fn load(&self) -> io::Result<Vec<u8>> {
        let mut output = Self::command("lookup").stdin(Stdio::null()).output()?;
        if !output.status.success() {
            return Err(unavailable());
        }
        if output.stdout.last() == Some(&b'\n') {
            output.stdout.pop();
        }
        Ok(output.stdout)
    }

    fn save(&self, session: &[u8]) -> io::Result<()> {
        if session.is_empty() {
            return self.clear();
        }
        let mut child = Self::command("store").stdin(Stdio::piped()).stdout(Stdio::null()).spawn()?;
        let result = child.stdin.take().ok_or_else(unavailable)?.write_all(session);
        let status = child.wait()?;
        result?;
        if status.success() { Ok(()) } else { Err(unavailable()) }
    }

    fn clear(&self) -> io::Result<()> {
        let status = Self::command("clear").stdin(Stdio::null()).stdout(Stdio::null()).status()?;
        if status.success() { Ok(()) } else { Err(unavailable()) }
    }
}

fn unavailable() -> io::Error {
    io::Error::other("Orca Secret Service operation failed")
}
