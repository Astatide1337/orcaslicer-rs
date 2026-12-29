use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use orca_hosts::{HostError, JobEvent, JobQueue, PostUploadAction, PrintHost, Progress, Upload, UploadObserver};

struct Host {
    started: Sender<String>,
    gate: Option<std::sync::Mutex<Receiver<()>>>,
}

impl PrintHost for Host {
    fn name(&self) -> &'static str {
        "test host"
    }
    fn host(&self) -> &str {
        "127.0.0.1"
    }
    fn test(&self) -> Result<(), HostError> {
        Ok(())
    }
    fn post_upload_actions(&self) -> &'static [PostUploadAction] {
        &[]
    }

    fn upload(&self, upload: &Upload, observer: &mut dyn UploadObserver) -> Result<(), HostError> {
        self.started.send(upload.destination.clone()).unwrap();
        if let Some(gate) = &self.gate {
            gate.lock().unwrap().recv_timeout(Duration::from_secs(2)).unwrap();
        }
        if observer.progress(Progress { uploaded: 1, total: 2 }) {
            return Err(HostError::Cancelled);
        }
        observer.info("complete", "mock");
        Ok(())
    }
}

#[test]
fn queues_jobs_in_order_skips_pending_cancel_and_keeps_processing() {
    let (started, calls) = mpsc::channel();
    let (release, blocked) = mpsc::channel();
    let mut queue = JobQueue::new().unwrap();
    let mut enqueue = |name: &str, gate: Option<Receiver<()>>| {
        queue
            .enqueue(
                Box::new(Host { started: started.clone(), gate: gate.map(std::sync::Mutex::new) }),
                Upload { destination: name.into(), ..Upload::default() },
            )
            .unwrap()
    };
    let first = enqueue("first", Some(blocked));
    assert_eq!(calls.recv_timeout(Duration::from_secs(2)).unwrap(), "first");
    let second = enqueue("second", None);
    let third = enqueue("third", None);
    assert_eq!([first.id, second.id, third.id], [0, 1, 2]);

    second.cancel();
    first.cancel();
    release.send(()).unwrap();
    queue.drain().unwrap();

    assert_eq!(calls.try_iter().collect::<Vec<_>>(), ["third"]);
    assert_eq!(
        first.events.iter().collect::<Vec<_>>(),
        [JobEvent::Started, JobEvent::Progress(0), JobEvent::Finished(Err(HostError::Cancelled)),]
    );
    assert_eq!(second.events.iter().collect::<Vec<_>>(), [JobEvent::Finished(Err(HostError::Cancelled))]);
    assert_eq!(
        third.events.iter().collect::<Vec<_>>(),
        [
            JobEvent::Started,
            JobEvent::Progress(0),
            JobEvent::Progress(50),
            JobEvent::Info { tag: "complete".into(), message: "mock".into() },
            JobEvent::Progress(100),
            JobEvent::Finished(Ok(())),
        ]
    );
}
