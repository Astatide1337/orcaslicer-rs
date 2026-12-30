//! GUI_ObjectList.cpp fix_model and FixModelByCgal.cpp.
//! Preserve successful earlier volumes even if a later one fails or is cancelled.
use super::*;

#[derive(Default)]
pub(crate) struct Report {
    pub modified: bool,
    paint_removed: bool,
    repaired: Vec<String>,
    failed: Vec<(String, String)>,
    unchanged: u32,
}

impl Report {
    pub fn message(&self, cat: &Language) -> String {
        let mut blocks = vec![];
        if self.paint_removed {
            blocks.push(cat.tr("Custom supports and color painting were removed before repairing.").to_owned());
        }
        if !self.repaired.is_empty() {
            let title = cat.plural(
                "The following model object has been repaired",
                "The following model objects have been repaired",
                self.repaired.len() as u32,
            );
            blocks.push(format!("{title}:\n   - {}", self.repaired.join("\n   - ")));
        }
        if !self.failed.is_empty() {
            let title = cat.plural(
                "Failed to repair the following model object",
                "Failed to repair the following model objects",
                self.failed.len() as u32,
            );
            let lines =
                self.failed.iter().map(|(name, error)| format!("{name}: {}", cat.tr(error))).collect::<Vec<_>>();
            blocks.push(format!("{title}:\n   - {}", lines.join("\n   - ")));
        }
        if self.unchanged > 0 {
            blocks.push(
                cat.plural(
                    "%1$d model object needed no repair.",
                    "%1$d model objects needed no repair.",
                    self.unchanged,
                )
                .replace("%1$d", &self.unchanged.to_string()),
            );
        }
        if blocks.is_empty() { cat.tr("Repairing was canceled").into() } else { blocks.join("\n\n") }
    }
}

fn painted(v: &orca_model::ModelVolume) -> bool {
    !v.supported_facets.is_empty()
        || !v.seam_facets.is_empty()
        || !v.mmu_segmentation_facets.is_empty()
        || !v.fuzzy_skin_facets.is_empty()
        || v.texture_displacement_facets.iter().any(|p| !p.is_empty())
}

pub(crate) fn run(s: &mut Scene, keep_paint: bool) -> Report {
    let mut report = Report::default();
    let chosen = s.chosen();
    for &index in &s.selected {
        let object = &mut s.model.objects[index];
        let parts = object.volumes.iter().any(|v| chosen.contains(&v.id));
        let mut modified = false;
        let mut cancelled = false;
        let mut errors = vec![];
        let count = object.volumes.len();
        for (i, v) in object.volumes.iter_mut().enumerate() {
            if parts && !chosen.contains(&v.id) {
                continue;
            }
            if !crate::edit_worker::progress(i, count) {
                cancelled = true;
                break;
            }
            let had_paint = painted(v);
            let result = orca_edit::repair_volume(v, keep_paint, |done, total| {
                let local = done.saturating_mul(100) / total.max(1);
                crate::edit_worker::progress(i * 100 + local, count * 100)
            });
            match result {
                Ok(stats) => {
                    report.paint_removed |= had_paint && !painted(v);
                    modified |= stats.modified;
                    if parts {
                        if stats.modified {
                            report.repaired.push(v.name.clone());
                        } else {
                            report.unchanged += 1;
                        }
                    }
                }
                Err("repair cancelled") => {
                    cancelled = true;
                    break;
                }
                Err(error) if parts => report.failed.push((v.name.clone(), error.into())),
                Err(error) if count > 1 => errors.push(format!("{}: {error}", v.name)),
                Err(error) => errors.push(error.into()),
            }
        }
        if modified {
            object.ensure_on_bed(false);
            report.modified = true;
        }
        if cancelled {
            break;
        }
        if !parts {
            if !errors.is_empty() {
                report.failed.push((object.name.clone(), errors.join("\n")));
            } else if modified {
                report.repaired.push(object.name.clone());
            } else {
                report.unchanged += 1;
            }
        }
    }
    if report.modified {
        s.focus = None;
    }
    report
}
