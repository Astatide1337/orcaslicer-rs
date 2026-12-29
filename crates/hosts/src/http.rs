//! HTTP conventions from upstream `slic3r/Utils/Http.cpp`.

use std::{
    fs::{self, File},
    io::{self, Cursor, Read},
    sync::Arc,
    time::Duration,
};

use rustls::{ClientConfig, RootCertStore, pki_types::CertificateDer};
use serde_json::Value;

use crate::{Connection, HostError, Progress, Result, Upload, UploadObserver};

pub(crate) fn error(message: impl Into<String>) -> HostError {
    HostError::Message(message.into())
}

pub(crate) fn agent(connection: &Connection) -> Result<ureq::Agent> {
    let mut builder = ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .redirects(0)
        .timeout_connect(Duration::from_secs(10))
        .user_agent("OrcaSlicer/2.5.5");
    if let Some(timeout) = connection.timeout {
        builder = builder.timeout(timeout);
    }
    if let Some(path) = &connection.ca_file {
        let data = fs::read(path).map_err(|e| error(format!("Could not read CA certificate: {e}")))?;
        let certificates = CertificateDer::pem_slice_iter(&data)
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|e| error(format!("Could not parse CA certificate: {e}")))?;
        if certificates.is_empty() {
            return Err(error("CA file contains no PEM certificates"));
        }
        let mut roots = RootCertStore::empty();
        for certificate in certificates {
            roots.add(certificate).map_err(|e| error(format!("Invalid CA certificate: {e}")))?;
        }
        builder =
            builder.tls_config(Arc::new(ClientConfig::builder().with_root_certificates(roots).with_no_client_auth()));
    }
    Ok(builder.build())
}

use rustls::pki_types::pem::PemObject;

pub(crate) fn request(agent: &ureq::Agent, connection: &Connection, method: &str, path: &str) -> ureq::Request {
    let url = url(&connection.host, path);
    let request = agent.request(method, &url);
    if connection.api_key.is_empty() { request } else { request.set("X-Api-Key", &connection.api_key) }
}

pub(crate) fn url(host: &str, path: &str) -> String {
    if host.starts_with("http://") || host.starts_with("https://") {
        let separator = if host.ends_with('/') { "" } else { "/" };
        format!("{host}{separator}{path}")
    } else {
        format!("http://{host}/{path}")
    }
}

pub(crate) struct Response {
    pub status: u16,
    pub body: String,
}

pub(crate) fn response(result: std::result::Result<ureq::Response, ureq::Error>) -> Result<Response> {
    let reply = match result {
        Ok(reply) | Err(ureq::Error::Status(_, reply)) => reply,
        Err(ureq::Error::Transport(e)) => {
            use std::error::Error;
            let mut source = e.source();
            while let Some(cause) = source {
                if let Some(io) = cause.downcast_ref::<io::Error>() {
                    match io.kind() {
                        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => return Err(timeout()),
                        io::ErrorKind::ConnectionReset => {
                            return Err(error(
                                "File/data transfer interrupted. Please check the printer and network, then try it again.",
                            ));
                        }
                        _ => {}
                    }
                }
                source = cause.source();
            }
            return Err(error(if e.kind() == ureq::ErrorKind::Dns {
                "The Hostname/IP/URL could not be parsed, please check it and try again.".into()
            } else {
                format!("HTTP transport error: {}", e.kind())
            }));
        }
    };
    let status = reply.status();
    const LIMIT: u64 = 1024 * 1024 * 1024;
    let mut bytes = Vec::new();
    reply.into_reader().take(LIMIT + 1).read_to_end(&mut bytes).map_err(|e| {
        if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) {
            timeout()
        } else {
            error(e.to_string())
        }
    })?;
    if bytes.len() as u64 > LIMIT {
        return Err(error("HTTP body data size exceeded limit (0 bytes)"));
    }
    let body = String::from_utf8(bytes).unwrap_or_default();
    if status >= 400 {
        let reason = moonraker_reason(&body).unwrap_or(body);
        return Err(error(format!("HTTP {status}: {reason}")));
    }
    if (300..400).contains(&status) && status != 304 {
        return Err(error(format!("HTTP {status}: redirect refused")));
    }
    Ok(Response { status, body })
}

fn timeout() -> HostError {
    error(
        "Connection timed out. Please check if the printer and computer network are functioning properly, and confirm that they are on the same network.",
    )
}

fn moonraker_reason(body: &str) -> Option<String> {
    let root: Value = serde_json::from_str(body).ok()?;
    let err = &root["error"];
    let message = err["message"].as_str()?.split('\0').next()?;
    let traceback = err["traceback"].as_str()?.trim_end_matches([' ', '\t', '\r', '\n']);
    if message.is_empty() {
        return None;
    }
    if traceback.is_empty() {
        return Some(message.into());
    }
    let last_trace = traceback.rfind("Traceback (most recent call last):");
    if let Some(code) = err["code"].as_i64() {
        let marker = format!("HTTP {code}: ");
        if let Some(at) = traceback.rfind(&marker)
            && last_trace.is_none_or(|start| start < at)
            && at + marker.len() < traceback.len()
        {
            let reason = &traceback[at + marker.len()..];
            return Some(if reason == format!("{message} ({message})") { message.into() } else { reason.into() });
        }
    }
    let exception = last_trace
        .and_then(|start| traceback[start..].split_once('\n'))
        .and_then(|(_, frames)| {
            frames
                .split_inclusive('\n')
                .scan(frames, |tail, line| {
                    let current = *tail;
                    *tail = &tail[line.len()..];
                    Some((current, line))
                })
                .find(|(_, line)| !line.starts_with([' ', '\r', '\n']))
        })
        .map_or_else(|| traceback.rsplit('\n').next().unwrap_or(traceback), |(tail, _)| tail);
    Some(format!("{message} ({exception})"))
}

pub(crate) fn multipart(
    request: ureq::Request,
    fields: &[(&str, &str)],
    upload: &Upload,
    observer: &mut dyn UploadObserver,
) -> Result<Response> {
    multipart_named(request, fields, "file", upload, observer)
}

pub(crate) fn multipart_named(
    request: ureq::Request,
    fields: &[(&str, &str)],
    file_field: &str,
    upload: &Upload,
    observer: &mut dyn UploadObserver,
) -> Result<Response> {
    // libcurl's legacy form API escapes double quotes and backslashes in multipart filenames.
    let boundary = format!("------------------------{:016x}", fastrand::u64(..));
    let filename = upload
        .filename_and_path()
        .0
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\r', "%0D")
        .replace('\n', "%0A");
    let mut prefix = String::new();
    for (name, value) in fields {
        prefix.push_str(&format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"));
    }
    prefix.push_str(&format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{file_field}\"; filename=\"{filename}\"\r\nContent-Type: application/octet-stream\r\n\r\n"));
    let suffix = format!("\r\n--{boundary}--\r\n");
    let (file, size) = upload_file(upload)?;
    let total = prefix.len() as u64 + size + suffix.len() as u64;
    let body = Cursor::new(prefix.into_bytes()).chain(file.take(size)).chain(Cursor::new(suffix.into_bytes()));
    send(request.set("Content-Type", &format!("multipart/form-data; boundary={boundary}")), body, total, observer)
}

pub(crate) fn upload_file(upload: &Upload) -> Result<(File, u64)> {
    let file = File::open(&upload.source).map_err(|_| error("Error reading file for file upload"))?;
    let bytes = file.metadata().map_err(|_| error("Error reading file for file upload"))?;
    if !bytes.is_file() {
        return Err(error("Error reading file for file upload"));
    }
    Ok((file, bytes.len()))
}

pub(crate) fn send(
    request: ureq::Request,
    reader: impl Read,
    total: u64,
    observer: &mut dyn UploadObserver,
) -> Result<Response> {
    if observer.progress(Progress::default()) {
        observer.progress(Progress::default());
        return Err(HostError::Cancelled);
    }
    let mut uploaded = 0;
    let mut cancelled = false;
    let mut reader = reader;
    let counted = ReadWith(|out: &mut [u8]| {
        if uploaded != 0 && observer.progress(Progress { uploaded, total }) {
            cancelled = true;
            return Err(io::Error::other("upload canceled"));
        }
        let count = reader.read(out)?;
        if count == 0 && uploaded < total {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "print file truncated"));
        }
        uploaded += count as u64;
        Ok(count)
    });
    let result = request.set("Content-Length", &total.to_string()).send(counted);
    if cancelled {
        observer.progress(Progress::default());
        return Err(HostError::Cancelled);
    }
    response(result)
}

struct ReadWith<F>(F);

impl<F: FnMut(&mut [u8]) -> io::Result<usize>> Read for ReadWith<F> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        (self.0)(output)
    }
}

pub(crate) fn percent_encode(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut escaped = String::new();
    for &byte in bytes {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            escaped.push(char::from(byte));
        } else {
            write!(escaped, "%{byte:02X}").unwrap();
        }
    }
    escaped
}

pub(crate) fn form_fields(request: ureq::Request, name: &str, value: &str) -> Result<Response> {
    let boundary = format!("------------------------{:016x}", fastrand::u64(..));
    let form =
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n--{boundary}--\r\n");
    response(
        request.set("Content-Type", &format!("multipart/form-data; boundary={boundary}")).send_bytes(form.as_bytes()),
    )
}
