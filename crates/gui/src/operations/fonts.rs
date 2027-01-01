//! GLGizmoEmboss.cpp, FontConfigHelp.cpp and WxFontUtils.cpp.
use super::styles::Action;
use super::*;
use crate::look::Look;
use crate::panel::{self, im::Im};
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
    /// Whether the file has outlines that the original can read, `create_font_file`.
    pub fn letters(&self) -> bool {
        let Ok(bytes) = std::fs::read(&self.path) else { return false };
        ttf_parser::Face::parse(&bytes, self.index).is_ok_and(|f| f.tables().glyf.is_some() || f.tables().cff.is_some())
    }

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

pub(super) fn description_parts(description: &str, source: FontSource) -> (&str, i32, i32, i32) {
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

/// The height of a row in the lists of styles and fonts, `scaled(32.f / 15.f)`.
const ROW: f32 = 38.;
/// The height of the letters in a picture
const TALL: f32 = 28.;

/// The text in a face, for a row of a list.
#[derive(Clone)]
struct Sample {
    path: PathBuf,
    text: String,
    config: FontProperties,
    size: f32,
    wide: f32,
    /// Free pixels above the letters
    pad: f32,
}

/// The lists of fonts and styles with their pictures, which are drawn in the background.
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
                let texture = image.map(|image| ctx.load_texture(name, image, egui::TextureOptions::NEAREST));
                self.images.push_back((name.clone(), texture));
                false
            }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(mpsc::TryRecvError::Disconnected) => false,
        });
    }

    fn queue(&mut self, name: &str, sample: Sample, ctx: &Context) {
        if self.pending.len() >= 2 || self.pending.contains_key(name) {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        let thread = std::thread::Builder::new().name("emboss-preview".into());
        let spawned = thread.spawn(move || {
            let _ = tx.send(sample.draw());
            ctx.request_repaint();
        });
        if spawned.is_ok() {
            self.pending.insert(name.into(), rx);
        }
    }

    /// Draws the picture `name` at a place, and asks for it if it is not there. Gives what to write instead.
    fn picture(&mut self, ui: &Ui, name: &str, at: Pos2, share: f32, sample: impl FnOnce() -> Sample) -> &'static str {
        if let Some((_, image)) = self.images.iter().find(|(key, _)| key == name) {
            let Some(image) = image else { return "No symbol" };
            let rect = Rect::from_min_size(at, image.size_vec2());
            egui::Image::new(image).tint(panel::ink(Look::of(ui)).gamma_multiply(share)).paint_at(ui, rect);
            return "";
        }
        let waits = self.pending.len() >= 2 && !self.pending.contains_key(name);
        self.queue(name, sample(), ui.ctx());
        if waits { "In queue" } else { "Loading" }
    }

    fn renew(&mut self, ctx: &Context, text: &str) {
        if self.text != text {
            self.text = text.into();
            self.images.clear();
            self.pending.clear();
        }
        self.poll(ctx);
    }

    /// `draw_font_list`. Gives the face that was picked.
    pub fn fonts(
        &mut self,
        im: &mut Im<'_>,
        (cat, [arrow, cross]): (&Language, [Option<egui::Image<'static>>; 2]),
        catalog: &Catalog,
        selected: &str,
        text: &str,
    ) -> Option<Face> {
        self.renew(im.ui.ctx(), text);
        let input = 12. * im.width("M");
        let r = im.combo_box("emboss font", 2. * input, selected, true);
        let opens = r.clicked();
        if opens {
            self.filter.clear();
        }
        let look = Look::of(im.ui);
        let line = Color32::from_rgba_unmultiplied(110, 110, 128, 128);
        let frame = egui::Frame::new().fill(look.panel).stroke(Stroke::new(1., line)).corner_radius(4);
        let (wide, mut picked) = (r.rect.width(), None);
        Popup::menu(&r).gap(4.).width(wide - 2.).frame(frame).close_behavior(CLOSE).show(|ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let (top, _) = ui.allocate_exact_size(vec2(wide - 2., ROW - 1.), Sense::hover());
            let edit = egui::TextEdit::singleline(&mut self.filter).frame(false).margin(Margin::ZERO);
            let inner = Rect::from_min_size(top.min + vec2(4., 9.), vec2(wide - 34., 18.));
            let mut field = ui.new_child(egui::UiBuilder::new().max_rect(inner));
            slim(&mut field);
            // Its own area, as the list would scroll to the cursor.
            let search = ScrollArea::horizontal().show(&mut field, |ui| {
                ui.add(edit.font(FontId::proportional(panel::TEXT)).desired_width(inner.width()))
            });
            if opens {
                search.inner.request_focus();
            }
            let place = Rect::from_min_size(top.right_top() + vec2(-24., 9.), Vec2::splat(18.));
            if let Some(icon) = if self.filter.is_empty() { arrow } else { cross } {
                icon.tint(panel::ink(look)).paint_at(ui, place);
            }
            let clear = ui.interact(place, ui.id().with("clear"), Sense::click());
            clear.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Clear"));
            if clear.clicked() {
                self.filter.clear();
            }
            let query = self.filter.to_lowercase();
            // Names that begin with the words come first.
            let mut names: Vec<(usize, &String)> = catalog
                .0
                .keys()
                .filter_map(|name| Some((name.to_lowercase().find(&query).filter(|_| !query.is_empty())?, name)))
                .collect();
            names.sort_by_key(|(at, _)| *at);
            if query.is_empty() {
                names = catalog.0.keys().map(|name| (0, name)).collect();
            }
            ui.painter().hline(top.x_range(), top.bottom(), Stroke::new(1., line));
            let high = 7.75 * ROW;
            let mut list = ScrollArea::vertical().max_height(high).min_scrolled_height(high).auto_shrink([false; 2]);
            if opens && let Some(now) = names.iter().position(|(_, name)| *name == selected) {
                list = list.vertical_scroll_offset((now as f32 * ROW - 3.4 * ROW).max(0.));
            }
            slim(ui);
            ui.set_clip_rect(ui.clip_rect().intersect(Rect::everything_left_of(top.right())));
            list.show_rows(ui, ROW, names.len(), |ui, rows| {
                for (_, name) in &names[rows] {
                    let Some(face) = catalog.regular(name) else { continue };
                    let (row, r) = ui.allocate_exact_size(vec2(wide - 5., ROW), Sense::click());
                    panel::choice(ui, row, &r, *name == selected);
                    panel::write(ui, row.min + vec2(28., 0.5 * ROW - 12.), &truncated(ui, name, input));
                    let first = self.text.lines().next().unwrap_or_default();
                    let text = if first.trim().is_empty() { "AaBbCc 123" } else { first }.to_owned();
                    let config = FontProperties {
                        collection_number: (face.index != 0).then_some(face.index),
                        ..Default::default()
                    };
                    let sample = || Sample { path: face.path.clone(), text, config, size: 10., wide: input, pad: 0. };
                    let at = pos2(row.left() + input + 29., row.top());
                    let state = self.picture(ui, name, at, 0.2, sample);
                    if !state.is_empty() {
                        let dots = if state == "No symbol" { " " } else { " ... " };
                        panel::write(ui, at, &format!("{dots}{}", cat.tr(state)));
                    }
                    r.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, *name == selected, *name));
                    panel::tip_over(&r, ui.ctx().content_rect(), name);
                    if r.clicked() {
                        picked = Some(face.clone());
                        ui.close();
                    }
                }
            });
        });
        picked
    }

    /// The list of `draw_style_list`, whose rows can be dragged to another place.
    pub fn styles(
        &mut self,
        im: &mut Im<'_>,
        catalog: &Catalog,
        styles: &mut super::styles::Styles,
        (stored, shown): (Option<usize>, &str),
        text: &str,
    ) -> (Response, Option<Action>) {
        self.renew(im.ui.ctx(), text);
        let wide = 24. * im.width("M");
        let name_width = im.width("Maximal style name..");
        let r = im.combo_box("emboss style", wide, shown, false);
        let look = Look::of(im.ui);
        let line = Color32::from_rgba_unmultiplied(110, 110, 128, 128);
        let frame = egui::Frame::new().fill(look.panel).stroke(Stroke::new(1., line));
        let frame = frame.inner_margin(Margin { left: 3, right: 0, top: 0, bottom: 0 });
        let (wide, mut picked, mut moved) = (r.rect.width(), None, None);
        // `max_height` of the popup, with the window padding around the rows and the bar behind them
        let (high, all) = (204., 20. + styles.items.len() as f32 * ROW);
        let across = wide + if all > high { 11. } else { 7. };
        Popup::menu(&r).gap(0.).width(across).frame(frame).show(|ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            slim(ui);
            ScrollArea::vertical().max_height(high).show(ui, |ui| {
                ui.allocate_space(vec2(across - 3., 9.));
                for (i, style) in styles.items.iter().enumerate() {
                    let (row, _) = ui.allocate_exact_size(vec2(wide, ROW), Sense::hover());
                    // The drag goes along with the style.
                    let id = ui.id().with(("style", &style.config.name));
                    let r = ui.interact(row, id, Sense::click_and_drag());
                    panel::choice(ui, row, &r, stored == Some(i));
                    let name = &style.config.name;
                    panel::write(ui, row.min + vec2(18., 0.5 * ROW - 12.), &truncated(ui, name, name_width));
                    if let Some(face) = catalog.resolve(&style.config) {
                        let config = style.config.properties.clone();
                        let (path, size) = (face.path.clone(), style.config.size_in_mm);
                        let text = self.text.clone();
                        let sample = || Sample { path, text, config, size, wide: name_width - 8., pad: 4. };
                        let key = format!("style {}", style.write());
                        self.picture(ui, &key, pos2(row.left() + name_width - 4., row.top()), 1., sample);
                    }
                    r.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, stored == Some(i), name));
                    panel::tip_over(&r, ui.ctx().content_rect(), name);
                    if r.clicked() {
                        picked = Some(Action::Load(i));
                        ui.close();
                    }
                    if r.drag_stopped() {
                        picked = Some(Action::Order);
                    }
                    if r.dragged()
                        && let Some(at) = ui.ctx().pointer_latest_pos()
                        && !row.contains(at)
                    {
                        moved = match at.y < row.top() {
                            true => i.checked_sub(1),
                            false => Some(i + 1).filter(|n| *n < styles.items.len()),
                        }
                        .map(|to| (i, to));
                    }
                }
                ui.add_space(11.);
            });
        });
        if let Some((from, to)) = moved {
            styles.swap(from, to);
        }
        (r, picked)
    }
}

const CLOSE: egui::PopupCloseBehavior = egui::PopupCloseBehavior::CloseOnClickOutside;

/// Bars that take no room from what they scroll.
pub(super) fn slim(ui: &mut Ui) {
    panel::im::thin_bars(ui);
    let scroll = &mut ui.spacing_mut().scroll;
    (scroll.floating, scroll.floating_width) = (true, scroll.bar_width);
}

/// `ImGuiWrapper::trunc`
pub(super) fn truncated(ui: &Ui, text: &str, wide: f32) -> String {
    if panel::width(ui, text) < wide {
        return text.into();
    }
    let room = wide - panel::width(ui, " ..");
    let mut kept = text.to_owned();
    while !kept.is_empty() && panel::width(ui, &kept) > room {
        kept.pop();
    }
    kept + " .."
}

impl Sample {
    /// `CreateFontImageJob` and `CreateFontStyleImagesJob`: the letters as high as the picture.
    fn draw(&self) -> Option<egui::ColorImage> {
        let bytes = std::fs::read(&self.path).ok()?;
        let letters = |text| orca_edit::emboss::layout_text(&bytes, text, self.size, &self.config, |_, _| true).ok();
        let shown = letters(&self.text).filter(|l| l.iter().any(|g| !g.shape.is_empty()));
        let letters = shown.or_else(|| letters("AaBbCc 123"))?;
        let rings: Vec<&[orca_geometry::Point]> = letters
            .iter()
            .flat_map(|g| &g.shape)
            .flat_map(|e| std::iter::once(&e.contour).chain(&e.holes))
            .map(|r| r.points.as_slice())
            .collect();
        let points = || rings.iter().flat_map(|r| r.iter());
        let (left, right) = (points().map(|p| p.x).min()?, points().map(|p| p.x).max()?);
        let (low, high) = (points().map(|p| p.y).min()?, points().map(|p| p.y).max()?);
        if right <= left || high <= low {
            return None;
        }
        let scale = f64::from(TALL) / (high - low) as f64;
        let wide = ((right - left) as f64 * scale).ceil().min(f64::from(self.wide)) as usize;
        let tall = (TALL + self.pad) as usize;
        let place =
            |p: &orca_geometry::Point| [(p.x - left) as f64 * scale, (high - p.y) as f64 * scale + f64::from(self.pad)];
        let edges: Vec<[[f64; 2]; 2]> = rings
            .iter()
            .flat_map(|r| r.iter().zip(r.iter().cycle().skip(1)).map(|(a, b)| [place(a), place(b)]))
            .collect();
        Some(egui::ColorImage::new([wide, tall], coverage([wide, tall], &edges)))
    }
}

/// The share of each pixel that is within closed lines, as white that is that much clear.
fn coverage([wide, tall]: [usize; 2], edges: &[[[f64; 2]; 2]]) -> Vec<Color32> {
    const LINES: usize = 8;
    let mut out = Vec::with_capacity(wide * tall);
    for y in 0..tall {
        let mut row = vec![0.; wide];
        for line in 0..LINES {
            let y = y as f64 + (line as f64 + 0.5) / LINES as f64;
            let mut cuts: Vec<f64> = edges
                .iter()
                .filter(|[a, b]| (a[1] <= y) != (b[1] <= y))
                .map(|[a, b]| a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]))
                .collect();
            cuts.sort_by(f64::total_cmp);
            for pair in cuts.chunks_exact(2) {
                let end = pair[1].min(wide as f64);
                for (x, share) in row.iter_mut().enumerate().take(end.ceil() as usize).skip(pair[0].max(0.) as usize) {
                    *share += (end.min(x as f64 + 1.) - pair[0].max(x as f64)).max(0.);
                }
            }
        }
        out.extend(row.iter().map(|s| Color32::from_white_alpha((s / LINES as f64 * 255.).round() as u8)));
    }
    out
}

#[test]
fn a_picture_shows_how_much_of_a_pixel_is_covered() {
    let square = [[0.5, 0.], [2., 0.], [2., 1.], [0.5, 1.]];
    let edges: Vec<_> = (0..4).map(|i| [square[i], square[(i + 1) % 4]]).collect();
    let alpha: Vec<u8> = coverage([3, 2], &edges).iter().map(|c| c.a()).collect();
    assert_eq!(alpha, [128, 255, 0, 0, 0, 0]);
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
