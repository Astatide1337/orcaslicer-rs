//! GLGizmoEmboss.cpp, FontConfigHelp.cpp and WxFontUtils.cpp.
use super::*;
use ab_glyph::{Font, FontVec, ScaleFont, point};
use orca_model::{FontProperties, FontSource, TextConfiguration};
use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::{self, Receiver};

pub(super) const SOURCE: FontSource = if cfg!(windows) {
    FontSource::Windows
} else if cfg!(target_os = "macos") {
    FontSource::Mac
} else {
    FontSource::Linux
};

#[derive(Clone, Debug)]
pub(super) struct Face {
    pub name: String,
    pub path: PathBuf,
    pub index: u32,
    pub weight: i32,
    // Fontconfig: roman = 0, italic = 100, oblique = 110.
    slant: i32,
    width: i32,
    monospace: bool,
}

fn weight_name(weight: i32) -> &'static str {
    match weight {
        100 => "thin",
        200 => "extraLight",
        300 => "light",
        500 => "medium",
        600 => "semibold",
        700 => "bold",
        800 => "extraBold",
        900 => "heavy",
        1000 => "extraHeavy",
        _ => "",
    }
}

fn description_weight(word: &str) -> Option<i32> {
    let normalized = word.to_ascii_lowercase().replace('-', "");
    (100..=1000).step_by(100).find(|&w| w != 400 && weight_name(w).eq_ignore_ascii_case(&normalized))
}

impl Face {
    pub fn italic(&self) -> bool {
        self.slant != 0
    }

    pub fn describe(&self, config: &mut TextConfiguration) {
        config.source = SOURCE;
        config.path = self.descriptor();
        config.properties.face_name = Some(self.name.clone());
        let lower = self.name.to_ascii_lowercase();
        config.properties.family = if self.monospace || lower.starts_with("courier") {
            Some("teletype".into())
        } else if lower.contains("sans") {
            Some("swiss".into())
        } else if lower.contains("serif") || lower.starts_with("times") {
            Some("roman".into())
        } else if lower.starts_with("old") {
            Some("decorative".into())
        } else {
            None
        };
        config.properties.style = self.italic().then(|| if self.slant == 110 { "slant" } else { "italic" }.into());
        let weight = weight_name(self.weight);
        config.properties.weight = (!weight.is_empty()).then(|| weight.into());
        // The original Linux resolver returns a file. Its collection defaults to face 0.
        config.properties.collection_number = None;
    }

    pub fn descriptor(&self) -> String {
        if cfg!(windows) {
            // wxNativeFontInfo::ToString, version 1, followed by LOGFONT fields.
            return format!("1;10;-13;0;0;0;{};{};0;0;1;0;0;0;0;{}", self.weight, u8::from(self.italic()), self.name);
        }
        if cfg!(target_os = "macos") {
            // wx accepts a family name in the PostScript-name slot of version 1.
            let style = if self.italic() { 93 } else { 90 };
            return format!("1;10;70;{style};{};0;0;{};-1", self.weight, self.name);
        }
        let mut words = vec![self.name.clone()];
        let weight = match self.weight {
            100 => "Thin",
            200 => "Ultra-Light",
            300 => "Light",
            380 => "Book",
            500 => "Medium",
            600 => "Semi-Bold",
            700 => "Bold",
            800 => "Ultra-Bold",
            900 => "Heavy",
            1000 => "Ultra-Heavy",
            _ => "",
        };
        let width = match self.width {
            50 => "Ultra-Condensed",
            63 => "Extra-Condensed",
            75 => "Condensed",
            87 => "Semi-Condensed",
            113 => "Semi-Expanded",
            125 => "Expanded",
            150 => "Extra-Expanded",
            200 => "Ultra-Expanded",
            _ => "",
        };
        for word in [
            weight,
            if self.slant == 110 {
                "Oblique"
            } else if self.italic() {
                "Italic"
            } else {
                ""
            },
            width,
        ] {
            if !word.is_empty() {
                words.push(word.into());
            }
        }
        // A trailing comma makes a family ending in a Pango style word unambiguous.
        if words.len() == 1 && self.name.split_whitespace().last().is_some_and(is_style_word) {
            words[0].push(',');
        }
        words.push("10".into());
        words.join(" ")
    }
}

fn is_style_word(word: &str) -> bool {
    description_weight(word).is_some()
        || matches!(
            word.to_ascii_lowercase().as_str(),
            "normal"
                | "regular"
                | "bold"
                | "italic"
                | "oblique"
                | "ultra-light"
                | "ultra-bold"
                | "ultra-heavy"
                | "book"
        )
        || word.ends_with("Condensed")
        || word.ends_with("Expanded")
}

fn description_parts(description: &str, source: FontSource) -> (&str, i32, i32, i32) {
    if source == FontSource::Windows {
        let mut fields = description.split(';');
        let v1 = fields.next() == Some("1");
        let weight = fields.nth(if v1 { 5 } else { 4 }).and_then(|v| v.parse().ok()).unwrap_or(400);
        let slant = if fields.next() == Some("1") { 100 } else { 0 };
        return (fields.nth(7).unwrap_or_default(), weight, slant, 100);
    }
    if source == FontSource::Mac {
        let fields: Vec<_> = description.split(';').take(9).collect();
        return match fields.as_slice() {
            ["1", _, _, style, weight, _, _, name, _] | ["0", _, _, style, weight, _, name, _] => {
                (name, weight.parse().unwrap_or(400), if *style == "93" || *style == "94" { 100 } else { 0 }, 100)
            }
            _ => ("", 400, 0, 100),
        };
    }
    let mut description = description.trim_start_matches("underlined ").trim_start_matches("strikethrough ");
    let (mut weight, mut slant, mut width) = (400, 0, 100);
    if let Some((name, size)) = description.rsplit_once(' ')
        && size.trim_end_matches("px").parse::<f32>().is_ok()
    {
        description = name;
    }
    while let Some((name, word)) = description.rsplit_once(' ') {
        match word.to_ascii_lowercase().as_str() {
            "italic" => slant = 100,
            "oblique" => slant = 110,
            "book" => weight = 380,
            "ultra-light" | "ultralight" => weight = 200,
            "ultra-bold" | "ultrabold" => weight = 800,
            "ultra-heavy" | "ultraheavy" => weight = 1000,
            "regular" | "normal" => {}
            "ultra-condensed" => width = 50,
            "extra-condensed" => width = 63,
            "condensed" => width = 75,
            "semi-condensed" => width = 87,
            "semi-expanded" => width = 113,
            "expanded" => width = 125,
            "extra-expanded" => width = 150,
            "ultra-expanded" => width = 200,
            _ => {
                if let Some(w) = description_weight(word) {
                    weight = w
                } else {
                    break;
                }
            }
        }
        description = name;
    }
    (description.trim_end_matches(','), weight, slant, width)
}

#[derive(Default)]
pub(super) struct Catalog(BTreeMap<String, Vec<Face>>);

impl Catalog {
    pub fn discover(root: &Path) -> Self {
        let mut catalog = Self::default();
        #[cfg(target_os = "linux")]
        catalog.linux();
        #[cfg(windows)]
        {
            if let Some(path) = std::env::var_os("WINDIR") {
                catalog.directory(&PathBuf::from(path).join("Fonts"));
            }
            for key in [
                r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts",
                r"HKCU\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts",
            ] {
                if let Ok(output) = std::process::Command::new("reg").args(["query", key]).output() {
                    for file in String::from_utf8_lossy(&output.stdout)
                        .lines()
                        .filter_map(|line| line.split_once("REG_SZ").map(|(_, path)| Path::new(path.trim())))
                        .filter(|file| file.is_absolute())
                    {
                        catalog.file(file);
                    }
                }
            }
            if let Some(path) = std::env::var_os("LOCALAPPDATA") {
                catalog.directory(&PathBuf::from(path).join("Microsoft/Windows/Fonts"));
            }
        }
        #[cfg(target_os = "macos")]
        {
            for path in ["/System/Library/Fonts", "/System/Library/Fonts/Supplemental", "/Library/Fonts"] {
                catalog.directory(Path::new(path));
            }
            if let Some(path) = std::env::var_os("HOME") {
                catalog.directory(&PathBuf::from(path).join("Library/Fonts"));
            }
        }
        if cfg!(any(target_os = "linux", windows)) {
            catalog.directory(&root.join("fonts"));
        }
        catalog
    }

    fn insert(&mut self, face: Face) {
        if !face.name.is_empty() && !face.name.starts_with('@') {
            let faces = self.0.entry(face.name.clone()).or_default();
            if !faces.iter().any(|f| f.path == face.path && f.index == face.index) {
                faces.push(face);
            }
        }
    }

    #[cfg(target_os = "linux")]
    fn linux(&mut self) {
        const FIELDS: &str =
            "%{family[0]}\t%{file}\t%{index}\t%{weight}\t%{slant}\t%{width}\t%{spacing}\t%{fontformat}\n";
        let read = |line: &str| {
            let [name, file, index, weight, slant, width, spacing, format] =
                <[&str; 8]>::try_from(line.split('\t').collect::<Vec<_>>()).ok()?;
            let index: u32 = index.parse().ok()?;
            if index > u16::MAX.into() || !matches!(format, "TrueType" | "CFF") {
                return None;
            }
            let weight = match weight.parse::<i32>().ok()? {
                ..=9 => 100,
                10..=44 => 200,
                45..=64 => 300,
                65..=77 => 380,
                78..=89 => 400,
                90..=99 => 500,
                100..=179 => 600,
                180..=202 => 700,
                203..=207 => 800,
                208..=212 => 900,
                _ => 1000,
            };
            Some(Face {
                name: name.into(),
                path: file.into(),
                index,
                weight,
                slant: slant.parse().ok()?,
                width: width.parse().ok()?,
                monospace: matches!(spacing, "100" | "110"),
            })
        };
        let run = |command, args: &[&str]| {
            std::process::Command::new(command)
                .args(args)
                .output()
                .ok()
                .filter(|out| out.status.success())
                .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        };
        if let Some(output) = run("fc-list", &["--format", FIELDS, ":scalable=true"]) {
            for face in output.lines().filter_map(read) {
                self.insert(face);
            }
        }
        for name in ["Sans", "Serif", "Monospace", "System-ui"] {
            for attributes in ["", ":weight=bold", ":slant=italic", ":weight=bold:slant=italic"] {
                if let Some(mut face) = run("fc-match", &["--format", FIELDS, &format!("{name}{attributes}")])
                    .as_deref()
                    .and_then(|s| s.lines().next())
                    .and_then(read)
                {
                    face.name = name.into();
                    self.insert(face);
                }
            }
        }
    }

    fn directory(&mut self, path: &Path) {
        for file in std::fs::read_dir(path).into_iter().flatten().flatten() {
            self.file(&file.path());
        }
    }

    fn file(&mut self, path: &Path) {
        use ttf_parser::name_id;
        if !path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|ext| ["ttf", "ttc", "otf", "otc"].iter().any(|kind| ext.eq_ignore_ascii_case(kind)))
        {
            return;
        }
        let Ok(bytes) = std::fs::read(path) else { return };
        for index in 0..ttf_parser::fonts_in_collection(&bytes).unwrap_or(1) {
            let Ok(face) = ttf_parser::Face::parse(&bytes, index) else { continue };
            if face.tables().glyf.is_none() && face.tables().cff.is_none() {
                continue;
            }
            let name = |id| {
                face.names()
                    .into_iter()
                    .filter(|n| n.name_id == id)
                    .filter_map(|n| {
                        n.to_string().map(|s| (n.language() != ttf_parser::Language::English_UnitedStates, s))
                    })
                    .min()
                    .map(|(_, s)| s)
            };
            let family = if cfg!(windows) {
                name(name_id::FAMILY)
            } else {
                name(name_id::TYPOGRAPHIC_FAMILY).or_else(|| name(name_id::FAMILY))
            };
            let Some(name) = family else { continue };
            self.insert(Face {
                name,
                path: path.to_owned(),
                index,
                weight: i32::from(face.weight().to_number()),
                slant: if face.is_oblique() {
                    110
                } else if face.is_italic() {
                    100
                } else {
                    0
                },
                width: 100,
                monospace: face.is_monospaced(),
            });
        }
    }

    pub fn get(&self, name: &str, weight: i32, slant: i32, width: i32) -> Option<&Face> {
        self.0
            .get(name)
            .or_else(|| self.0.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, v)| v))?
            .iter()
            .min_by_key(|f| {
                (
                    f.slant != slant,
                    f.italic() != (slant != 0),
                    f.width.abs_diff(width),
                    f.weight.abs_diff(weight),
                    &f.path,
                    f.index,
                )
            })
    }

    pub fn regular(&self, name: &str) -> Option<&Face> {
        self.get(name, 400, 0, 100)
    }

    pub fn resolve(&self, config: &TextConfiguration) -> Option<&Face> {
        if config.source == SOURCE {
            let (family, weight, slant, width) = description_parts(&config.path, SOURCE);
            if let Some(face) = self.get(family, weight, slant, width) {
                return Some(face);
            }
            if !family.is_empty() {
                return config.properties.face_name.as_deref().and_then(|name| self.get(name, weight, slant, width));
            }
        }
        let f = &config.properties;
        self.get(
            f.face_name.as_deref()?,
            f.weight.as_deref().and_then(description_weight).unwrap_or(400),
            match f.style.as_deref() {
                Some("italic") => 100,
                Some("slant") => 110,
                _ => 0,
            },
            100,
        )
    }

    pub fn fallback(&self, props: &FontProperties) -> Option<&Face> {
        let names: &[_] = match props.family.as_deref() {
            Some("modern" | "teletype") => &["Monospace", "Consolas", "Menlo"],
            Some("roman") => &["Serif", "Times New Roman", "Times"],
            _ => &["Sans", "Segoe UI", "Helvetica"],
        };
        names
            .iter()
            .find_map(|name| {
                self.get(
                    name,
                    props.weight.as_deref().and_then(description_weight).unwrap_or(400),
                    match props.style.as_deref() {
                        Some("italic") => 100,
                        Some("slant") => 110,
                        _ => 0,
                    },
                    100,
                )
            })
            .or_else(|| self.regular("Sarabun"))
            .or_else(|| self.0.values().find_map(|faces| faces.first()))
    }

    pub fn variant(&self, face: &Face, bold: bool, italic: bool) -> Option<&Face> {
        let slants = if italic { [100, 110] } else { [0, 0] };
        let weights: &[_] = if bold { &[700, 900, 800, 1000] } else { &[400] };
        slants
            .into_iter()
            .flat_map(|slant| weights.iter().map(move |weight| (slant, *weight)))
            .filter_map(|(slant, weight)| self.get(&face.name, weight, slant, face.width))
            .find(|next| next.italic() == italic && (next.weight >= 600) == bold)
    }
}

#[derive(Default)]
pub(super) struct Fonts {
    pub catalog: Option<Catalog>,
    pending: Option<Receiver<Catalog>>,
}

impl Fonts {
    pub fn load(&mut self, root: &Path, ctx: &Context) {
        if let Some(pending) = &self.pending {
            match pending.try_recv() {
                Ok(catalog) => self.catalog = Some(catalog),
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => self.catalog = Some(Catalog::default()),
            }
            self.pending = None;
        }
        if self.catalog.is_none() {
            let (send, receive) = mpsc::channel();
            let (root, ctx) = (root.to_owned(), ctx.clone());
            if std::thread::Builder::new()
                .name("emboss-fonts".into())
                .spawn(move || {
                    let _ = send.send(Catalog::discover(&root));
                    ctx.request_repaint();
                })
                .is_ok()
            {
                self.pending = Some(receive);
            } else {
                self.catalog = Some(Catalog::default());
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Picker {
    filter: String,
    text: String,
    images: VecDeque<(String, Option<egui::TextureHandle>)>,
    pending: HashMap<String, Receiver<Option<egui::ColorImage>>>,
}

impl Picker {
    fn poll(&mut self, ctx: &Context) {
        self.pending.retain(|name, pending| match pending.try_recv() {
            Ok(image) => {
                if self.images.len() == 32 {
                    self.images.pop_front();
                }
                let texture = image.map(|image| ctx.load_texture(name, image, egui::TextureOptions::LINEAR));
                self.images.push_back((name.clone(), texture));
                false
            }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(mpsc::TryRecvError::Disconnected) => false,
        });
    }

    fn queue(&mut self, face: &Face, ctx: &Context) {
        if self.pending.len() >= 2 || self.pending.contains_key(&face.name) {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let (sample, face, ctx) = (self.text.clone(), face.clone(), ctx.clone());
        let name = face.name.clone();
        if std::thread::Builder::new()
            .name("emboss-preview".into())
            .spawn(move || {
                let _ = tx.send(preview(&face, &sample));
                ctx.request_repaint();
            })
            .is_ok()
        {
            self.pending.insert(name, rx);
        }
    }

    pub fn show(&mut self, ui: &mut Ui, cat: &Language, catalog: &Catalog, selected: &str, text: &str) -> Option<Face> {
        let text: String = text.lines().find(|line| !line.trim().is_empty()).unwrap_or("").chars().take(24).collect();
        if self.text != text {
            self.text = text;
            self.images.clear();
            self.pending.clear();
        }
        self.poll(ui.ctx());
        let mut result = None;
        let opening = !egui::ComboBox::is_open(ui.ctx(), ui.make_persistent_id(Id::new("emboss font")));
        if opening {
            self.filter.clear();
        }
        egui::ComboBox::from_id_salt("emboss font")
            .width(336.)
            .selected_text(selected)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                let search = ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text(cat.tr("Search")));
                if opening || ui.ctx().memory(|memory| memory.focused().is_none()) {
                    search.request_focus();
                }
                let query = self.filter.to_lowercase();
                let names: Vec<_> = catalog.0.keys().filter(|name| name.to_lowercase().contains(&query)).collect();
                ScrollArea::vertical().max_height(240.).show_rows(ui, 27., names.len(), |ui, rows| {
                    for name in &names[rows] {
                        let Some(face) = catalog.regular(name) else { continue };
                        ui.horizontal(|ui| {
                            let response =
                                ui.add_sized([150., 27.], Button::selectable(selected == *name, *name).truncate());
                            if response.clicked() {
                                result = Some(face.clone());
                                ui.close();
                            }
                            match self.images.iter().find(|(key, _)| key == *name) {
                                Some((_, Some(image))) => {
                                    let response = ui.add(
                                        egui::Image::new((image.id(), vec2(132., 24.)))
                                            .tint(ui.visuals().text_color())
                                            .sense(egui::Sense::click()),
                                    );
                                    if response.clicked() {
                                        result = Some(face.clone());
                                        ui.close();
                                    }
                                }
                                Some((_, None)) => {
                                    ui.label(cat.tr("No symbol"));
                                }
                                None => {
                                    ui.label(cat.tr("Loading"));
                                    self.queue(face, ui.ctx());
                                }
                            }
                        });
                    }
                });
            });
        if result.is_some() {
            self.filter.clear();
        }
        result
    }
}

fn preview(face: &Face, text: &str) -> Option<egui::ColorImage> {
    let bytes = std::fs::read(&face.path).ok()?;
    let font = FontVec::try_from_vec_and_index(bytes, face.index).ok()?;
    let scaled = font.as_scaled(21.);
    let mut x = 1.;
    let baseline = scaled.ascent() + 2.;
    let mut pixels = vec![0u8; 132 * 24];
    for c in if text.is_empty() { &face.name } else { text }.chars().take(24) {
        let id = font.glyph_id(c);
        if id.0 == 0 {
            continue;
        }
        let glyph = id.with_scale_and_position(21., point(x, baseline));
        if let Some(outline) = font.outline_glyph(glyph) {
            let bounds = outline.px_bounds();
            outline.draw(|a, b, coverage| {
                let (a, b) = (a as i32 + bounds.min.x as i32, b as i32 + bounds.min.y as i32);
                if (0..132).contains(&a) && (0..24).contains(&b) {
                    let pixel = &mut pixels[b as usize * 132 + a as usize];
                    *pixel = (*pixel).max((coverage * 255.) as u8);
                }
            });
        }
        x += scaled.h_advance(id);
        if x >= 132. {
            break;
        }
    }
    pixels.iter().any(|&v| v != 0).then(|| {
        let rgba: Vec<_> = pixels.into_iter().flat_map(|a| [255, 255, 255, a]).collect();
        egui::ColorImage::from_rgba_unmultiplied([132, 24], &rgba)
    })
}

#[test]
fn native_descriptors_and_catalog_matching() {
    assert_eq!(description_parts("DejaVu Sans Bold Oblique 10", FontSource::Linux), ("DejaVu Sans", 700, 110, 100));
    assert_eq!(description_parts("Family Medium, 11", FontSource::Linux), ("Family Medium", 400, 0, 100));
    assert_eq!(
        description_parts("1;10;-13;0;0;0;700;1;0;0;1;0;0;0;0;Segoe UI", FontSource::Windows),
        ("Segoe UI", 700, 100, 100)
    );
    let mut catalog = Catalog::default();
    for (name, path, weight, slant) in [
        ("Face", "regular.ttf", 400, 0),
        ("Face", "bold-italic.ttf", 700, 100),
        ("@vertical", "vertical.ttf", 400, 0),
        ("Sans", "regular.ttf", 400, 0),
    ] {
        catalog.insert(Face {
            name: name.into(),
            path: path.into(),
            index: 0,
            weight,
            slant,
            width: 100,
            monospace: false,
        });
    }
    assert_eq!(catalog.0.keys().cloned().collect::<Vec<_>>(), ["Face", "Sans"]);
    let regular = catalog.regular("Face").unwrap();
    assert_eq!(regular.path, Path::new("regular.ttf"));
    assert_eq!(catalog.variant(regular, true, true).unwrap().path, Path::new("bold-italic.ttf"));
    assert!(catalog.variant(regular, true, false).is_none());
    let missing = TextConfiguration {
        source: FontSource::Windows,
        path: "Missing".into(),
        properties: FontProperties { face_name: Some("Missing".into()), ..Default::default() },
        ..Default::default()
    };
    assert!(catalog.resolve(&missing).is_none());
    assert_eq!(catalog.fallback(&missing.properties).unwrap().name, "Sans");
}
