//! OrcaSlicer project metadata from Format/bbs_3mf.cpp.
use super::*;
use orca_model::{
    CutId, CutInfo, EmbossShape, FontProperties, FontSource, HorizontalAlign, ModelVolume, SvgFile, TextConfiguration,
    VerticalAlign,
    custom_gcode::{Info, Item, Mode, Type},
};
pub(super) const CUT: &str = "Metadata/cut_information.xml";
pub(super) const CUSTOM: &str = "Metadata/custom_gcode_per_layer.xml";

pub(super) fn load(parts: &BTreeMap<String, Vec<u8>>, p: &mut Project, config: bool) -> Result<()> {
    if let Some(data) = parts.get(CUT) {
        let doc = xml(data)?;
        for n in children(doc.root_element(), "object") {
            let index = attr(n, "id").parse::<usize>().map_err(|_| bad())?;
            let Some(o) = p.model.objects.get_mut(index.wrapping_sub(1)) else { continue };
            if let Some(c) = children(n, "cut_id").next() {
                o.cut_id = Some(CutId {
                    id: attr(c, "id").parse().map_err(|_| bad())?,
                    check_sum: attr(c, "check_sum").parse().map_err(|_| bad())?,
                    connectors_cnt: attr(c, "connectors_cnt").parse().map_err(|_| bad())?,
                });
            }
            for c in children(n, "connectors").flat_map(|s| children(s, "connector")) {
                let j = attr(c, "volume_id").parse::<usize>().map_err(|_| bad())?;
                if let Some(v) = o.volumes.get_mut(j) {
                    v.cut_info = Some(CutInfo {
                        connector_type: attr(c, "type").parse().map_err(|_| bad())?,
                        radius_tolerance: attr(c, "r_tolerance").parse().map_err(|_| bad())?,
                        height_tolerance: attr(c, "h_tolerance").parse().map_err(|_| bad())?,
                    })
                }
            }
        }
    }
    if config && let Some(data) = parts.get(CUSTOM) {
        // Boost.PropertyTree retains literal line breaks inside G-code attributes.
        let mut quoted = false;
        let mut escaped = Vec::with_capacity(data.len());
        for &b in data {
            if b == b'"' {
                quoted = !quoted
            }
            if quoted && b == b'\n' { escaped.extend_from_slice(b"&#10;") } else { escaped.push(b) }
        }
        let doc = xml(&escaped)?;
        let root = doc.root_element();
        if children(root, "plate").next().is_none() {
            p.model.plates_custom_gcodes.insert(0, codes(root)?);
        }
        for plate in children(root, "plate") {
            if let Some(id) = children(plate, "plate_info")
                .next()
                .and_then(|s| attr(s, "id").parse::<usize>().ok())
                .and_then(|i| i.checked_sub(1))
            {
                p.model.plates_custom_gcodes.insert(id, codes(plate)?);
            }
        }
        if let Some(first) = p.model.plates_custom_gcodes.get(&0) {
            p.model.custom_gcode = first.clone()
        }
    }
    Ok(())
}
fn codes(n: Node<'_, '_>) -> Result<Info> {
    let mut info = Info::default();
    if let Some(m) = children(n, "mode").next() {
        info.mode = match attr(m, "value") {
            "SingleExtruder" => Mode::SingleExtruder,
            "MultiAsSingle" => Mode::MultiAsSingle,
            _ => Mode::MultiExtruder,
        }
    }
    for l in children(n, "layer") {
        let color = attr(l, "color");
        let g = attr(l, "gcode");
        let (kind, extra) = if let Some(t) = l.attribute("type") {
            (
                match t {
                    "0" => Type::ColorChange,
                    "1" => Type::PausePrint,
                    "2" => Type::ToolChange,
                    "3" => Type::Template,
                    "4" => Type::Custom,
                    _ => Type::Unknown,
                },
                attr(l, "extra"),
            )
        } else {
            match g {
                "M600" => (Type::ColorChange, ""),
                "M601" => (Type::PausePrint, color),
                "tool_change" => (Type::ToolChange, ""),
                _ => (Type::Custom, g),
            }
        };
        info.gcodes.push(Item {
            print_z: attr(l, "top_z").parse().map_err(|_| bad())?,
            extruder: attr(l, "extruder").parse::<i32>().map_err(|_| bad())? as u32,
            kind,
            extra: extra.into(),
            color: color.into(),
        })
    }
    Ok(info)
}
pub(super) fn details(
    s: Node<'_, '_>,
    v: &mut ModelVolume,
    parts: &BTreeMap<String, Vec<u8>>,
    budget: &mut usize,
) -> Result<()> {
    if let Some(n) = children(s, "slic3rpe:text").chain(children(s, "text")).next() {
        let optional = |k| n.attribute(k).filter(|s| !s.is_empty()).map(String::from);
        v.text_configuration = Some(TextConfiguration {
            text: attr(n, "text").into(),
            name: attr(n, "style_name").into(),
            path: attr(n, "font_descriptor").into(),
            size_in_mm: attr(n, "line_height").parse().unwrap_or_default(),
            source: match attr(n, "font_descriptor_type") {
                "wxFontDescriptor_Windows" => FontSource::Windows,
                "wxFontDescriptor_Linux" => FontSource::Linux,
                "wxFontDescriptor_MacOsX" => FontSource::Mac,
                "file_name" => FontSource::FilePath,
                _ => FontSource::Undefined,
            },
            properties: FontProperties {
                char_gap: attr(n, "char_gap").parse().ok().filter(|&x| x != 0),
                line_gap: attr(n, "line_gap").parse().ok().filter(|&x| x != 0),
                boldness: attr(n, "boldness").parse().ok(),
                skew: attr(n, "skew").parse().ok(),
                collection_number: attr(n, "collection").parse().ok().filter(|&x| x > 0),
                per_glyph: attr(n, "per_glyph") == "1",
                align: (
                    match attr(n, "horizontal") {
                        "left" | "0" => HorizontalAlign::Left,
                        "right" | "2" => HorizontalAlign::Right,
                        _ => HorizontalAlign::Center,
                    },
                    match attr(n, "vertical") {
                        "top" | "0" => VerticalAlign::Top,
                        "bottom" | "2" => VerticalAlign::Bottom,
                        _ => VerticalAlign::Center,
                    },
                ),
                family: optional("family"),
                face_name: optional("face_name"),
                style: optional("style"),
                weight: optional("weight"),
            },
        });
    }
    if let Some(n) = children(s, "slic3rpe:shape").chain(children(s, "shape")).next() {
        let path = attr(n, "filepath3mf");
        let file_data = parts.get(path);
        if let Some(d) = file_data {
            *budget = budget.checked_sub(d.len()).ok_or_else(bad)?
        }
        let depth = attr(n, "depth").parse::<f32>().unwrap_or_default();
        v.emboss_shape = Some(EmbossShape {
            scale: f64::from(attr(n, "scale").parse::<f32>().unwrap_or_default()),
            is_healed: attr(n, "unhealed") != "1",
            depth: if depth == 0. { 10. } else { depth.into() },
            use_surface: attr(n, "use_surface") == "1",
            fix_3mf_transform: n.attribute("transform").map(matrix).transpose()?,
            svg_file: Some(SvgFile {
                path: attr(n, "filepath").into(),
                path_in_3mf: path.into(),
                file_data: file_data.map(|d| d.as_slice().into()),
            }),
            ..Default::default()
        });
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresetKind {
    Process,
    Filament,
    Machine,
}
impl PresetKind {
    pub(super) fn prefix(self) -> &'static str {
        match self {
            Self::Process => "Metadata/process_settings_",
            Self::Machine => "Metadata/machine_settings_",
            Self::Filament => "Metadata/filament_settings_",
        }
    }
}
#[derive(Clone, Debug)]
pub struct EmbeddedPreset {
    pub kind: PresetKind,
    pub name: String,
    pub version: String,
    pub config: DynamicConfig,
}
pub(super) fn presets(parts: &BTreeMap<String, Vec<u8>>, p: &mut Project) {
    for (path, data) in parts {
        let ini = path.starts_with("Metadata/print_setting_");
        let Some(kind) = [PresetKind::Process, PresetKind::Filament, PresetKind::Machine]
            .into_iter()
            .find(|k| path.starts_with(k.prefix()) || ini && *k == PresetKind::Process)
        else {
            continue;
        };
        let mut config = DynamicConfig::default();
        let version = if ini {
            if std::str::from_utf8(data).ok().and_then(|s| config.load_ini(s, &mut p.substitutions).ok()).is_none() {
                p.warnings.push(format!("Invalid embedded preset {path}"));
                continue;
            }
            String::new()
        } else {
            let Ok(mut header) = config.load_json(data, &mut p.substitutions, true) else {
                p.warnings.push(format!("Invalid embedded preset {path}"));
                continue;
            };
            header.remove("version").unwrap_or_default()
        };
        let name = match kind {
            PresetKind::Process => config.string("print_settings_id"),
            PresetKind::Machine => config.string("printer_settings_id"),
            PresetKind::Filament => config.strings("filament_settings_id").and_then(|v| v.first()).map(String::as_str),
        };
        if let Some(name) = name {
            p.presets.push(EmbeddedPreset { kind, name: name.into(), version, config })
        } else {
            p.warnings.push(format!("Missing settings ID in {path}"))
        }
    }
}

impl Project {
    /// Parsed view of the original slice statistics. Keep the XML bytes too,
    /// since newer slicers can add fields to any record.
    pub fn slice_info(&self) -> Result<Option<Document<'_>>> {
        self.parts.get("Metadata/slice_info.config").map(|bytes| xml(bytes)).transpose()
    }

    /// Resolve a plate attachment inside the package only. This includes
    /// thumbnail_file, thumbnail_no_light_file, top_file, pick_file and gcode_file.
    pub fn plate_attachment(&self, plate: usize, key: &str) -> Option<&[u8]> {
        let name = self.plates.get(plate)?.settings.get(key)?.trim_start_matches('/');
        self.parts.get(name).map(Vec::as_slice)
    }

    pub fn is_published(&self) -> bool {
        self.metadata.get("orca_published").is_some_and(|s| s == "1")
    }
}
