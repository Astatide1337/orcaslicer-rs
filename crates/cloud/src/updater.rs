//! Per-vendor check and staged installation from slic3r/Utils/PresetUpdater.cpp.

use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    time::Duration,
};

use orca_config::SubstitutionContext;
use orca_presets::PresetBundle;
use ring::digest;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct VendorOffer {
    #[serde(alias = "version")]
    pub vendor_version: String,
    pub download_url: String,
    #[serde(default)]
    pub changelog: String,
    pub sha256: Option<String>,
}

const OFFER_LIMIT: usize = 1_048_576;

pub struct StagedVendor {
    stage: tempfile::TempDir,
    vendor: String,
    version: String,
    pub description: String,
    pub forced: bool,
    opc: bool,
}

impl StagedVendor {
    pub fn install(self, root: &Path, ctx: &mut SubstitutionContext) -> orca_presets::Result<()> {
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join(".orca-vendor-update.lock"))?;
        lock.lock()?;
        if let Some(installed) = active_version(root, &self.vendor, ctx)?
            && version_key(&self.version)? <= version_key(&installed)?
        {
            return Err("Vendor update is no longer newer".into());
        }
        let index = format!("{}.json", self.vendor);
        let opc = format!("{}.opc", self.vendor);
        let json_paths = [index.as_str(), self.vendor.as_str()];
        let opc_paths = [opc.as_str()];
        let replacement = if self.opc { &opc_paths[..] } else { &json_paths[..] };
        replace_vendor(root, &self.stage.path().join("data"), [&index, &opc, &self.vendor], replacement)
    }
}

pub struct VendorUpdater {
    endpoint: url::Url,
    agent: ureq::Agent,
}

impl VendorUpdater {
    pub fn new(endpoint: &str) -> orca_presets::Result<Self> {
        Ok(Self {
            endpoint: update_url(endpoint)?,
            agent: ureq::AgentBuilder::new()
                .redirects(0)
                .try_proxy_from_env(false)
                .timeout_connect(Duration::from_secs(5))
                .timeout(Duration::from_secs(120))
                .build(),
        })
    }

    pub fn check(
        &self,
        vendor: &str,
        slicer_version: &str,
        installed: &str,
    ) -> orca_presets::Result<Option<VendorOffer>> {
        validate_vendor(vendor)?;
        let mut url = self.endpoint.clone();
        url.query_pairs_mut().append_pair("vendor", vendor).append_pair("orca_version", slicer_version);
        let response = self.agent.get(url.as_str()).call().map_err(|_| "Vendor update check failed")?;
        if response.status() != 200 {
            return Err("Unexpected vendor check HTTP status".into());
        }
        let mut body = Vec::new();
        response.into_reader().take(OFFER_LIMIT as u64 + 1).read_to_end(&mut body)?;
        if body.len() > OFFER_LIMIT {
            return Err("Vendor update offer exceeds size limit".into());
        }
        let value: serde_json::Value = serde_json::from_slice(&body)?;
        if value.get("vendor_version").is_none() || value.get("download_url").is_none() {
            return Ok(None);
        }
        let offered: VendorOffer = serde_json::from_value(value)?;
        let newer = version_key(&offered.vendor_version)? > version_key(installed)?;
        Ok((newer && !offered.download_url.is_empty()).then_some(offered))
    }

    /// `check_new_vendors`: asks which vendors there are besides the installed ones, given with their versions.
    pub fn check_new(
        &self,
        installed: &BTreeMap<String, String>,
        slicer_version: &str,
    ) -> orca_presets::Result<BTreeMap<String, VendorOffer>> {
        let mut url = self.endpoint.clone();
        url.path_segments_mut().map_err(|()| "Invalid vendor update URL")?.pop_if_empty().push("new");
        url.query_pairs_mut().append_pair("orcaslicer_version", slicer_version);
        let response = self
            .agent
            .post(url.as_str())
            .set("Content-Type", "application/json")
            .send_string(&serde_json::to_string(installed)?)
            .map_err(|_| "Vendor update check failed")?;
        if response.status() != 200 {
            return Err("Unexpected vendor check HTTP status".into());
        }
        let mut body = Vec::new();
        response.into_reader().take(OFFER_LIMIT as u64 + 1).read_to_end(&mut body)?;
        if body.len() > OFFER_LIMIT {
            return Err("Vendor update offer exceeds size limit".into());
        }
        let entries: BTreeMap<String, serde_json::Value> = serde_json::from_slice(&body)?;
        let offers = entries.into_iter().filter_map(|(vendor, entry)| {
            let offer: VendorOffer = serde_json::from_value(entry).ok()?;
            (validate_vendor(&vendor).is_ok() && !offer.download_url.is_empty()).then_some((vendor, offer))
        });
        Ok(offers.collect())
    }

    /// Validate and stage the full vendor download before touching active data.
    /// Files are renamed on the same filesystem. Failed commits restore the
    /// previous representation before returning.
    pub fn install(
        &self,
        root: &Path,
        vendor: &str,
        offer: &VendorOffer,
        ctx: &mut SubstitutionContext,
    ) -> orca_presets::Result<()> {
        self.stage(root, vendor, offer, ctx)?.install(root, ctx)
    }

    pub fn stage(
        &self,
        root: &Path,
        vendor: &str,
        offer: &VendorOffer,
        ctx: &mut SubstitutionContext,
    ) -> orca_presets::Result<StagedVendor> {
        validate_vendor(vendor)?;
        let url = update_url(&offer.download_url)?;
        // The public server gives no checksum, and the original does not ask for one.
        let checksum = offer.sha256.as_deref();
        if checksum.is_some_and(|sum| sum.len() != 64 || !sum.bytes().all(|byte| byte.is_ascii_hexdigit())) {
            return Err("Invalid vendor update checksum".into());
        }
        fs::create_dir_all(root)?;
        let stage = tempfile::tempdir_in(root)?;
        let mut package = tempfile::tempfile_in(stage.path())?;
        self.download(&url, checksum, &mut package)?;
        let mut archive = zip::ZipArchive::new(package)?;
        if archive.len() > 32_768 {
            return Err("Too many vendor archive entries".into());
        }
        let data = stage.path().join("data");
        fs::create_dir(&data)?;
        let index = format!("{vendor}.json");
        let opc = format!("{vendor}.opc");
        let mut expanded = 0u64;
        for i in 0..archive.len() {
            let entry = archive.by_index(i)?;
            let Some(entry_path) = entry.enclosed_name() else { return Err("Unsafe vendor archive path".into()) };
            if entry_path.components().any(|part| !matches!(part, Component::Normal(_)))
                || entry.name()?.contains(['\\', ':'])
                || entry_path.components().count() > 32
                || entry.unix_mode().is_some_and(|mode| mode & 0o170000 == 0o120000)
                || !(entry_path == Path::new(&index) || entry_path == Path::new(&opc) || entry_path.starts_with(vendor))
            {
                return Err("Unexpected entry in vendor archive".into());
            }
            let output = data.join(entry_path);
            if entry.is_dir() {
                fs::create_dir_all(output)?;
            } else {
                const EXPANSION_LIMIT: u64 = 512 * 1024 * 1024;
                fs::create_dir_all(output.parent().ok_or("Invalid vendor destination")?)?;
                let mut file = fs::OpenOptions::new().create_new(true).write(true).open(output)?;
                expanded += io::copy(&mut entry.take(EXPANSION_LIMIT - expanded + 1), &mut file)?;
                if expanded > EXPANSION_LIMIT {
                    return Err("Expanded vendor archive exceeds size limit".into());
                }
                file.sync_all()?;
            }
        }
        let is_opc = data.join(&opc).is_file();
        let (version, description, forced) = if is_opc {
            (orca_presets::validate_vendor_cache(&data.join(&opc), vendor)?, String::new(), false)
        } else {
            if fs::read_dir(data.join(vendor))?.next().transpose()?.is_none() {
                return Err("Missing vendor preset files".into());
            }
            let bytes = fs::read(data.join(&index))?;
            let manifest: serde_json::Value =
                serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))?;
            let bundle = PresetBundle::load_source_vendor(&data, vendor, false, ctx)?;
            let version = bundle.vendors.get(vendor).ok_or("Invalid vendor manifest")?.version.clone();
            (version, manifest["description"].as_str().unwrap_or_default().into(), manifest["force_update"] == "1")
        };
        if version_key(&version)? != version_key(&offer.vendor_version)? {
            return Err("Vendor download version does not match the offer".into());
        }
        Ok(StagedVendor { stage, vendor: vendor.into(), version, description, forced, opc: is_opc })
    }

    fn download(&self, url: &url::Url, checksum: Option<&str>, file: &mut fs::File) -> orca_presets::Result<()> {
        const LIMIT: u64 = 128 * 1024 * 1024;
        const REDIRECTS: usize = 8;
        let get = |url: &url::Url| self.agent.get(url.as_str()).call().map_err(|_| "Vendor archive download failed");
        let (mut url, mut response) = (url.clone(), get(url)?);
        // The packages are on GitHub, which sends every download on to another address.
        for _ in 0..REDIRECTS {
            let Some(next) = response.header("Location").filter(|_| (300..400).contains(&response.status())) else {
                break;
            };
            url = update_url(url.join(next)?.as_str())?;
            response = get(&url)?;
        }
        if response.status() != 200 {
            return Err("Unexpected vendor archive HTTP status".into());
        }
        let content_length = response.header("Content-Length").and_then(|value| value.parse::<u64>().ok());
        if content_length.is_some_and(|length| length > LIMIT) {
            return Err("Vendor archive exceeds size limit".into());
        }
        let mut input = response.into_reader().take(LIMIT + 1);
        let mut hash = digest::Context::new(&digest::SHA256);
        let mut buffer = [0u8; 16 * 1024];
        loop {
            let n = input.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            hash.update(&buffer[..n]);
            file.write_all(&buffer[..n])?;
        }
        let actual: String = hash.finish().as_ref().iter().map(|byte| format!("{byte:02x}")).collect();
        if input.limit() == 0
            || content_length.is_some_and(|length| length != LIMIT + 1 - input.limit())
            || checksum.is_some_and(|checksum| !actual.eq_ignore_ascii_case(checksum))
        {
            return Err("Vendor archive checksum or size mismatch".into());
        }
        file.sync_all()?;
        Ok(())
    }
}

fn replace_vendor(
    root: &Path,
    data: &Path,
    representations: [&str; 3],
    replacement: &[&str],
) -> orca_presets::Result<()> {
    if let [only] = replacement
        && representations.iter().filter(|name| *name != only).all(|name| {
            matches!(fs::symlink_metadata(root.join(name)), Err(error) if error.kind() == io::ErrorKind::NotFound)
        })
    {
        // A cache-only installation has a single live path. Replace it
        // directly so concurrent readers always see either complete cache.
        fs::rename(data.join(only), root.join(only))?;
        return Ok(());
    }
    let backup = tempfile::Builder::new().prefix(".orca-update-rollback-").tempdir_in(root)?;
    let mut moved = Vec::new();
    let mut installed = Vec::new();
    let outcome = (|| -> io::Result<()> {
        for name in representations {
            let path = root.join(name);
            if fs::symlink_metadata(&path).is_ok() {
                fs::rename(&path, backup.path().join(name))?;
                moved.push(name);
            }
        }
        for &name in replacement {
            fs::rename(data.join(name), root.join(name))?;
            installed.push(name);
        }
        Ok(())
    })();
    if let Err(error) = outcome {
        let restored =
            installed.into_iter().rev().try_for_each(|name| fs::rename(root.join(name), data.join(name))).and_then(
                |()| moved.into_iter().rev().try_for_each(|name| fs::rename(backup.path().join(name), root.join(name))),
            );
        if restored.is_err() {
            let saved = backup.keep();
            return Err(format!("Vendor install failed and rollback is in {}", saved.display()).into());
        }
        return Err(error.into());
    }
    Ok(())
}

fn active_version(root: &Path, vendor: &str, ctx: &mut SubstitutionContext) -> orca_presets::Result<Option<String>> {
    let opc: PathBuf = root.join(format!("{vendor}.opc"));
    if opc.is_file() {
        return orca_presets::validate_vendor_cache(&opc, vendor).map(Some);
    }
    if root.join(format!("{vendor}.json")).is_file() {
        let bundle = PresetBundle::load_source_vendor(root, vendor, false, ctx)?;
        return Ok(bundle.vendors.get(vendor).map(|profile| profile.version.clone()));
    }
    Ok(None)
}

pub(crate) fn update_url(endpoint: &str) -> orca_presets::Result<url::Url> {
    let url = url::Url::parse(endpoint)?;
    let loopback = matches!(url.host(), Some(url::Host::Ipv4(ip)) if ip.is_loopback());
    if url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || (url.scheme() != "https" && !(url.scheme() == "http" && loopback))
    {
        return Err("Invalid vendor update URL".into());
    }
    Ok(url)
}

fn version_key(version: &str) -> orca_presets::Result<[u32; 3]> {
    // The pinned semver parser packs the last two components into one patch.
    let normalized = orca_presets::profile_version(version).ok_or("Invalid vendor version")?;
    let mut parts = normalized.split('.').map(str::parse::<u32>);
    let major = parts.next().ok_or("Missing vendor major version")??;
    let minor = parts.next().ok_or("Missing vendor minor version")??;
    let prefix = parts.next().ok_or("Missing vendor patch version")??;
    let suffix = parts.next().ok_or("Missing vendor build version")??;
    let patch = prefix.checked_mul(100).and_then(|value| value.checked_add(suffix)).ok_or("Vendor patch overflow")?;
    Ok([major, minor, patch])
}

fn validate_vendor(vendor: &str) -> orca_presets::Result<()> {
    if vendor.is_empty()
        || vendor == "."
        || vendor == ".."
        || vendor.chars().any(|character| {
            character.is_control() || matches!(character, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
    {
        return Err("Invalid vendor identifier".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(status: &str, length: usize, body: Vec<u8>) -> (String, std::thread::JoinHandle<()>) {
        use std::{io::BufRead, net::TcpListener};
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let url = format!("http://{}/vendor", listener.local_addr().unwrap());
        let header = format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
        let server = std::thread::spawn(move || {
            let (mut peer, _) = listener.accept().unwrap();
            let mut request = String::new();
            let mut reader = io::BufReader::new(&mut peer);
            let mut sent = 0;
            loop {
                request.clear();
                reader.read_line(&mut request).unwrap();
                if let Some(value) = request.to_ascii_lowercase().strip_prefix("content-length:") {
                    sent = value.trim().parse().unwrap();
                }
                if request == "\r\n" || request.is_empty() {
                    break;
                }
            }
            reader.read_exact(&mut vec![0; sent]).unwrap();
            peer.write_all(header.as_bytes()).unwrap();
            peer.write_all(&body).unwrap();
        });
        (url, server)
    }

    #[test]
    fn vendor_order_uses_original_packed_patch() {
        assert_eq!(version_key("2.5.500").unwrap(), version_key("02.05.05.00").unwrap());
        assert!(version_key("2.5.3.105").unwrap() > version_key("2.5.4.01").unwrap());
        assert!(version_key("2.6.0.0").unwrap() > version_key("2.5.99.99").unwrap());
    }

    #[test]
    fn checks_version_and_handles_offline_and_unauthorized() {
        let body = br#"{"vendor_version":"02.05.501","download_url":"https://example.test/vendor.zip"}"#;
        let (url, server) = response("200 OK", body.len(), body.to_vec());
        let updater = VendorUpdater::new(&url).unwrap();
        assert!(updater.check("Demo", "2.5.5", "02.05.05.00").unwrap().is_some());
        server.join().unwrap();
        assert!(updater.check("Demo", "2.5.5", "02.05.05.00").is_err());
        let (url, server) = response("401 Unauthorized", 0, vec![]);
        assert!(VendorUpdater::new(&url).unwrap().check("Demo", "2.5.5", "02.05.05.00").is_err());
        server.join().unwrap();
    }

    #[test]
    fn asks_for_new_vendors_and_skips_incomplete_entries() -> orca_presets::Result<()> {
        let body = br#"{"New":{"version":"02.00.00.00","download_url":"https://example.test/n.zip"},
            "NoUrl":{"version":"02.00.00.00"},"..":{"version":"1.0.0.0","download_url":"https://example.test/x"}}"#;
        let (url, server) = response("200 OK", body.len(), body.to_vec());
        let installed = BTreeMap::from([("Old".into(), "01.00.00.00".into())]);
        let offers = VendorUpdater::new(&url)?.check_new(&installed, "2.5.5")?;
        server.join().unwrap();
        assert_eq!(offers.keys().collect::<Vec<_>>(), ["New"]);
        assert_eq!(offers["New"].vendor_version, "02.00.00.00");
        let (url, server) = response("500 Error", 0, vec![]);
        assert!(VendorUpdater::new(&url)?.check_new(&installed, "2.5.5").is_err());
        server.join().unwrap();
        Ok(())
    }

    #[test]
    fn checks_archive_before_replacing_vendor() -> orca_presets::Result<()> {
        fn bytes(second_file: &str) -> orca_presets::Result<Vec<u8>> {
            let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file("Demo.json", options)?;
            zip.write_all(br#"{"name":"Demo","version":"02.05.05.01","force_update":"1"}"#)?;
            zip.start_file(second_file, options)?;
            zip.write_all(b"asset")?;
            Ok(zip.finish()?.into_inner())
        }
        let root = tempfile::tempdir()?;
        let manifest = root.path().join("Demo.json");
        let old = br#"{"name":"Demo","version":"02.05.05.00"}"#;
        fs::write(&manifest, old)?;
        let mut ctx = SubstitutionContext::new(orca_config::SubstitutionRule::Disable);
        for (file, truncated, hash, expected) in [
            ("Demo/asset", true, "good", false),
            ("Demo/asset", true, "none", false),
            ("Demo/asset", false, "bad", false),
            ("Demo/../outside", false, "good", false),
            ("Demo/asset", false, "good", true),
        ] {
            let body = bytes(file)?;
            let mut sha256 =
                digest::digest(&digest::SHA256, &body).as_ref().iter().map(|b| format!("{b:02x}")).collect::<String>();
            if hash == "bad" {
                sha256 = "0".repeat(64);
            }
            let (url, server) = response("200 OK", body.len() + usize::from(truncated), body);
            let updater = VendorUpdater::new(&url)?;
            let offer = VendorOffer {
                vendor_version: "02.05.05.01".into(),
                download_url: url,
                changelog: String::new(),
                sha256: (hash != "none").then_some(sha256),
            };
            let staged = updater.stage(root.path(), "Demo", &offer, &mut ctx);
            server.join().unwrap();
            assert_eq!(fs::read(&manifest)?, old);
            assert_eq!(staged.is_ok(), expected, "{file} truncated={truncated} hash={hash}");
            if let Ok(staged) = staged {
                assert!(staged.forced);
                staged.install(root.path(), &mut ctx)?;
                assert_eq!(fs::read(root.path().join("Demo/asset"))?, b"asset");
                assert_ne!(fs::read(&manifest)?, old);
            }
        }
        assert!(!root.path().join("outside").exists());
        Ok(())
    }

    #[test]
    fn follows_a_redirect_and_needs_no_checksum() -> orca_presets::Result<()> {
        use std::net::TcpListener;
        let (target, server) = response("200 OK", 7, b"package".to_vec());
        let hops = TcpListener::bind(("127.0.0.1", 0))?;
        let first = url::Url::parse(&format!("http://{}/vendor", hops.local_addr()?))?;
        let redirect = std::thread::spawn(move || {
            for target in [target.as_str(), "http://example.test/vendor"] {
                let (mut peer, _) = hops.accept().unwrap();
                let mut request = [0; 4096];
                assert!(peer.read(&mut request).unwrap() > 0);
                write!(
                    peer,
                    "HTTP/1.1 302 Found\r\nLocation: {target}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .unwrap();
            }
        });
        let updater = VendorUpdater::new(first.as_str())?;
        let mut file = tempfile::NamedTempFile::new()?;
        updater.download(&first, None, file.as_file_mut())?;
        assert_eq!(fs::read(file.path())?, b"package");
        server.join().unwrap();
        // A redirect may not leave the encrypted connection.
        assert!(updater.download(&first, None, &mut tempfile::tempfile()?).is_err());
        redirect.join().unwrap();
        Ok(())
    }

    #[test]
    #[ignore = "asks the public update server"]
    fn installs_what_the_public_server_offers() -> orca_presets::Result<()> {
        let updater = VendorUpdater::new("https://check-version.orcaslicer.com/profile")?;
        let vendor = "OrcaFilamentLibrary";
        let offer = updater.check(vendor, "2.5.5", "02.00.00.00")?.ok_or("nothing offered")?;
        let root = tempfile::tempdir()?;
        let mut ctx = SubstitutionContext::new(orca_config::SubstitutionRule::Enable);
        updater.install(root.path(), vendor, &offer, &mut ctx)?;
        let installed = active_version(root.path(), vendor, &mut ctx)?.ok_or("nothing installed")?;
        assert_eq!(version_key(&installed)?, version_key(&offer.vendor_version)?);
        Ok(())
    }

    #[test]
    fn restores_previous_vendor_when_second_rename_fails() -> orca_presets::Result<()> {
        let root = tempfile::tempdir()?;
        let stage = tempfile::tempdir_in(root.path())?;
        fs::write(root.path().join("Demo.opc"), b"previous cache")?;
        // The second staged representation is absent, forcing a failure
        // after the first rename has already succeeded.
        fs::write(stage.path().join("Demo.json"), b"new manifest")?;
        assert!(
            replace_vendor(root.path(), stage.path(), ["Demo.json", "Demo.opc", "Demo"], &["Demo.json", "Demo"])
                .is_err()
        );
        assert_eq!(fs::read(root.path().join("Demo.opc"))?, b"previous cache");
        assert!(!root.path().join("Demo.json").exists());
        assert_eq!(fs::read(stage.path().join("Demo.json"))?, b"new manifest");
        Ok(())
    }
}
