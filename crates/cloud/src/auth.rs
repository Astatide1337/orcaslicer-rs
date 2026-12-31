//! OAuth token exchange from slic3r/Utils/OrcaCloudServiceAgent.cpp.

use std::{
    fs::{File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, RecvTimeoutError},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use orca_hosts::LoopbackCallback;
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Cloud, CloudError, TokenFile};

/// A store for the refresh session. Implementations must keep its bytes secret.
pub trait SessionStore {
    fn load(&self) -> io::Result<Vec<u8>>;
    fn save(&self, session: &[u8]) -> io::Result<()>;
    fn clear(&self) -> io::Result<()>;
}

impl<T: SessionStore + ?Sized> SessionStore for Box<T> {
    fn load(&self) -> io::Result<Vec<u8>> {
        (**self).load()
    }
    fn save(&self, session: &[u8]) -> io::Result<()> {
        (**self).save(session)
    }
    fn clear(&self) -> io::Result<()> {
        (**self).clear()
    }
}

impl SessionStore for TokenFile {
    fn load(&self) -> io::Result<Vec<u8>> {
        TokenFile::load(self)
    }

    fn save(&self, session: &[u8]) -> io::Result<()> {
        TokenFile::save(self, session)
    }

    fn clear(&self) -> io::Result<()> {
        TokenFile::clear(self)
    }
}

#[derive(Serialize, Deserialize)]
struct RefreshSession {
    refresh_token: String,
    user_id: String,
    username: String,
    nickname: String,
}

// Deliberately has neither Debug nor Serialize since this includes a bearer token.
pub struct Session {
    access_token: String,
    refresh: RefreshSession,
    pub avatar: String,
    expires_at: Option<SystemTime>,
}

impl Session {
    pub fn access_token(&self) -> &str {
        &self.access_token
    }

    pub fn user_id(&self) -> &str {
        &self.refresh.user_id
    }

    pub fn username(&self) -> &str {
        &self.refresh.username
    }

    pub fn nickname(&self) -> &str {
        &self.refresh.nickname
    }

    /// Deadline for the runtime's refresh timer. JWT claims are scheduling
    /// hints only. They are never used to authorize an operation locally.
    pub fn refresh_after(&self, now: SystemTime) -> Option<Duration> {
        let expiry = self.expires_at?;
        Some(expiry.duration_since(now).unwrap_or_default().saturating_sub(Duration::from_secs(900)))
    }

    fn parse(response: Value) -> Result<Self, CloudError> {
        let access_token = field(&response, "access_token");
        let access_token = if access_token.is_empty() { field(&response, "token") } else { access_token };
        let (user_id, metadata, avatar) = if response["user"].is_object() {
            let user = &response["user"];
            (field(user, "id"), &user["user_metadata"], field(&user["user_metadata"], "avatar_url"))
        } else {
            (field(&response, "user_id"), &response, field(&response, "avatar"))
        };
        let refresh_token = field(&response, "refresh_token");
        if access_token.is_empty() || user_id.is_empty() || refresh_token.is_empty() {
            return Err(CloudError::InvalidResponse);
        }
        let username = field(metadata, "username");
        let nickname = ["display_name", "nickname", "full_name", "name"]
            .into_iter()
            .map(|key| field(metadata, key))
            .find(|value| !value.is_empty())
            .unwrap_or(username);
        Ok(Self {
            access_token: access_token.into(),
            refresh: RefreshSession {
                refresh_token: refresh_token.into(),
                user_id: user_id.into(),
                username: username.into(),
                nickname: nickname.into(),
            },
            avatar: avatar.into(),
            expires_at: jwt_expiry(access_token),
        })
    }
}

fn field<'a>(object: &'a Value, key: &str) -> &'a str {
    object[key].as_str().unwrap_or_default()
}

fn jwt_expiry(token: &str) -> Option<SystemTime> {
    let payload = token.split('.').nth(1)?;
    let bytes = URL_SAFE_NO_PAD.decode(payload).ok()?;
    let claim: Value = serde_json::from_slice(&bytes).ok()?;
    UNIX_EPOCH.checked_add(Duration::from_secs(claim["exp"].as_u64()?))
}

pub const LOGIN_COMPLETE: [&str; 2] =
    ["Authentication complete", "You can return to OrcaSlicer. This window will close automatically."];
pub const LOGIN_FAILED: [&str; 2] =
    ["Authentication failed", "Something went wrong. Please return to OrcaSlicer and try again."];

/// Browser authorization with a listener bound before the URL is shown.
pub struct BrowserLogin {
    pub authorization_url: url::Url,
    listener: LoopbackCallback,
    verifier: String,
    state: String,
}

impl BrowserLogin {
    pub fn finish<S: SessionStore>(
        self,
        oauth: &mut OAuth<S>,
        timeout: Duration,
        cancelled: impl FnMut() -> bool,
    ) -> Result<Session, CloudError> {
        self.finish_translated(oauth, timeout, cancelled, str::to_owned)
    }

    pub fn finish_translated<S: SessionStore>(
        self,
        oauth: &mut OAuth<S>,
        timeout: Duration,
        cancelled: impl FnMut() -> bool,
        translate: impl Fn(&str) -> String,
    ) -> Result<Session, CloudError> {
        let (mut browser, target) =
            self.listener.wait("/callback", timeout, cancelled).map_err(|_| CloudError::Callback)?;
        let query =
            |key| target.query_pairs().find_map(|(name, value)| (name == key).then_some(value)).unwrap_or_default();
        let result = oauth.exchange_code(&query("code"), &self.verifier, &self.state, &query("state"));
        let (status, [title, message]) =
            if result.is_ok() { ("200 OK", LOGIN_COMPLETE) } else { ("400 Bad Request", LOGIN_FAILED) };
        let escape = |text| translate(text).replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        let html = format!(
            "<!doctype html><meta charset=\"utf-8\"><title>{}</title><h2>{}</h2><p>{}</p>\
             <script>setTimeout(function(){{window.close();}},1500);</script>",
            escape(title),
            escape(title),
            escape(message),
        );
        let _ = write!(
            browser,
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
            html.len()
        );
        result
    }
}

/// Token exchange for one profile directory and its session store.
pub struct OAuth<S> {
    cloud: Cloud,
    api_key: String,
    store: S,
    lock_path: Option<PathBuf>,
}

impl<S: SessionStore> OAuth<S> {
    pub fn new(endpoint: &str, api_key: String, store: S) -> Result<Self, CloudError> {
        Ok(Self { cloud: Cloud::new(endpoint)?, api_key, store, lock_path: None })
    }

    /// Use the same profile directory for all processes sharing a store.
    pub fn with_profile_directory(mut self, directory: &Path) -> Self {
        self.lock_path = Some(directory.join("orca_refresh_token.lock"));
        self
    }

    fn lock_session(&self) -> Result<Option<File>, CloudError> {
        self.lock_path
            .as_ref()
            .map(|path| {
                let file = OpenOptions::new().create(true).truncate(false).read(true).write(true).open(path)?;
                file.lock()?;
                Ok(file)
            })
            .transpose()
            .map_err(|_: io::Error| CloudError::SessionStorage)
    }

    pub fn begin_browser_login(&self, provider: &str, port: Option<u16>) -> Result<BrowserLogin, CloudError> {
        let port = port.unwrap_or(41172);
        let listener = (0..3)
            .filter_map(|offset| port.checked_add(offset))
            .find_map(|candidate| LoopbackCallback::bind(candidate).ok())
            .ok_or(CloudError::Callback)?;
        let redirect = format!("http://localhost:{}/callback", listener.port().map_err(|_| CloudError::Callback)?);
        let rng = SystemRandom::new();
        let mut verifier = [0u8; 32];
        let mut state = [0u8; 16];
        rng.fill(&mut verifier).and_then(|()| rng.fill(&mut state)).map_err(|_| CloudError::Callback)?;
        let verifier = URL_SAFE_NO_PAD.encode(verifier);
        let challenge = URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, verifier.as_bytes()));
        let state = state.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
        let mut authorization_url = self.cloud.endpoint_url("/auth/v1/authorize")?;
        authorization_url.query_pairs_mut().extend_pairs([
            ("provider", provider),
            ("redirect_to", redirect.as_str()),
            ("state", state.as_str()),
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "s256"),
        ]);
        Ok(BrowserLogin { authorization_url, listener, verifier, state })
    }

    /// Called by the runtime timer at Session::refresh_after().
    pub fn refresh_if_due(&mut self, session: &mut Session, now: SystemTime) -> Result<bool, CloudError> {
        if session.refresh_after(now).is_some_and(|delay| !delay.is_zero()) {
            return Ok(false);
        }
        *session = match self.refresh() {
            Err(CloudError::Transport | CloudError::InvalidResponse) => {
                thread::sleep(Duration::from_millis(750));
                self.refresh()?
            }
            Err(CloudError::Http(code)) if !matches!(code, 400 | 401 | 403) => {
                thread::sleep(Duration::from_millis(750));
                self.refresh()?
            }
            result => result?,
        };
        Ok(true)
    }

    /// Run the timer on a caller-owned worker until cancellation or a failed
    /// refresh. A callback publishes the newly rotated session to its consumer.
    pub fn run_refresh_schedule(
        &mut self,
        session: &mut Session,
        stop: &Receiver<()>,
        mut refreshed: impl FnMut(&Session),
    ) -> Result<(), CloudError> {
        let mut minimum_delay = Duration::ZERO;
        loop {
            let now = SystemTime::now();
            let delay = session.refresh_after(now).unwrap_or_default().max(minimum_delay);
            match stop.recv_timeout(delay) {
                Ok(()) | Err(RecvTimeoutError::Disconnected) => return Ok(()),
                Err(RecvTimeoutError::Timeout) => {}
            }
            if self.refresh_if_due(session, SystemTime::now())? {
                refreshed(session);
            }
            // An opaque or already-expired token must not cause a busy loop.
            minimum_delay = Duration::from_secs(1);
        }
    }

    /// Wipe the local state even when the remote revoke request fails.
    pub fn logout(&mut self, session: &mut Option<Session>, revoke: bool) -> Result<(), CloudError> {
        let _lock = self.lock_session()?;
        let remote = if let Some(session) = session.take().filter(|_| revoke) {
            self.cloud.revoke_session(&self.api_key, &session.access_token, &session.refresh.refresh_token)
        } else {
            Ok(())
        };
        self.store.clear().map_err(|_| CloudError::SessionStorage)?;
        remote
    }

    pub fn exchange_code(
        &mut self,
        code: &str,
        verifier: &str,
        expected_state: &str,
        returned_state: &str,
    ) -> Result<Session, CloudError> {
        if code.is_empty() || verifier.is_empty() || expected_state.is_empty() || expected_state != returned_state {
            return Err(CloudError::InvalidResponse);
        }
        let _lock = self.lock_session()?;
        self.exchange("pkce", json!({"auth_code":code,"code_verifier":verifier}))
    }

    pub fn stored_user(&self) -> Option<(String, String)> {
        let saved = self.store.load().ok()?;
        let session: RefreshSession = serde_json::from_slice(&saved).ok()?;
        let name = if session.nickname.is_empty() { session.username } else { session.nickname };
        Some((session.user_id, name))
    }

    pub fn refresh(&mut self) -> Result<Session, CloudError> {
        let _lock = self.lock_session()?;
        let saved = self.store.load().map_err(|_| CloudError::SessionStorage)?;
        let token = if saved.starts_with(b"{") {
            let session: RefreshSession = serde_json::from_slice(&saved).map_err(|_| CloudError::InvalidResponse)?;
            session.refresh_token
        } else {
            String::from_utf8(saved).map_err(|_| CloudError::InvalidResponse)?
        };
        if token.is_empty() {
            return Err(CloudError::InvalidResponse);
        }
        self.exchange("refresh_token", json!({"refresh_token":token}))
    }

    fn exchange(&mut self, grant: &str, body: Value) -> Result<Session, CloudError> {
        let response = self.cloud.token_request(grant, &self.api_key, &body.to_string())?;
        let session = Session::parse(response)?;
        let saved = serde_json::to_vec(&session.refresh).map_err(|_| CloudError::SessionStorage)?;
        self.store.save(&saved).map_err(|_| CloudError::SessionStorage)?;
        Ok(session)
    }
}
