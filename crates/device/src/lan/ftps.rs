//! Implicit FTPS with a protected passive data connection.
use super::{Config, tls};
use std::{
    io::{BufRead, BufReader, Read, Write},
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) fn upload(
    config: &Config,
    remote: &str,
    file: impl Read,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64),
) -> Result<(), String> {
    let pin = config.pin();
    // A config belongs to one transfer. Sharing its TLS cache across the
    // control/data streams lets the data channel resume the control session.
    let settings = tls::config(pin.clone());
    let control = tls::open((config.ip, config.ports.ftps).into(), &config.serial, settings.clone())?;
    // Status came from this printer before, so its certificate is known.
    if !pin.exists() {
        return Err(tls::CHANGED.into());
    }
    tls::keep(&control, &pin)?;
    let mut control = BufReader::new(control);
    expect(reply(&mut control)?, &[220])?;
    let user = command(&mut control, "USER bblp")?;
    if user.0 == 331 {
        let pass = command(&mut control, &format!("PASS {}", config.code))?;
        expect(pass, &[230])?;
    } else {
        expect(user, &[230])?;
    }
    expect(command(&mut control, "PBSZ 0")?, &[200])?;
    expect(command(&mut control, "PROT P")?, &[200])?;
    expect(command(&mut control, "TYPE I")?, &[200])?;

    check_cancel(cancel)?;
    let (code, line) = command(&mut control, "EPSV")?;
    let port = if code == 229 {
        let address = passive(&line)?;
        let delimiter = address.chars().next().ok_or("Invalid FTPS passive data address.")?;
        address.split(delimiter).nth(3).and_then(|s| s.parse().ok())
    } else {
        let line = expect(command(&mut control, "PASV")?, &[227])?;
        let address = passive(&line)?;
        let fields: Vec<u8> = address
            .split(',')
            .map(str::trim)
            .map(str::parse)
            .collect::<Result<_, _>>()
            .map_err(|_| "Invalid FTPS passive data address.")?;
        match fields.as_slice() {
            [_, _, _, _, high, low] => Some(u16::from_be_bytes([*high, *low])),
            _ => None,
        }
    }
    .filter(|port| *port != 0)
    .ok_or("Invalid FTPS passive data port.")?;

    // Connect only to the paired printer, even if PASV advertises another IP.
    let socket = tls::connect((config.ip, port).into())?;
    send(&mut control, &format!("STOR {remote}"))?;
    let transfer = (|| {
        let mut data = tls::handshake(socket, &config.serial, settings)?;
        tls::keep(&data, &pin)?;
        expect(reply(&mut control)?, &[125, 150])?;
        let mut file = BufReader::with_capacity(65536, file);
        let mut sent = 0;
        loop {
            if cancel.load(Ordering::Relaxed) {
                data.conn.send_close_notify();
                let _ = data.flush();
                return Err("Upload canceled.".into());
            }
            let chunk = file.fill_buf().map_err(|_| "Could not read the sliced project.")?;
            if chunk.is_empty() {
                break;
            }
            data.write_all(chunk).map_err(|_| "Printer file transfer disconnected.")?;
            let count = chunk.len();
            file.consume(count);
            sent += count as u64;
            progress(sent);
        }
        data.conn.send_close_notify();
        data.flush().map_err(|_| "Printer file transfer disconnected.")?;
        Ok::<_, String>(())
    })();
    if let Err(error) = transfer {
        // Use a unique remote name for each transfer so cleanup cannot remove another job.
        let _ = reply(&mut control);
        let _ = command(&mut control, &format!("DELE {remote}"));
        return Err(error);
    }
    // The printer may still be writing a large file to its card.
    let _ = control.get_ref().sock.set_read_timeout(Some(std::time::Duration::from_secs(60)));
    expect(reply(&mut control)?, &[226, 250])?;
    if let Err(error) = check_cancel(cancel) {
        let _ = send(&mut control, &format!("DELE {remote}"));
        return Err(error);
    }
    let _ = send(&mut control, "QUIT");
    Ok(())
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) { Err("Upload canceled.".into()) } else { Ok(()) }
}

fn send(stream: &mut BufReader<tls::Stream>, text: &str) -> Result<(), String> {
    write!(stream.get_mut(), "{text}\r\n")
        .and_then(|()| stream.get_mut().flush())
        .map_err(|_| "Printer FTPS connection lost.".into())
}

fn command(stream: &mut BufReader<tls::Stream>, text: &str) -> Result<(u16, String), String> {
    send(stream, text)?;
    reply(stream)
}

fn reply(stream: &mut BufReader<tls::Stream>) -> Result<(u16, String), String> {
    let mut line = String::new();
    let mut multiline = None;
    for _ in 0..64 {
        line.clear();
        if stream.take(4096).read_line(&mut line).map_err(|_| "Printer FTPS did not reply.")? == 0
            || !line.ends_with('\n')
        {
            break;
        }
        if let Some(code) = line.get(..3).and_then(|value| value.parse().ok()) {
            match (multiline, line.as_bytes().get(3)) {
                (None, Some(b'-')) => multiline = Some(code),
                (None, Some(b' ')) => return Ok((code, line)),
                (Some(initial), Some(b' ')) if code == initial => return Ok((code, line)),
                _ => {}
            }
        }
    }
    Err("Invalid reply from printer FTPS.".into())
}

fn expect((code, line): (u16, String), accepted: &[u16]) -> Result<String, String> {
    if accepted.contains(&code) {
        Ok(line)
    } else if code == 530 {
        Err("Printer rejected the FTPS access code.".into())
    } else {
        Err(format!("Printer refused the FTPS operation (reply {code})."))
    }
}

fn passive(line: &str) -> Result<&str, String> {
    line.split_once('(')
        .and_then(|(_, rest)| rest.split_once(')'))
        .map(|(address, _)| address)
        .ok_or_else(|| "Invalid FTPS passive data address.".into())
}
