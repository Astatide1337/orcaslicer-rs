//! HTTP Digest client authentication for printers that issue a Digest challenge.

use std::collections::BTreeMap;

use sha2::{Digest, Sha256};

use crate::{Result, http};

#[derive(Clone)]
pub struct DigestCredentials {
    pub username: String,
    pub password: String,
}

impl DigestCredentials {
    pub(crate) fn call(&self, request: ureq::Request) -> Result<std::result::Result<ureq::Response, ureq::Error>> {
        let initial = request.clone().call();
        match challenge(&initial) {
            Some(value) => Ok(self.authorize(request, value)?.call()),
            None => Ok(initial),
        }
    }

    pub(crate) fn probe(&self, request: ureq::Request) -> Result<ureq::Request> {
        let initial = request.clone().send_bytes(b"");
        match challenge(&initial) {
            Some(value) => self.authorize(request, value),
            None => {
                http::response(initial)?;
                Ok(request)
            }
        }
    }

    fn authorize(&self, request: ureq::Request, value: &str) -> Result<ureq::Request> {
        let fields = parameters(value).ok_or_else(|| http::error("Invalid HTTP Digest challenge"))?;
        let get = |key| fields.get(key).map(String::as_str);
        let realm = get("realm").ok_or_else(|| http::error("Missing HTTP Digest realm"))?;
        let nonce = get("nonce").ok_or_else(|| http::error("Missing HTTP Digest nonce"))?;
        let algorithm = get("algorithm").unwrap_or("MD5");
        let use_sha = match algorithm.to_ascii_lowercase().as_str() {
            "md5" | "md5-sess" => false,
            "sha-256" | "sha-256-sess" => true,
            _ => return Err(http::error("Unsupported HTTP Digest algorithm")),
        };
        if get("qop").is_some_and(|qop| !qop.split(',').any(|option| option.trim() == "auth")) {
            return Err(http::error("Unsupported HTTP Digest quality of protection"));
        }
        let mut random = [0; 16];
        getrandom::fill(&mut random).map_err(|_| http::error("Could not generate HTTP Digest nonce"))?;
        let cnonce = encode_nonce(&random);
        let url = url::Url::parse(request.url()).map_err(|e| http::error(e.to_string()))?;
        let target = &url[url::Position::BeforePath..url::Position::AfterQuery];
        let hash = |value: String| {
            if use_sha {
                Sha256::digest(value).iter().map(|b| format!("{b:02x}")).collect()
            } else {
                format!("{:x}", md5::compute(value))
            }
        };
        let mut a1 = hash(format!("{}:{realm}:{}", self.username, self.password));
        let session = algorithm.to_ascii_lowercase().ends_with("-sess");
        if session {
            a1 = hash(format!("{a1}:{nonce}:{cnonce}"));
        }
        let a2 = hash(format!("{}:{target}", request.method()));
        let uses_qop = get("qop").is_some();
        let response = if uses_qop {
            hash(format!("{a1}:{nonce}:00000001:{cnonce}:auth:{a2}"))
        } else {
            hash(format!("{a1}:{nonce}:{a2}"))
        };
        let quoted = |value: &str| format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""));
        let mut authorization = format!(
            "Digest username={}, realm={}, nonce={}, uri={}, response=\"{response}\"",
            quoted(&self.username),
            quoted(realm),
            quoted(nonce),
            quoted(target),
        );
        if let Some(opaque) = get("opaque") {
            authorization.push_str(&format!(", opaque={}", quoted(opaque)));
        }
        if uses_qop {
            authorization.push_str(&format!(", qop=auth, nc=00000001, cnonce=\"{cnonce}\""));
        } else if session {
            authorization.push_str(&format!(", cnonce=\"{cnonce}\""));
        }
        if get("algorithm").is_some() {
            authorization.push_str(&format!(", algorithm={algorithm}"));
        }
        Ok(request.set("Authorization", &authorization))
    }
}

fn encode_nonce(bytes: &[u8]) -> String {
    use base64::{Engine, engine::general_purpose::STANDARD};
    STANDARD.encode(bytes)
}

fn challenge(result: &std::result::Result<ureq::Response, ureq::Error>) -> Option<&str> {
    let Err(ureq::Error::Status(401, reply)) = result else { return None };
    reply.all("WWW-Authenticate").into_iter().find_map(|value| {
        let (scheme, fields) = value.split_once(' ')?;
        scheme.eq_ignore_ascii_case("Digest").then_some(fields)
    })
}

fn parameters(mut value: &str) -> Option<BTreeMap<String, String>> {
    let mut fields = BTreeMap::new();
    while !value.trim().is_empty() {
        let (key, rest) = value.trim().split_once('=')?;
        let rest = rest.trim_start();
        let (decoded, tail) = if let Some(quoted) = rest.strip_prefix('"') {
            let mut decoded = String::new();
            let mut escaped = false;
            let mut end = None;
            for (index, ch) in quoted.char_indices() {
                match ch {
                    _ if escaped => {
                        decoded.push(ch);
                        escaped = false;
                    }
                    '\\' => escaped = true,
                    '"' => {
                        end = Some(index + 1);
                        break;
                    }
                    _ => decoded.push(ch),
                }
            }
            (decoded, &quoted[end?..])
        } else {
            let end = rest.find(',').unwrap_or(rest.len());
            (rest[..end].trim().to_owned(), &rest[end..])
        };
        fields.insert(key.trim().to_ascii_lowercase(), decoded);
        let tail = tail.trim_start();
        if tail.is_empty() {
            break;
        }
        value = tail.strip_prefix(',')?;
    }
    Some(fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authenticates_an_rfc_digest_challenge() {
        let request = ureq::get("http://127.0.0.1/dir/index.html");
        let credential = DigestCredentials { username: "Mufasa".into(), password: "Circle Of Life".into() };
        let auth = credential.authorize(request,
            r#"realm="testrealm@host.com", qop="auth,auth-int", nonce="dcd98b7102dd2f0e8b11d0f600bfb0c093", opaque="5ccc069c403ebaf9f0171e9517f40e41""#,
        ).unwrap();
        let fields = parameters(auth.header("Authorization").unwrap().strip_prefix("Digest ").unwrap()).unwrap();
        assert_eq!(fields["uri"], "/dir/index.html");
        assert_eq!(fields["qop"], "auth");
        assert_eq!(fields["nc"], "00000001");
        let data = format!(
            "939e7578ed9e3c518a452acee763bce9:{nonce}:00000001:{cnonce}:auth:39aff3a2bab6126f332b942af96d3366",
            nonce = fields["nonce"],
            cnonce = fields["cnonce"]
        );
        assert_eq!(fields["response"], format!("{:x}", md5::compute(data)));
    }
}
