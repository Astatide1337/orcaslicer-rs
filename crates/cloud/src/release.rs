//! Application version checks from GUI_App::check_new_version_sf.

use std::{cmp::Ordering, io::Read, time::Duration};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::hmac;
use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default)]
pub struct ReleaseQuery<'a> {
    pub installation: &'a str,
    pub version: &'a str,
    pub os: &'a str,
    pub architecture: &'a str,
    pub os_info: &'a str,
}

impl ReleaseQuery<'_> {
    pub fn encode(self) -> String {
        [
            ("arch", self.architecture),
            ("iid", self.installation),
            ("os", self.os),
            ("os_info", self.os_info),
            ("v", self.version),
        ]
        .into_iter()
        .filter(|(_, value)| !value.is_empty())
        .map(|(key, value)| format!("{key}={}", encode_component(value)))
        .collect::<Vec<_>>()
        .join("&")
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ReleaseOffer {
    pub version: String,
    pub url: String,
    pub description: String,
}

pub fn check_release(
    endpoint: &str,
    query: ReleaseQuery<'_>,
    stable: bool,
    signature: Option<(&[u8], u128)>,
) -> orca_presets::Result<Option<ReleaseOffer>> {
    let mut url = super::updater::update_url(endpoint)?;
    url.set_fragment(None);
    let canonical = query.encode();
    if !canonical.is_empty() {
        let combined = url.query().filter(|existing| !existing.is_empty()).map_or_else(
            || canonical.clone(),
            |existing| format!("{existing}{}{canonical}", if existing.ends_with('&') { "" } else { "&" }),
        );
        url.set_query(Some(&combined));
    }
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .try_proxy_from_env(false)
        .timeout_connect(Duration::from_secs(5))
        .timeout(Duration::from_secs(10))
        .build();
    let mut request = agent.get(url.as_str()).set("accept", "application/vnd.github.v3+json");
    if let Some((key, timestamp)) = signature.filter(|(key, _)| !key.is_empty() && !canonical.is_empty()) {
        let hmac_key = hmac::Key::new(hmac::HMAC_SHA256, key);
        let message = format!("GET\n{}\n{canonical}\n{timestamp}", url.path());
        let tag = URL_SAFE_NO_PAD.encode(hmac::sign(&hmac_key, message.as_bytes()).as_ref());
        request = request.set("X-Orca-Ts", &timestamp.to_string()).set("X-Orca-Sig", &format!("v1:{tag}"));
    }
    let response = request.call().map_err(|_| "Application version check failed")?;
    if response.status() != 200 {
        return Ok(None);
    }
    let mut body = String::new();
    response.into_reader().take(2 * 1024 * 1024).read_to_string(&mut body)?;
    if body.trim().is_empty() {
        return Ok(None);
    }
    let releases = serde_json::from_str(&body)?;
    Ok(select_release(&releases, query.version, stable))
}

pub fn select_release(releases: &Value, current: &str, stable: bool) -> Option<ReleaseOffer> {
    let mut release = None;
    let mut pre = None;
    let mut consider = |node: &Value| {
        let Some(tag) = node.get("tag_name").and_then(text) else { return };
        let Some(version) = ReleaseVersion::parse(tag.strip_prefix('v').unwrap_or(&tag)) else { return };
        let slot = if matches!(node["prerelease"].to_string().trim_matches('"'), "true" | "1") {
            &mut pre
        } else {
            &mut release
        };
        if slot.as_ref().is_none_or(|(best, _): &(ReleaseVersion, _)| version.precedence(best).is_gt()) {
            let url = node.get("html_url").and_then(text).unwrap_or_default();
            let description = node.get("body").and_then(text).unwrap_or_default();
            *slot = Some((version, (url, description)));
        }
    };
    match releases {
        Value::Object(entries) if !entries.contains_key("tag_name") => entries.values().for_each(&mut consider),
        Value::Array(entries) => entries.iter().for_each(&mut consider),
        value => consider(value),
    }
    let prefer_release = stable
        || release.as_ref().is_some_and(|(best, _)| pre.as_ref().is_none_or(|(v, _)| v.precedence(best).is_lt()));
    let chosen = if prefer_release { release } else { pre }?;
    let (version, (url, description)) = chosen;
    if ReleaseVersion::parse(current).is_some_and(|current| version.precedence(&current).is_le()) {
        return None;
    }
    Some(ReleaseOffer { version: version.display(), url, description })
}

fn encode_component(value: &str) -> String {
    let mut encoded = String::new();
    use std::fmt::Write as _;
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~!*()'".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Object(_) | Value::Array(_) => Some(String::new()),
        _ => Some(value.to_string()),
    }
}

struct ReleaseVersion {
    number: [i32; 3],
    pre: Option<String>,
    build: Option<String>,
}

impl ReleaseVersion {
    fn parse(value: &str) -> Option<Self> {
        if value.len() > 255 {
            return None;
        }
        let (value, build) = suffix(value, '+')?;
        let (value, pre) = suffix(value, '-')?;
        let fields: Vec<_> = value.split('.').collect();
        if !(2..=4).contains(&fields.len()) {
            return None;
        }
        let mut numbers = [0i32; 4];
        for (num, field) in numbers.iter_mut().zip(&fields) {
            if field.is_empty() || !field.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            *num = field.parse().ok()?;
        }
        let [major, minor, mut patch, fourth] = numbers;
        if fields.len() == 4 {
            patch = patch.checked_mul(100)?.checked_add(fourth)?;
        }
        let number = [major, minor, patch];
        if pre.is_none() && (number == [0; 3] || number == [i32::MAX; 3]) {
            return None;
        }
        Some(Self { number, pre: pre.map(str::to_owned), build: build.map(str::to_owned) })
    }

    fn precedence(&self, other: &Self) -> Ordering {
        self.number.cmp(&other.number).then_with(|| match (self.pre.as_deref(), other.pre.as_deref()) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(a), Some(b)) => {
                (a == "dev").cmp(&(b == "dev")).then_with(|| match (a.parse::<u64>(), b.parse::<u64>()) {
                    (Ok(a), Ok(b)) => a.cmp(&b),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    _ => a.cmp(b),
                })
            }
        })
    }

    fn display(&self) -> String {
        let [major, minor, patch] = self.number;
        let pre = self.pre.as_ref().map_or_else(String::new, |s| format!("-{s}"));
        let build = self.build.as_ref().map_or_else(String::new, |s| format!("+{s}"));
        format!("{major}.{minor}.{patch}{pre}{build}")
    }
}

fn suffix(value: &str, delimiter: char) -> Option<(&str, Option<&str>)> {
    match value.split_once(delimiter) {
        Some((value, part)) if !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric()) => {
            Some((value, Some(part)))
        }
        Some(_) => None,
        None => Some((value, None)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/libslic3r/test_semver.cpp
    #[test]
    fn a_dev_build_ranks_above_its_prereleases_and_below_its_release() {
        let v = |s| ReleaseVersion::parse(s).unwrap();
        for (lower, higher) in [
            ("2.5.0-alpha", "2.5.0-dev"),
            ("2.5.0-beta", "2.5.0-dev"),
            ("2.5.0-rc", "2.5.0-dev"),
            ("2.5.0-alpha", "2.5.0-beta"),
            ("2.5.0-dev", "2.5.0"),
            ("2.4.2", "2.5.0-dev"),
            ("2.5.0", "2.6.0-dev"),
        ] {
            assert_eq!(v(lower).precedence(&v(higher)), Ordering::Less, "{lower} < {higher}");
            assert_eq!(v(higher).precedence(&v(lower)), Ordering::Greater);
        }
        assert_eq!(v("2.5.0-dev").precedence(&v("2.5.0-dev")), Ordering::Equal);
    }
}
