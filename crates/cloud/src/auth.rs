//! OAuth token exchange from slic3r/Utils/OrcaCloudServiceAgent.cpp.

use std::io;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Cloud, CloudError, TokenFile};

/// A store for the refresh session. Implementations must keep its bytes secret.
pub trait SessionStore {
    fn load(&self) -> io::Result<Vec<u8>>;
    fn save(&self, session: &[u8]) -> io::Result<()>;
    fn clear(&self) -> io::Result<()>;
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
        })
    }
}

fn field<'a>(object: &'a Value, key: &str) -> &'a str {
    object[key].as_str().unwrap_or_default()
}

/// Token exchange for one client instance. Callers own browser authorization
/// and must serialize refreshes across processes sharing a store.
pub struct OAuth<S> {
    cloud: Cloud,
    api_key: String,
    store: S,
}

impl<S: SessionStore> OAuth<S> {
    pub fn new(endpoint: &str, api_key: String, store: S) -> Result<Self, CloudError> {
        Ok(Self { cloud: Cloud::new(endpoint)?, api_key, store })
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
        self.exchange("pkce", json!({"auth_code":code,"code_verifier":verifier}))
    }

    pub fn refresh(&mut self) -> Result<Session, CloudError> {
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
