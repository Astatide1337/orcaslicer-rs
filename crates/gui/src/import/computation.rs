//! Recompute the dialog preview from immutable inputs. Dropping the receiver
//! prevents a late result from replacing a newer mapping, even after Cancel.
use super::{App, Paint, texture_import};
use eframe::egui::{Context, Id, Modal, ProgressBar};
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
pub(super) struct Pending {
    progress: Arc<Progress>,
    result: Receiver<Option<texture_import::Conversion>>,
}
impl Drop for Pending {
    fn drop(&mut self) {
        self.progress.cancelled.store(true, Ordering::Relaxed);
    }
}

impl Paint {
    pub(super) fn recompute(&mut self, ctx: &Context, auto: bool) -> Result<(), String> {
        let sources = self.sources.clone();
        let meshes = texture_import::meshes(&sources, &self.model).ok_or("Failed to convert model colors")?;
        let count = if auto { 0 } else { self.count };
        let level = self.smooth;
        let ctx = ctx.clone();
        let (tx, result) = mpsc::channel();
        let progress = Arc::new(Progress::default());
        let state = progress.clone();
        std::thread::Builder::new()
            .name("texture-colors".into())
            .spawn(move || {
                let output = texture_import::convert_with_progress(&sources, &meshes, count, level, |percent| {
                    if state.cancelled.load(Ordering::Relaxed) {
                        return false;
                    }
                    if state.percent.swap(percent, Ordering::Relaxed) != percent {
                        ctx.request_repaint()
                    }
                    true
                });
                if tx.send(output).is_ok() {
                    ctx.request_repaint()
                }
            })
            .map_err(|e| e.to_string())?;
        self.computation = Some(Pending { progress, result });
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
    pub(super) fn computing_colors(&mut self, ctx: &Context, paint: &mut Paint) {
        let percent = paint.computation.as_ref().unwrap().progress.percent.load(Ordering::Relaxed);
        let dialog = Modal::new(Id::new("texture progress")).show(ctx, |ui| {
            ui.heading(self.tr("Processing"));
            ui.label(self.tr("Computing texture colors..."));
            ui.add(ProgressBar::new(percent as f32 / 100.).show_percentage());
            ui.button(self.tr("Cancel")).clicked()
        });
        if dialog.inner || dialog.should_close() {
            paint.cancel_recompute();
        } else if paint.receive_colors(&self.import_filaments()).is_err() {
            self.message = self.tr("Computation failed. Please adjust parameters and retry.");
        }
        if paint.computation.is_none() {
            ctx.request_repaint()
        } else {
            // A disconnected worker cannot send the completion repaint.
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }
}
