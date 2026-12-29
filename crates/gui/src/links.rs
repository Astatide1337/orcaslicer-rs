//! Downloader.cpp, DownloaderFileGet.cpp and GUI_App.cpp check_new_version_sf.
use super::*;
use orca_cloud::ReleaseQuery;
use percent_encoding::percent_decode_str;
use std::{
    io::{Read, Write},
    sync::mpsc,
    time::Duration,
};
use url::Url;

pub fn is_link(text: &str) -> bool {
    text.split_once("://").is_some_and(|(scheme, _)| {
        matches!(
            scheme.to_ascii_lowercase().as_str(),
            "orcaslicer" | "prusaslicer" | "bambustudio" | "cura" | "bambustudioopen"
        )
    })
}
fn target(text: &str) -> Option<Url> {
    let (scheme, rest) = text.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let data = if scheme == "bambustudioopen" {
        rest
    } else {
        let prefix = rest.split_once('=')?.0;
        if !matches!(prefix.to_ascii_lowercase().as_str(), "open?file" | "open/?file") {
            return None;
        }
        &rest[prefix.len() + 1..]
    };
    let decoded = percent_decode_str(data).decode_utf8().ok()?;
    let url = Url::parse(&decoded).ok()?;
    if !url.username().is_empty() || url.password().is_some() || url.scheme() != "https" {
        return None;
    }
    let host = url.domain()?;
    let domains: &[&str] = match scheme.as_str() {
        "prusaslicer" => &["printables.com"],
        "bambustudio" | "bambustudioopen" => &["makerworld.com"],
        "cura" => &["thingiverse.com"],
        "orcaslicer" => &["printables.com", "makerworld.com", "thingiverse.com"],
        _ => return None,
    };
    domains.iter().any(|d| host == *d || host.strip_suffix(d).is_some_and(|p| p.ends_with('.'))).then_some(url)
}
fn get(url: &Url) -> orca_presets::Result<ureq::Response> {
    let response =
        ureq::AgentBuilder::new().redirects(0).timeout(Duration::from_secs(30)).build().get(url.as_str()).call()?;
    if response.status() != 200 {
        return Err(format!("HTTP {}", response.status()).into());
    }
    Ok(response)
}
fn update(endpoint: &str, stable: bool, iid: &str) -> orca_presets::Result<String> {
    let url = Url::parse(endpoint)?;
    if !(url.scheme() == "http" && url.host_str() == Some("127.0.0.1")
        || url.scheme() == "https" && url.domain() == Some("check-version.orcaslicer.com"))
    {
        return Err("Invalid update URL".into());
    }
    let os = match std::env::consts::OS {
        "windows" => "win",
        "macos" => "macos",
        "linux" => "linux",
        _ => "unknown",
    };
    let architecture = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86" => "i386",
        "x86_64" => "x86_64",
        _ => "unknown",
    };
    let query = ReleaseQuery { installation: iid, version: env!("CARGO_PKG_VERSION"), os, architecture, os_info: "" };
    Ok(match orca_cloud::check_release(url.as_str(), query, stable, None)? {
        Some(offer) => format!("Update available\n{}", offer.version),
        None => "OrcaSlicer is up to date".into(),
    })
}
fn download(url: Url, dir: PathBuf) -> orca_presets::Result<PathBuf> {
    let name = url.path_segments().and_then(|mut s| s.next_back()).ok_or("Missing model name")?;
    if ![".3mf", ".stl", ".obj"].iter().any(|ext| name.to_ascii_lowercase().ends_with(ext))
        || name.contains([':', '/', '\\'])
    {
        return Err("Unsupported model file".into());
    }
    std::fs::create_dir_all(&dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(&dir)?;
    let limit = 1024 * 1024 * 1024;
    if std::io::copy(&mut get(&url)?.into_reader().take(limit + 1), &mut tmp)? > limit {
        return Err("Download too large".into());
    }
    tmp.flush()?;
    let path = dir.join(name);
    tmp.persist_noclobber(&path)?;
    Ok(path)
}
pub enum Response {
    File(PathBuf),
    Message(String),
}
#[derive(Default)]
pub struct Requests {
    pending: Vec<mpsc::Receiver<Response>>,
    confirm: Option<Url>,
}
impl Requests {
    fn start(&mut self, work: impl FnOnce() -> orca_presets::Result<Response> + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        self.pending.push(rx);
        std::thread::spawn(move || {
            let _ = tx.send(work().unwrap_or_else(|e| Response::Message(e.to_string())));
        });
    }
    pub fn open(&mut self, text: &str) -> Result<(), String> {
        self.confirm = Some(target(text).ok_or("Could not start download due to malformed URL")?);
        Ok(())
    }
}
impl App {
    pub fn update_check(&mut self) {
        let value = self.desktop.text("version_check_url");
        let endpoint = if value.is_empty() { "https://check-version.orcaslicer.com/latest" } else { value }.to_owned();
        let stable = self.desktop.flag("check_stable_update_only");
        let iid = ["updater_iid", "iid"]
            .into_iter()
            .map(|key| self.desktop.text(key))
            .find(|id| !id.is_empty())
            .unwrap_or_default()
            .to_owned();
        self.requests.start(move || update(&endpoint, stable, &iid).map(Response::Message));
    }
    pub fn poll_requests(&mut self, ctx: &Context) {
        if let Some(url) = self.requests.confirm.clone() {
            Window::new(self.tr("Download")).collapsible(false).show(ctx, |ui| {
                ui.label(url.as_str());
                if ui.button(self.tr("Download")).clicked() {
                    let dir = self.desktop.text("download_path");
                    let folder = if dir.is_empty() {
                        self.desktop.path.as_deref().and_then(Path::parent).unwrap_or(&self.root).join("downloads")
                    } else {
                        dir.into()
                    };
                    self.requests.start(move || download(url, folder).map(Response::File));
                    self.requests.confirm = None;
                }
                if ui.button(self.tr("Cancel")).clicked() {
                    self.requests.confirm = None
                }
            });
        }
        if !self.requests.pending.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(150));
        }
        for rx in std::mem::take(&mut self.requests.pending) {
            match rx.try_recv() {
                Ok(Response::File(path)) => self.load(&path),
                Ok(Response::Message(s)) => self.message = s,
                Err(mpsc::TryRecvError::Empty) => self.requests.pending.push(rx),
                Err(e) => self.message = e.to_string(),
            }
        }
    }
}

#[test]
fn loopback_versions_and_host_boundaries() {
    use std::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/latest", listener.local_addr().unwrap());
    let serve = std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = [0; 1024];
            assert!(sock.read(&mut buf).unwrap() > 0);
            let json = r#"[{"tag_name":"v2.5.6"},{"tag_name":"v2.6.0-beta","prerelease":true}]"#;
            write!(sock, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}", json.len())
                .unwrap();
        }
    });
    assert!(update(&url, true, "").unwrap().ends_with("2.5.6"));
    assert!(update(&url, false, "").unwrap().ends_with("2.6.0-beta"));
    serve.join().unwrap();
    assert!(target("PrusaSlicer://open/?file=https%3A%2F%2Ffiles.printables.com%2Fx.3mf").is_some());
    for host in ["evilprintables.com", "printables.com.evil.org", "printables.com@evil.org"] {
        assert!(target(&format!("prusaslicer://open?file=https://{host}/x.stl")).is_none())
    }
}
