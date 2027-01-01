//! The Text and SVG panels and the brim ears, used with the pointer and the keys through whole frames.
use super::*;
use glam::DVec3;
use orca_geometry::Transformation;
use orca_model::{ModelVolume, ModelVolumeType as Kind};

const SCREEN: Vec2 = vec2(1400., 1000.);
const CUBE: &str = "../../oracle/export/cases/s3913_29/20mm_cube.obj";
/// One inch wide and high.
const SQUARE: &str =
    r#"<svg xmlns="http://www.w3.org/2000/svg" width="96" height="96"><path d="M0 0L96 0L96 96L0 96Z"/></svg>"#;

struct Bench {
    app: App,
    ctx: Context,
    dir: tempfile::TempDir,
    shown: Vec<(String, Rect)>,
}

fn texts(shape: &Shape, found: &mut Vec<(String, Rect)>) {
    match shape {
        Shape::Text(t) => found.push((t.galley.text().to_owned(), t.galley.rect.translate(t.pos.to_vec2()))),
        Shape::Vec(all) => all.iter().for_each(|s| texts(s, found)),
        _ => {}
    }
}

impl Bench {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("fonts")).unwrap();
        let fonts = FontDefinitions::default();
        for (file, name) in [("HarmonyOS_Sans_SC_Regular.ttf", "Ubuntu-Light"), ("Hack.ttf", "Hack")] {
            std::fs::write(dir.path().join("fonts").join(file), fonts.font_data[name].font.as_ref()).unwrap();
        }
        std::fs::write(dir.path().join("square.svg"), SQUARE).unwrap();
        let mut app = App::new(dir.path());
        // Windows names an object by what follows the last backslash.
        app.load(Path::new(&CUBE.replace('/', std::path::MAIN_SEPARATOR_STR)));
        app.editor.scene.selected = [0].into();
        let mut bench = Self { app, ctx: Context::default(), dir, shown: vec![] };
        bench.frame(vec![]);
        bench.frame(vec![]);
        bench
    }

    fn frame(&mut self, events: Vec<Event>) {
        let modifiers = events.iter().find_map(|e| match e {
            Event::Key { modifiers, .. } => Some(*modifiers),
            _ => None,
        });
        let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, SCREEN));
        let raw = RawInput { screen_rect, events, modifiers: modifiers.unwrap_or_default(), ..Default::default() };
        let output = self.ctx.run(raw, |ctx| self.app.draw(ctx, None));
        self.shown.clear();
        output.shapes.iter().for_each(|s| texts(&s.shape, &mut self.shown));
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        let event = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
        self.frame(vec![event(true), event(false)]);
        self.frame(vec![]);
    }

    fn undo(&mut self) {
        self.key(Key::Z, Modifiers::COMMAND);
    }

    fn button(pos: Pos2, button: PointerButton, pressed: bool) -> Event {
        Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }
    }

    fn click(&mut self, pos: Pos2, with: PointerButton) {
        self.frame(vec![Event::PointerMoved(pos)]);
        self.frame(vec![Self::button(pos, with, true)]);
        self.frame(vec![Self::button(pos, with, false)]);
        self.frame(vec![]);
    }

    /// Where a text of the last frame is.
    fn find(&self, text: impl Fn(&str) -> bool) -> Rect {
        let found = self.shown.iter().rev().find(|(s, _)| text(s));
        found.unwrap_or_else(|| panic!("not shown: {:?}", self.shown)).1
    }

    fn press(&mut self, text: &str) {
        let at = self.find(|s| s == text).center();
        self.click(at, PointerButton::Primary);
    }

    /// The box right of the name of a row.
    fn slider(&self, row: &str) -> Rect {
        let name = self.find(|s| s == row);
        let value = |s: &str| s.ends_with(" mm") || s.ends_with(" °");
        let hit = |r: &Rect| (r.center().y - name.center().y).abs() < 4. && r.left() > name.right();
        let text = self.shown.iter().find(|(s, r)| value(s) && hit(r)).expect("no slider").1;
        // The narrowest thing at the number that can be dragged.
        let at = text.center();
        self.ctx.viewport(|v| {
            let all = v.prev_pass.widgets.layers().flat_map(|(_, w)| w);
            let bars = all.filter(|w| w.sense.senses_drag() && w.rect.contains(at)).map(|w| w.rect);
            bars.min_by(|a, b| a.width().total_cmp(&b.width())).expect("no slider")
        })
    }

    /// Drags a slider to a share of its range over several frames. The last movement comes with the release.
    fn drag(&mut self, row: &str, to: f32) {
        let bar = self.slider(row);
        // The handle is 10 wide and stays 2 from the edges.
        let at = |t: f32| pos2(bar.left() + 7. + t * (bar.width() - 14.), bar.center().y);
        self.frame(vec![Event::PointerMoved(at(0.5))]);
        self.frame(vec![Self::button(at(0.5), PointerButton::Primary, true)]);
        for k in 1..6 {
            let before = self.part().transform;
            self.frame(vec![Event::PointerMoved(at(0.5 + (to - 0.5) * k as f32 / 7.))]);
            assert_ne!(self.part().transform, before, "the shape follows the pointer");
        }
        self.frame(vec![Event::PointerMoved(at(to)), Self::button(at(to), PointerButton::Primary, false)]);
        self.frame(vec![]);
        self.frame(vec![]);
    }

    fn part(&self) -> &ModelVolume {
        self.app.editor.scene.model.objects[0].volumes.last().unwrap()
    }

    fn part_mut(&mut self) -> &mut ModelVolume {
        self.app.editor.scene.model.objects[0].volumes.last_mut().unwrap()
    }

    fn world(&self, copy: usize) -> Transformation {
        self.app.editor.scene.model.objects[0].instances[copy].transform.compose(self.part().transform)
    }

    /// The box around the last part in the world.
    fn bounds(&self) -> [[f64; 3]; 2] {
        let mut mesh = self.part().mesh.as_ref().clone();
        mesh.transform(self.world(0), true);
        let (min, max) = mesh.bounds();
        [min, max].map(|p| p.map(f64::from))
    }

    fn size(&self) -> [f64; 3] {
        let [min, max] = self.bounds();
        std::array::from_fn(|k| max[k] - min[k])
    }

    fn add_svg(&mut self) {
        self.app.add_svg(self.dir.path().join("square.svg"), Some(0), Kind::ModelPart, None).unwrap();
        self.settle();
    }

    fn add_text(&mut self) {
        self.app.begin_operation("gizmo_emboss");
        for _ in 0..2000 {
            self.frame(vec![]);
            if self.app.editor.scene.model.objects[0].volumes.len() > 1 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(self.app.message, "");
        self.settle();
        self.press("Advanced");
        self.settle();
    }

    fn settle(&mut self) {
        for _ in 0..3 {
            self.frame(vec![]);
        }
    }

    fn open(&self) -> Option<&'static str> {
        self.app.prepare.operation.as_ref().and_then(|(_, _, op)| op.tool())
    }

    /// Saves the project and opens it in a new window, with the panel of the last part.
    fn reopened(&self) -> Self {
        let path = self.dir.path().join(format!("{}.3mf", file_count(self)));
        crate::job::save_new(&path, &self.app.editor.scene.project().unwrap()).unwrap();
        let mut copy = Self::new();
        copy.app.editor = Editor::default();
        copy.app.editor.load(&path).unwrap();
        copy.app.editor.scene.selected = [0].into();
        copy.app.editor.scene.focus = Some(copy.part().id);
        copy
    }
}

fn file_count(bench: &Bench) -> usize {
    std::fs::read_dir(bench.dir.path()).unwrap().count()
}

fn near<const N: usize>(a: [f64; N], b: [f64; N], by: f64) {
    assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < by), "{a:?} {b:?}");
}

#[test]
fn delete_takes_away_the_selected_ears_and_undo_keeps_the_tool() {
    let mut b = Bench::new();
    for x in 0..3 {
        let ear = orca_model::BrimPoint { pos: [x as f32, 0., 0.], head_front_radius: 1. };
        b.app.editor.scene.model.objects[0].brim_points.push(ear);
    }
    b.app.begin_operation("gizmo_brim_ears");
    let Some((_, _, Operation::Ears(ears::Tool { selected, .. }))) = &mut b.app.prepare.operation else { panic!() };
    *selected = vec![0, 2];
    b.key(Key::Delete, Modifiers::NONE);
    let objects = &b.app.editor.scene.model.objects;
    assert_eq!(objects.len(), 1);
    assert_eq!(objects[0].brim_points.iter().map(|p| p.pos[0]).collect::<Vec<_>>(), [1.]);
    b.undo();
    assert_eq!(b.app.editor.scene.model.objects[0].brim_points.len(), 3);
    assert_eq!(b.open(), Some("gizmo_brim_ears"));
}

#[test]
fn the_corners_get_ears_in_one_edit() {
    let mut b = Bench::new();
    b.app.begin_operation("gizmo_brim_ears");
    b.settle();
    let ears = |b: &Bench| b.app.editor.scene.model.objects[0].brim_points.len();
    b.press("Auto-generate");
    assert_eq!(ears(&b), 4);
    b.undo();
    assert_eq!(ears(&b), 0);
}

#[test]
fn undo_works_in_the_panels_and_can_take_their_part_away() {
    for (add, tool) in [(Bench::add_svg as fn(&mut Bench), "svg"), (Bench::add_text, "gizmo_emboss")] {
        let mut b = Bench::new();
        add(&mut b);
        let place = b.part().transform;
        b.drag("Rotation", 0.6);
        assert_ne!(b.part().transform, place);
        b.undo();
        assert_eq!(b.part().transform, place);
        assert_eq!(b.open(), Some(tool));
        b.find(|s| s == "0.00 °");
        if tool == "gizmo_emboss" {
            // The keys belong to a field that is being typed in.
            b.press("Embossed text");
            b.undo();
            assert_eq!(b.app.editor.scene.model.objects[0].volumes.len(), 2);
            b.press("Advanced");
        }
        b.undo();
        assert_eq!(b.app.editor.scene.model.objects[0].volumes.len(), 1);
        assert_eq!((b.open(), b.app.message.as_str()), (None, ""));
    }
}

#[test]
fn undo_past_an_emptied_text_leaves_no_message() {
    let mut b = Bench::new();
    b.add_text();
    let Some((_, _, Operation::Text(tool))) = &mut b.app.prepare.operation else { panic!() };
    tool.text.clear();
    b.undo();
    assert_eq!((b.open(), b.app.message.as_str()), (None, ""));
}

#[test]
fn a_style_with_another_font_makes_the_letters_of_that_font_at_once() {
    let style = |b: &mut Bench, active: usize| {
        // Each platform describes a font in its own way.
        let catalog = fonts::Catalog::discover(b.dir.path());
        let settings = &mut b.app.desktop.config.settings;
        settings["font"] = serde_json::json!({ "active_font": active.to_string() });
        // Windows groups the weights of a font apart.
        let ubuntu = if cfg!(windows) { "Ubuntu Light" } else { "Ubuntu" };
        for (k, font) in [(1, ubuntu), (2, "Hack")] {
            settings[format!("font:{k}")] = serde_json::json!({
                "name": format!("Style {k}"), "descriptor": catalog.regular(font).unwrap().descriptor(),
                "line_height": "10.000000", "depth": "1.000000",
            });
        }
        b.add_text();
        b.part().mesh.vertices().to_vec()
    };
    let hack = style(&mut Bench::new(), 2);
    let mut b = Bench::new();
    assert_ne!(style(&mut b, 1), hack);
    b.press("Style 1");
    b.press("Style 2");
    assert_eq!(b.part().text_configuration.as_ref().unwrap().name, "Style 2");
    assert_eq!(b.part().mesh.vertices(), hack);
}

#[test]
fn a_mirrored_drawing_turns_the_way_that_is_asked_and_stays_there() {
    for mirror_instance in [false, true] {
        for axis in 0..2 {
            let mut b = Bench::new();
            b.add_svg();
            let mut m = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
            m[axis][axis] = -1.;
            let m = Transformation::from_linear(m);
            let o = &mut b.app.editor.scene.model.objects[0];
            let t = if mirror_instance { &mut o.instances[0].transform } else { &mut o.volumes[1].transform };
            *t = t.compose(m);
            b.app.editor.revision += 1;
            b.settle();
            b.drag("Rotation", 7. / 12.);
            let mut angles = vec![emboss::angle(b.world(0))];
            for _ in 0..3 {
                b.press("+");
                angles.push(emboss::angle(b.world(0)));
            }
            assert!(angles.iter().all(|a| (a - 30.).abs() < 0.01), "{mirror_instance} {axis} {angles:?}");
        }
    }
}

#[test]
fn the_distance_does_not_add_up_without_a_surface_below() {
    let mut b = Bench::new();
    b.add_svg();
    // Beside the cube.
    let mut place = b.part().transform;
    place.set_offset([60., 0., 10.]);
    b.part_mut().transform = place;
    b.app.editor.revision += 1;
    b.settle();
    // The range is twice the depth of 10 mm to both sides.
    b.drag("From surface", 0.5125);
    let mut heights = vec![b.part().transform.offset()[2]];
    for _ in 0..3 {
        b.press("+");
        heights.push(b.part().transform.offset()[2]);
    }
    assert!(heights.iter().all(|z| (z - 10.5).abs() < 1e-3), "{heights:?}");
    // The depth is 13 mm now.
    b.drag("From surface", 0.5 + 1. / 52.);
    assert!((b.part().transform.offset()[2] - 11.).abs() < 1e-3);
}

#[test]
fn dragging_a_slider_is_one_step() {
    let cases = [
        (Bench::add_svg as fn(&mut Bench), &["Rotation", "From surface", "Size"][..]),
        (Bench::add_text, &["Rotation", "From surface"]),
    ];
    for (add, rows) in cases {
        for row in rows {
            let mut b = Bench::new();
            add(&mut b);
            let place = b.part().transform;
            b.drag(row, 0.65);
            assert_ne!(b.part().transform, place, "{row}");
            b.app.editor.command("undo").unwrap();
            assert_eq!(b.part().transform, place, "{row}");
            // Another drag is another step.
            b.settle();
            b.drag(row, 0.6);
            let first = b.part().transform;
            b.drag(row, 0.7);
            b.app.editor.command("undo").unwrap();
            assert_eq!(b.part().transform, first, "{row}");
        }
    }
}

#[test]
fn a_drawing_that_hangs_over_an_edge_keeps_its_size_when_it_is_opened_again() {
    let mut b = Bench::new();
    b.add_svg();
    let mut place = b.part().transform;
    let [x, y, z] = place.offset();
    place.set_offset([x + 12., y, z]);
    b.part_mut().transform = place;
    b.app.editor.revision += 1;
    b.settle();
    let label = b.find(|s| s == "Use surface");
    b.click(pos2(label.left() + 126., label.center().y), PointerButton::Primary);
    assert!(b.part().emboss_shape.as_ref().unwrap().use_surface);
    assert!(b.size()[0] < 15., "it is cut at the edge");
    for mut b in [b.reopened(), b] {
        let cut = b.size();
        b.app.prepare.operation = None;
        b.app.edit_svg();
        b.settle();
        b.find(|s| s == "25.40 x 25.40 mm");
        // Making it again changes the thickness only.
        b.press("+");
        near(b.size(), [cut[0], cut[1], cut[2] + 1.], 1e-3);
    }
}

#[test]
fn the_size_of_a_drawing_counts_the_scale_of_its_part() {
    let mut b = Bench::new();
    b.add_svg();
    let place = b.part().transform;
    b.part_mut().transform = place.compose(emboss::scaling([2., 3., 1.]));
    b.app.editor.revision += 1;
    b.settle();
    b.find(|s| s == "50.80 x 76.20 mm");
    b.press("+");
    near(b.size(), [50.8, 76.2, 11.], 1e-3);
    // 5 to 100 mm wide.
    b.drag("Size", 0.6);
    near(b.size(), [62., 93., 11.], 1e-3);
    b.find(|s| s == "62.00 x 93.00 mm");
    // A stretched drawing turns without leaning over.
    b.drag("Rotation", 0.75);
    near(b.size(), [93., 62., 11.], 1e-3);
    // The mesh has the size of the drawing, and the place of the part the rest.
    let (min, max) = b.part().mesh.bounds();
    near([f64::from(max[0] - min[0]), f64::from(max[1] - min[1])], [25.4, 25.4], 1e-3);
    // And after opening the file.
    let mut copy = b.reopened();
    copy.app.edit_svg();
    copy.settle();
    copy.find(|s| s == "62.00 x 93.00 mm");
    copy.press("+");
    near(copy.size(), [93., 62., 12.], 1e-3);
}

#[test]
fn a_part_stays_where_it_is_when_it_is_edited_after_opening_the_file() {
    for (add, step) in [(Bench::add_svg as fn(&mut Bench), 1.), (Bench::add_text, 0.1)] {
        let mut b = Bench::new();
        add(&mut b);
        b.drag("Rotation", 0.55);
        let [min, max] = b.bounds();
        let once = b.reopened();
        // Saved again without a change.
        let twice = once.reopened();
        for mut copy in [once, twice] {
            near(copy.bounds()[0], min, 1e-3);
            let scene = &copy.app.editor.scene;
            assert!(scene.model.objects[0].volumes[1].emboss_shape.as_ref().unwrap().fix_3mf_transform.is_some());
            if step == 1. {
                copy.app.edit_svg();
            } else {
                copy.app.begin_operation("gizmo_emboss");
                for _ in 0..2000 {
                    copy.frame(vec![]);
                    if copy.shown.iter().any(|(s, _)| s == "Done") {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            }
            copy.settle();
            // The last of the rows with a stepper is the depth.
            copy.press("+");
            let [low, high] = copy.bounds();
            near(low, min, 1e-3);
            near(high, [max[0], max[1], max[2] + step], 1e-3);
            assert!(copy.part().emboss_shape.as_ref().unwrap().fix_3mf_transform.is_none());
        }
    }
}

#[test]
fn facing_the_camera_keeps_the_size_and_the_mirroring() {
    let mut b = Bench::new();
    b.add_svg();
    let place = b.part().transform;
    b.part_mut().transform = place.compose(emboss::scaling([-2., 0.5, 1.]));
    b.app.editor.revision += 1;
    b.settle();
    b.press("Face the camera");
    let world = b.world(0);
    let eye = b.app.camera.rotation().transpose().transform_vector3(glam::Vec3::Z).as_dvec3();
    assert!(emboss::axis(world, 2).dot(eye) > 0.999);
    near([0, 1, 2].map(|k| emboss::axis(world, k).length()), [2., 0.5, 1.], 1e-6);
    assert!(mirrored(world));
    b.find(|s| s == "50.80 x 12.70 mm");
}

impl Bench {
    /// Where a point of the world is on the screen.
    fn on_screen(&self, p: DVec3) -> Pos2 {
        let size = self.app.previous_size.unwrap();
        let rect = Rect::from_min_max((SCREEN - vec2(size.x, size.y)).to_pos2(), SCREEN.to_pos2());
        let q = self.app.camera.matrix(size).project_point3(p.as_vec3());
        rect.center() + vec2(q.x, -q.y) * rect.size() * 0.5
    }

    fn add_here(&mut self) {
        self.app.emboss_fonts.chosen_drawing = Some(|| {
            let path = std::env::temp_dir().join(format!("orca-square-{}.svg", std::process::id()));
            std::fs::write(&path, SQUARE).unwrap();
            Some(path)
        });
        self.app.add_emboss(Some(Kind::ModelPart), false);
        let _ = std::fs::remove_file(std::env::temp_dir().join(format!("orca-square-{}.svg", std::process::id())));
        assert_eq!(self.app.editor.scene.model.objects[0].volumes.len(), 2);
    }
}

#[test]
fn a_part_goes_where_the_menu_was_opened() {
    for turned in [1., -1.] {
        let mut b = Bench::new();
        let o = &mut b.app.editor.scene.model.objects[0];
        let mut second = o.instances[0].transform.compose(emboss::scaling([turned, 1., 1.]));
        let [x, y, z] = second.offset();
        emboss::turn(&mut second, Transformation::default(), 90.);
        second.set_offset([x + 45., y, z]);
        o.add_instance(second);
        b.app.editor.scene.start_assembly();
        b.app.editor.revision += 1;
        b.app.camera.view("view_top");
        b.app.camera.target = glam::Vec3::new(x as f32 + 20., y as f32, 10.);
        b.app.camera.zoom = 6.;
        b.settle();
        let object = &b.app.editor.scene.model.objects[0];
        let height = object.instance_bounding_box(&object.instances[1], false).max[2];
        let point = DVec3::new(x + 48., y + 2., height);
        let at = b.on_screen(point);
        b.click(at, PointerButton::Secondary);
        assert!(b.app.prepare.clicked.is_some());
        b.add_here();
        let world = b.world(1);
        near(world.offset(), point.to_array(), 0.1);
        assert!(emboss::axis(world, 2).z > 0.999, "{world:?}");
    }
}

#[test]
fn a_menu_of_the_list_does_not_use_an_old_click() {
    let mut b = Bench::new();
    let [x, y, _] = b.app.editor.scene.model.objects[0].bounding_box_exact().center();
    b.app.camera.view("view_top");
    b.app.camera.target = glam::Vec3::new(x as f32, y as f32, 10.);
    b.app.camera.zoom = 6.;
    b.settle();
    let at = b.on_screen(DVec3::new(x + 3., y + 3., 20.));
    b.click(at, PointerButton::Secondary);
    assert!(b.app.prepare.clicked.is_some());
    b.key(Key::Escape, Modifiers::NONE);
    b.app.editor.scene.selected = [0].into();
    let o = &mut b.app.editor.scene.model.objects[0];
    o.translate_instances([30., 0., 0.]);
    b.app.editor.revision += 1;
    b.app.show_objects(true);
    b.settle();
    let row = b.find(|s| s.starts_with("20mm_cube")).center();
    b.click(row, PointerButton::Secondary);
    b.add_here();
    // The original looks for the middle in whole pixels, and one is a sixth of a millimetre here.
    near(b.world(0).offset(), [x + 30., y, 20.], 0.17);
}

#[test]
fn a_drawing_without_its_file_keeps_a_name() {
    let mut b = Bench::new();
    b.add_svg();
    let label = b.find(|s| s == ".svg");
    // The arrow of the file menu is right of the reload button.
    b.click(pos2(label.right() + 53., label.center().y), PointerButton::Primary);
    b.press("Forget the file path");
    assert_eq!(b.part().emboss_shape.as_ref().unwrap().svg_file.as_ref().unwrap().path, "");
    b.press("+");
    assert_eq!(b.part().name, "square");
    b.part_mut().name.clear();
    b.press("+");
    assert_eq!(b.part().name, "SVG shape");
}

#[test]
fn a_press_on_the_object_paints_and_one_beside_it_turns_the_view() {
    let mut b = Bench::new();
    b.app.action("gizmo_fdm_supports", &b.ctx.clone());
    b.settle();
    let painted = |b: &Bench| !b.part().supported_facets.is_empty();
    let [min, max] = b.bounds().map(DVec3::from);
    let on = b.on_screen(((min + max) / 2.).with_z(max.z));
    let aside = b.on_screen(max.with_z(0.)) + vec2(200., 0.);
    let press = |pos, pressed| Bench::button(pos, PointerButton::Primary, pressed);
    let view = b.app.camera.yaw;
    b.frame(vec![Event::PointerMoved(on)]);
    b.frame(vec![press(on, true)]);
    assert!(painted(&b), "a press paints at once");
    b.frame(vec![Event::PointerMoved(on + vec2(30., 0.))]);
    b.frame(vec![Event::PointerMoved(aside)]);
    b.frame(vec![press(aside, false)]);
    b.settle();
    assert_eq!(b.app.camera.yaw, view);
    b.undo();
    assert!(!painted(&b), "a stroke is one step");
    b.frame(vec![Event::PointerMoved(on)]);
    b.frame(vec![press(on, true), press(on, false)]);
    b.settle();
    assert!(painted(&b), "a click within one frame paints");
    b.undo();
    b.frame(vec![Event::PointerMoved(aside)]);
    b.frame(vec![press(aside, true)]);
    for k in 1..5 {
        b.frame(vec![Event::PointerMoved(aside.lerp(on, k as f32 / 4.))]);
    }
    b.frame(vec![press(on, false)]);
    assert!(!painted(&b));
    assert_ne!(b.app.camera.yaw, view);
}

#[test]
fn a_style_is_dragged_to_another_place_and_stays_there() {
    let mut b = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    b.app.desktop.path = Some(folder.path().join("OrcaSlicer.conf"));
    b.app.desktop.baseline = b.app.desktop.config.settings.clone();
    b.add_text();
    let names = |b: &Bench| -> Vec<String> {
        b.app.emboss_fonts.styles.as_ref().unwrap().items.iter().map(|s| s.config.name.clone()).collect()
    };
    let before = names(&b);
    let (first, third) = (before[0].clone(), before[2].clone());
    let row = b.find(|s| s == "Style").center();
    // The name of the style is in the box next to it.
    let list = b.shown.iter().find(|(s, r)| *s == first && (r.center().y - row.y).abs() < 4.).unwrap().1.center();
    b.click(list, PointerButton::Primary);
    let at = |b: &Bench, name: &str| b.shown.iter().rfind(|(s, _)| s == name).unwrap().1.center();
    let (from, to) = (at(&b, &first), at(&b, &third));
    b.frame(vec![Event::PointerMoved(from)]);
    b.frame(vec![Bench::button(from, PointerButton::Primary, true)]);
    for k in 1..=10 {
        b.frame(vec![Event::PointerMoved(from + (to - from) * k as f32 / 10.)]);
    }
    for _ in 0..3 {
        b.frame(vec![]);
    }
    b.frame(vec![Bench::button(to, PointerButton::Primary, false)]);
    b.frame(vec![]);
    let after = names(&b);
    assert_eq!(after[..3], [before[1].clone(), third, first]);
    assert_eq!(b.app.desktop.config.settings["font:3"]["name"], after[2].as_str());
}

#[test]
fn a_dropped_drawing_goes_on_the_object_under_the_pointer_or_on_the_bed() {
    let mut b = Bench::new();
    let drop = |b: &mut Bench, at: Pos2| {
        b.frame(vec![Event::PointerMoved(at)]);
        let path = Some(b.dir.path().join("square.svg"));
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)),
            dropped_files: vec![egui::DroppedFile { path, ..Default::default() }],
            ..Default::default()
        };
        let _ = b.ctx.run(raw, |ctx| b.app.draw(ctx, None));
        std::thread::sleep(std::time::Duration::from_millis(110));
        b.frame(vec![]);
        b.frame(vec![]);
        assert!(matches!(b.app.prepare.operation, Some((_, _, Operation::Svg(_)))));
    };
    let cube = b.on_screen(DVec3::from(b.app.editor.scene.model.objects[0].instances[0].transform.offset()));
    drop(&mut b, cube);
    let objects = &b.app.editor.scene.model.objects;
    assert_eq!((objects.len(), objects[0].volumes.len()), (1, 2));
    assert_eq!(objects[0].volumes[1].name, "square");
    drop(&mut b, cube + vec2(0., 300.));
    let objects = &b.app.editor.scene.model.objects;
    assert_eq!((objects.len(), objects[1].name.as_str()), (2, "square"));
}
