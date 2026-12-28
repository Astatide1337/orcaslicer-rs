//! Answers the requests of oracle/print/cases.py like the C++ program there.
use orca_config::static_config::{FullPrintConfig, PrintConfig, PrintObjectConfig, PrintRegionConfig, StaticConfig};
use orca_config::{ConfigOption, DynamicConfig, SubstitutionContext, SubstitutionRule, defs};
use orca_geometry::{BoundingBox, ExPolygon, Polygon, Surface, Transformation};
use orca_mesh::IndexedTriangleSet;
use orca_model::custom_gcode::{Item, Type};
use orca_model::{Model, ModelVolumeType, ObjectId};
use orca_slicer::print::*;
use orca_toolpath::{ExtrusionEntity, ExtrusionEntityCollection, ExtrusionPath};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt::Write;

struct Dump {
    out: String,
    full: bool,
    /// Whether to go on after slicing.
    steps: bool,
    hash: u64,
}
macro_rules! put {
    ($d:expr, $($arg:tt)*) => { write!($d.out, $($arg)*).unwrap() };
}
impl Dump {
    fn bits(&mut self, v: f64) {
        put!(self, " {:x}", v.to_bits());
    }
    fn add(&mut self, v: i64) {
        if self.full {
            put!(self, " {v}");
        }
        self.hash = (self.hash ^ v as u64).wrapping_mul(1099511628211);
    }
    fn polygon(&mut self, p: &Polygon) {
        self.add(p.points.len() as i64);
        for q in &p.points {
            self.add(q.x);
            self.add(q.y);
        }
    }
    fn shapes(&mut self, e: &[ExPolygon]) {
        put!(self, " {}", e.len());
        if e.is_empty() {
            return;
        }
        self.hash = 14695981039346656037;
        for x in e {
            self.polygon(&x.contour);
            self.add(x.holes.len() as i64);
            x.holes.iter().for_each(|h| self.polygon(h));
        }
        put!(self, ":{:x}", self.hash);
    }
    fn options<'a>(&mut self, title: &str, options: impl Iterator<Item = (&'a str, ConfigOption)>) {
        put!(self, "\t{title}");
        let options: BTreeMap<_, _> = options.collect();
        for (key, option) in options {
            let v = option.serialize().unwrap();
            if defs::PRINT_CONFIG.get(key).is_some_and(|d| d.default_option().serialize().unwrap() == v) {
                continue;
            }
            put!(self, " {key}={}", serde_json::to_string(&v).unwrap());
        }
    }
    fn dynamic(&mut self, title: &str, c: &DynamicConfig) {
        self.options(title, c.iter().map(|(k, o)| (k, o.clone())));
    }
    fn fixed<T: StaticConfig>(&mut self, title: &str, c: &T) {
        self.options(title, T::keys().into_iter().map(|k| (k, c.option(k).unwrap())));
    }
    fn numbers(&mut self, title: &str, v: &[u32]) {
        put!(self, "\t{title}");
        v.iter().for_each(|x| put!(self, " {x}"));
    }

    fn print(&mut self, print: &mut Print) {
        let s = &print.settings;
        self.fixed::<PrintConfig>("print", &s.config);
        self.fixed::<PrintObjectConfig>("object", &s.default_object_config);
        self.fixed::<PrintRegionConfig>("region", &s.default_region_config);
        self.dynamic("full", &s.full_config);
        self.dynamic("original", &s.original_full_config);
        put!(self, "\tshrinkage");
        s.shrinkage_compensation.into_iter().for_each(|v| self.bits(v));
        put!(self, " {} {}", u8::from(s.same_shrinkage), u8::from(s.support_used));
        self.numbers("filaments", &print.object_filaments());
        self.numbers("all_filaments", &print.filaments(true));
        for o in &mut print.objects {
            put!(self, "\tOBJECT");
            o.trafo.matrix.into_iter().flatten().for_each(|v| self.bits(v));
            put!(self, "\tplace {} {}", o.center_offset.x, o.center_offset.y);
            o.size.into_iter().for_each(|v| put!(self, " {v}"));
            self.bits(o.max_z as f64);
            o.instances.iter().for_each(|i| put!(self, " {},{},{}", i.instance, i.shift.x, i.shift.y));
            self.fixed("config", &o.config);
            for r in &o.regions.all {
                self.fixed("REGION", &r.config);
                let volume = |id: ObjectId| o.model.volumes.iter().position(|v| v.id == id).unwrap() as i32;
                put!(self, " {}", r.gradient_volume.map_or(-1, volume));
            }
            let id = |i: Option<usize>| i.map_or(-1, |i| i as i32);
            for range in &o.regions.ranges {
                put!(self, "\tRANGE");
                range.heights.into_iter().for_each(|v| self.bits(v));
                for (volume, e) in &range.extents {
                    put!(self, " / {volume}");
                    e.min.iter().chain(&e.max).for_each(|v| put!(self, " {:x}", v.to_bits()));
                }
                range.volumes.iter().for_each(|v| put!(self, " v{},{},{}", v.volume, id(v.parent), id(v.region)));
                range.painted.iter().for_each(|v| put!(self, " p{},{},{}", v.filament, v.parent, v.region));
                for v in &range.fuzzy_skin {
                    let (kind, parent) = match v.parent {
                        FuzzySkinParent::Volume(i) => (0, i),
                        FuzzySkinParent::Painted(i) => (1, i),
                    };
                    put!(self, " f{kind},{parent},{}", v.region);
                }
            }
            let p = &o.slicing;
            put!(self, "\tslicing {} {}", p.base_raft_layers, p.interface_raft_layers);
            let values = [
                p.layer_height,
                p.min_layer_height,
                p.max_layer_height,
                p.max_support_layer_height,
                p.first_print_layer_height,
                p.first_object_layer_height,
                p.gap_raft_object,
                p.gap_object_support,
                p.gap_support_object,
                p.object_print_z_min,
                p.object_print_z_max,
                p.object_print_z_uncompensated_max,
                p.object_shrinkage_compensation_z,
            ];
            values.into_iter().for_each(|v| self.bits(v));
            put!(self, "\tslice");
            if let Err(e) = o.slice(&print.settings) {
                put!(self, " error {}", serde_json::to_string(&e.to_string()).unwrap());
                continue;
            }
            self.layers(o);
            if self.steps
                && let Err(e) = self.steps(&print.settings, o)
            {
                put!(self, " error {e}");
            }
        }
    }
    fn number(&mut self, v: f64) {
        self.add(v.to_bits() as i64);
    }
    fn surfaces(&mut self, all: &[Surface]) {
        put!(self, " {}", all.len());
        if all.is_empty() {
            return;
        }
        self.hash = 14695981039346656037;
        for s in all {
            self.add(s.surface_type as i64);
            self.number(s.thickness);
            self.add(s.thickness_layers.into());
            self.number(s.bridge_angle);
            self.add(s.extra_perimeters.into());
            self.polygon(&s.expolygon.contour);
            self.add(s.expolygon.holes.len() as i64);
            s.expolygon.holes.iter().for_each(|h| self.polygon(h));
        }
        put!(self, ":{:x}", self.hash);
    }
    fn path(&mut self, p: &ExtrusionPath) {
        let flags = [p.role as i64, p.can_reverse.into(), p.no_extrusion.into(), p.z_contoured.into()];
        flags.into_iter().for_each(|v| self.add(v));
        self.add(p.inset_idx.into());
        self.add(p.curve_degree.into());
        [p.overhang_degree, p.mm3_per_mm, p.width.into(), p.height.into()].into_iter().for_each(|v| self.number(v));
        self.add(p.polyline.points.len() as i64);
        p.polyline.points.iter().flat_map(|q| [q.x, q.y, q.z]).for_each(|v| self.add(v));
        for part in &p.polyline.fitting_result {
            let kind = part.arc.map_or(1, |arc| if arc.ccw { 3 } else { 2 });
            [part.start as i64, part.end as i64, kind].into_iter().for_each(|v| self.add(v));
            if let Some(arc) = part.arc {
                self.add(arc.circle.center.x);
                self.add(arc.circle.center.y);
                [arc.circle.radius, arc.length, arc.angle].into_iter().for_each(|v| self.number(v));
            }
        }
    }
    fn entities(&mut self, c: &ExtrusionEntityCollection) {
        let header = [b'C'.into(), c.entities.len() as i64, c.inset_idx.into(), c.no_sort.into()];
        header.into_iter().for_each(|v| self.add(v));
        self.add((!c.no_sort && c.is_reverse).into());
        for e in &c.entities {
            match e {
                ExtrusionEntity::Collection(c) => self.entities(c),
                ExtrusionEntity::Path(p) => {
                    self.add(b'P'.into());
                    self.path(p);
                }
                ExtrusionEntity::Loop(l) => {
                    let after = i64::from(l.print_after_infill);
                    let header = [b'L'.into(), l.inset_idx.into(), l.loop_role.into(), after, l.paths.len() as i64];
                    header.into_iter().for_each(|v| self.add(v));
                    l.paths.iter().for_each(|p| self.path(p));
                }
                ExtrusionEntity::MultiPath { paths, can_reverse, inset_idx } => {
                    let header = [b'M'.into(), (*inset_idx).into(), (*can_reverse).into(), paths.len() as i64];
                    header.into_iter().for_each(|v| self.add(v));
                    paths.iter().for_each(|p| self.path(p));
                }
            }
        }
    }
    fn extrusions(&mut self, c: &ExtrusionEntityCollection) {
        put!(self, " {}", c.entities.len());
        if !c.entities.is_empty() {
            self.hash = 14695981039346656037;
            self.entities(c);
            put!(self, ":{:x}", self.hash);
        }
    }
    fn each(&mut self, title: &str, o: &PrintObject, f: impl Fn(&mut Self, &LayerRegion)) {
        put!(self, "\t{title}");
        o.layers.iter().flat_map(|l| &l.regions).for_each(|r| f(self, r));
    }
    fn fill(&mut self, title: &str, o: &PrintObject) {
        self.each(title, o, |d, r| d.surfaces(&r.fill_surfaces.surfaces));
    }
    fn steps(&mut self, print: &PrintSettings, o: &mut PrintObject) -> Result<()> {
        o.make_perimeters(print, 1000)?;
        self.each("anchored", o, |d, r| {
            d.shapes(&r.slices.surfaces.iter().map(|s| s.expolygon.clone()).collect::<Vec<_>>())
        });
        self.each("walls", o, |d, r| d.extrusions(&r.perimeters));
        self.each("gaps", o, |d, r| d.extrusions(&r.thin_fills));
        self.fill("inside", o);
        self.each("fill", o, |d, r| d.shapes(&r.fill_expolygons));
        self.each("no_overlap", o, |d, r| d.shapes(&r.fill_no_overlap_expolygons));
        o.detect_surfaces_type(print)?;
        self.each("typed", o, |d, r| d.surfaces(&r.slices.surfaces));
        self.fill("detected", o);
        o.prepare_fill_surfaces(print);
        self.fill("prepared", o);
        o.discover_vertical_shells(print)?;
        self.fill("vertical", o);
        o.discover_horizontal_shells(print)?;
        self.fill("horizontal", o);
        o.process_external_surfaces(print)?;
        self.fill("external", o);
        let islands: Vec<_> = o.layers.iter().map(|l| &l.lslices[..]).collect();
        let (count, bodies) = connected_bodies(&islands);
        put!(self, "\tbodies {count}");
        o.separated_body_bboxes = vec![BoundingBox::default(); count];
        for (layer, ids) in o.layers.iter_mut().zip(bodies) {
            put!(self, " /");
            for (&id, &bbox) in ids.iter().zip(&layer.lslices_bboxes) {
                put!(self, " {id}");
                o.separated_body_bboxes[id].merge_box(bbox);
            }
            layer.lslices_separated_component_ids = ids;
        }
        o.bridge_over_infill(print)?;
        self.fill("bridges", o);
        o.combine_infill(print)?;
        self.fill("combined", o);
        o.simplify_extrusions(print);
        self.each("simplified", o, |d, r| d.extrusions(&r.perimeters));
        o.detect_overhangs_for_lift(print);
        put!(self, "\toverhangs");
        o.layers.iter().for_each(|l| self.shapes(&l.overhangs_for_lift));
        Ok(())
    }
    fn layers(&mut self, o: &PrintObject) {
        for l in &o.layers {
            put!(self, "\tLAYER {}", l.id);
            [l.slice_z, l.print_z, l.height].into_iter().for_each(|v| self.bits(v));
            self.shapes(&l.lslices);
            for b in &l.lslices_bboxes {
                put!(self, " [{} {} {} {}]", b.min.x, b.min.y, b.max.x, b.max.y);
            }
            for r in &l.regions {
                put!(self, " /");
                let slices: Vec<_> = r.slices.surfaces.iter().map(|s| s.expolygon.clone()).collect();
                self.shapes(&slices);
                self.shapes(&r.raw_slices);
            }
        }
        for v in &o.first_layer_slices {
            put!(self, "\tVOLUME {}", v.volume);
            v.slices.iter().for_each(|e| self.shapes(e));
        }
        for g in &o.first_layer_groups {
            put!(self, "\tGROUP {}", g.id);
            g.volumes.iter().for_each(|v| put!(self, ",{v}"));
            self.shapes(&g.slices);
        }
    }
}

fn floats(v: &Value) -> Vec<f64> {
    v.as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect()
}
fn matrix(v: &Value) -> Transformation {
    let m = floats(v);
    Transformation { matrix: [0, 1, 2].map(|i| m[4 * i..4 * i + 4].try_into().unwrap()) }
}
fn deserialize(config: &mut DynamicConfig, values: &Value) {
    for (key, value) in values.as_object().unwrap() {
        let mut context = SubstitutionContext::new(SubstitutionRule::Disable);
        config.set_deserialize(key, value.as_str().unwrap(), &mut context).unwrap();
    }
}
fn read_model(objects: &Value) -> Model {
    let mut model = Model::default();
    for r in objects.as_array().unwrap() {
        let object = model.add_object();
        deserialize(&mut object.config, &r["config"]);
        for r in r["volumes"].as_array().unwrap() {
            let vertices = r["vertices"].as_array().unwrap().iter().map(|v| {
                let v = floats(v);
                [v[0] as f32, v[1] as f32, v[2] as f32]
            });
            let faces = r["faces"].as_array().unwrap().iter().map(|f| {
                let f = floats(f);
                [0, 1, 2].map(|i| f[i] as usize)
            });
            use ModelVolumeType::*;
            let kinds = [ModelPart, NegativeVolume, ParameterModifier, SupportBlocker, SupportEnforcer];
            let mesh = IndexedTriangleSet::new(vertices.collect(), faces.collect()).unwrap();
            let volume = object.add_volume(mesh, kinds[r["type"].as_u64().unwrap() as usize]);
            volume.transform = matrix(&r["matrix"]);
            deserialize(&mut volume.config, &r["config"]);
            for (facets, texts) in
                [(&mut volume.mmu_segmentation_facets, &r["colors"]), (&mut volume.fuzzy_skin_facets, &r["fuzzy"])]
            {
                // nlohmann::json visits face keys lexicographically in the reference.
                for (face, text) in texts.as_object().unwrap() {
                    facets.set_triangle_from_string(face.parse().unwrap(), text.as_str().unwrap());
                }
            }
        }
        for i in r["instances"].as_array().unwrap() {
            object.add_instance(matrix(i));
        }
        for range in r["ranges"].as_array().unwrap() {
            let heights = [0, 1].map(|i| range[i].as_f64().unwrap());
            let same = object.layer_config_ranges.iter().find(|(h, _)| *h == heights);
            let mut config = same.map_or_else(DynamicConfig::default, |(_, c)| c.clone());
            deserialize(&mut config, &range[2]);
            object.layer_config_ranges.insert(heights, config);
        }
    }
    for change in objects[0]["tool_changes"].as_array().into_iter().flatten() {
        let v = floats(change);
        let item = Item {
            print_z: v[0],
            kind: Type::ToolChange,
            extruder: v[1] as u32,
            color: String::new(),
            extra: String::new(),
        };
        model.custom_gcode.gcodes.push(item);
    }
    model
}

fn answer(line: &str, full: bool) -> String {
    let r: Value = serde_json::from_str(line).unwrap();
    let mut d = Dump { out: String::new(), full, steps: r.get("steps").is_some(), hash: 0 };
    let mut print = Print::default();
    print.settings.is_bbl_printer = r["bbl"].as_bool().unwrap();
    for pass in r["passes"].as_array().unwrap() {
        put!(d, "\tAPPLY");
        let mut config = DynamicConfig::new(&defs::PRINT_CONFIG);
        for key in FullPrintConfig::keys() {
            config.insert(key, defs::PRINT_CONFIG.get(key).unwrap().default_option());
        }
        deserialize(&mut config, &pass["config"]);
        match print.apply(read_model(&pass["objects"]), config) {
            Ok(()) => d.print(&mut print),
            Err(e) => put!(d, "\terror {}", serde_json::to_string(&e.to_string()).unwrap()),
        }
    }
    d.out.split_off(1)
}

fn main() {
    let full = std::env::var_os("FULL").is_some();
    for line in std::io::stdin().lines() {
        println!("{}", answer(&line.unwrap(), full));
    }
}

#[test]
fn matches_the_reference() {
    for fixture in [include_str!("../tests/print.txt"), include_str!("../tests/print_steps.txt")] {
        let mut lines = fixture.lines();
        while let (Some(request), Some(expected)) = (lines.next(), lines.next()) {
            assert_eq!(answer(request, false), expected, "{request}");
        }
    }
}
