//! Run expensive Prepare edits on an isolated scene. Only the UI thread
//! commits a completed scene, and only to the revision that created it.
use super::*;
use crate::scene::{Editor, Scene};
use crate::tree::repair::Report;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[derive(Default)]
struct Progress {
    cancelled: AtomicBool,
    percent: AtomicUsize,
}
// Each worker is a fresh thread for exactly one operation. Direct calls on
// the UI thread and unit tests have no cancellation request.
thread_local! {
    static CURRENT: std::cell::OnceCell<Arc<Progress>> = const { std::cell::OnceCell::new() };
}
pub(super) fn progress(done: usize, total: usize) -> bool {
    CURRENT.with(|cell| {
        cell.get().is_none_or(|p| {
            if total > 0 {
                p.percent.store(done.saturating_mul(100) / total, Ordering::Relaxed);
            }
            !p.cancelled.load(Ordering::Relaxed)
        })
    })
}
pub(super) struct Pending {
    revision: u64,
    receiver: Receiver<Result<(Scene, Option<Report>), String>>,
    repairing: bool,
    /// Belongs to the step before, as the repair of a cut does.
    pub amends: bool,
    report: Option<Report>,
    progress: Arc<Progress>,
}
impl Drop for Pending {
    fn drop(&mut self) {
        self.progress.cancelled.store(true, Ordering::Relaxed);
    }
}
impl Pending {
    pub fn start(
        editor: &Editor,
        ctx: &Context,
        edit: impl FnOnce(&mut Scene) -> Result<(), String> + Send + 'static,
    ) -> Result<Self, String> {
        Self::spawn(editor, ctx, false, move |s| edit(s).map(|()| None))
    }
    pub(super) fn repair(editor: &Editor, ctx: &Context, keep_paint: bool) -> Result<Self, String> {
        Self::spawn(editor, ctx, true, move |s| Ok(Some(crate::tree::repair::run(s, keep_paint))))
    }
    fn spawn(
        editor: &Editor,
        ctx: &Context,
        repairing: bool,
        edit: impl FnOnce(&mut Scene) -> Result<Option<Report>, String> + Send + 'static,
    ) -> Result<Self, String> {
        let (tx, receiver) = mpsc::channel();
        let mut scene = editor.scene.clone();
        let ctx = ctx.clone();
        let progress = Arc::new(Progress::default());
        let handle = progress.clone();
        std::thread::Builder::new()
            .name("prepare-edit".into())
            .spawn(move || {
                CURRENT.with(|cell| assert!(cell.set(handle).is_ok()));
                let result = edit(&mut scene).map(|report| (scene, report));
                let _ = tx.send(result);
                ctx.request_repaint();
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { receiver, repairing, amends: false, report: None, revision: editor.revision, progress })
    }
    pub(super) fn poll(&mut self, editor: &mut Editor) -> Option<Result<(), String>> {
        let result = match self.receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Disconnected) => Err("Edit worker stopped".into()),
            Err(TryRecvError::Empty) => return None,
        };
        Some(if !self.repairing && self.progress.cancelled.load(Ordering::Relaxed) {
            Ok(())
        } else if self.revision != editor.revision {
            Err("The project changed during the edit".into())
        } else {
            result.and_then(|(next, report)| {
                self.report = report;
                if self.report.as_ref().is_some_and(|r| !r.modified) {
                    return Ok(());
                }
                if self.amends {
                    editor.amend(|s| *s = next);
                    return Ok(());
                }
                editor.edit(|s| {
                    *s = next;
                    Ok(())
                })
            })
        })
    }
}
impl App {
    pub(super) fn run_edit(
        &mut self,
        ctx: &Context,
        edit: impl FnOnce(&mut Scene) -> Result<(), String> + Send + 'static,
    ) {
        if self.prepare.pending.is_some() {
            self.message = "Another edit is still running".into();
            return;
        }
        match Pending::start(&self.editor, ctx, edit) {
            Ok(task) => self.prepare.pending = Some(task),
            Err(e) => self.message = e,
        }
    }
    pub(super) fn poll_edit(&mut self, ctx: &Context) {
        let Some(task) = &mut self.prepare.pending else { return };
        if let Some(result) = task.poll(&mut self.editor) {
            match (result, task.report.take()) {
                (Err(e), _) => (self.message, self.prepare.cutting) = (e, false),
                (Ok(()), Some(report)) => {
                    self.notices.short_info(report.message(&self.cat));
                    if report.modified {
                        self.view = None;
                    }
                }
                _ => self.check_cut(),
            }
            self.prepare.pending = None;
            ctx.request_repaint();
        } else if !task.progress.cancelled.load(Ordering::Relaxed) {
            let modal = Modal::new(Id::new("pending edit")).show(ctx, |ui| {
                ui.spinner();
                ui.add(ProgressBar::new(task.progress.percent.load(Ordering::Relaxed).min(100) as f32 * 0.01));
                ui.label(if task.repairing { self.cat.tr("Repairing model object") } else { "Applying edit…" });
                if ui.button(self.cat.tr("Cancel")).clicked() {
                    task.progress.cancelled.store(true, Ordering::Relaxed);
                }
            });
            if modal.should_close() {
                task.progress.cancelled.store(true, Ordering::Relaxed);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancelled_and_stale_edits_do_not_replace_the_scene() -> Result<(), String> {
        let mut e = Editor::default();
        for mode in 0..3 {
            let mut task = Pending::start(&e, &Context::default(), |s| {
                s.selected.insert(33);
                Ok(())
            })?;
            if mode == 0 {
                task.progress.cancelled.store(true, Ordering::Relaxed)
            }
            if mode == 1 {
                e.edit(|s| {
                    s.selected.insert(12);
                    Ok(())
                })?;
            }
            let start = std::time::Instant::now();
            let result = loop {
                if let Some(r) = task.poll(&mut e) {
                    break r;
                }
                assert!(start.elapsed().as_secs() < 10);
                std::thread::yield_now();
            };
            assert_eq!(result.is_err(), mode == 1);
            assert_eq!(e.scene.selected.contains(&33), mode == 2);
        }
        e.command("undo")?;
        assert_eq!(e.scene.selected, [12].into());
        Ok(())
    }
}
