//! User-profile sync endpoints from OrcaCloudServiceAgent.cpp.

use std::{fmt, io::Read, time::Duration};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::{Uuid, uuid};

const PULL: &str = "/api/v1/sync/pull";
const PUSH: &str = "/api/v1/sync/push";
const FORCE_PUSH: &str = "/api/v1/sync/force-push";
const DELETE: &str = "/api/v1/sync/delete";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloudError {
    Url,
    Transport,
    Http(u16),
    InvalidResponse,
    SessionStorage,
    Callback,
}

impl fmt::Display for CloudError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Url => f.write_str("Invalid Orca cloud URL"),
            Self::Transport => f.write_str("Orca cloud request failed"),
            Self::Http(code) => write!(f, "Orca cloud returned HTTP {code}"),
            Self::Callback => f.write_str("Orca sign-in callback failed"),
            Self::SessionStorage => f.write_str("Could not access Orca session storage"),
            Self::InvalidResponse => f.write_str("Invalid Orca cloud response"),
        }
    }
}

impl std::error::Error for CloudError {}

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub updated_time: i64,
    pub created_time: i64,
    pub content: Value,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Pull {
    pub next_cursor: i64,
    pub upserts: Vec<Profile>,
    pub deletes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub enum Push {
    Updated(i64),
    Conflict { code: i64, server: Option<Profile>, server_deleted: bool },
}

pub fn profile_id(name: &str, user_id: &str) -> Option<Uuid> {
    const NAMESPACE: Uuid = uuid!("f47ac10b-58cc-4372-a567-0e02b2c3d479");
    if name.is_empty() {
        return None;
    }
    let input = if user_id.is_empty() { name.to_owned() } else { format!("{user_id}/{name}") };
    Some(Uuid::new_v5(&NAMESPACE, input.as_bytes()))
}

pub struct Cloud {
    endpoint: url::Url,
    agent: ureq::Agent,
}

impl Cloud {
    pub fn new(endpoint: &str) -> Result<Self, CloudError> {
        let endpoint = url::Url::parse(endpoint).map_err(|_| CloudError::Url)?;
        let loopback = matches!(endpoint.host(), Some(url::Host::Ipv4(ip)) if ip.is_loopback());
        if (endpoint.scheme() != "https" && !(endpoint.scheme() == "http" && loopback))
            || endpoint.host().is_none()
            || !endpoint.username().is_empty()
            || endpoint.password().is_some()
        {
            return Err(CloudError::Url);
        }
        let agent = ureq::AgentBuilder::new()
            .redirects(0)
            .try_proxy_from_env(false)
            .timeout_connect(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .build();
        Ok(Self { endpoint, agent })
    }

    fn request(&self, method: &str, path: &str, token: &str, body: Option<&str>) -> Result<(u16, String), CloudError> {
        let url = self.endpoint.join(path).map_err(|_| CloudError::Url)?;
        if token.bytes().any(|byte| byte <= b' ' || byte >= 127) {
            return Err(CloudError::Transport);
        }
        let mut request = self.agent.request(method, url.as_str()).set("User-Agent", "OrcaSlicer/2.5.5");
        if !token.is_empty() {
            request = request.set("Authorization", &format!("Bearer {token}"));
        }
        let response = if let Some(body) = body {
            request.set("Content-Type", "application/json").send_string(body)
        } else {
            request.call()
        };
        let response = match response {
            Ok(response) | Err(ureq::Error::Status(_, response)) => response,
            Err(_) => return Err(CloudError::Transport),
        };
        let status = response.status();
        let mut data = String::new();
        response
            .into_reader()
            .take(64 * 1024 * 1024 + 1)
            .read_to_string(&mut data)
            .map_err(|_| CloudError::InvalidResponse)?;
        if data.len() > 64 * 1024 * 1024 {
            return Err(CloudError::InvalidResponse);
        }
        Ok((status, data))
    }

    pub(crate) fn endpoint_url(&self, path: &str) -> Result<url::Url, CloudError> {
        self.endpoint.join(path).map_err(|_| CloudError::Url)
    }

    pub(crate) fn revoke_session(&self, api_key: &str, token: &str, refresh: &str) -> Result<(), CloudError> {
        if [api_key, token]
            .into_iter()
            .any(|value| value.is_empty() || value.bytes().any(|byte| byte <= b' ' || byte >= 127))
        {
            return Err(CloudError::Transport);
        }
        let url = self.endpoint_url("/auth/v1/logout?scope=local")?;
        let response = self
            .agent
            .post(url.as_str())
            .set("User-Agent", "OrcaSlicer/2.5.5")
            .set("apikey", api_key)
            .set("Authorization", &format!("Bearer {token}"))
            .set("Content-Type", "application/json")
            .send_string(&json!({"refresh_token":refresh}).to_string())
            .map_err(|error| match error {
                ureq::Error::Status(code, _) => CloudError::Http(code),
                _ => CloudError::Transport,
            })?;
        if (200..300).contains(&response.status()) { Ok(()) } else { Err(CloudError::Http(response.status())) }
    }

    pub(crate) fn token_request(&self, grant: &str, api_key: &str, body: &str) -> Result<Value, CloudError> {
        let url = self.endpoint.join(&format!("/auth/v1/token?grant_type={grant}")).map_err(|_| CloudError::Url)?;
        if api_key.is_empty() || api_key.bytes().any(|byte| byte <= b' ' || byte >= 127) {
            return Err(CloudError::Transport);
        }
        let response = self
            .agent
            .post(url.as_str())
            .set("User-Agent", "OrcaSlicer/2.5.5")
            .set("apikey", api_key)
            .set("Content-Type", "application/json")
            .send_string(body)
            .map_err(|error| match error {
                ureq::Error::Status(code, _) => CloudError::Http(code),
                _ => CloudError::Transport,
            })?;
        if !(200..300).contains(&response.status()) {
            return Err(CloudError::Http(response.status()));
        }
        let mut data = Vec::new();
        response.into_reader().take(1024 * 1024 + 1).read_to_end(&mut data).map_err(|_| CloudError::InvalidResponse)?;
        if data.len() > 1024 * 1024 {
            return Err(CloudError::InvalidResponse);
        }
        serde_json::from_slice(&data).map_err(|_| CloudError::InvalidResponse)
    }

    pub fn pull(&self, token: &str, cursor: i64) -> Result<Pull, CloudError> {
        self.pull_snapshot(token, cursor).map(|(pull, _)| pull)
    }

    pub(crate) fn pull_snapshot(&self, token: &str, cursor: i64) -> Result<(Pull, bool), CloudError> {
        let path = if cursor == 0 { PULL.to_owned() } else { format!("{PULL}?cursor={cursor}") };
        let (mut status, mut body) = self.request("GET", &path, token, None)?;
        let mut complete = cursor == 0;
        if status == 410 {
            (status, body) = self.request("GET", PULL, token, None)?;
            complete = true;
        }
        match status {
            200 => serde_json::from_str(&body).map(|pull| (pull, complete)).map_err(|_| CloudError::InvalidResponse),
            304 => Ok((Pull::default(), false)),
            status => Err(CloudError::Http(status)),
        }
    }

    pub fn push(
        &self,
        token: &str,
        id: &str,
        name: &str,
        content: &Value,
        cursor: &str,
        force: bool,
    ) -> Result<Push, CloudError> {
        let mut body = json!({"id": id, "name": name, "content": content});
        if !cursor.is_empty() {
            body["original_updated_time"] = json!(cursor);
        }
        let body = body.to_string();
        if body.len() > 1_048_576 {
            return Err(CloudError::Http(413));
        }
        let (status, body) = self.request("POST", if force { FORCE_PUSH } else { PUSH }, token, Some(&body))?;
        match status {
            200 => {
                let response: Value = serde_json::from_str(&body).map_err(|_| CloudError::InvalidResponse)?;
                response["updated_time"]
                    .as_i64()
                    .filter(|time| *time != 0)
                    .map(Push::Updated)
                    .ok_or(CloudError::InvalidResponse)
            }
            409 => {
                let response: Option<Value> = serde_json::from_str(&body).ok();
                let code = response.as_ref().and_then(|body| body["code"].as_i64()).unwrap_or(0);
                let server =
                    response.as_ref().and_then(|body| serde_json::from_value(body["server_profile"].clone()).ok());
                Ok(Push::Conflict { code, server, server_deleted: response == Some(Value::Null) })
            }
            status => Err(CloudError::Http(status)),
        }
    }

    pub fn delete(&self, token: &str, id: &str) -> Result<(), CloudError> {
        if id.len() != 36 || Uuid::parse_str(id).is_err() {
            return Ok(());
        }
        let (status, body) = self.request("DELETE", &format!("{DELETE}?resource=profiles&id={id}"), token, None)?;
        let acknowledged = status == 404 && serde_json::from_str::<Value>(&body).is_ok_and(|v| v["status"] == "failed");
        if matches!(status, 200 | 204) || acknowledged { Ok(()) } else { Err(CloudError::Http(status)) }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedProfile {
    pub id: Uuid,
    pub updated_time: Option<i64>,
}

impl Cloud {
    /// Creates a preset by its deterministic ID. A matching duplicate in the
    /// same account is treated as an earlier successful create.
    pub fn create_profile(
        &self,
        token: &str,
        account: &str,
        name: &str,
        values: &std::collections::BTreeMap<String, String>,
    ) -> Result<CreatedProfile, CloudError> {
        let id = profile_id(name, account).ok_or(CloudError::InvalidResponse)?;
        let mut content = json!({"name":name,"type":"print"});
        for (key, value) in values.iter().filter(|(key, _)| key.as_str() != "updated_time") {
            content[key] = json!(value);
        }
        let updated_time = match self.push(token, &id.to_string(), name, &content, "", false)? {
            Push::Updated(time) => Some(time),
            Push::Conflict { code: -2, server: Some(server), .. } if server.id == id.to_string() => {
                Some(server.updated_time).filter(|time| *time != 0)
            }
            Push::Conflict { .. } => return Err(CloudError::Http(409)),
        };
        Ok(CreatedProfile { id, updated_time })
    }
}
