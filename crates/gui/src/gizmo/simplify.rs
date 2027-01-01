//! GLGizmoSimplify: the worker refreshes the preview without editing the project.
use super::*;
use crate::panel::im::{FONT, Im, PLAIN};
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc::{self, Receiver, TryRecvError},
};

#[derive(Clone, Copy, PartialEq)]
struct Setting {
    count: usize,
    error: f32,
}

#[derive(Default)]
struct Progress {
    cancelled: AtomicBool,
    percent: AtomicUsize,
}

struct Work {
    result: Receiver<Result<Scene, &'static str>>,
    progress: Arc<Progress>,
}
impl Drop for Work {
    fn drop(&mut self) {
        self.progress.cancelled.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub(super) struct Preview {
    setting: Option<Setting>,
    ready: bool,
    work: Option<Work>,
    pub(super) scene: Option<Box<Scene>>,
    pub(super) wireframe: bool,
    anchor: Option<Pos2>,
}

impl Preview {
    fn start(
        &mut self,
        setting: Setting,
        ctx: &Context,
        mut scene: Scene,
        object: usize,
        volume: usize,
    ) -> Result<(), String> {
        self.ready = false;
        self.setting = Some(setting);
        let progress = Arc::new(Progress::default());
        let shared = progress.clone();
        let (tx, result) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("simplify-preview".into())
            .spawn(move || {
                let original = &scene.model.objects[object].volumes[volume].mesh;
                let next = orca_edit::simplify_mesh(original, setting.count, setting.error, |done, total| {
                    if total > 0 {
                        shared.percent.store(done.saturating_mul(100) / total, Ordering::Relaxed);
                    }
                    !shared.cancelled.load(Ordering::Relaxed)
                });
                let _ = tx.send(next.map(|(mesh, _)| {
                    let part = &mut scene.model.objects[object].volumes[volume];
                    part.mesh = Arc::new(mesh);
                    part.mmu_segmentation_facets = Default::default();
                    scene
                }));
                ctx.request_repaint();
            })
            .map_err(|e| e.to_string())?;
        self.work = Some(Work { result, progress });
        Ok(())
    }

    fn poll(&mut self) -> Option<Result<Scene, &'static str>> {
        let work = self.work.as_ref()?;
        let result = match work.result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Disconnected) => Err("Simplification preview stopped"),
            Err(TryRecvError::Empty) => return None,
        };
        let cancelled = work.progress.cancelled.load(Ordering::Relaxed);
        self.work = None;
        if cancelled {
            self.setting = None;
            return None;
        }
        self.ready = result.is_ok();
        Some(result)
    }
}

impl Gizmo {
    fn setting(&self) -> Setting {
        if self.by_count {
            Setting { count: self.target, error: f32::MAX }
        } else {
            Setting { count: 0, error: self.max_error }
        }
    }

    pub(crate) fn simplify_wireframe(&self) -> Option<usize> {
        (self.id == "simplify" && self.simplifier.wireframe).then_some(self.volume)
    }

    pub(super) fn simplify_anchor(&mut self, ui: &Ui, canvas: Rect, app: &App) -> Pos2 {
        *self.simplifier.anchor.get_or_insert_with(|| {
            let width = ["Detail level", "Decimate ratio"]
                .iter()
                .map(|s| crate::panel::width(ui, &app.tr(s)))
                .fold(0., f32::max);
            let bottom = width + crate::panel::width(ui, ":MM") + FONT + 6.;
            let offset = vec2(1.25 * bottom, (FONT + 4.) * 5.);
            let pointer = app.prepare.pointer.unwrap_or(canvas.center());
            // Below the main toolbar
            let min = canvas.min + vec2(0., 30.);
            (pointer - offset).clamp(min, (canvas.max - 2. * offset).max(min))
        })
    }
    pub(super) fn simplify_panel(&mut self, im: &mut Im<'_>, app: &mut App) -> (bool, bool) {
        if let Some(result) = self.simplifier.poll() {
            match result {
                Ok(scene) => {
                    self.simplifier.scene = Some(Box::new(scene));
                    app.view = None;
                    im.ui.ctx().request_repaint();
                }
                Err(e) => app.message = e.into(),
            }
        }

        self.cut.keep_paint = app.desktop.flag("keep_painting");
        let original = &app.editor.scene.model.objects[self.selected].volumes[self.volume];
        let count = original.mesh.indices().len();
        let [name, triangles, detail, ratio] =
            ["Mesh name", "Triangles", "Detail level", "Decimate ratio"].map(|s| app.tr(s));
        let space = 8.;
        let left = im.widest([name.as_str(), triangles.as_str()]) + 2. * FONT + space;
        let bottom = im.widest([detail.as_str(), ratio.as_str()]) + 4. * FONT;
        let slider = 5. * FONT;
        let gray = Color32::from_gray(107);
        // `push_common_window_style` leaves the spacing and the padding of ImGui.
        (im.space, im.pad) = (vec2(8., 4.), PLAIN);
        im.ink = look::Look::of(im.ui).pick(0x262E30, 0xE6E6E7);
        let title = im.title(&app.tr("Simplify"));
        if title.dragged()
            && let Some(anchor) = &mut self.simplifier.anchor
        {
            *anchor += title.drag_delta();
            im.ui.ctx().request_repaint();
        }
        im.text(&format!("{name}:"));
        im.same_line(left);
        let name = &original.name;
        let label = if name.len() > 30 {
            let end = (0..=27).rfind(|&i| name.is_char_boundary(i)).unwrap_or(0);
            format!("{}...", &name[..end])
        } else {
            name.clone()
        };
        im.coloured(&label, gray);
        im.text(&format!("{triangles}:"));
        im.same_line(left);
        im.coloured(&count.to_string(), gray);
        im.separator();

        if im.dot("detail", !self.by_count).clicked() {
            self.by_count = !self.by_count;
        }
        im.same_line(0.);
        im.label(&detail, !self.by_count);
        im.same_line(bottom);
        let levels = ["Extra high", "High", "Medium", "Low", "Extra low"].map(|s| app.tr(s));
        if im.levels("level", &mut self.detail, &levels, bottom - space, !self.by_count) {
            self.max_error = ERRORS[self.detail];
        }

        if im.dot("ratio", self.by_count).clicked() {
            self.by_count = !self.by_count;
        }
        if !self.by_count {
            self.target = self
                .simplifier
                .scene
                .as_ref()
                .map_or(count, |s| s.model.objects[self.selected].volumes[self.volume].mesh.indices().len());
            self.ratio = 100. * (1. - self.target as f32 / count.max(1) as f32);
        }
        im.same_line(0.);
        im.label(&ratio, self.by_count);
        im.same_line(bottom);
        if im.slider_enabled("percent", &mut self.ratio, 0. ..=100., slider + space, self.by_count).changed {
            self.count_by_ratio(count);
        }
        im.same_line(0.);
        let width = im.width("100.00%") + space;
        if let Some(next) = im.percent("percent input", self.ratio, width, self.by_count) {
            self.ratio = next.clamp(0., 100.);
            self.count_by_ratio(count);
        }
        im.dummy(Vec2::ZERO);
        im.same_line(bottom + space);
        let label = if self.target == 1 { "%1% triangle" } else { "%1% triangles" };
        im.label(&app.tr(label).replace("%1%", &self.target.to_string()), self.by_count);

        if im.check(&app.tr("Show wireframe"), &mut self.simplifier.wireframe).changed() {
            app.view = None;
            im.ui.ctx().request_repaint();
        }

        let setting = self.setting();
        if self.simplifier.setting != Some(setting) {
            if let Some(work) = &self.simplifier.work {
                work.progress.cancelled.store(true, Ordering::Relaxed);
            } else if let Err(e) =
                self.simplifier.start(setting, im.ui.ctx(), app.editor.scene.clone(), self.selected, self.volume)
            {
                app.message = e;
            }
        }
        let cancelling = self.simplifier.work.as_ref().is_some_and(|w| w.progress.cancelled.load(Ordering::Relaxed));
        if let Some(work) = self.simplifier.work.as_ref().filter(|_| !cancelling) {
            let progress = work.progress.percent.load(Ordering::Relaxed).min(100);
            im.progress(progress as f32 / 100., bottom - space);
            im.same_line_after(10.);
            im.coloured(&format!("{progress}%"), gray);
            im.ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
        } else {
            im.dummy(vec2(bottom - space, -1.));
        }
        im.same_line(bottom + slider + FONT);
        let running = self.simplifier.work.is_some();
        let mut apply = im.action(&app.tr("Apply"), !running && self.simplifier.ready, true);
        if running {
            apply = apply.on_hover_text(app.tr("Unable to apply when processing preview"));
        }
        im.same_line_after(10.);
        let mut cancel = im.action(&app.tr("Cancel"), !cancelling, false);
        if cancelling {
            cancel = cancel.on_hover_text(app.tr("Operation already cancelling. Please wait a few seconds."));
        }
        (apply.clicked(), cancel.clicked())
    }
}
