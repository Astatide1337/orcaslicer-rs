//! What the menus of the object list do to objects, and the small dialogs they open:
//! `ObjectList::order_objects`, `Plater::set_number_of_copies`, `convert_unit` and `replace_all_with_stl`.
use crate::{App, controls, scene::Scene};
use eframe::egui::*;
use orca_model::{ConversionType, Model, ModelVolume};
use std::path::{Path, PathBuf};

/// `ObjectOrder`
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Order {
    Name,
    Filament,
    Height,
    Size,
}

pub enum Dialog {
    /// The number of instances being asked for.
    Copies(i32),
    /// A title and a text to read.
    Report(&'static str, String),
    /// The notice after a modifier is added, and whether it is not to come again.
    Modifier(bool),
}

/// `wxCmpNatural`: digits compare as numbers, everything else without regard to case.
fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    fn parts(s: &str) -> Vec<(u128, String)> {
        let mut out = vec![];
        let mut rest = s;
        while !rest.is_empty() {
            let digit = rest.starts_with(|c: char| c.is_ascii_digit());
            let end = rest.find(|c: char| c.is_ascii_digit() != digit).unwrap_or(rest.len());
            let (head, tail) = rest.split_at(end);
            out.push(match digit {
                true => (head.parse().unwrap_or(u128::MAX), String::new()),
                false => (u128::MAX, head.to_lowercase()),
            });
            rest = tail;
        }
        out
    }
    parts(a).cmp(&parts(b))
}

/// Reads the first part of a model file.
fn read_part(path: &Path) -> Result<ModelVolume, String> {
    let mut m = Model::default();
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("obj")) {
        orca_project::load_obj(&mut m, path, None).map_err(|e| e.to_string())?;
    } else {
        orca_project::load_stl(&mut m, path, None, 80).map_err(|e| e.to_string())?;
    }
    m.objects.into_iter().flat_map(|o| o.volumes).next().ok_or_else(|| "Empty file".into())
}

impl Scene {
    /// Puts the objects of the current plate, or of every plate, in order. Choosing the order they
    /// already have reverses it. Returns whether anything moved.
    pub(crate) fn order_objects(&mut self, order: Order, all: bool) -> bool {
        let value = |i: usize| {
            let o = &self.model.objects[i];
            match order {
                Order::Name => 0.,
                Order::Filament => f64::from(o.config.int("extruder").unwrap_or(1)),
                Order::Height => o.instance_bounding_box(&o.instances[0], false).max[2],
                Order::Size => {
                    let b = o.instance_bounding_box(&o.instances[0], false);
                    (0..3).map(|a| b.max[a] - b.min[a]).product()
                }
            }
        };
        let count = self.model.objects.len();
        let sorted = |descending: bool| {
            let mut places: Vec<usize> = (0..count).collect();
            for plate in 0..self.plates.plates.len() {
                if !all && plate != self.current {
                    continue;
                }
                let slots: Vec<usize> =
                    (0..count).filter(|&i| self.plates.find_instance((i, 0)) == Some(plate)).collect();
                let mut held = slots.clone();
                held.sort_by(|&a, &b| {
                    let (a, b) = if descending { (b, a) } else { (a, b) };
                    match order {
                        Order::Name => natural(&self.model.objects[a].name, &self.model.objects[b].name),
                        _ => value(a).total_cmp(&value(b)),
                    }
                });
                for (slot, object) in slots.into_iter().zip(held) {
                    places[slot] = object;
                }
            }
            places
        };
        let unchanged: Vec<usize> = (0..count).collect();
        let mut places = sorted(false);
        if places == unchanged {
            places = sorted(true);
        }
        if places == unchanged {
            return false;
        }
        let selected: Vec<_> = self.selected.iter().map(|&i| self.model.objects[i].id).collect();
        let mut held: Vec<_> = std::mem::take(&mut self.model.objects).into_iter().map(Some).collect();
        self.model.objects = places.into_iter().filter_map(|i| held[i].take()).collect();
        self.selected = (0..count).filter(|&i| selected.contains(&self.model.objects[i].id)).collect();
        true
    }

    /// The volumes a command works on: the chosen parts, or all parts of the selected objects.
    fn chosen_volumes(&self) -> Vec<(usize, Vec<usize>)> {
        let chosen = self.chosen();
        self.selected
            .iter()
            .filter_map(|&i| {
                let o = self.model.objects.get(i)?;
                let mut parts: Vec<usize> =
                    (0..o.volumes.len()).filter(|&j| chosen.contains(&o.volumes[j].id)).collect();
                if parts.is_empty() {
                    parts = (0..o.volumes.len()).collect();
                }
                Some((i, parts))
            })
            .collect()
    }

    /// Whether `append_menu_items_convert_unit` offers this conversion: none of the chosen parts has
    /// had it already, and only converted parts are restored.
    pub(crate) fn can_convert(&self, conversion: ConversionType) -> bool {
        let volumes = self.chosen_volumes();
        !volumes.is_empty()
            && volumes.iter().all(|(i, parts)| {
                parts.iter().all(|&j| {
                    let s = &self.model.objects[*i].volumes[j].source;
                    match conversion {
                        ConversionType::FromInch => !s.from_inches,
                        ConversionType::ToInch => s.from_inches,
                        ConversionType::FromMeter => !s.from_meters,
                        ConversionType::ToMeter => s.from_meters,
                    }
                })
            })
    }

    /// Converted objects replace the old ones at the end of the list, selected.
    pub(crate) fn convert_units(&mut self, conversion: ConversionType) {
        let targets = self.chosen_volumes();
        let mut converted = vec![];
        for (i, parts) in targets.into_iter().rev() {
            let old = self.model.objects.remove(i);
            let parts = if parts.len() == old.volumes.len() { vec![] } else { parts };
            let mut new = old.convert_units(conversion, &parts, i);
            if new.auto_drop {
                new.ensure_on_bed(false);
            }
            converted.push(new);
        }
        let first = self.model.objects.len();
        self.model.objects.extend(converted.into_iter().rev());
        self.selected = (first..self.model.objects.len()).collect();
        self.focus = None;
    }

    /// Makes the selected object have `count` instances; none removes it.
    pub(crate) fn set_instances(&mut self, count: usize) -> Result<(), String> {
        let &i = self.selected.first().ok_or("Select an object")?;
        if count == 0 {
            self.model.objects.remove(i);
            self.selected.clear();
        } else {
            let step = self.instance_offset();
            let o = &mut self.model.objects[i];
            while o.instances.len() < count {
                let t = o.instances.last().ok_or("Missing instance")?.transform;
                o.add_instance(t).translate([step, step, 0.]);
            }
            o.instances.truncate(count);
        }
        // The original leaves the last of several copies selected.
        let object = self.selected.first().and_then(|&i| self.model.objects.get(i));
        self.focus = object.filter(|o| o.instances.len() > 1).and_then(|o| Some(o.instances.last()?.id));
        Ok(())
    }

    /// Puts the file in the place of a part, which keeps its kind, settings and position.
    pub(crate) fn replace_volume(&mut self, object: usize, part: usize, path: &Path) -> Result<(), String> {
        let mut v = read_part(path)?;
        let o = self.model.objects.get_mut(object).ok_or("Missing object")?;
        let old = o.volumes.get(part).ok_or("Missing part")?;
        v.kind = old.kind;
        v.config = old.config.clone();
        v.transform = old.transform;
        if o.volumes.len() == 1 {
            o.input_file = path.to_string_lossy().into_owned();
        }
        if self.focus == Some(old.id) {
            self.focus = Some(v.id);
        }
        o.volumes[part] = v;
        if o.auto_drop {
            o.ensure_on_bed(false);
        }
        Ok(())
    }

    /// Every chosen part that was read from a file takes the file of the same name in `folder`.
    fn replacements(&self, folder: &Path) -> Vec<(usize, usize, String, Result<PathBuf, &'static str>)> {
        let mut found = vec![];
        for (i, parts) in self.chosen_volumes() {
            for j in parts {
                let v = &self.model.objects[i].volumes[j];
                if v.source.input_file.is_empty() {
                    continue;
                }
                let input = Path::new(&v.source.input_file);
                let new = folder.join(input.file_name().unwrap_or_default());
                let new = if new == input {
                    Err("✖ Skipped %s: same file.\n")
                } else if !new.exists() {
                    Err("✖ Skipped %s: file does not exist.\n")
                } else {
                    Ok(new)
                };
                found.push((i, j, v.name.clone(), new));
            }
        }
        found
    }
}

impl App {
    /// `ObjectList::load_generic_subobject`: shows the object list and says where the settings are.
    pub(crate) fn modifier_added(&mut self) {
        self.show_objects(true);
        let seen = &self.desktop.config.settings["app"]["do_not_show_modifer_tips"];
        if seen.as_str().is_none_or(str::is_empty) && seen.as_bool() != Some(true) {
            self.prepare.list_dialog = Some(Dialog::Modifier(false));
        }
    }

    /// `replace_all_with_stl`: asks for a folder and reports what was replaced.
    pub(crate) fn replace_all(&mut self) {
        match crate::dialog::folder() {
            Ok(Some(folder)) => self.replace_from(&folder),
            Ok(None) => {}
            Err(e) => self.message = e,
        }
    }

    fn replace_from(&mut self, folder: &Path) {
        let found = self.editor.scene.replacements(folder);
        let mut status = format!("{}{}\n\n", self.tr("Replaced with 3D files from directory:\n"), folder.display());
        let cat = &self.cat;
        let result = self.editor.edit(|s| {
            for (i, j, name, new) in found {
                let line = match new
                    .and_then(|p| s.replace_volume(i, j, &p).map_err(|_| "✖ Skipped %s: failed to replace.\n"))
                {
                    Ok(()) => "✔ Replaced %s.\n",
                    Err(line) => line,
                };
                status += &cat.tr(line).replacen("%s", &name, 1);
            }
            Ok(())
        });
        match result {
            Ok(()) => self.prepare.list_dialog = Some(Dialog::Report("Replaced volumes", status)),
            Err(e) => self.message = e,
        }
        self.view = None;
    }

    pub(crate) fn list_dialog(&mut self, ctx: &Context) {
        let Some(mut dialog) = self.prepare.list_dialog.take() else { return };
        let mut ok = false;
        let response = controls::Modal::new(Id::new("list-dialog")).show(ctx, |ui| {
            match &mut dialog {
                Dialog::Copies(count) => {
                    controls::title(ui, self.tr("Copies of the selected object"));
                    ui.horizontal(|ui| {
                        ui.label(self.tr("Number of copies:"));
                        spin(ui, count);
                    });
                    ui.add_space(6.);
                    ui.separator();
                }
                Dialog::Modifier(hide) => {
                    controls::title(ui, self.tr("Add Modifier"));
                    ui.label(self.tr("Switch to per-object setting mode to edit modifier settings."));
                    ui.add_space(10.);
                    controls::tick(ui, hide, self.tr("Don't show again"));
                }
                Dialog::Report(title, text) => {
                    controls::title(ui, self.tr(title));
                    ui.label(text.as_str());
                }
            }
            controls::answers(ui, |ui| {
                if matches!(dialog, Dialog::Copies(_)) {
                    // The system dialog of the original: two plain buttons, the refusal first.
                    if controls::other(ui, true, self.tr("Cancel")).clicked() {
                        ui.close();
                    }
                    ok = controls::other(ui, true, self.tr("OK")).clicked();
                } else {
                    ok = controls::main(ui, true, self.tr("OK")).clicked();
                }
                ok |= ui.input(|i| i.key_pressed(Key::Enter));
            });
        });
        if let Dialog::Modifier(true) = dialog
            && (ok || response.should_close())
        {
            self.desktop.config.settings["app"]["do_not_show_modifer_tips"] = "1".into();
        }
        if let Dialog::Copies(count) = dialog
            && ok
        {
            let count = usize::try_from(count).unwrap_or_default();
            if let Err(e) = self.editor.edit(|s| s.set_instances(count)) {
                self.message = e;
            }
            self.view = None;
        } else if !ok && !response.should_close() {
            self.prepare.list_dialog = Some(dialog);
        }
    }
}

/// The spin box of `wxGetNumberFromUser`: the number, selected on opening, and its two buttons.
fn spin(ui: &mut Ui, value: &mut i32) {
    let line = crate::look::Look::of(ui).line;
    Frame::new().stroke(Stroke::new(1., line)).inner_margin(2).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 0.;
        let id = ui.make_persistent_id("copies");
        let typed = ui.data(|d| d.get_temp::<String>(id));
        let mut text = typed.unwrap_or_else(|| value.to_string());
        let edit = TextEdit::singleline(&mut text).id(id).frame(false).desired_width(40.).margin(vec2(6., 6.));
        let field = ui.add(edit);
        let mut keep = field.has_focus();
        if field.changed() {
            *value = text.trim().parse().unwrap_or(0).clamp(0, 1000);
        }
        // Not drawn in the pass before this one: the box has just opened.
        let (seen, pass) = (id.with("seen"), ui.ctx().cumulative_pass_nr());
        if !ui.is_sizing_pass() {
            if ui.data(|d| d.get_temp::<u64>(seen)).is_none_or(|last| last + 1 < pass) {
                controls::select_all(ui, &field, &text);
            }
            ui.data_mut(|d| d.insert_temp(seen, pass));
        }
        for (label, step) in [("−", -1), ("+", 1)] {
            if ui.add(Button::new(label).frame(false).min_size(Vec2::splat(30.))).clicked() {
                *value = (*value + step).clamp(0, 1000);
                keep = false;
            }
        }
        ui.data_mut(|d| match keep {
            true => d.insert_temp(id, text),
            false => d.remove::<String>(id),
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two_cubes() -> (tempfile::TempDir, App) {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new(root.path());
        let cube = Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj");
        app.editor.load(cube).unwrap();
        app.editor.load(cube).unwrap();
        app.editor.scene.model.objects[0].name = "part10".into();
        app.editor.scene.model.objects[1].name = "part9".into();
        (root, app)
    }
    fn names(app: &App) -> Vec<&str> {
        app.editor.scene.model.objects.iter().map(|o| o.name.as_str()).collect()
    }

    #[test]
    fn objects_order_by_name_and_reverse_when_already_in_order() {
        let (_root, mut app) = two_cubes();
        app.editor.scene.selected = [0].into();
        assert!(app.editor.scene.order_objects(Order::Name, true));
        assert_eq!(names(&app), ["part9", "part10"]);
        // The selection stays on its object.
        assert_eq!(app.editor.scene.selected, [1].into());
        assert!(app.editor.scene.order_objects(Order::Name, true));
        assert_eq!(names(&app), ["part10", "part9"]);
    }

    #[test]
    fn instances_and_units_change() {
        let (_root, mut app) = two_cubes();
        let s = &mut app.editor.scene;
        s.selected = [0].into();
        s.set_instances(3).unwrap();
        assert_eq!(s.model.objects[0].instances.len(), 3);
        assert_eq!(s.focus(), Some(s.model.objects[0].instances[2].id));
        assert!(s.instance_picked());
        s.set_instances(1).unwrap();
        assert_eq!(s.model.objects[0].instances.len(), 1);
        assert!(!s.instance_picked());
        assert!(s.can_convert(ConversionType::FromInch));
        assert!(!s.can_convert(ConversionType::ToInch));
        s.convert_units(ConversionType::FromInch);
        assert_eq!(names(&app), ["part9", "part10"]);
        let s = &mut app.editor.scene;
        let size = s.model.objects[1].bounding_box_exact();
        assert!((size.max[0] - size.min[0] - 508.).abs() < 1e-3);
        assert!(s.can_convert(ConversionType::ToInch) && !s.can_convert(ConversionType::FromInch));
        s.set_instances(0).unwrap();
        assert_eq!(names(&app), ["part9"]);
    }

    #[test]
    fn replacing_from_a_folder_reports_each_part() {
        let (root, mut app) = two_cubes();
        app.editor.scene.selected = [0, 1].into();
        app.editor.scene.model.objects[1].volumes[0].source.input_file = "/nowhere/gone.stl".into();
        let cube = Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj");
        std::fs::copy(cube, root.path().join("20mm_cube.obj")).unwrap();
        app.replace_from(root.path());
        let Some(Dialog::Report(_, status)) = &app.prepare.list_dialog else { panic!() };
        assert!(status.contains("✔ Replaced"), "{status}");
        assert!(status.contains("file does not exist"), "{status}");
    }

    #[test]
    fn a_modifier_is_followed_by_its_notice_until_it_is_turned_off() {
        let (_root, mut app) = two_cubes();
        app.modifier_added();
        assert!(matches!(app.prepare.list_dialog.take(), Some(Dialog::Modifier(false))));
        assert!(app.prepare.object_settings);
        app.desktop.config.settings["app"]["do_not_show_modifer_tips"] = "1".into();
        app.modifier_added();
        assert!(app.prepare.list_dialog.is_none());
    }
}
