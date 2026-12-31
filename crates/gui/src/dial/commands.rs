//! `NativeCommands.cpp`
use super::*;

pub struct Command {
    pub key: &'static str,
    pub title: &'static str,
    pub group: &'static str,
    pub input: Input,
    pub icon: &'static str,
    files: &'static str,
}
pub fn catalogue() -> impl Iterator<Item = Command> {
    include_str!("commands.tsv").lines().map(|line| {
        let mut f = line.split('\t');
        let mut next = || f.next().unwrap_or_default();
        let (key, title, group) = (next(), next(), next());
        let input = match next() {
            "percent" => Input::Percent,
            "tab" => Input::Tab,
            _ => Input::None,
        };
        Command { key, title, group, input, icon: next(), files: next() }
    })
}
/// The layer at a percentage of all layers.
pub fn layer(percent: &str, last: usize) -> usize {
    let percent = percent.parse::<f64>().unwrap_or(50.).clamp(0., 100.);
    (percent / 100. * last as f64).round() as usize
}

impl App {
    fn show_prepare(&mut self) {
        self.home = false;
        self.preview.active = false;
    }
    /// A command on the selected objects, with the message for an empty selection.
    fn object_command(&mut self, id: &'static str, ctx: &Context) -> Option<&'static str> {
        self.show_prepare();
        if !self.enabled(id) {
            return Some("Select an object first.");
        }
        self.action(id, ctx);
        None
    }
    fn edit_selected(&mut self, f: impl FnOnce(&mut scene::Scene) -> Result<(), String>) -> Option<&'static str> {
        self.show_prepare();
        if self.editor.scene.selected.is_empty() {
            return Some("Select an object first.");
        }
        if let Err(e) = self.editor.edit(f) {
            self.message = e;
        }
        self.view = None;
        None
    }
    /// Runs a command of the catalogue. Returns what the user has to know.
    pub fn command(&mut self, key: &'static str, param: &str, ctx: &Context) -> Option<&'static str> {
        use orca_calibration::Mode as Test;
        let test = |app: &mut Self, mode| {
            app.show_prepare();
            if app.job.is_none() {
                app.calibration = Some(app.calibration_forms.open(mode, &app.editor.scene.config));
            }
        };
        let mode = |app: &mut Self, mode| {
            app.desktop.select_mode(mode);
            app.settings.mode = mode;
        };
        match key {
            "sync_presets" => {
                if self.cloud_name().is_none() || self.desktop.flag("stealth_mode") {
                    return Some("Sign in to sync presets.");
                }
                self.cloud_sync(ctx);
            }
            "slice_and_preview" => {
                if self.enabled("slice_plate") {
                    self.action("slice_plate", ctx);
                }
                self.home = false;
                self.preview.enter();
            }
            "go_to_layer" => {
                self.home = false;
                self.preview.enter();
                if let Some(last) = self.preview.last_layer() {
                    self.preview.jump(layer(param, last));
                }
            }
            "go_to_tab" => self.open_tab(param, ctx),
            "load_project" => self.action("open_project", ctx),
            "import_file" => self.action("import_model", ctx),
            "save_project" | "save_project_as" => {
                if self.enabled(key) {
                    self.action(key, ctx);
                }
            }
            "open_preferences" => self.desktop.preferences = true,
            "mode_simple" => mode(self, Mode::Simple),
            "mode_advanced" => mode(self, Mode::Advanced),
            "mode_expert" => mode(self, Mode::Expert),
            "toggle_developer_mode" => {
                let on = !self.desktop.flag("developer_mode");
                self.desktop.config.settings["app"]["developer_mode"] = on.into();
                self.desktop.dirty = true;
                self.settings.mode = self.desktop.effective_mode();
                return Some(if on { "Developer mode enabled." } else { "Developer mode disabled." });
            }
            "export_all_sliced_file" if !self.output.as_ref().is_some_and(|o| o.1.all) => {}
            "export_stl_multi" | "export_drc_multi" => {
                if self.enabled("export_stl") {
                    self.export_each(if key == "export_stl_multi" { "stl" } else { "drc" });
                }
            }
            "export_gcode"
            | "export_sliced_file"
            | "export_all_sliced_file"
            | "export_stl"
            | "export_drc_single"
            | "export_3mf" => {
                let id = match key {
                    "export_drc_single" => "export_drc",
                    "export_3mf" => "export_project",
                    "export_gcode" => "export_gcode",
                    "export_stl" => "export_stl",
                    "export_all_sliced_file" => "export_all_archive",
                    _ => "export_sliced_file",
                };
                if self.enabled(id)
                    && let Err(e) = self.save_file(id)
                {
                    self.message = e;
                }
            }
            "calib_temperature" => test(self, Some(Test::Temperature)),
            "calib_max_volumetric" => test(self, Some(Test::VolumetricSpeed)),
            "calib_pressure_advance" => test(self, Some(Test::PressureTower)),
            "calib_flow_ratio" => test(self, None),
            "calib_retraction" => test(self, Some(Test::Retraction)),
            "calib_cornering" => test(self, Some(Test::Cornering)),
            "calib_input_shaping_freq" => test(self, Some(Test::Frequency)),
            "calib_input_shaping_damp" => test(self, Some(Test::Damping)),
            "calib_vfa" => test(self, Some(Test::Vfa)),
            "view_default" => {
                self.camera.select_view("view_plate", &mut self.desktop);
                self.fit = Some(crate::camera::Fit::Bed);
            }
            "view_fit_bed" => self.fit = Some(crate::camera::Fit::Bed),
            "view_toggle_perspective" => {
                self.camera.set_type(!self.camera.perspective, &mut self.desktop);
            }
            key if key.starts_with("view_") => self.camera.select_view(key, &mut self.desktop),
            "obj_delete" => return self.object_command("delete_selected", ctx),
            "obj_delete_all" => return self.object_command("delete_all", ctx),
            "obj_instances_up" => return self.object_command("add_instance", ctx),
            "obj_instances_down" => return self.object_command("remove_instance", ctx),
            "obj_arrange" => return self.object_command("arrange", ctx),
            "obj_orient" => return self.object_command("orient", ctx),
            "obj_split_objects" | "obj_split_parts" => {
                self.show_prepare();
                if self.editor.scene.selected.len() != 1 {
                    return Some("Select an object first.");
                }
                self.prepare.tree.split(key == "obj_split_objects", self.editor.revision);
            }
            "obj_mirror_x" | "obj_mirror_y" | "obj_mirror_z" => {
                let axis = ["obj_mirror_x", "obj_mirror_y"].iter().position(|k| *k == key).unwrap_or(2);
                if !self.editor.scene.can_mirror() {
                    self.show_prepare();
                    return Some("Select an object first.");
                }
                return self.edit_selected(|s| s.mirror(axis));
            }
            "obj_fit_volume" => return self.object_command("fit_print_volume", ctx),
            "import_zip_archive" => self.action("import_zip", ctx),
            "export_toolpaths_obj" => {
                if self.enabled("export_toolpaths")
                    && let Err(e) = self.save_file("export_toolpaths")
                {
                    self.message = e;
                }
            }
            "obj_center" => {
                return self.edit_selected(|s| {
                    let to = s.center();
                    let boxes: Vec<_> = s.selected.iter().map(|&i| s.model.objects[i].bounding_box_exact()).collect();
                    let delta = std::array::from_fn(|a| {
                        let min = boxes.iter().map(|b| b.min[a]).fold(f64::INFINITY, f64::min);
                        let max = boxes.iter().map(|b| b.max[a]).fold(f64::NEG_INFINITY, f64::max);
                        if a == 2 { 0. } else { to[a] - (min + max) / 2. }
                    });
                    for &i in &s.selected {
                        s.model.objects[i].translate_instances(delta);
                    }
                    Ok(())
                });
            }
            "obj_drop" => {
                return self.edit_selected(|s| {
                    let low = |i: &usize| s.model.objects[*i].bounding_box_exact().min[2];
                    let z = s.selected.iter().map(low).fold(f64::INFINITY, f64::min);
                    for &i in &s.selected {
                        s.model.objects[i].translate_instances([0., 0., -z]);
                    }
                    Ok(())
                });
            }
            "add_primitive_text" | "add_primitive_svg" if self.editor.scene.selected.len() != 1 => {
                self.show_prepare();
                self.begin_standalone_emboss(key == "add_primitive_text");
            }
            "add_primitive_text" => return self.object_command("gizmo_emboss", ctx),
            "add_primitive_svg" => return self.object_command("svg", ctx),
            key if key.starts_with("add_primitive_") => {
                self.show_prepare();
                let side = self.editor.scene.primitive_side();
                self.prepare.tree.add_shape(&key["add_primitive_".len()..], side, self.editor.revision);
            }
            key if key.starts_with("add_handy_") => {
                self.show_prepare();
                let files = catalogue().find(|c| c.key == key).map_or("", |c| c.files);
                let folder = self.root.join("handy_models");
                // Bundled projects are added as models: they must not take the place of the open project.
                let objects = self.editor.scene.model.objects.len();
                self.begin_import(files.split(',').map(|f| folder.join(f)).collect(), false, true);
                let config = &self.editor.scene.config;
                if key == "add_handy_orca_string_hell"
                    && config.bool("only_one_wall_top") == Some(true)
                    && crate::rules::number(config, "min_width_top_surface", 0) > 0.
                {
                    self.settings.string_hell = Some(self.editor.revision);
                }
                let arranged = matches!(key, "add_handy_orca_cube" | "add_handy_orcasliced_combo");
                if arranged && self.editor.scene.model.objects.len() > objects {
                    self.action("arrange", ctx);
                }
            }
            "plate_add" | "plate_delete" => {
                let id = if key == "plate_add" { "add_plate" } else { "delete_plate" };
                let full = self.editor.scene.plates.plates.len() >= orca_plates::MAX_PLATES;
                if !self.editor.enabled(id) || key == "plate_add" && full {
                    return Some(match key {
                        "plate_add" => "Cannot add another plate (maximum reached).",
                        _ => "Cannot delete the only plate.",
                    });
                }
                self.show_prepare();
                self.action(id, ctx);
            }
            "plate_duplicate" => {
                if self.job.is_some() || self.editor.scene.plates.plates.len() >= orca_plates::MAX_PLATES {
                    return Some("Cannot duplicate a plate (maximum reached).");
                }
                self.show_prepare();
                if let Err(e) = self.editor.edit(scene::Scene::duplicate_plate) {
                    self.message = e;
                }
                self.view = None;
            }
            "plate_rename" => {
                self.show_prepare();
                self.prepare.panels.request = Some(self.editor.scene.current);
            }
            "plate_toggle_lock" => {
                let locked = self.editor.edit(|s| {
                    s.plates.plates[s.current].locked ^= true;
                    Ok(())
                });
                if let Err(e) = locked {
                    self.message = e;
                }
            }
            "plate_goto" => {
                let s = &mut self.editor.scene;
                let index = param.parse::<i64>().unwrap_or(0).clamp(0, s.plates.plates.len() as i64 - 1) as usize;
                if s.current != index {
                    s.current = index;
                    s.selected.clear();
                    self.view = None;
                }
            }
            "import_configs" => self.import_configs(),
            "export_config" => self.export_bundle(),
            "preset_bundle" => self.open_bundles(),
            "help_keyboard_shortcuts" => self.keys = true,
            "help_setup_wizard" => self.start_guide(guide::Page::Welcome, false),
            "help_open_config_folder" => {
                let folder = self.desktop.path.as_deref().and_then(Path::parent);
                if let Some(Err(e)) = folder.map(pages::open_path) {
                    self.message = e;
                }
            }
            "help_troubleshoot" => self.open_troubleshoot(ctx),
            "help_tip_of_the_day" => self.notices.tips.open = true,
            "help_check_updates" => self.update_check(),
            "help_about" => self.desktop.about = true,
            "open_wiki" => ctx.open_url(OpenUrl::new_tab("https://www.orcaslicer.com/wiki/")),
            "open_youtube" => ctx.open_url(OpenUrl::new_tab("https://www.youtube.com/@OfficialOrcaSlicer/videos")),
            "open_plugins" => self.open_plugins(),
            "refresh_plugins" => self.refresh_plugins(),
            "sync_ams" => self.sync_ams_from_dial(),
            "install_plugin" => crate::plugins::open_plugin_hub(ctx),
            "install_local_plugin" => self.install_local_plugin(),
            "help_migrate_filament_presets" => self.check_filament_migration(true),
            "help_benchmark_3d_scene" => self.start_benchmark(),
            "help_network_test" => self.open_network_test(),
            "reset_window_layout" => self.reset_window_layout(ctx),
            _ => return Some("Unknown command."),
        }
        None
    }
}

impl App {
    pub fn string_hell_question(&mut self, ctx: &Context) {
        let Some(revision) = self.settings.string_hell else { return };
        if revision != self.editor.revision {
            self.settings.string_hell = None;
            return;
        }
        let mut answer = None;
        let modal = Modal::new(Id::new("string hell suggestion")).show(ctx, |ui| {
            ui.set_max_width(460.);
            crate::controls::title(ui, self.tr("Suggestion"));
            ui.label(self.tr("This model features text embossment on the top surface. For optimal results, it is advisable to set the 'One Wall Threshold (min_width_top_surface)' to 0 for the 'Only One Wall on Top Surfaces' to work best.\nYes - Change these settings automatically\nNo  - Do not change these settings for me"));
            crate::controls::answers(ui, |ui| {
                for (label, yes) in [("Yes", true), ("No", false)] {
                    let r = if yes { crate::controls::main(ui, true, self.tr(label)) } else { crate::controls::other(ui, true, self.tr(label)) };
 if r.clicked() {
                        answer = Some(yes);
                    }
                }
            });
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                answer = Some(false);
            }
        });
        if modal.should_close() {
            answer = Some(false);
        }
        if let Some(yes) = answer {
            self.answer_string_hell(yes);
        }
    }

    pub(super) fn answer_string_hell(&mut self, yes: bool) {
        use orca_config::{Value, option::FloatOrPercent};
        if self.settings.string_hell.take() != Some(self.editor.revision) || !yes {
            return;
        }
        let before = self.editor.scene.config.clone();
        let result = self
            .editor
            .configure_fields(|scene| {
                scene
                    .config
                    .set("min_width_top_surface", Value::FloatOrPercent(FloatOrPercent::new(0., false)))
                    .map_err(|e| e.to_string())
            })
            .and_then(|()| self.sync_edits(&before, orca_presets::Kind::Process).map_err(|e| e.to_string()));
        if let Err(e) = result {
            self.message = e;
        }
    }
}
