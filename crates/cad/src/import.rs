//! SketchImport.cpp: keep the source art centred, then apply placement on replay.
use super::*;
use orca_edit::emboss;
use orca_geometry::{ExPolygon, union_ex};
use orca_project::nanosvg::{self, Paint};
pub type Regions = Vec<Vec<Vec<[f64; 2]>>>;
pub fn transform(regions: &Regions, offset: [f64; 2], scale: [f64; 2]) -> Regions {
    let mut copy = regions.clone();
    for p in copy.iter_mut().flatten().flatten() {
        for i in 0..2 {
            p[i] = p[i] * scale[i] + offset[i]
        }
    }
    copy
}
fn center(polys: Vec<ExPolygon>, scale: f64) -> Result<Regions> {
    if polys.is_empty() {
        return Err("No filled outlines");
    }
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    let regions = polys
        .into_iter()
        .map(|p| {
            std::iter::once(p.contour)
                .chain(p.holes)
                .map(|ring| {
                    ring.points
                        .into_iter()
                        .map(|p| {
                            let q = [p.x as f64 * scale, p.y as f64 * scale];
                            for i in 0..2 {
                                min[i] = min[i].min(q[i]);
                                max[i] = max[i].max(q[i])
                            }
                            q
                        })
                        .collect()
                })
                .collect()
        })
        .collect();
    Ok(transform(&regions, [0, 1].map(|i| -0.5 * (min[i] + max[i])), [1., 1.]))
}
pub fn text(font: &[u8], content: &str, height: f32) -> Result<Regions> {
    if !height.is_finite() || height <= 0. || content.is_empty() {
        return Err("Invalid text or height");
    }
    let glyphs = emboss::text_shapes(font, content, height, 0, |_, _| true)?;
    let shapes = glyphs.into_iter().flat_map(|g| g.shape).collect::<Vec<_>>();
    center(union_ex(&shapes), emboss::text_scale(font, height)?)
}
pub fn svg(data: &[u8], scale: f64) -> Result<Regions> {
    if !scale.is_finite() || scale <= 0. {
        return Err("Invalid SVG scale");
    }
    let mut image = nanosvg::parse(data, "mm", 96.);
    // The line around a filled shape would become a band.
    image.shapes.iter_mut().filter(|s| s.fill != Paint::None).for_each(|s| s.stroke = Paint::None);
    let shapes = emboss::drawing::drawn(&image, 1e6, 0.3)?;
    center(shapes.into_iter().flat_map(|d| d.shape).collect(), scale * 1e-6)
}
