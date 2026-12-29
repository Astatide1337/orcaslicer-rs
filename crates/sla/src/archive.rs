//! Format/SL1.cpp. SL1 and SL1S contain the same two INI files and an
//! ordered sequence of grayscale PNG layers.
use crate::{Display, Statistics};
use orca_config::{DynamicConfig, SubstitutionContext, SubstitutionRule, enums::SLADisplayOrientation};
use orca_geometry::{ExPolygon, Scale};
use std::{
    collections::BTreeMap,
    io::{self, Cursor, Read, Write},
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

const MAX_BYTES: usize = 256 * 1024 * 1024;

/// Profile and encoded image payloads, before marching squares.
pub struct Archive {
    pub profile: DynamicConfig,
    pub substitutions: SubstitutionContext,
    pub images: Vec<(String, Vec<u8>)>,
}

pub fn read(bytes: &[u8]) -> io::Result<Archive> {
    if bytes.len() > MAX_BYTES {
        return Err(io::Error::other("SLA archive too large"));
    }
    let mut zip = ZipArchive::new(Cursor::new(bytes))?;
    let mut images = Vec::new();
    let mut ini = Vec::new();
    let mut remaining = MAX_BYTES;
    for i in 0..zip.len() {
        let entry = zip.by_index(i)?;
        let name = entry.name()?.to_ascii_lowercase();
        if name.contains("thumbnail") || !(name.ends_with(".png") || name == "prusaslicer.ini") {
            continue;
        }
        let mut data = Vec::new();
        entry.take(remaining as u64 + 1).read_to_end(&mut data)?;
        remaining =
            remaining.checked_sub(data.len()).ok_or_else(|| io::Error::other("expanded SLA archive too large"))?;
        if name == "prusaslicer.ini" {
            ini = data;
        } else {
            images.push((name, data));
        }
    }
    images.sort_by(|a, b| a.0.cmp(&b.0));
    let mut profile = DynamicConfig::default();
    let mut substitutions = SubstitutionContext::new(SubstitutionRule::Enable);
    profile
        .load_ini(std::str::from_utf8(&ini).map_err(io::Error::other)?, &mut substitutions)
        .map_err(io::Error::other)?;
    Ok(Archive { profile, substitutions, images })
}

impl Display {
    pub fn from_profile(cfg: &DynamicConfig) -> io::Result<Self> {
        let missing = || io::Error::other("incomplete SLA display profile");
        let pixels = |k| cfg.int(k).and_then(|n| usize::try_from(n).ok()).ok_or_else(missing);
        Ok(Self {
            pixels: [pixels("display_pixels_x")?, pixels("display_pixels_y")?],
            mm: [cfg.float("display_width").ok_or_else(missing)?, cfg.float("display_height").ok_or_else(missing)?],
            portrait: cfg.enumeration::<SLADisplayOrientation>("display_orientation").ok_or_else(missing)?
                == SLADisplayOrientation::Portrait,
            mirror: [
                cfg.bool("display_mirror_x").ok_or_else(missing)?,
                cfg.bool("display_mirror_y").ok_or_else(missing)?,
            ],
            gamma: cfg.float("gamma_correction").ok_or_else(missing)?,
        })
    }
}

pub struct Job<'a> {
    pub project: &'a str,
    pub profile: &'a DynamicConfig,
    pub statistics: &'a Statistics,
    pub hollow: bool,
    pub timestamp_utc: &'a str,
    pub build_id: &'a str,
}

fn ini(map: BTreeMap<&str, String>) -> String {
    map.into_iter().map(|(k, v)| format!("{k} = {v}\n")).collect()
}

impl Job<'_> {
    /// Write the printer job from positioned, merged layers. The caller supplies
    /// the UTC creation stamp and build ID, which differ between builds/runs.
    pub fn write(&self, layers: &[Vec<ExPolygon>], scale: Scale) -> io::Result<Vec<u8>> {
        if self.project.is_empty() || self.project.contains(['/', '\\', '\0', '\r', '\n']) {
            return Err(io::Error::other("invalid SLA project name"));
        }
        let mut profile = BTreeMap::new();
        for (key, opt) in self.profile.iter() {
            if !matches!(key, "compatible_printers" | "compatible_prints") && !opt.is_nil() {
                profile.insert(key, opt.serialize().map_err(io::Error::other)?);
            }
        }
        let get = |key| profile.get(key).cloned().unwrap_or_default();
        let s = self.statistics;
        let config = BTreeMap::from([
            ("action", "print".into()),
            ("jobDir", self.project.into()),
            ("layerHeight", get("layer_height")),
            ("expTime", get("exposure_time")),
            ("expTimeFirst", get("initial_exposure_time")),
            ("expUserProfile", u8::from(get("material_print_speed") == "slow").to_string()),
            ("materialName", get("sla_material_settings_id")),
            ("printerModel", get("printer_model")),
            ("printerVariant", get("printer_variant")),
            ("printerProfile", get("printer_settings_id")),
            ("printProfile", get("sla_print_settings_id")),
            ("fileCreationTimestamp", self.timestamp_utc.into()),
            ("prusaSlicerVersion", self.build_id.into()),
            ("usedMaterial", format!("{:.6}", (s.object_mm3 + s.support_mm3) / 1000.)),
            (
                "numFade",
                self.profile
                    .int("faded_layers")
                    .ok_or_else(|| io::Error::other("missing faded_layers"))?
                    .max(0)
                    .to_string(),
            ),
            ("numSlow", s.slow_layers.to_string()),
            ("numFast", s.fast_layers.to_string()),
            ("printTime", format!("{:.6}", s.estimated_seconds)),
            ("hollow", u8::from(self.hollow).to_string()),
        ]);
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default();
        zip.start_file("config.ini", options)?;
        zip.write_all(ini(config).as_bytes())?;
        zip.start_file("prusaslicer.ini", options)?;
        zip.write_all(ini(profile).as_bytes())?;
        let mut raster = Display::from_profile(self.profile)?.raster(scale).map_err(io::Error::other)?;
        for (i, layer) in layers.iter().enumerate() {
            raster.clear();
            for poly in layer {
                raster.draw(poly).map_err(io::Error::other)?;
            }
            zip.start_file(format!("{}{:05}.png", self.project, i), options)?;
            zip.write_all(&raster.to_png())?;
        }
        Ok(zip.finish()?.into_inner())
    }
}
