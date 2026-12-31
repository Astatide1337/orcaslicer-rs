//! SceneBenchmark.cpp: times every frame while the camera turns and the layer slider moves.
use super::*;
use std::{
    fmt::Write,
    time::{Duration, Instant},
};

const WARMUP: usize = 30;
/// A scene runs its path twice: timing the frames, then averaging the render timings.
const PASS: usize = 360;
const SCENE: usize = WARMUP + 2 * PASS;
const TITLE: &str = "Benchmark 3D Scene";

#[derive(Default)]
struct Stats {
    fps: f64,
    average: f64,
    median: f64,
    p95: f64,
    p99: f64,
    max: f64,
}
/// A label, its digits after the point and its value.
type Row = (&'static str, usize, fn(&Stats) -> f64);
fn stats(mut ms: Vec<f64>) -> Stats {
    if ms.is_empty() {
        return Stats::default();
    }
    ms.sort_by(f64::total_cmp);
    let (n, total) = (ms.len(), ms.iter().sum::<f64>());
    let percentile = |p: f64| ms[((p * n as f64 / 100.).ceil() as usize).clamp(1, n) - 1];
    Stats {
        fps: if total > 0. { 1000. * n as f64 / total } else { 0. },
        average: total / n as f64,
        median: percentile(50.),
        p95: percentile(95.),
        p99: percentile(99.),
        max: ms[n - 1],
    }
}
struct Scene {
    name: &'static str,
    frame: Vec<f64>,
    cpu: Vec<f64>,
}
#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Loading,
    Prepare,
    Slicing(u8),
    Preview,
    Layers,
}
pub struct Run {
    stage: Stage,
    frame: usize,
    last: Instant,
    target: glam::Vec3,
    zoom: f64,
    camera: camera::Camera,
    layers: [usize; 2],
    scenes: Vec<Scene>,
    error: Option<&'static str>,
}
#[derive(Default)]
pub enum Benchmark {
    #[default]
    Off,
    Confirm,
    Running(Box<Run>),
    Report(Option<String>, String),
}

/// Two turns around the model, three times from below the plate to nearly above it, zooming twice.
fn path(frame: usize) -> (f32, f32, f64) {
    use std::f64::consts::PI;
    let t = frame as f64 / PASS as f64;
    let azimuth = (-0.75 + 4. * t) * 180.;
    let elevation = 30. + 55. * (6. * PI * t).sin();
    ((-azimuth - 90.) as f32, (90. - elevation) as f32, 1. + 0.4 * (4. * PI * t).sin())
}
/// Down to the first layer and back up.
fn top_layer(frame: usize, last: usize) -> usize {
    let t = frame as f64 / PASS as f64;
    (last as f64 * (1. - 2. * t).abs()).round() as usize
}

impl App {
    pub fn start_benchmark(&mut self) {
        if !matches!(self.benchmark, Benchmark::Running(_)) {
            self.benchmark = Benchmark::Confirm;
        }
    }
    /// Loads the model into the new project.
    pub fn load_benchmark(&mut self, ctx: &Context) {
        self.command("add_handy_orcasliced_combo", "", ctx);
        self.benchmark = Benchmark::Running(Box::new(Run {
            stage: Stage::Loading,
            frame: 0,
            last: Instant::now(),
            target: glam::Vec3::ZERO,
            zoom: 1.,
            camera: self.camera.clone(),
            layers: [0; 2],
            scenes: vec![],
            error: None,
        }));
    }
    fn begin_scene(&mut self, run: &mut Run, stage: Stage) {
        run.stage = stage;
        run.frame = 0;
        run.camera = self.camera.clone();
        let name = match stage {
            Stage::Prepare => "Prepare",
            Stage::Preview => "Preview",
            _ => "Layers",
        };
        run.scenes.push(Scene { name, frame: vec![], cpu: vec![] });
        if stage == Stage::Layers {
            run.layers = self.preview.layers();
            self.pose(run, 0);
        }
    }
    fn pose(&mut self, run: &Run, frame: usize) {
        let (yaw, zenith, zoom) = path(frame);
        self.camera.target = run.target;
        (self.camera.yaw, self.camera.zenith) = (yaw, zenith);
        self.camera.zoom = run.zoom * zoom;
        self.fit = None;
    }
    fn stop_scene(&mut self, run: &mut Run) {
        if !matches!(run.stage, Stage::Prepare | Stage::Preview | Stage::Layers) {
            return;
        }
        if run.frame < SCENE {
            run.scenes.pop();
        }
        if run.stage == Stage::Layers {
            self.preview.set_layers(run.layers);
        }
        self.camera = run.camera.clone();
    }
    /// Before a frame is drawn. True while the benchmark goes on.
    fn step(&mut self, run: &mut Run, ctx: &Context) -> bool {
        match run.stage {
            Stage::Loading => {
                if self.job.is_some() || self.files.modal() {
                    return true;
                }
                let bounds = self.editor.scene.model.bounding_box_exact();
                if self.editor.scene.model.objects.is_empty() {
                    run.error = Some("The benchmark model could not be loaded.");
                    return false;
                }
                let (min, max) = (glam::DVec3::from(bounds.min), glam::DVec3::from(bounds.max));
                run.target = ((min + max) / 2.).as_vec3();
                let view = self.previous_size.unwrap_or(glam::Vec2::splat(800.));
                run.zoom = f64::from(view.min_element()) / (1.1 * (max - min).length());
                self.editor.scene.selected.clear();
                self.begin_scene(run, Stage::Prepare);
            }
            Stage::Slicing(polls) => {
                if self.job.is_some() {
                    return true;
                }
                if !self.preview.active || !self.preview.has_toolpaths() {
                    if polls > 30 {
                        run.error = Some("Slicing failed, so only Prepare was measured.");
                        return false;
                    }
                    run.stage = Stage::Slicing(polls + 1);
                    return true;
                }
                self.begin_scene(run, Stage::Preview);
            }
            _ => {}
        }
        if self.home || (run.stage == Stage::Prepare) == self.preview.active {
            run.error = Some("The benchmark stopped because the 3D view was hidden.");
            return false;
        }
        let now = Instant::now();
        let ms = (now - run.last).as_secs_f64() * 1000.;
        run.last = now;
        if (WARMUP + 1..=WARMUP + PASS).contains(&run.frame) {
            run.scenes.last_mut().unwrap().frame.push(ms);
        }
        if run.frame == SCENE {
            let stage = run.stage;
            self.stop_scene(run);
            match stage {
                Stage::Prepare => {
                    run.stage = Stage::Slicing(0);
                    self.action("slice_plate", ctx);
                }
                Stage::Preview => self.begin_scene(run, Stage::Layers),
                _ => return false,
            }
            return true;
        }
        if run.stage == Stage::Layers {
            // The warm-up ends where the path starts, so the slider moves in every frame.
            let frame = if run.frame < WARMUP { PASS - WARMUP + run.frame } else { (run.frame - WARMUP) % PASS };
            let last = self.preview.last_layer().unwrap_or(0);
            self.preview.set_layers([0, top_layer(frame, last)]);
        } else {
            self.pose(run, if run.frame < WARMUP { 0 } else { (run.frame - WARMUP) % PASS });
        }
        run.frame += 1;
        true
    }
    pub fn benchmark_step(&mut self, ctx: &Context) {
        if !matches!(self.benchmark, Benchmark::Running(_)) {
            return;
        }
        let Benchmark::Running(mut run) = std::mem::take(&mut self.benchmark) else { return };
        if self.step(&mut run, ctx) {
            let waiting = matches!(run.stage, Stage::Loading | Stage::Slicing(_));
            if waiting {
                ctx.request_repaint_after(Duration::from_millis(100));
            } else {
                ctx.request_repaint();
            }
            self.benchmark = Benchmark::Running(run);
        } else {
            self.finish_benchmark(*run);
        }
    }
    fn finish_benchmark(&mut self, mut run: Run) {
        self.stop_scene(&mut run);
        let report = if run.scenes.is_empty() { String::new() } else { self.report(&run) };
        self.benchmark = Benchmark::Report(run.error.map(|e| self.tr(e)), report);
    }
    /// After a frame is drawn.
    pub fn benchmark_dialog(&mut self, ctx: &Context, start: Instant) {
        if let Benchmark::Running(run) = &mut self.benchmark
            && run.frame > WARMUP + PASS
        {
            run.scenes.last_mut().unwrap().cpu.push(start.elapsed().as_secs_f64() * 1000.);
        }
        match std::mem::take(&mut self.benchmark) {
            Benchmark::Off => {}
            Benchmark::Confirm => {
                let answer = Modal::new(Id::new("benchmark question")).show(ctx, |ui| {
                    ui.set_max_width(460.);
                    crate::controls::title(ui, self.tr(TITLE));
                    ui.label(self.tr("The benchmark replaces the current project with the OrcaSliced Combo and slices it. It turns the camera around the model in Prepare and in Preview, then moves the layer slider through the sliced layers, timing every frame, and shows the results."));
                    ui.label(self.tr("It uses the current graphics settings and usually takes less than a minute. The main window stays locked until it finishes."));
                    crate::controls::answers(ui, |ui| {
                        if crate::controls::main(ui, true, self.tr("Start")).clicked() {
                            Some(true)
                        } else {
                            crate::controls::other(ui, true, self.tr("Cancel")).clicked().then_some(false)
                        }
                    })
                });
                match answer.inner {
                    Some(true) => self.request(files::Next::Benchmark, ctx),
                    None if !answer.should_close() => self.benchmark = Benchmark::Confirm,
                    _ => {}
                }
            }
            Benchmark::Running(run) => {
                let (status, scene) = match run.stage {
                    Stage::Loading => ("Loading the benchmark model", 0),
                    Stage::Prepare => ("Turning the camera in Prepare", 0),
                    Stage::Slicing(_) => ("Slicing", 1),
                    Stage::Preview => ("Turning the camera in Preview", 1),
                    Stage::Layers => ("Moving through the layers in Preview", 2),
                };
                let done = (scene * SCENE + run.frame % SCENE) as f32 / (3 * SCENE) as f32;
                // A corner of the view, away from the model. The rest of the window stays locked.
                let area = Modal::default_area(Id::new("benchmark")).anchor(Align2::LEFT_BOTTOM, [365., -20.]);
                let modal = Modal::new(Id::new("benchmark")).area(area);
                let answer = modal.show(ctx, |ui| {
                    ui.set_width(300.);
                    ui.label(format!("{}…", self.tr(status)));
                    ui.add(ProgressBar::new(done).desired_height(8.));
                    ui.button(self.tr("Cancel")).clicked()
                });
                if answer.inner || ctx.input(|i| i.key_pressed(Key::Escape)) {
                    let mut run = run;
                    self.stop_scene(&mut run);
                } else {
                    self.benchmark = Benchmark::Running(run);
                }
            }
            Benchmark::Report(error, text) => {
                let modal = Modal::new(Id::new("benchmark report")).show(ctx, |ui| {
                    ui.set_width(560.);
                    crate::controls::title(ui, self.tr(TITLE));
                    if let Some(e) = &error {
                        ui.label(e);
                    }
                    if !text.is_empty() {
                        ScrollArea::vertical().max_height(560.).show(ui, |ui| {
                            ui.add(TextEdit::multiline(&mut text.as_str()).code_editor().desired_width(f32::INFINITY));
                        });
                    }
                    crate::controls::answers(ui, |ui| {
                        if !text.is_empty()
                            && crate::controls::main(ui, true, self.tr("Copy"))
                                .tip(self.tr("Copy the results to the clipboard"))
                                .clicked()
                        {
                            ctx.copy_text(text.clone());
                        }
                        crate::controls::other(ui, true, self.tr("OK")).clicked()
                    })
                });
                if !modal.inner && !modal.should_close() {
                    self.benchmark = Benchmark::Report(error, text);
                }
            }
        }
    }
    fn report(&self, run: &Run) -> String {
        let mut out = String::new();
        let gpu = self.desktop.system.lines().find_map(|l| l.strip_prefix("GPU: ")).unwrap_or_default();
        let size = self.previous_size.unwrap_or_default();
        let camera = if self.camera.perspective { "perspective" } else { "orthographic" };
        let _ = writeln!(out, "OrcaSlicer 3D scene benchmark\nVersion:    {}", env!("CARGO_PKG_VERSION"));
        let _ = writeln!(out, "GPU:        {gpu}");
        let _ = writeln!(out, "Viewport:   {:.0} x {:.0} px, {camera} camera", size.x, size.y);
        if let Some(b) = &self.settings.bundle {
            let name = |kind| {
                let coll = b.collection(kind);
                let name = coll.edited.as_ref().map_or("", |p| &p.name);
                format!("{name}{}", if coll.current_is_dirty() { " (modified)" } else { "" })
            };
            use orca_presets::Kind;
            let _ = writeln!(out, "Presets:    {}, {}", name(Kind::Machine), name(Kind::Process));
        }
        let _ = writeln!(out, "Scene:      OrcaSliced Combo, {PASS} frames per pass");
        let (vertices, layers) = self.preview.counts();
        if vertices > 0 {
            let _ = writeln!(out, "Toolpaths:  {vertices} vertices, {layers} layers");
        }
        let all: Vec<_> = run.scenes.iter().map(|s| stats(s.frame.clone())).collect();
        let _ = write!(out, "\n{:22}", "");
        for s in &run.scenes {
            let _ = write!(out, "{:>10}", s.name);
        }
        out.push('\n');
        let rows: [Row; 6] = [
            ("Average FPS", 1, |s| s.fps),
            ("  average", 2, |s| s.average),
            ("  median", 2, |s| s.median),
            ("  95th percentile", 2, |s| s.p95),
            ("  99th percentile", 2, |s| s.p99),
            ("  maximum", 2, |s| s.max),
        ];
        for (i, (label, digits, value)) in rows.into_iter().enumerate() {
            if i == 1 {
                out.push_str("Frame time (ms)\n");
            }
            let _ = write!(out, "{label:<22}");
            for s in &all {
                let _ = write!(out, "{:>10.digits$}", value(s));
            }
            out.push('\n');
        }
        for s in &run.scenes {
            let _ = writeln!(out, "\nRender timings, {} (ms per frame)\n{:22}{:>10}", s.name, "", "CPU");
            let _ = writeln!(out, "  {:<20}{:>10.2}", "total", stats(s.cpu.clone()).average);
        }
        out
    }
}

/// test_scene_benchmark.cpp, and the paths.
#[test]
fn percentiles_and_paths() {
    // By nearest rank: the p-th percentile of 1 to 100 ms in any order is the p-th frame time.
    let s = stats((0..100).map(|i| f64::from(i * 37 % 100 + 1)).collect());
    assert_eq!((s.average, s.median, s.p95, s.p99, s.max), (50.5, 50., 95., 99., 100.));
    assert!((s.fps - 1000. / 50.5).abs() < 1e-9);
    let s = stats((1..=360).map(f64::from).collect());
    assert_eq!((s.median, s.p95, s.p99), (180., 342., 357.));
    let s = stats(vec![4.]);
    assert_eq!((s.fps, s.median, s.p99, s.max), (250., 4., 4., 4.));
    let s = stats(vec![]);
    assert_eq!((s.fps, s.average, s.max), (0., 0., 0.));
    assert_eq!(path(0), (45., 60., 1.));
    assert!((0..PASS).all(|i| (4.9..=115.1).contains(&path(i).1)));
    assert_eq!((top_layer(0, 90), top_layer(180, 90), top_layer(270, 90)), (90, 0, 45));
}
