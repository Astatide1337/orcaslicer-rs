//! Recompute the dialog preview from immutable inputs. Dropping the receiver
//! prevents a late result from replacing a newer mapping, even after Cancel.
use super::{App, Paint, texture_import};
use crate::controls::Modal;
use eframe::egui::{Context, Id, ProgressBar};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc::{self, Receiver, TryRecvError},
};

#[derive(Default)]
struct Progress {
    cancelled: AtomicBool,
    percent: AtomicUsize,
}
pub struct Pending<T> {
    progress: Arc<Progress>,
    result: Receiver<T>,
}
impl<T> Drop for Pending<T> {
    fn drop(&mut self) {
        self.progress.cancelled.store(true, Ordering::Relaxed);
    }
}

#[derive(Clone, Default)]
pub(crate) struct Queue(Arc<std::sync::Mutex<()>>);
impl Queue {
    pub(super) fn start<T: Send + 'static>(
        &self,
        ctx: Option<Context>,
        work: impl FnOnce(&dyn Fn(usize) -> bool) -> T + Send + 'static,
    ) -> Result<Pending<T>, String> {
        let queue = self.0.clone();
        let (tx, result) = mpsc::channel();
        let progress = Arc::new(Progress::default());
        let state = progress.clone();
        std::thread::Builder::new()
            .name("texture-colors".into())
            .spawn(move || {
                // A cancelled smoothing pass may still be unwinding. Avoid starting
                // another large allocation until the previous worker releases it.
                let _active = loop {
                    match queue.try_lock() {
                        Ok(guard) => break guard,
                        Err(std::sync::TryLockError::Poisoned(e)) => break e.into_inner(),
                        Err(std::sync::TryLockError::WouldBlock) => {
                            if state.cancelled.load(Ordering::Relaxed) {
                                return;
                            }
                            std::thread::sleep(std::time::Duration::from_millis(10));
                        }
                    }
                };
                if state.cancelled.load(Ordering::Relaxed) {
                    return;
                }
                let output = work(&|percent| {
                    if state.cancelled.load(Ordering::Relaxed) {
                        return false;
                    }
                    if state.percent.swap(percent, Ordering::Relaxed) != percent
                        && let Some(ctx) = &ctx
                    {
                        ctx.request_repaint()
                    }
                    true
                });
                if tx.send(output).is_ok()
                    && let Some(ctx) = &ctx
                {
                    ctx.request_repaint()
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Pending { progress, result })
    }
}
impl<T> Pending<T> {
    fn cancelled(&self, app: &App, ctx: &Context) -> bool {
        let percent = self.progress.percent.load(Ordering::Relaxed);
        let dialog = Modal::new(Id::new("texture progress")).show(ctx, |ui| {
            crate::controls::title(ui, app.tr("Processing"));
            ui.label(app.tr("Computing texture colors..."));
            ui.add(ProgressBar::new(percent as f32 / 100.).show_percentage());
            crate::controls::answers(ui, |ui| crate::controls::other(ui, true, app.tr("Cancel")).clicked())
        });
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
        dialog.inner || dialog.should_close() || ctx.input(|i| i.key_pressed(eframe::egui::Key::Escape))
    }
}

impl Paint {
    pub(super) fn recompute(&mut self, ctx: &Context, auto: bool) -> Result<(), String> {
        let sources = self.sources.clone();
        let meshes = texture_import::meshes(&sources, &self.model).ok_or("Failed to convert model colors")?;
        let count = if auto { 0 } else { self.count };
        let level = self.smooth;
        self.computation = Some(self.queue.start(Some(ctx.clone()), move |check| {
            texture_import::convert_with_progress(&sources, &meshes, count, level, check)
        })?);
        Ok(())
    }
    pub(super) fn cancel_recompute(&mut self) {
        self.computation = None;
        self.count = self.applied_count;
        self.smooth = self.applied_smooth;
    }
    pub(super) fn receive_colors(&mut self, existing: &[String]) -> Result<bool, ()> {
        let Some(pending) = &self.computation else { return Ok(true) };
        let output = match pending.result.try_recv() {
            Err(TryRecvError::Empty) => return Ok(false),
            Err(TryRecvError::Disconnected) => None,
            Ok(output) => output,
        };
        self.computation = None;
        let (colors, assignments) = output.ok_or(())?;
        if colors.len() >= 2 {
            self.count = colors.len();
        }
        self.applied_count = self.count;
        self.applied_smooth = self.smooth;
        self.colors = colors;
        self.assignments = assignments;
        self.preview.invalidate();
        self.rematch(existing, true);
        Ok(true)
    }
}
impl App {
    pub(super) fn initial_colors(&mut self, ctx: &Context, pending: Pending<Result<Paint, String>>) {
        if pending.cancelled(self, ctx) {
            return;
        }
        let result = match pending.result.try_recv() {
            Ok(output) => output.and_then(|paint| self.converted(paint)),
            Err(TryRecvError::Empty) => {
                self.files.import = Some(super::Prompt::Computing(pending));
                return;
            }
            Err(TryRecvError::Disconnected) => Err(self.tr("Computation failed. Please adjust parameters and retry.")),
        };
        if let Err(error) = result {
            self.message = error;
        }
        ctx.request_repaint();
    }

    pub(super) fn computing_colors(&mut self, ctx: &Context, paint: &mut Paint) {
        if paint.computation.as_ref().is_some_and(|p| p.cancelled(self, ctx)) {
            paint.cancel_recompute();
        } else if paint.receive_colors(&self.import_filaments()).is_err() {
            self.message = self.tr("Computation failed. Please adjust parameters and retry.");
        }
        if paint.computation.is_none() {
            ctx.request_repaint()
        }
    }
}
