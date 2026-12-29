//! Upstream `slic3r/Utils/SimplyPrint.cpp`.

use std::{
    io::{Read, Seek, SeekFrom, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{Connection, HostError, PostUploadAction, PrintHost, Progress, Result, Upload, UploadObserver, http};

const CLIENT: &str = "simplyprintorcaslicer";
const CALLBACK: &str = "http://localhost:21328/callback";
const SCOPE: &str = "user.read files.temp_upload";
const MAX_SINGLE: u64 = 100_000_000;
const CHUNK_SIZE: u64 = MAX_SINGLE - 1_000_000;

#[derive(Clone, Default)]
pub struct SimplyPrintTokens {
    pub access_token: String,
    pub refresh_token: String,
}

pub struct SimplyPrintLogin {
    pub url: String,
    verifier: String,
    state: String,
}

/// Bound before opening the browser so the redirect endpoint cannot be raced.
pub struct SimplyPrintCallback {
    listener: TcpListener,
    login: SimplyPrintLogin,
}

impl SimplyPrintCallback {
    pub fn authorization_url(&self) -> &str {
        &self.login.url
    }

    pub fn wait(self, host: &SimplyPrint, timeout: Duration, mut cancelled: impl FnMut() -> bool) -> Result<()> {
        let start = Instant::now();
        while let Some(left) = timeout.checked_sub(start.elapsed()).filter(|left| !left.is_zero()) {
            if cancelled() {
                return Err(HostError::Cancelled);
            }
            match self.listener.accept() {
                Ok((mut stream, _)) => {
                    let target = match callback_target(&mut stream, left) {
                        Ok(target) => target,
                        Err(_) => {
                            let _ = stream.write_all(
                                b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            );
                            continue;
                        }
                    };
                    if target.path() != "/callback" {
                        let _ = stream
                            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                        continue;
                    }
                    let mut pairs = target.query_pairs().collect::<Vec<_>>();
                    let mut take =
                        |key| pairs.iter().position(|(name, _)| name == key).map(|index| pairs.swap_remove(index).1);
                    let state = take("state").unwrap_or_default();
                    let code = take("code").unwrap_or_default();
                    let error = take("error_code").unwrap_or_default();
                    let result = if state != self.login.state {
                        Err(http::error("The provided state is not correct."))
                    } else if code.is_empty() {
                        let message = if error == "user_denied" {
                            "Please give the required permissions when authorizing this application."
                        } else {
                            "Something unexpected happened when trying to log in, please try again."
                        };
                        Err(http::error(message))
                    } else {
                        host.complete_login(self.login, &code, &state)
                    };
                    // The upstream success and failure redirect to the same page.
                    let location = http::url(host.host(), "login-success");
                    if let Ok(url) = url::Url::parse(&location) {
                        let escaped = url
                            .as_str()
                            .replace('&', "&amp;")
                            .replace('"', "&quot;")
                            .replace('<', "&lt;")
                            .replace('>', "&gt;");
                        let page = format!(
                            concat!(
                                "<html><head><meta charset=\"utf-8\">",
                                "<meta http-equiv=\"refresh\" content=\"0;url={}\">",
                                "<style>body{{font-family:Arial,sans-serif;background:#f7f7f7;color:#222;margin:32px;}}",
                                "a.button{{display:inline-block;padding:10px 16px;margin-top:12px;background:#0f8bff;color:#fff;text-decoration:none;border-radius:6px;}}",
                                "</style></head><body><div class=\"container\">",
                                "<h2>Authentication complete</h2>",
                                "<p>You can return to OrcaSlicer. If your browser does not redirect automatically, use the button below.</p>",
                                "<a class=\"button\" href=\"{}\">Continue</a>",
                                "<script>setTimeout(function(){{try{{window.close();}}catch(e){{}}}},1500);</script>",
                                "</div></body></html>"
                            ),
                            escaped, escaped
                        );
                        let _ = write!(
                            stream,
                            "HTTP/1.1 302 Found\r\nLocation: {url}\r\ncontent-type: text/html\r\ncontent-length: {}\r\n\r\n{page}",
                            page.len()
                        );
                    }
                    return result;
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(left.min(Duration::from_millis(25)));
                }
                Err(error) => return Err(http::error(error.to_string())),
            }
        }
        Err(http::error("OAuth callback timed out"))
    }
}

fn callback_target(stream: &mut TcpStream, timeout: Duration) -> Result<url::Url> {
    let parse_error = || http::error("Invalid OAuth callback request");
    let timeout = timeout.min(Duration::from_secs(1));
    let start = Instant::now();
    stream.set_write_timeout(Some(timeout)).map_err(|_| parse_error())?;
    let mut buffer = [0; 8192];
    let mut filled = 0;
    let request = loop {
        let remaining = timeout.checked_sub(start.elapsed()).filter(|left| !left.is_zero()).ok_or_else(parse_error)?;
        stream.set_read_timeout(Some(remaining)).map_err(|_| parse_error())?;
        let read = stream.read(&mut buffer[filled..]).map_err(|_| parse_error())?;
        if read == 0 {
            return Err(parse_error());
        }
        filled += read;
        if let Some(end) = buffer[..filled].windows(4).position(|bytes| bytes == b"\r\n\r\n") {
            let header = std::str::from_utf8(&buffer[..end]).map_err(|_| parse_error())?;
            break header.lines().next().unwrap_or_default();
        }
    };
    let mut fields = request.split_ascii_whitespace();
    match (fields.next(), fields.next(), fields.next(), fields.next()) {
        (Some("GET"), Some(target), Some("HTTP/1.0" | "HTTP/1.1"), None)
            if target.starts_with('/') && !target.starts_with("//") =>
        {
            url::Url::parse(&format!("http://localhost{target}")).map_err(|_| parse_error())
        }
        _ => Err(parse_error()),
    }
}

pub struct SimplyPrint {
    pub connection: Connection,
    pub api: String,
    pub tokens: Mutex<SimplyPrintTokens>,
}

impl SimplyPrint {
    pub fn login(&self) -> Result<SimplyPrintLogin> {
        let nonce = || {
            let mut bytes = [0; 32];
            getrandom::fill(&mut bytes).map_err(|_| http::error("Could not generate OAuth nonce"))?;
            Ok::<String, HostError>(bytes.iter().map(|b| format!("{b:02x}")).collect())
        };
        let verifier = nonce()?;
        let state = nonce()?;
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier));
        let query = encode_query(&[
            ("client_id", CLIENT),
            ("redirect_uri", CALLBACK),
            ("scope", SCOPE),
            ("response_type", "code"),
            ("state", &state),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
        ]);
        Ok(SimplyPrintLogin {
            url: http::url(self.host(), &format!("panel/oauth2/authorize?{query}")),
            verifier,
            state,
        })
    }

    pub fn listen_for_login(&self) -> Result<SimplyPrintCallback> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 21328)).map_err(|e| http::error(e.to_string()))?;
        listener.set_nonblocking(true).map_err(|e| http::error(e.to_string()))?;
        Ok(SimplyPrintCallback { listener, login: self.login()? })
    }

    pub fn complete_login(&self, login: SimplyPrintLogin, code: &str, state: &str) -> Result<()> {
        if login.state != state {
            return Err(http::error("Invalid OAuth callback state"));
        }
        let tokens = self
            .token(&[
                ("client_id", CLIENT),
                ("redirect_uri", CALLBACK),
                ("grant_type", "authorization_code"),
                ("code", code),
                ("code_verifier", &login.verifier),
                ("scope", SCOPE),
            ])
            .map_err(|failure| {
                let message = failure.to_string();
                let description = message
                    .split_once(": ")
                    .and_then(|(_, body)| serde_json::from_str::<Value>(body).ok())
                    .and_then(|body| body["error_description"].as_str().map(str::to_owned));
                http::error(description.unwrap_or_else(|| "Unknown error".into()))
            })?;
        *self.tokens.lock().map_err(|_| http::error("SimplyPrint token state is unavailable"))? = tokens;
        Ok(())
    }

    fn current_tokens(&self) -> Result<SimplyPrintTokens> {
        self.tokens
            .lock()
            .map(|tokens| tokens.clone())
            .map_err(|_| http::error("SimplyPrint token state is unavailable"))
    }

    pub fn logout(&self) -> Result<()> {
        *self.tokens.lock().map_err(|_| http::error("SimplyPrint token state is unavailable"))? =
            SimplyPrintTokens::default();
        Ok(())
    }

    fn token(&self, fields: &[(&str, &str)]) -> Result<SimplyPrintTokens> {
        let url = http::url(&self.api, "oauth2/Token");
        let timeout = Duration::from_secs(5);
        let agent = http::agent_with_connect_timeout(&self.connection, timeout)?;
        let timeout = self.connection.timeout.map_or(timeout, |limit| limit.min(timeout));
        let reply = http::form(agent.post(&url).timeout(timeout), fields, false)?;
        let value: Value = serde_json::from_str(&reply.body).map_err(|_| http::error("Unknown error"))?;
        let token = |key| {
            value[key].as_str().filter(|s| !s.is_empty()).map(str::to_owned).ok_or_else(|| http::error("Unknown error"))
        };
        Ok(SimplyPrintTokens { access_token: token("access_token")?, refresh_token: token("refresh_token")? })
    }

    fn call(
        &self,
        request: ureq::Request,
        initial: &SimplyPrintTokens,
        mut send: impl FnMut(ureq::Request) -> Result<http::Response>,
    ) -> Result<http::Response> {
        let label = "SimplyPrint token state is unavailable";
        if initial.access_token.is_empty() {
            return Err(http::error("SimplyPrint account not linked. Go to Connect options to set it up."));
        }
        let make = |access| {
            request
                .clone()
                .set("Authorization", &format!("Bearer {access}"))
                .set("User-Agent", "SimplyPrint Orca Plugin")
        };
        match send(make(&initial.access_token)) {
            Err(HostError::Message(message))
                if message.starts_with("HTTP 401:") && !initial.refresh_token.is_empty() =>
            {
                let mut tokens = self.tokens.lock().map_err(|_| http::error(label))?;
                *tokens = self.token(&[
                    ("grant_type", "refresh_token"),
                    ("client_id", CLIENT),
                    ("refresh_token", &initial.refresh_token),
                ])?;
                let request = make(&tokens.access_token);
                drop(tokens);
                send(request)
            }
            result => result,
        }
    }

    fn complete(
        &self,
        agent: &ureq::Agent,
        upload: &Upload,
        chunk: Option<&str>,
        initial: &SimplyPrintTokens,
        observer: &mut dyn UploadObserver,
    ) -> Result<()> {
        let request = agent.post(&http::url(self.host(), "api/files/TempUpload"));
        let reply = self.call(request, initial, |request| match chunk {
            Some(id) => http::form_fields(request, "chunkId", id),
            None => http::multipart(request, &[], upload, observer),
        })?;
        let body: Value = serde_json::from_str(&reply.body).map_err(|_| http::error("Unknown error"))?;
        let id = body["uuid"].as_str().ok_or_else(|| http::error("Unknown error"))?;
        let url = http::url(
            self.host(),
            &format!(
                "panel?{}",
                encode_query(&[("import", &format!("tmp:{id}")), ("filename", upload.filename_and_path().0),])
            ),
        );
        observer.info("open_url", &url);
        Ok(())
    }

    fn chunks(
        &self,
        agent: &ureq::Agent,
        upload: &Upload,
        size: u64,
        initial: &SimplyPrintTokens,
        observer: &mut dyn UploadObserver,
    ) -> Result<()> {
        let count = size.div_ceil(CHUNK_SIZE);
        let route = http::url(&self.api, "0/files/ChunkReceive");
        let mut id = String::new();
        let mut delete_token = String::new();
        let filename = upload.filename_and_path().0;
        let result = (|| {
            for i in 0..count {
                let position = i * CHUNK_SIZE;
                let length = CHUNK_SIZE.min(size - position);
                let index = i.to_string();
                let chunks = count.to_string();
                let total = size.to_string();
                let mut query = vec![("i", index.as_str()), ("temp", "true")];
                if i == 0 {
                    query.extend([("filename", filename), ("chunks", &chunks), ("totalsize", &total)]);
                } else {
                    query.push(("id", &id));
                }
                let request = agent.post(&format!("{route}?{}", encode_query(&query)));
                let reply = self.call(request, initial, |request| {
                    let (mut file, _) = http::upload_file(upload)?;
                    file.seek(SeekFrom::Start(position)).map_err(|e| http::error(e.to_string()))?;
                    let mut chunk_observer = ChunkObserver { observer, position, size };
                    http::upload_part(
                        request,
                        &[],
                        http::MultipartFile {
                            field: "file",
                            name: filename,
                            data: file.take(length),
                            size: length,
                            trailing: &[],
                        },
                        &mut chunk_observer,
                        None,
                    )
                })?;
                if i == 0 {
                    let value: Value = serde_json::from_str(&reply.body).map_err(|_| http::error("Unknown error"))?;
                    id = value["id"].as_u64().ok_or_else(|| http::error("Unknown error"))?.to_string();
                    delete_token = value["delete_token"].as_str().ok_or_else(|| http::error("Unknown error"))?.into();
                }
            }
            self.complete(agent, upload, Some(&id), initial, observer)
        })();
        if result.is_err() && !id.is_empty() && !delete_token.is_empty() {
            let query = encode_query(&[("id", &id), ("temp", "true"), ("delete", &delete_token)]);
            let _ = self.call(agent.get(&format!("{route}?{query}")), initial, |r| http::response(r.call()));
        }
        result
    }
}

pub(crate) struct ChunkObserver<'a> {
    pub observer: &'a mut dyn UploadObserver,
    pub position: u64,
    pub size: u64,
}
impl UploadObserver for ChunkObserver<'_> {
    fn progress(&mut self, progress: Progress) -> bool {
        self.observer
            .progress(Progress { uploaded: (self.position + progress.uploaded).min(self.size), total: self.size })
    }
}

pub(crate) fn encode_query(fields: &[(&str, &str)]) -> String {
    fields.iter().map(|(k, v)| format!("{k}={}", http::percent_encode(v.as_bytes()))).collect::<Vec<_>>().join("&")
}

impl PrintHost for SimplyPrint {
    fn name(&self) -> &'static str {
        "SimplyPrint"
    }
    fn host(&self) -> &str {
        &self.connection.host
    }
    fn post_upload_actions(&self) -> &'static [PostUploadAction] {
        &[PostUploadAction::QueuePrint]
    }
    fn test(&self) -> Result<()> {
        let agent = http::agent(&self.connection)?;
        let request = agent.get(&http::url(&self.api, "oauth2/TokenInfo")).set("Accept", "application/json");
        self.call(request, &self.current_tokens()?, |r| http::response(r.call()))
            .map(|_| ())
            .map_err(|_| HostError::Rejected)
    }
    fn upload(&self, upload: &Upload, observer: &mut dyn UploadObserver) -> Result<()> {
        let agent = http::agent(&self.connection)?;
        let (_, size) = http::upload_file(upload)?;
        // The original saves refreshed credentials for subsequent sessions.
        // Other requests in this upload continue to use the opening tokens.
        let initial = self.current_tokens()?;
        if size > MAX_SINGLE {
            self.chunks(&agent, upload, size, &initial, observer)
        } else {
            self.complete(&agent, upload, None, &initial, observer)
        }
    }
}
