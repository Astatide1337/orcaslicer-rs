//! The single upload worker from upstream `slic3r/Utils/PrintHost.cpp`.

use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
};

use crate::{HostError, PrintHost, Progress, Result, Upload, UploadObserver};

#[derive(Debug, PartialEq, Eq)]
pub enum JobEvent {
    Started,
    Progress(u8),
    Info { tag: String, message: String },
    Finished(Result<()>),
}

pub struct Job {
    pub id: u64,
    pub events: Receiver<JobEvent>,
    canceled: Arc<AtomicBool>,
}

impl Job {
    pub fn cancel(&self) {
        self.canceled.store(true, Ordering::Relaxed);
    }
}

struct Pending {
    host: Box<dyn PrintHost>,
    upload: Upload,
    canceled: Arc<AtomicBool>,
    events: Sender<JobEvent>,
}

pub struct JobQueue {
    pending: Option<Sender<Pending>>,
    stopping: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    next_id: u64,
}

impl JobQueue {
    pub fn new() -> io::Result<Self> {
        let (pending, jobs) = mpsc::channel::<Pending>();
        let stopping = Arc::new(AtomicBool::new(false));
        let shutdown = Arc::clone(&stopping);
        let worker = thread::Builder::new().name("orca-print-host".into()).spawn(move || {
            for job in jobs {
                run_job(job, &shutdown);
            }
        })?;
        Ok(Self { pending: Some(pending), stopping, worker: Some(worker), next_id: 0 })
    }

    pub fn enqueue(&mut self, host: Box<dyn PrintHost>, upload: Upload) -> Result<Job> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or_else(|| crate::http::error("Print job ID exhausted"))?;
        let canceled = Arc::new(AtomicBool::new(false));
        let (sender, events) = mpsc::channel();
        let pending = self.pending.as_ref().ok_or_else(|| crate::http::error("Print queue is closed"))?;
        pending
            .send(Pending { host, upload, canceled: Arc::clone(&canceled), events: sender })
            .map_err(|_| crate::http::error("Print queue is closed"))?;
        Ok(Job { id, events, canceled })
    }

    /// Finish queued jobs in order and wait for the active transfer to return.
    pub fn drain(mut self) -> thread::Result<()> {
        self.pending.take();
        self.worker.take().expect("Queue worker exists").join()
    }
}

impl Drop for JobQueue {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Relaxed);
        self.pending.take();
    }
}

struct JobObserver<'a> {
    events: &'a Sender<JobEvent>,
    canceled: &'a AtomicBool,
    stopping: &'a AtomicBool,
    percentage: u8,
}

impl JobObserver<'_> {
    fn is_canceled(&self) -> bool {
        self.canceled.load(Ordering::Relaxed) || self.stopping.load(Ordering::Relaxed)
    }

    fn report(&mut self, percentage: u8) {
        if self.percentage != percentage {
            self.percentage = percentage;
            let _ = self.events.send(JobEvent::Progress(percentage));
        }
    }
}

impl UploadObserver for JobObserver<'_> {
    fn progress(&mut self, progress: Progress) -> bool {
        if self.is_canceled() {
            return true;
        }
        // Reserve 100% for an acknowledged upload and any post-upload print request.
        let percentage =
            (u128::from(progress.uploaded) * 100).checked_div(u128::from(progress.total)).unwrap_or_default().min(99)
                as u8;
        self.report(percentage);
        false
    }

    fn info(&mut self, tag: &str, message: &str) {
        let _ = self.events.send(JobEvent::Info { tag: tag.into(), message: message.into() });
    }
}

fn run_job(job: Pending, stopping: &AtomicBool) {
    let mut observer = JobObserver { events: &job.events, canceled: &job.canceled, stopping, percentage: 0 };
    let result = if observer.is_canceled() {
        Err(HostError::Cancelled)
    } else {
        let _ = job.events.send(JobEvent::Started);
        let _ = job.events.send(JobEvent::Progress(0));
        let result = job.host.upload(&job.upload, &mut observer);
        if result.is_ok() {
            observer.report(100);
        }
        result
    };
    let _ = job.events.send(JobEvent::Finished(result));
}
