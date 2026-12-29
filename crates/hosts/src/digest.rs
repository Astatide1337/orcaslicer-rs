//! HTTP Digest client authentication for printers that issue a Digest challenge.

use std::{
    collections::BTreeMap,
    io::{self, Read},
};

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
            Some(value) => Ok(self.authorize(request, value, |hash| hash.entity(io::empty()))?.call()),
            None => Ok(initial),
        }
    }

    pub(crate) fn probe(
        &self,
        request: ureq::Request,
        entity: impl FnOnce(Algorithm) -> Result<String>,
    ) -> Result<ureq::Request> {
        let initial = request.clone().send_bytes(b"");
        match challenge(&initial) {
            Some(value) => self.authorize(request, value, entity),
            None => {
                http::response(initial)?;
                Ok(request)
            }
        }
    }

    fn authorize(
        &self,
        request: ureq::Request,
        value: &str,
        entity: impl FnOnce(Algorithm) -> Result<String>,
    ) -> Result<ureq::Request> {
        let fields = parameters(value).ok_or_else(|| http::error("Invalid HTTP Digest challenge"))?;
        let get = |key| fields.get(key).map(String::as_str);
        let realm = get("realm").ok_or_else(|| http::error("Missing HTTP Digest realm"))?;
        let nonce = get("nonce").ok_or_else(|| http::error("Missing HTTP Digest nonce"))?;
        let algorithm = get("algorithm").unwrap_or("MD5");
        let hash = match algorithm.to_ascii_lowercase().as_str() {
            "md5" | "md5-sess" => Algorithm::Md5,
            "sha-256" | "sha-256-sess" => Algorithm::Sha256,
            _ => return Err(http::error("Unsupported HTTP Digest algorithm")),
        };
        let qop = match get("qop") {
            Some(options) => {
                let mut options = options.split(',').map(str::trim);
                if options.clone().any(|option| option.eq_ignore_ascii_case("auth")) {
                    Some("auth")
                } else if options.any(|option| option.eq_ignore_ascii_case("auth-int")) {
                    Some("auth-int")
                } else {
                    return Err(http::error("Unsupported HTTP Digest quality of protection"));
                }
            }
            None => None,
        };
        let mut random = [0; 16];
        getrandom::fill(&mut random).map_err(|_| http::error("Could not generate HTTP Digest nonce"))?;
        let cnonce = encode_nonce(&random);
        let url = url::Url::parse(request.url()).map_err(|e| http::error(e.to_string()))?;
        let target = &url[url::Position::BeforePath..url::Position::AfterQuery];
        let mut a1 = hash.text(format!("{}:{realm}:{}", self.username, self.password));
        let session = algorithm.to_ascii_lowercase().ends_with("-sess");
        if session {
            a1 = hash.text(format!("{a1}:{nonce}:{cnonce}"));
        }
        let a2 = if qop == Some("auth-int") {
            hash.text(format!("{}:{target}:{}", request.method(), entity(hash)?))
        } else {
            hash.text(format!("{}:{target}", request.method()))
        };
        let response = if let Some(qop) = qop {
            hash.text(format!("{a1}:{nonce}:00000001:{cnonce}:{qop}:{a2}"))
        } else {
            hash.text(format!("{a1}:{nonce}:{a2}"))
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
        if let Some(qop) = qop {
            authorization.push_str(&format!(", qop={qop}, nc=00000001, cnonce=\"{cnonce}\""));
        } else if session {
            authorization.push_str(&format!(", cnonce=\"{cnonce}\""));
        }
        if get("algorithm").is_some() {
            authorization.push_str(&format!(", algorithm={algorithm}"));
        }
        Ok(request.set("Authorization", &authorization))
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Algorithm {
    Md5,
    Sha256,
}

impl Algorithm {
    fn text(self, value: String) -> String {
        match self {
            Self::Md5 => format!("{:x}", md5::compute(value)),
            Self::Sha256 => Sha256::digest(value).iter().map(|byte| format!("{byte:02x}")).collect(),
        }
    }

    pub(crate) fn entity(self, mut bytes: impl Read) -> Result<String> {
        let failure = |e: io::Error| http::error(format!("Could not hash upload for HTTP Digest: {e}"));
        match self {
            Self::Md5 => {
                let mut hash = md5::Context::new();
                io::copy(&mut bytes, &mut hash).map_err(failure)?;
                Ok(format!("{:x}", hash.finalize()))
            }
            Self::Sha256 => {
                let mut hash = Sha256::new();
                let mut block = [0; 8192];
                loop {
                    let count = bytes.read(&mut block).map_err(failure)?;
                    if count == 0 {
                        break;
                    }
                    hash.update(&block[..count]);
                }
                Ok(hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
            }
        }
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
            |hash| hash.entity(io::empty()),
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
