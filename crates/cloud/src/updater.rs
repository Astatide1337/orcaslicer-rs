//! Per-vendor check and staged installation from slic3r/Utils/PresetUpdater.cpp.

use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use orca_config::SubstitutionContext;
use orca_presets::PresetBundle;
use ring::digest;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct VendorOffer {
    pub vendor_version: String,
    pub download_url: String,
    #[serde(default)]
    pub changelog: String,
    pub sha256: Option<String>,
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
        let reader = response.into_reader().take(1_048_576);
        let value: serde_json::Value = serde_json::from_reader(reader)?;
        if value.get("vendor_version").is_none() || value.get("download_url").is_none() {
            return Ok(None);
        }
        let offered: VendorOffer = serde_json::from_value(value)?;
        let newer = version_key(&offered.vendor_version)? > version_key(installed)?;
        Ok((newer && !offered.download_url.is_empty()).then_some(offered))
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
        validate_vendor(vendor)?;
        let url = update_url(&offer.download_url)?;
        let checksum = offer.sha256.as_deref().ok_or("Missing vendor update checksum")?;
        if checksum.len() != 64 || !checksum.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("Invalid vendor update checksum".into());
        }
        fs::create_dir_all(root)?;
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join(".orca-vendor-update.lock"))?;
        lock.lock()?;
        let stage = tempfile::tempdir_in(root)?;
        let mut package = tempfile::tempfile_in(stage.path())?;
        self.download(&url, checksum, &mut package)?;
        let mut archive = zip::ZipArchive::new(package)?;
        let data = stage.path().join("data");
        fs::create_dir(&data)?;
        let index = format!("{vendor}.json");
        let opc = format!("{vendor}.opc");
        let mut expanded = 0u64;
        for i in 0..archive.len() {
            let entry = archive.by_index(i)?;
            let Some(entry_path) = entry.enclosed_name() else { return Err("Unsafe vendor archive path".into()) };
            if entry.unix_mode().is_some_and(|mode| mode & 0o170000 == 0o120000)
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
        let mut replacement = vec![index.as_str(), vendor];
        let version = if data.join(&opc).is_file() {
            replacement = vec![opc.as_str()];
            orca_presets::validate_vendor_cache(&data.join(&opc), vendor)?
        } else {
            if fs::read_dir(data.join(vendor))?.next().transpose()?.is_none() {
                return Err("Missing vendor preset files".into());
            }
            let bundle = PresetBundle::load_source_vendor(&data, vendor, false, ctx)?;
            bundle.vendors.get(vendor).ok_or("Invalid vendor manifest")?.version.clone()
        };
        if version_key(&version)? != version_key(&offer.vendor_version)? {
            return Err("Vendor download version does not match the offer".into());
        }
        if let Some(installed) = active_version(root, vendor, ctx)?
            && version_key(&version)? <= version_key(&installed)?
        {
            return Err("Vendor update is no longer newer".into());
        }
        replace_vendor(root, &data, [&index, &opc, vendor], &replacement)
    }

    fn download(&self, url: &url::Url, checksum: &str, file: &mut fs::File) -> orca_presets::Result<()> {
        const LIMIT: u64 = 128 * 1024 * 1024;
        let response = self.agent.get(url.as_str()).call().map_err(|_| "Vendor archive download failed")?;
        if response.status() != 200 {
            return Err("Unexpected vendor archive HTTP status".into());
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
        if input.limit() == 0 || !actual.eq_ignore_ascii_case(checksum) {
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

fn version_key(version: &str) -> orca_presets::Result<[u32; 4]> {
    let Some(version) = orca_presets::profile_version(version) else { return Err("Invalid vendor version".into()) };
    let mut result = [0; 4];
    for (part, parsed) in result.iter_mut().zip(version.split('.')) {
        *part = parsed.parse()?;
    }
    Ok(result)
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
