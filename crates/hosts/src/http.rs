//! HTTP conventions from upstream `slic3r/Utils/Http.cpp`.

use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Cursor, Read, Seek, Write},
    net::{TcpStream, ToSocketAddrs},
    sync::Arc,
    time::Duration,
};

use rustls::{ClientConfig, RootCertStore, pki_types::CertificateDer};
use serde_json::Value;

use crate::{Connection, DigestCredentials, HostError, Progress, Result, Upload, UploadObserver};

pub(crate) fn error(message: impl Into<String>) -> HostError {
    HostError::Message(message.into())
}

pub(crate) fn agent(connection: &Connection) -> Result<ureq::Agent> {
    agent_with_connect_timeout(connection, Duration::from_secs(10))
}

pub(crate) fn agent_with_connect_timeout(connection: &Connection, connect_timeout: Duration) -> Result<ureq::Agent> {
    let mut builder = ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .redirects(0)
        .timeout_connect(connection.timeout.map_or(connect_timeout, |timeout| timeout.min(connect_timeout)))
        .user_agent("OrcaSlicer/2.5.5");
    if let Some(timeout) = connection.timeout {
        builder = builder.timeout(timeout);
    }
    if connection.ca_file.is_some() {
        builder = builder.tls_config(tls_config(connection)?);
    }
    Ok(builder.build())
}

pub(crate) fn tls_config(connection: &Connection) -> Result<Arc<ClientConfig>> {
    let roots = if let Some(path) = &connection.ca_file {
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
        roots
    } else {
        RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned())
    };
    Ok(Arc::new(ClientConfig::builder().with_root_certificates(roots).with_no_client_auth()))
}

// URL-backed clients escape the literal quotes required by RepRapFirmware's legacy route.
pub(crate) fn get_legacy_target(connection: &Connection, path: &str) -> Result<Response> {
    raw_request(connection, "GET", path, &[], b"", &mut ())
}

// RFC HTTP field values permit obs-text. The printer's filename header needs
// the original UTF-8 bytes, which the normal client's ASCII policy rejects.
pub(crate) fn raw_request(
    connection: &Connection,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
    observer: &mut dyn UploadObserver,
) -> Result<Response> {
    let raw = url(&connection.host, path);
    let endpoint = url::Url::parse(&raw).map_err(|e| error(e.to_string()))?;
    let host = endpoint.host_str().ok_or_else(|| error("Missing print host"))?;
    let hostname = host.trim_matches(['[', ']']);
    let port = endpoint.port_or_known_default().ok_or_else(|| error("Invalid print host port"))?;
    let authority = &endpoint[url::Position::BeforeHost..url::Position::AfterPort];
    let target = if let Some((_, query)) = raw.split_once('?') {
        format!("{}?{query}", endpoint.path())
    } else {
        endpoint.path().to_string()
    };
    if target.bytes().any(|b| !(33..=126).contains(&b)) || target.contains('#') {
        return Err(error("Invalid print request target"));
    }
    let mut request = format!(
        "{method} {target} HTTP/1.1\r\nHost: {authority}\r\nUser-Agent: OrcaSlicer/2.5.5\r\nConnection: close\r\n"
    );
    if !headers.iter().any(|(key, _)| key.eq_ignore_ascii_case("Accept")) {
        request.push_str("Accept: */*\r\n");
    }
    for (key, value) in headers {
        if value.bytes().any(|b| b < b' ' || b == 127) {
            return Err(error("Invalid print request header"));
        }
        request.push_str(&format!("{key}: {value}\r\n"));
    }
    if method == "PUT" {
        request.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    request.push_str("\r\n");
    if !body.is_empty() && observer.progress(Progress::default()) {
        return Err(HostError::Cancelled);
    }
    let deadline = connection.timeout;
    let address = (hostname, port)
        .to_socket_addrs()
        .map_err(socket_error)?
        .next()
        .ok_or_else(|| error("Missing print host address"))?;
    // ElegooLink sets 30 seconds explicitly for its raw PUT upload.
    let default_connect = Duration::from_secs(if method == "PUT" { 30 } else { 10 });
    let connect_timeout = deadline.map_or(default_connect, |timeout| timeout.min(default_connect));
    let tcp = TcpStream::connect_timeout(&address, connect_timeout).map_err(socket_error)?;
    tcp.set_read_timeout(deadline).map_err(socket_error)?;
    tcp.set_write_timeout(deadline).map_err(socket_error)?;
    fn exchange(
        mut stream: impl Read + Write,
        request: &str,
        body: &[u8],
        observer: &mut dyn UploadObserver,
    ) -> Result<Response> {
        stream.write_all(request.as_bytes()).map_err(socket_error)?;
        let total = body.len() as u64;
        let mut uploaded = 0;
        for block in body.chunks(16 * 1024) {
            stream.write_all(block).map_err(socket_error)?;
            uploaded += block.len() as u64;
            if uploaded < total && observer.progress(Progress { uploaded, total }) {
                return Err(HostError::Cancelled);
            }
        }
        if total > 0 {
            observer.progress(Progress { uploaded, total });
        }
        stream.flush().map_err(socket_error)?;
        const LIMIT: u64 = 4 * 1024 * 1024;
        let mut data = Vec::new();
        let mut stream = BufReader::new(stream);
        let mut content_length = None;
        let mut chunked = false;
        loop {
            let from = data.len();
            if (&mut stream).take(64 * 1024).read_until(b'\n', &mut data).map_err(socket_error)? == 0
                || data.len() > 64 * 1024
            {
                return Err(error("Invalid legacy print response headers"));
            }
            let line = &data[from..];
            if line == b"\r\n" || line == b"\n" {
                break;
            }
            if let Ok(line) = std::str::from_utf8(line)
                && let Some((key, value)) = line.split_once(':')
            {
                if key.eq_ignore_ascii_case("Content-Length") {
                    content_length = value.trim().parse::<u64>().ok();
                }
                if key.eq_ignore_ascii_case("Transfer-Encoding") {
                    chunked = true;
                }
            }
        }
        let length = content_length.filter(|_| !chunked);
        if length.is_some_and(|n| n > LIMIT) {
            return Err(error("Legacy print response exceeds 4 MiB"));
        }
        let bytes = stream.take(length.unwrap_or(LIMIT + 1)).read_to_end(&mut data).map_err(socket_error)? as u64;
        if bytes > LIMIT || length.is_some_and(|n| n != bytes) {
            return Err(error("Invalid legacy print response body length"));
        }
        response(String::from_utf8_lossy(&data).parse::<ureq::Response>())
    }
    if endpoint.scheme() == "https" {
        let name = rustls::pki_types::ServerName::try_from(hostname.to_owned()).map_err(|e| error(e.to_string()))?;
        let tls = rustls::ClientConnection::new(tls_config(connection)?, name).map_err(|e| error(e.to_string()))?;
        exchange(rustls::StreamOwned::new(tls, tcp), &request, body, observer)
    } else {
        exchange(tcp, &request, body, observer)
    }
}

fn socket_error(e: io::Error) -> HostError {
    if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) {
        timeout()
    } else {
        error(e.to_string())
    }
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
                curl_error(&e)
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

/// `Http::priv::curl_error`: what curl says about the same failure.
fn curl_error(e: &ureq::Transport) -> String {
    use std::error::Error;
    let causes = std::iter::successors(e.source(), |cause| (*cause).source());
    let tls = causes.clone().find_map(|cause| {
        let io = cause.downcast_ref::<io::Error>().and_then(|io| io.get_ref());
        io.and_then(|inner| inner.downcast_ref::<rustls::Error>()).or_else(|| cause.downcast_ref())
    });
    let has = |kind| causes.clone().filter_map(|c| c.downcast_ref::<io::Error>()).any(|e| e.kind() == kind);
    let (text, detail, code) = match (tls, e.kind()) {
        (Some(rustls::Error::InvalidCertificate(why)), _) => {
            ("SSL peer certificate or SSH remote key was not OK", format!("{why:?}"), 60)
        }
        (Some(why), _) => ("SSL connect error", why.to_string(), 35),
        (_, ureq::ErrorKind::InvalidUrl) => ("URL using bad/illegal format or missing URL", String::new(), 3),
        (_, ureq::ErrorKind::UnknownScheme) => ("Unsupported protocol", String::new(), 1),
        (_, ureq::ErrorKind::BadStatus | ureq::ErrorKind::BadHeader) => ("Weird server reply", String::new(), 8),
        (_, ureq::ErrorKind::Io) if has(io::ErrorKind::ConnectionAborted) => {
            ("Server returned nothing (no headers, no data)", "Empty reply from server".into(), 52)
        }
        (_, ureq::ErrorKind::Io) => ("Failure when receiving data from the peer", String::new(), 56),
        _ => {
            let place = e.url().and_then(|u| Some((u.host_str()?.to_owned(), u.port_or_known_default()?)));
            let refused = has(io::ErrorKind::ConnectionRefused);
            let detail = place.filter(|_| refused).map_or_else(String::new, |(host, port)| {
                format!("Failed to connect to {host} port {port}: Connection refused")
            });
            ("Couldn't connect to server", detail, 7)
        }
    };
    format!("curl:{text}:\n{detail}\n[Error {code}]")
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
    multipart_authenticated(request, fields, file_field, upload, observer, None)
}

pub(crate) fn multipart_authenticated(
    request: ureq::Request,
    fields: &[(&str, &str)],
    file_field: &str,
    upload: &Upload,
    observer: &mut dyn UploadObserver,
    digest: Option<&DigestCredentials>,
) -> Result<Response> {
    let (file, size) = upload_file(upload)?;
    upload_part(
        request,
        fields,
        MultipartFile {
            field: file_field,
            name: upload.filename_and_path().0,
            data: file.take(size),
            size,
            trailing: &[],
        },
        observer,
        digest,
    )
}

pub(crate) struct MultipartFile<'a, R> {
    pub field: &'a str,
    pub name: &'a str,
    pub data: R,
    pub size: u64,
    pub trailing: &'a [(&'a str, &'a str)],
}

pub(crate) fn upload_part(
    request: ureq::Request,
    fields: &[(&str, &str)],
    part: MultipartFile<'_, impl Read>,
    observer: &mut dyn UploadObserver,
    digest: Option<&DigestCredentials>,
) -> Result<Response> {
    let boundary = format!("------------------------{:016x}", fastrand::u64(..));
    let filename = part.name.replace('\\', "\\\\").replace('"', "\\\"").replace('\r', "%0D").replace('\n', "%0A");
    let mut prefix = multipart_fields(&boundary, fields);
    prefix.push_str(&format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"; filename=\"{filename}\"\r\nContent-Type: application/octet-stream\r\n\r\n", part.field));
    let suffix = format!("\r\n{}--{boundary}--\r\n", multipart_fields(&boundary, part.trailing));
    let total = prefix.len() as u64 + part.size + suffix.len() as u64;
    let body = Cursor::new(prefix.into_bytes()).chain(part.data).chain(Cursor::new(suffix.into_bytes()));
    send_with_headers(
        request,
        body,
        total,
        observer,
        digest,
        Some(&format!("multipart/form-data; boundary={boundary}")),
    )
}

fn multipart_fields(boundary: &str, fields: &[(&str, &str)]) -> String {
    use std::fmt::Write;
    let mut parts = String::new();
    for (name, value) in fields {
        write!(parts, "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").unwrap();
    }
    parts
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
    send_authenticated(request, reader, total, observer, None)
}

pub(crate) fn send_authenticated(
    request: ureq::Request,
    reader: impl Read,
    total: u64,
    observer: &mut dyn UploadObserver,
    digest: Option<&DigestCredentials>,
) -> Result<Response> {
    send_with_headers(request, reader, total, observer, digest, None)
}

fn send_with_headers(
    request: ureq::Request,
    mut source: impl Read,
    total: u64,
    observer: &mut dyn UploadObserver,
    digest: Option<&DigestCredentials>,
    content_type: Option<&str>,
) -> Result<Response> {
    if observer.progress(Progress::default()) {
        observer.progress(Progress::default());
        return Err(HostError::Cancelled);
    }
    let mut buffered = None;
    let request = match digest {
        Some(digest) => digest.probe(request, |algorithm| {
            let mut file = tempfile::tempfile().map_err(socket_error)?;
            let mut copied = 0;
            let mut block = [0; 8192];
            while copied < total {
                if observer.progress(Progress::default()) {
                    return Err(HostError::Cancelled);
                }
                let size = block.len().min((total - copied).try_into().unwrap_or(usize::MAX));
                let count = source.read(&mut block[..size]).map_err(socket_error)?;
                if count == 0 {
                    return Err(error("print file truncated"));
                }
                file.write_all(&block[..count]).map_err(socket_error)?;
                copied += count as u64;
            }
            file.rewind().map_err(socket_error)?;
            let hash = algorithm.entity(&mut file)?;
            file.rewind().map_err(socket_error)?;
            buffered = Some(file);
            Ok(hash)
        })?,
        None => request,
    };
    let request =
        if let Some(content_type) = content_type { request.set("Content-Type", content_type) } else { request };
    let mut uploaded = 0;
    let mut cancelled = false;
    let reader: &mut dyn Read = match &mut buffered {
        Some(file) => file,
        None => &mut source,
    };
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
    form(request, &[(name, value)], false)
}

pub(crate) fn form(request: ureq::Request, fields: &[(&str, &str)], mime: bool) -> Result<Response> {
    let boundary = format!("------------------------{:016x}", fastrand::u64(..));
    let parts = if mime {
        fields.iter().map(|(name, value)| format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\nContent-Type: multipart/form-data\r\n\r\n{value}\r\n")).collect()
    } else {
        multipart_fields(&boundary, fields)
    };
    let form = format!("{parts}--{boundary}--\r\n");
    response(
        request.set("Content-Type", &format!("multipart/form-data; boundary={boundary}")).send_bytes(form.as_bytes()),
    )
}

#[test]
fn failures_read_like_those_of_curl() {
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    let address = format!("http://127.0.0.1:{port}");
    let ask = || response(ureq::get(&address).call()).map(|_| ()).unwrap_err().to_string();
    let closing = std::thread::spawn(move || {
        use std::io::Read;
        let (mut socket, _) = server.accept().unwrap();
        let _ = socket.read(&mut [0; 1024]);
    });
    assert_eq!(ask(), "curl:Server returned nothing (no headers, no data):\nEmpty reply from server\n[Error 52]");
    closing.join().unwrap();
    let refused = format!("Failed to connect to 127.0.0.1 port {port}: Connection refused");
    assert_eq!(ask(), format!("curl:Couldn't connect to server:\n{refused}\n[Error 7]"));
}
