//! Refine once for the union of the painted faces. All active slots share
//! that mesh so the first layer cannot invalidate the next one's face ids.
use super::*;
use crate::bake::{self, Displace};
pub fn refined(
    volume: &ModelVolume,
    layers: &[Layer<'_>],
    edge: f64,
    mut progress: impl FnMut(usize) -> bool,
) -> Result<Option<Mesh>, &'static str> {
    let mesh = &volume.mesh;
    if !volume.mmu_segmentation_facets.is_empty()
        || !volume.supported_facets.is_empty()
        || !volume.seam_facets.is_empty()
        || !volume.fuzzy_skin_facets.is_empty()
    {
        return Ok(None);
    }
    let mut slots = vec![0u8; mesh.indices().len()];
    let mut sources = vec![];
    for (slot, paint) in volume.texture_displacement_facets.iter().enumerate() {
        if paint.is_empty() {
            continue;
        }
        let Some(l) = layers.iter().find(|l| l.slot == slot && !l.png.is_empty()) else { return Ok(None) };
        if !progress(slot) {
            return Err("Texture bake cancelled");
        }
        for (i, bits) in slots.iter_mut().enumerate() {
            match paint.get_triangle_as_string(i).as_str() {
                "" | "0" => {}
                "4" => *bits |= 1 << slot,
                _ => return Ok(None),
            }
        }
        let image = Image::decode(l.png, l.adjustments).ok_or("Cannot decode texture")?;
        let (patch, _) = TriangleSelector::new(mesh, paint).get_facets_strict(1);
        if patch.indices().is_empty() {
            continue;
        }
        let ns = normals(mesh, &slots.iter().map(|&m| m & (1 << slot) != 0).collect::<Vec<_>>());
        sources.push((l, image, Frame::new(&patch, &ns)));
    }
    if sources.is_empty() {
        return Ok(None);
    }
    let flags: Vec<_> = slots.iter().map(|&m| m == 0).collect();
    let mut stage = 10;
    let mut result = bake::refine(mesh, &flags, edge, 1_000_000, || {
        stage = (stage + 2).min(48);
        progress(stage)
    })?;
    let mut masks = HashMap::new();
    for (tri, &source) in result.positions.chunks_exact(3).zip(&result.parent) {
        for &p in tri {
            *masks.entry(bake::key(p.map(f64::from))).or_insert(0u8) |= slots[source];
        }
    }
    if !progress(50) {
        return Err("Texture bake cancelled");
    }
    let settings = Displace {
        amplitude: 1.,
        bottom_angle: 0.,
        min_z: mesh.vertices().iter().map(|p| p[2]).fold(f32::MAX, f32::min),
        ..Default::default()
    };
    result.displace(settings, |p, _, blend| {
        let mask = masks[&bake::key(p.map(f64::from))];
        let mut height = None;
        for (l, img, frame) in &sources {
            if mask & (1 << l.slot) == 0 {
                continue;
            }
            let h = img
                .taps(l, p, blend, frame, None)
                .into_iter()
                .filter(|(_, w)| *w > 0.)
                .map(|(uv, w)| w * img.sample(uv, l.tile, None))
                .sum::<f32>();
            let value = (h - l.midlevel) * l.depth_mm * if l.invert { -1. } else { 1. };
            height = Some(height.map_or(value, |prev| l.blend.apply(prev, value)));
        }
        height.unwrap_or(0.)
    });
    drop(masks);
    if !progress(75) {
        return Err("Texture bake cancelled");
    }
    if !result.moved {
        return Ok(Some((**mesh).clone()));
    }
    result.bottom(settings.min_z);
    let locked: Vec<_> = result.excluded.chunks_exact(3).map(|f| f[0] > 0.99).collect();
    let before = locked.len().max(1);
    result.decimate(
        250_000 + locked.iter().filter(|&&x| x).count(),
        true,
        (edge / 32.).clamp(0.005, 0.05),
        &locked,
        &[],
        |n| progress(75 + 24 * before.saturating_sub(n) / before),
    )?;
    if !progress(100) {
        return Err("Texture bake cancelled");
    }
    result.welded().map(Some)
}
