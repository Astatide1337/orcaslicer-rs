//! The panel's side of `ModelVolume::displacement`, in TextureDisplacement.cpp's JSON.
//! Only what the panel changed is written back, so unknown and unsupported values survive.
//! Pixels come from the archive; a layer's local `path` is never read.
use super::*;
use orca_model::{DisplacementStack, ObjectId};
use serde_json::{Map, Value, json};

type Options = orca_edit::texture::Options;

#[derive(PartialEq)]
struct Snapshot {
    layers: [Map<String, Value>; 8],
    pngs: [Arc<[u8]>; 8],
    pipeline: [(bool, f64); 8],
    options: Map<String, Value>,
}

pub(super) struct Owner {
    pub id: ObjectId,
    stack: Option<Arc<DisplacementStack>>,
    base: Snapshot,
}

fn object(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

fn layer(t: &Texture) -> Map<String, Value> {
    let mut map = object(json!({
        "color_enabled": t.colors,
        "projection_method": if t.unwrap { 3 } else { t.projection },
        "tile_enabled": t.tile != 0,
        "tile_method": t.tile.saturating_sub(1),
        "tiling_scale": t.scale,
        "rotation_deg": t.angle,
        "offset": t.offset,
        "invert": t.invert,
        "midlevel": t.midlevel,
        "blend_mode": t.blend,
        "depth_mm": t.depth,
        "lscm_seam_angle_deg": t.seam,
        "edge_smoothing": t.smoothing > 0.,
    }));
    if t.smoothing > 0. {
        map.insert("edge_smoothing_amount".into(), json!(t.smoothing));
    }
    map
}

fn snapshot(textures: &[Texture; 8], options: Options) -> Snapshot {
    let mut map = object(json!({
        "displace_border": options.displace_border,
        "smooth_strength": options.smooth_strength,
        "smooth_enabled": options.smooth_iterations > 0,
    }));
    if options.smooth_iterations > 0 {
        map.insert("smooth_iterations".into(), json!(options.smooth_iterations));
    }
    Snapshot {
        layers: std::array::from_fn(|i| layer(&textures[i])),
        pipeline: std::array::from_fn(|i| (textures[i].refine, textures[i].edge)),
        pngs: std::array::from_fn(|i| textures[i].png.clone()),
        options: map,
    }
}

fn read(j: &Value, textures: &mut [Texture; 8], options: &mut Options, images: &[Option<Vec<u8>>; 8]) -> usize {
    let float = |v: &Value, to: &mut f32| *to = v.as_f64().map_or(*to, |x| x as f32);
    let flag = |v: &Value, to: &mut bool| *to = v.as_bool().unwrap_or(*to);
    let o = &j["options"];
    flag(&o["displace_border"], &mut options.displace_border);
    float(&o["smooth_strength"], &mut options.smooth_strength);
    if o["smooth_enabled"].as_bool() == Some(true) {
        options.smooth_iterations = o["smooth_iterations"].as_u64().unwrap_or(2).min(100) as usize;
    }
    for t in textures.iter_mut() {
        flag(&o["pipeline_v2"], &mut t.refine);
        if let Some(edge) = o["v2_refine_mm"].as_f64().filter(|x| *x > 0.) {
            t.edge = edge;
        }
    }
    for l in j["layers"].as_array().into_iter().flatten() {
        let Some(i) = l["slot"].as_u64().map(|i| i as usize).filter(|i| *i < 8) else { continue };
        let t = &mut textures[i];
        if let Some(png) = &images[i] {
            t.load(png.clone());
        }
        flag(&l["color_enabled"], &mut t.colors);
        t.colors &= t.has_color;
        match l["projection_method"].as_u64() {
            Some(3) => t.unwrap = true,
            Some(p @ (0..=2 | 4..=5)) => t.projection = p as usize,
            _ => {}
        }
        t.tile = if l["tile_enabled"].as_bool() == Some(false) {
            0
        } else if l["tile_method"].as_u64() == Some(1) {
            2
        } else {
            1
        };
        float(&l["tiling_scale"], &mut t.scale);
        float(&l["rotation_deg"], &mut t.angle);
        float(&l["offset"][0], &mut t.offset[0]);
        float(&l["offset"][1], &mut t.offset[1]);
        flag(&l["invert"], &mut t.invert);
        float(&l["midlevel"], &mut t.midlevel);
        t.blend = l["blend_mode"].as_u64().filter(|b| *b < 5).map_or(t.blend, |b| b as usize);
        float(&l["depth_mm"], &mut t.depth);
        float(&l["lscm_seam_angle_deg"], &mut t.seam);
        if l["edge_smoothing"].as_bool() == Some(true) {
            t.smoothing = 0.5;
            float(&l["edge_smoothing_amount"], &mut t.smoothing);
        }
    }
    o["active_slot"].as_u64().map_or(0, |i| i.min(7) as usize)
}

impl Brush {
    /// Fills the panel from the owner: the focused part, else the first one with a stack.
    /// Reloads when undo or redo replaced the stack under the panel.
    pub(super) fn load_settings(&mut self, s: &scene::Scene) {
        if self.channel.is_some() {
            return;
        }
        let selected = s.selected.first().and_then(|&i| s.model.objects.get(i));
        let parts = || selected.into_iter().flat_map(|o| &o.volumes).filter(|v| v.is_model_part());
        let Some(v) = parts()
            .find(|v| Some(v.id) == s.focus)
            .or_else(|| parts().find(|v| v.displacement.is_some()))
            .or_else(|| parts().next())
        else {
            return;
        };
        if let Some(owner) = &self.owner
            && owner.id == v.id
            && v.displacement.as_ref().map(Arc::as_ptr) == owner.stack.as_ref().map(Arc::as_ptr)
        {
            return;
        }
        self.slot = 0;
        *self.textures = Default::default();
        self.options = Default::default();
        if let Some(stack) = &v.displacement
            && let Ok(j) = serde_json::from_slice(&stack.settings)
        {
            self.slot = read(&j, &mut self.textures, &mut self.options, &stack.images);
        }
        let base = snapshot(&self.textures, self.options);
        self.owner = Some(Owner { id: v.id, stack: v.displacement.clone(), base });
    }

    /// The owner's new stack, or nothing when the panel changed nothing worth keeping.
    fn changed_stack(&self) -> Option<DisplacementStack> {
        let owner = self.owner.as_ref()?;
        let now = snapshot(&self.textures, self.options);
        if owner.base == now {
            return None;
        }
        let mut root: Value = owner
            .stack
            .as_ref()
            .and_then(|s| serde_json::from_slice(&s.settings).ok())
            .unwrap_or_else(|| json!({"version": 1, "options": {}, "layers": []}));
        let mut images = owner.stack.as_ref().map_or_else(Default::default, |s| s.images.clone());
        let mut changed = false;
        let mut options = Map::new();
        for (key, value) in &now.options {
            if owner.stack.is_none() || owner.base.options.get(key) != Some(value) {
                options.insert(key.clone(), value.clone());
            }
        }
        let (refine, edge) = now.pipeline[self.slot];
        let previous = owner.base.pipeline[self.slot];
        if refine != previous.0 || owner.stack.is_none() {
            options.insert("pipeline_v2".into(), json!(refine));
        }
        if edge != previous.1 || owner.stack.is_none() {
            options.insert("v2_refine_mm".into(), json!(edge));
        }
        let layers = root.get_mut("layers")?.as_array_mut()?;
        for (i, fields) in now.layers.iter().enumerate() {
            let png = &now.pngs[i];
            let new_image = *png != owner.base.pngs[i];
            let found = layers.iter_mut().find(|l| l["slot"].as_u64() == Some(i as u64));
            let l = match found {
                Some(l) => l,
                None if !png.is_empty() => {
                    let mut l = fields.clone();
                    l.insert("slot".into(), json!(i));
                    l.insert("name".into(), json!(format!("Texture {}", i + 1)));
                    layers.push(Value::Object(l));
                    changed = true;
                    images[i] = Some(png.to_vec());
                    continue;
                }
                None => continue,
            };
            let l = l.as_object_mut()?;
            for (key, value) in fields {
                if owner.base.layers[i].get(key) != Some(value) {
                    l.insert(key.clone(), value.clone());
                    changed = true;
                }
            }
            if new_image {
                // The old label would name the replaced picture.
                l.insert("path".into(), json!(""));
                images[i] = (!png.is_empty()).then(|| png.to_vec());
                changed = true;
            }
        }
        // Looking at another slot alone is not an edit.
        if !changed && (options.is_empty() || layers.is_empty()) {
            return None;
        }
        if !root["options"].is_object() {
            root["options"] = json!({});
        }
        let target = root["options"].as_object_mut()?;
        target.extend(options);
        target.insert("active_slot".into(), json!(self.slot));
        Some(DisplacementStack { settings: serde_json::to_vec(&root).ok()?, images })
    }

    /// One undo step, only when something changed.
    pub(super) fn save_settings(&mut self, editor: &mut Editor) -> Result<(), String> {
        let (Some(owner), Some(stack)) = (&self.owner, self.changed_stack()) else { return Ok(()) };
        let id = owner.id;
        if !editor.scene.model.objects.iter().flat_map(|o| &o.volumes).any(|v| v.id == id) {
            return Ok(());
        }
        let stack = Arc::new(stack);
        editor.edit(|s| {
            if let Some(v) = s.model.objects.iter_mut().flat_map(|o| &mut o.volumes).find(|v| v.id == id) {
                v.displacement = Some(stack.clone());
            }
            Ok(())
        })?;
        self.owner = Some(Owner { id, stack: Some(stack), base: snapshot(&self.textures, self.options) });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(shade: f32) -> Vec<u8> {
        let mut img = resvg::tiny_skia::Pixmap::new(4, 4).unwrap();
        img.fill(resvg::tiny_skia::Color::from_rgba(shade, shade, shade, 1.).unwrap());
        img.encode_png().unwrap()
    }

    #[test]
    fn opening_texture_controls_keeps_saved_midlevel() {
        let mut textures = Default::default();
        let mut options = Options::default();
        let slot =
            read(&json!({"layers":[{"slot":0,"midlevel":2.0}]}), &mut textures, &mut options, &Default::default());
        let before = snapshot(&textures, options);
        let ctx = Context::default();
        let _ = ctx.run(Default::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| textures[slot].controls(ui, &mut options));
        });
        assert_eq!(textures[slot].midlevel, 2.);
        assert!(before == snapshot(&textures, options));
    }

    #[test]
    fn settings_round_trip() -> Result<(), String> {
        let mut e = Editor::default();
        e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        e.scene.selected = [0].into();
        let mut images: [Option<Vec<u8>>; 8] = Default::default();
        images[2] = Some(png(1.));
        let settings = serde_json::to_vec(&json!({"version": 1, "future": 7,
            "options": {"active_slot": 2, "v2_refine_mm": 0.0, "panel_mode": 1},
            "layers": [{"slot": 2, "path": "/nonexistent.png", "projection_method": 4,
                "depth_mm": 25.0, "smoothing": 0.25, "mystery": [1]}]}))
        .unwrap();
        let original = Arc::new(DisplacementStack { settings, images });
        e.scene.model.objects[0].volumes[0].displacement = Some(original.clone());
        let mut brush = Brush::new("gizmo_displacement");
        brush.load_settings(&e.scene);
        assert_eq!((brush.slot, brush.textures[2].depth), (2, 25.));
        brush.slot = 0;
        assert!(brush.changed_stack().is_none(), "a no-op must keep unsupported values");

        brush.textures[2].depth = 0.5;
        brush.textures[5].load(png(0.5));
        brush.save_settings(&mut e)?;
        let committed = e.revision;
        brush.save_settings(&mut e)?;
        assert_eq!(e.revision, committed);
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("displacement.3mf");
        job::save_new(&file, &e.scene.project()?)?;
        let mut copy = Editor::default();
        copy.load(&file)?;
        let stack = copy.scene.model.objects[0].volumes[0].displacement.clone().ok_or("lost")?;
        let j: Value = serde_json::from_slice(&stack.settings).unwrap();
        let l = &j["layers"][0];
        assert_eq!((&j["future"], &j["options"]["panel_mode"]), (&json!(7), &json!(1)));
        assert_eq!((&l["mystery"], &l["smoothing"], &l["projection_method"]), (&json!([1]), &json!(0.25), &json!(4)));
        assert_eq!((&l["depth_mm"], &l["path"]), (&json!(0.5), &json!("/nonexistent.png")));
        assert_eq!(j["layers"][1]["slot"], 5);
        assert_eq!(stack.images[2], original.images[2]);
        assert!(stack.images[5].is_some());

        e.command("undo")?;
        let kept = e.scene.model.objects[0].volumes[0].displacement.as_ref().ok_or("lost")?;
        assert_eq!(kept.settings, original.settings);
        brush.load_settings(&e.scene);
        assert_eq!(brush.textures[2].depth, 25.);
        assert!(brush.textures[5].png.is_empty());
        Ok(())
    }
}
