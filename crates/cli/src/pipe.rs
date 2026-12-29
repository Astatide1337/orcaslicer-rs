//! Linux cli_callback_mgr_t in OrcaSlicer.cpp. A slow reader must not
//! block a slice. Pending notifications share a single slot.
use serde_json::json;
use std::io::Write;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[derive(Default, Debug)]
struct State {
    plate: usize,
    count: usize,
    progress: u32,
    total: u32,
    pending: Option<(bool, String)>,
    stop: bool,
}

impl State {
    fn update(&mut self, percent: u32, text: &str, warning: bool) {
        if !warning {
            if percent <= self.progress {
                return;
            }
            self.progress = percent;
            let total = if self.plate == 0 {
                percent
            } else if self.count <= 1 {
                (3. + 0.9 * f64::from(percent)) as u32
            } else {
                let prior = 3f32 + (self.plate - 1) as f32 * 90. / self.count as f32;
                (f64::from(prior) + f64::from(percent) * 0.9 / self.count as f64) as u32
            };
            self.total = self.total.max(total);
        }
        self.pending = Some((warning, text.to_owned()));
    }

    fn take(&mut self) -> Option<Vec<u8>> {
        let (warning, text) = self.pending.take()?;
        let key = if warning { "warning" } else { "message" };
        let mut line = json!({(key):text,"plate_count":self.count,"plate_index":self.plate,
            "plate_percent":self.progress,"total_percent":self.total})
        .to_string()
        .into_bytes();
        line.push(b'\n');
        // snprintf's final byte is reserved for the NUL.
        line.truncate(511);
        Some(line)
    }
}

#[derive(Default, Debug)]
pub(crate) struct Pipe {
    inner: Option<Worker>,
}

#[derive(Debug)]
struct Worker {
    shared: Arc<(Mutex<State>, Condvar)>,
    handle: Option<JoinHandle<()>>,
}

impl Pipe {
    pub fn start(path: &str) -> Self {
        if !path.is_empty() {
            use std::os::unix::fs::OpenOptionsExt;
            let mut options = std::fs::OpenOptions::new();
            options.write(true).custom_flags(libc::O_NONBLOCK);
            for i in 0..50 {
                if i > 0 {
                    thread::sleep(Duration::from_millis(20));
                }
                if let Ok(mut file) = options.open(path) {
                    let shared = Arc::new((Mutex::new(State::default()), Condvar::new()));
                    let pair = shared.clone();
                    let handle = thread::Builder::new().spawn(move || {
                        thread::sleep(Duration::from_millis(20));
                        let (lock, wake) = &*pair;
                        let mut state = lock.lock().unwrap();
                        loop {
                            state = wake.wait_while(state, |s| !s.stop && s.pending.is_none()).unwrap();
                            if let Some(line) = state.take() {
                                let _ = file.write(&line);
                            }
                            if state.stop {
                                break;
                            }
                        }
                    });
                    if let Ok(handle) = handle {
                        return Self { inner: Some(Worker { shared, handle: Some(handle) }) };
                    }
                    break;
                }
            }
        }
        Self::default()
    }
    pub fn plate(&self, plate: usize, count: usize) {
        if let Some(worker) = &self.inner {
            let mut s = worker.shared.0.lock().unwrap();
            s.plate = plate;
            s.count = count;
            s.progress = 0;
        }
    }
    fn send(&self, percent: u32, text: &str, warning: bool) {
        if let Some(worker) = &self.inner {
            let (lock, wake) = &*worker.shared;
            lock.lock().unwrap().update(percent, text, warning);
            wake.notify_one();
        }
    }
    pub fn progress(&self, percent: u32, text: &str) {
        self.send(percent, text, false)
    }
    pub fn warning(&self, text: &str) {
        self.send(0, text, true)
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        let (lock, wake) = &*self.shared;
        lock.lock().unwrap().stop = true;
        wake.notify_one();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn later_plate_keeps_total_and_warning_keeps_percent() {
        let mut state = State { plate: 2, count: 3, ..State::default() };
        state.update(50, "Generating support", false);
        assert_eq!(state.total, 48);
        state.update(40, "Z contouring", false);
        assert_eq!(state.progress, 50);
        state.update(0, "check this", true);
        assert_eq!(
            std::str::from_utf8(&state.take().unwrap()).unwrap(),
            "{\"plate_count\":3,\"plate_index\":2,\"plate_percent\":50,\"total_percent\":48,\"warning\":\"check this\"}\n"
        );
        assert!(state.take().is_none());
        state.plate = 0;
        state.progress = 0;
        state.update(100, "All done, Success", false);
        assert_eq!(state.total, 100);
    }
}
