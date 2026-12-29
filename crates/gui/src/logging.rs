//! GUI_App::init_app_config and utils.cpp set_log_path_and_level.
use chrono::Local;
use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

const LIMIT: u64 = 100 * 1024 * 1024;
pub struct Log {
    base: PathBuf,
    index: u32,
    file: File,
    bytes: u64,
}
fn level(value: &str) -> usize {
    ["fatal", "error", "warning", "info", "debug", "trace"].iter().position(|v| *v == value).unwrap_or(3)
}
impl Log {
    pub fn new(dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let base = dir.join(format!("{}{}.log", Local::now().format("debug_%a_%b_%d_%H_%M_%S_"), std::process::id()));
        Self::open(base, 0)
    }
    pub fn paths(&self) -> Vec<PathBuf> {
        (0..=self.index).map(|i| self.base.with_added_extension(i.to_string())).collect()
    }
    fn open(base: PathBuf, index: u32) -> io::Result<Self> {
        let file = File::options().create(true).append(true).open(base.with_added_extension(index.to_string()))?;
        let bytes = file.metadata()?.len();
        Ok(Self { base, index, file, bytes })
    }
    pub fn record(&mut self, threshold: &str, severity: &str, event: &str) -> io::Result<()> {
        if level(severity) > level(threshold) {
            return Ok(());
        }
        let line = format!(
            "[{severity}]\t{}[Thread {:?}]:{event}\n",
            Local::now().format("%Y-%m-%d %H:%M:%S%.6f"),
            std::thread::current().id()
        );
        if self.bytes + line.len() as u64 > LIMIT {
            *self = Self::open(self.base.clone(), self.index + 1)?;
        }
        self.file.write_all(line.as_bytes())?;
        self.bytes += line.len() as u64;
        self.file.flush()
    }
}
#[test]
fn severity_and_rotation() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut log = Log::new(dir.path())?;
    assert!(log.base.file_name().unwrap().to_string_lossy().starts_with("debug_"));
    log.record("warning", "info", "suppressed")?;
    log.record("warning", "error", "retained")?;
    let text = fs::read_to_string(log.base.with_added_extension("0"))?;
    assert!(text.starts_with("[error]\t") && text.ends_with(":retained\n"));
    log.bytes = LIMIT;
    log.record("trace", "trace", "new file")?;
    assert!(fs::read_to_string(log.base.with_added_extension("1"))?.ends_with(":new file\n"));
    Ok(())
}
