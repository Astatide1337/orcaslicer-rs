//! Arrange options of GLCanvas3D.cpp, and the arranging and filling of plates.
use super::*;
use orca_config::enums::{PrintSequence, PrinterStructure};
use orca_plates::{Notice, WindowOptions, arrange_window, fill_bed};
use serde_json::json;

/// Runtime choices of the arrange and orient menus.
#[derive(Clone)]
pub struct Placement {
    pub arrange: WindowOptions,
    /// The user's choice per print sequence, for as long as the printer stays the same.
    align: [Option<(String, bool)>; 2],
    pub orient: orca_arrange::OrientParams,
}

impl Default for Placement {
    fn default() -> Self {
        let orient = orca_arrange::OrientParams { overhang_angle: 60., ..Default::default() };
        Self { arrange: Default::default(), align: Default::default(), orient }
    }
}

impl Editor {
    pub(super) fn arrange(&mut self, plate: Option<usize>) -> Result<(), String> {
        let options = self.placement.arrange.clone();
        let mut notices = vec![];
        self.edit(|s| {
            notices = arrange_window(&mut s.model, &mut s.plates, &s.config, plate, &options)?;
            Ok(())
        })?;
        self.notices = notices;
        Ok(())
    }
    /// The object that a plate can be filled with.
    pub fn fill_source(&self) -> Option<(usize, usize)> {
        let s = &self.scene;
        let &object = s.selected.first().filter(|_| s.selected.len() == 1)?;
        let instances = &s.model.objects.get(object)?.instances;
        let focus = s.focus();
        let instance = instances.iter().position(|i| Some(i.id) == focus).unwrap_or(0);
        (instances.iter().all(|i| i.printable) && !instances.is_empty()).then_some((object, instance))
    }
    pub(super) fn fill(&mut self, instances: bool) -> Result<(), String> {
        let source = self.fill_source().ok_or("Select an object")?;
        let options = self.placement.arrange.clone();
        self.edit(|s| {
            s.current = s.plates.find_instance(source).unwrap_or(s.current);
            fill_bed(&mut s.model, &s.plates, &s.config, source, &options, instances)?;
            Ok(())
        })
    }
}

fn keys(sequential: bool) -> [&'static str; 4] {
    let [distance, rotation] = if sequential {
        ["min_object_distance_fff_seq_print", "enable_rotation_fff_seq_print"]
    } else {
        ["min_object_distance_fff", "enable_rotation_fff"]
    };
    [distance, rotation, "allow_multi_materials_on_same_plate", "avoid_extrusion_cali_region"]
}

impl App {
    fn sequential(&self) -> bool {
        self.editor.scene.config.enumeration("print_sequence") == Some(PrintSequence::ByObject)
    }
    pub(super) fn load_arrange_options(&mut self) {
        let sequential = self.sequential();
        let c = &self.editor.scene.config;
        let stored = &self.desktop.config.settings["arrange"];
        let flag = |key: &str, default| match &stored[key] {
            serde_json::Value::Bool(v) => *v,
            serde_json::Value::String(v) if !v.is_empty() => v == "1" || v == "true",
            _ => default,
        };
        let [distance, rotation, multi, avoid] = keys(sequential);
        let printer = c.string("printer_model").unwrap_or_default();
        let rotations = flag(rotation, false);
        let align = self.editor.placement.align[usize::from(sequential)].as_ref();
        let upright = c.enumeration("printer_structure") == Some(PrinterStructure::I3);
        self.editor.placement.arrange = WindowOptions {
            distance: stored[distance].as_str().and_then(|v| v.trim().parse().ok()).unwrap_or(0f32).max(0.),
            rotations,
            multi_material: flag(multi, true),
            avoid_calibration: flag(avoid, true),
            align_to_y: !rotations && align.filter(|(p, _)| p == printer).map_or(upright, |(_, on)| *on),
            bambu: self.printer_kind(c).0,
        };
    }
    pub(super) fn arrange_menu(&mut self, ui: &mut Ui) {
        self.load_arrange_options();
        let sequential = self.sequential();
        let c = &self.editor.scene.config;
        let printer = c.string("printer_model").unwrap_or_default().to_owned();
        let scans = c.bool("scan_first_layer") == Some(true);
        let mut o = self.editor.placement.arrange.clone();
        let before = o.clone();
        let cat = &self.cat;
        ui.horizontal(|ui| {
            ui.label(cat.tr("Spacing"));
            ui.add(
                Slider::new(&mut o.distance, 0.0..=100.)
                    .clamping(SliderClamping::Never)
                    .fixed_decimals(2)
                    .drag_value_speed(0.05),
            );
        });
        o.distance = o.distance.max(0.);
        ui.label(cat.tr("0 means auto spacing."));
        ui.separator();
        crate::controls::tick(ui, &mut o.rotations, cat.tr("Auto rotate for arrangement"));
        crate::controls::tick(ui, &mut o.multi_material, cat.tr("Allow multiple materials on same plate"));
        if o.bambu && scans {
            crate::controls::tick(ui, &mut o.avoid_calibration, cat.tr("Avoid extrusion calibration region"));
        }
        ui.add_enabled(!o.rotations, Checkbox::new(&mut o.align_to_y, cat.tr("Align to Y axis")));
        ui.separator();
        let (mut go, mut reset) = (false, false);
        ui.horizontal(|ui| {
            go = ui.button(cat.tr("Arrange")).clicked();
            reset = ui.button(cat.tr("Reset")).clicked();
        });
        let names = keys(sequential);
        if o.align_to_y != before.align_to_y {
            self.editor.placement.align[usize::from(sequential)] = Some((printer, o.align_to_y));
        }
        let values = |o: &WindowOptions| {
            [json!(o.distance.to_string()), json!(o.rotations), json!(o.multi_material), json!(o.avoid_calibration)]
        };
        for ((name, old), new) in names.iter().zip(values(&before)).zip(values(&o)) {
            if old != new {
                self.desktop.config.settings["arrange"][name] = new;
                self.desktop.dirty = true;
            }
        }
        if reset {
            self.editor.placement.align[usize::from(sequential)] = None;
            if let Some(stored) = self.desktop.config.settings["arrange"].as_object_mut() {
                names.iter().for_each(|name| drop(stored.remove(*name)));
            }
            self.desktop.dirty = true;
        }
        if go {
            self.action("arrange", ui.ctx());
            ui.close();
        }
    }
    pub(super) fn arrange_notices(&mut self) {
        for notice in std::mem::take(&mut self.editor.notices) {
            let text = match notice {
                Notice::Locked => {
                    self.tr("All the selected objects are on a locked plate.\nCannot auto-arrange these objects.")
                }
                Notice::PlateLocked => self.tr("This plate is locked.\nCannot auto-arrange on this plate."),
                Notice::NothingToArrange => self.tr("No arrangeable objects are selected."),
                Notice::Unpackable => self.tr(
                    "Arranging complete, but some items were not able to be arranged. Reduce spacing and try again.",
                ),
                Notice::ZeroSize(name) => {
                    let text = self.tr("Object %s has zero size and can't be arranged.").replace("%s", &name);
                    self.notices.warn(text);
                    continue;
                }
            };
            self.notices.warn(text.to_owned());
        }
    }
}
