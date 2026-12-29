//! Headless print hosts from upstream `slic3r/Utils/PrintHost.hpp`.

pub mod bonjour;
mod console;
mod duet;
mod esp3d;
mod flashair;
mod http;
mod mks;
mod moonraker;
mod obico;
mod octoprint;
mod prusa;
mod queue;
mod repetier;
#[cfg(target_os = "linux")]
pub mod serial;
mod settings;

use std::{collections::BTreeMap, fmt, path::PathBuf, time::Duration};

pub use console::{ConsoleMessage, TcpConsole};
pub use duet::Duet;
pub use esp3d::Esp3d;
pub use flashair::FlashAir;
pub use mks::Mks;
pub use moonraker::Moonraker;
pub use obico::Obico;
pub use octoprint::{AstroBox, OctoPrint};
pub use prusa::{PrusaHost, PrusaService};
pub use queue::{Job, JobEvent, JobQueue};
pub use repetier::Repetier;
pub use settings::{from_config, web_ui_url};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PostUploadAction {
    #[default]
    None,
    StartPrint,
    StartSimulation,
    QueuePrint,
}

#[derive(Clone, Default)]
pub struct Upload {
    /// The caller retains ownership of the source file.
    pub source: PathBuf,
    pub destination: String,
    pub group: String,
    pub storage: String,
    pub action: PostUploadAction,
    pub extended: BTreeMap<String, String>,
}

impl Upload {
    fn filename_and_path(&self) -> (&str, &str) {
        self.destination.rsplit_once('/').map_or((self.destination.as_str(), ""), |(path, name)| (name, path))
    }

    fn plate_index(&self) -> Option<&str> {
        self.extended.get("plateindex").map(String::as_str).filter(|s| !s.is_empty())
    }
}

#[derive(Clone, Default)]
pub struct Connection {
    pub host: String,
    pub api_key: String,
    pub ca_file: Option<PathBuf>,
    /// Optional total transfer deadline. Upstream has a connect deadline only by default.
    pub timeout: Option<Duration>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostError {
    Message(String),
    Rejected,
    Cancelled,
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Message(message) => f.write_str(message),
            Self::Rejected => f.write_str("The print host did not complete the operation."),
            Self::Cancelled => f.write_str("Upload canceled"),
        }
    }
}

impl std::error::Error for HostError {}

type Result<T> = std::result::Result<T, HostError>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub uploaded: u64,
    pub total: u64,
}

pub trait UploadObserver {
    /// Return true to cancel.
    fn progress(&mut self, _progress: Progress) -> bool {
        false
    }

    fn info(&mut self, _tag: &str, _message: &str) {}
}

impl UploadObserver for () {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Storage {
    pub path: String,
    pub name: String,
}

pub trait PrintHost: Send + Sync {
    fn name(&self) -> &'static str;
    fn host(&self) -> &str;
    fn test(&self) -> Result<()>;
    fn upload(&self, upload: &Upload, observer: &mut dyn UploadObserver) -> Result<()>;
    fn post_upload_actions(&self) -> &'static [PostUploadAction];
    fn test_ok_message(&self) -> String {
        format!("Connection to {} is working correctly.", self.name())
    }
    fn test_failed_message(&self, error: &HostError) -> String {
        format!("Could not connect to {}: {error}", self.name())
    }
    fn storages(&self) -> Result<Vec<Storage>> {
        Ok(Vec::new())
    }
    fn groups(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    fn printers(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
}

const START_PRINT: &[PostUploadAction] = &[PostUploadAction::StartPrint];
