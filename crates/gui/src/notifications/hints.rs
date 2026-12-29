//! DailyTips.cpp and the part of HintNotification.cpp behind it. The original switches its hint notification off, so
//! the tips show in a window of their own and below the slicing progress.
use super::*;

#[derive(Default)]
pub(crate) struct Tips {
    pages: Vec<Tip>,
    page: usize,
    pub open: bool,
}
struct Tip {
    /// The headline and, after a line break, the text with the <b> marks.
    text: String,
    wiki: String,
}

/// `unescape_string_cstyle`. Unknown escapes stay.
fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match (c, if c == '\\' { chars.next() } else { None }) {
            ('\\', Some('n')) => out.push('\n'),
            ('\\', Some('r')) => out.push('\r'),
            (_, Some(c)) => out.push(c),
            (c, None) => out.push(c),
        }
    }
    out
}

fn read(file: &str) -> Vec<Tip> {
    let sections = file.lines().filter(|l| !l.trim_start().starts_with(['#', ';'])).collect::<Vec<_>>().join("\n");
    let tip = |section: &str| {
        let value = |key| section.lines().filter_map(|l| l.split_once('=')).find(|(k, _)| k.trim() == key);
        let wiki = value("documentation_link").map_or("", |(_, v)| v.trim());
        Some(Tip { text: unescape(value("text")?.1.trim()), wiki: wiki.into() })
    };
    sections.split("[hint:").skip(1).filter_map(tip).collect()
}

impl Tips {
    fn load(&mut self, root: &Path) {
        if self.pages.is_empty()
            && let Ok(file) = std::fs::read_to_string(root.join("data/hints.ini"))
        {
            self.pages = read(&file);
            self.shuffle();
        }
    }
    fn shuffle(&mut self) {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        self.page = (now.as_nanos() as usize).checked_rem(self.pages.len()).unwrap_or(0);
    }
    fn turn(&mut self, back: bool) {
        let n = self.pages.len().max(1);
        self.page = (self.page + if back { n - 1 } else { 1 }) % n;
    }
    /// A slice starts: another tip, and the window makes room for the progress.
    pub fn slicing(&mut self, root: &Path) {
        self.load(root);
        self.shuffle();
        self.open = false;
    }

    fn text(&self, ui: &mut Ui, cat: &Language) {
        let Some(tip) = self.pages.get(self.page) else { return };
        let text = cat.tr(&tip.text);
        let accent = ui.visuals().selection.bg_fill;
        // Without a line break the original shows nothing.
        let Some((title, body)) = text.split_once('\n') else { return };
        ui.label(RichText::new(title).strong().color(accent));
        let mut job =
            text::LayoutJob { wrap: text::TextWrapping::wrap_at_width(ui.available_width()), ..Default::default() };
        let font = TextStyle::Body.resolve(ui.style());
        for (i, part) in body.split("<b>").enumerate() {
            let (bold, rest) = if i == 0 { ("", part) } else { part.split_once("</b>").unwrap_or((part, "")) };
            job.append(bold, 0., TextFormat::simple(font.clone(), accent));
            job.append(rest, 0., TextFormat::simple(font.clone(), ui.visuals().text_color()));
        }
        ui.label(job);
        if !tip.wiki.is_empty() {
            let line = cat.tr("For more information, please check out our Wiki");
            let word = cat.tr("Wiki");
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 0.;
                ui.label(line.split(word).next().unwrap_or_default());
                ui.hyperlink_to(word, &tip.wiki);
            });
        }
    }
    fn pager(&mut self, ui: &mut Ui) {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button("›").clicked() {
                self.turn(false);
            }
            if ui.button("‹").clicked() {
                self.turn(true);
            }
            ui.label(format!("{}/{}", self.page + 1, self.pages.len()));
        });
    }

    /// The panel below the slicing progress. It returns whether it was opened or folded.
    pub fn panel(&mut self, ui: &mut Ui, cat: &Language, root: &Path, open: bool) -> Option<bool> {
        self.load(root);
        if self.pages.is_empty() {
            return None;
        }
        ui.separator();
        if !open {
            return ui.link(RichText::new(format!("{} ▶", cat.tr("Daily Tips"))).strong()).clicked().then_some(true);
        }
        ScrollArea::vertical().id_salt("tip").max_height(95.).show(ui, |ui| self.text(ui, cat));
        let mut fold = None;
        ui.horizontal(|ui| {
            fold = ui.link(format!("{} ▼", cat.tr("Collapse"))).clicked().then_some(false);
            self.pager(ui);
        });
        fold
    }
}

impl App {
    pub(crate) fn daily_tips(&mut self, ctx: &Context) {
        let tips = &mut self.notices.tips;
        if !tips.open {
            return;
        }
        tips.load(&self.root);
        let mut open = !ctx.input(|i| i.key_pressed(Key::Escape));
        let cat = &self.cat;
        Window::new(cat.tr("Daily Tips"))
            .id("daily tips".into())
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos(ctx.content_rect().center())
            .pivot(Align2::CENTER_CENTER)
            .fixed_size([400., 435.])
            .show(ctx, |ui| {
                ScrollArea::vertical().auto_shrink(false).max_height(400.).show(ui, |ui| tips.text(ui, cat));
                tips.pager(ui);
            });
        tips.open = open;
    }
}

#[test]
fn tips_in_file_order() {
    let file = "# [hint:none]\n[hint:A]\ntext = One\\nWith <b>bold</b> text\ndocumentation_link = https://a.b/c=d\n[hint:B]\n\
        text = Two\\nSay \\\"x\\\"\nweight = 3\n";
    let mut tips = Tips { pages: read(file), ..Default::default() };
    assert_eq!(tips.pages.len(), 2);
    assert_eq!(tips.pages[0].text, "One\nWith <b>bold</b> text");
    assert_eq!(tips.pages[0].wiki, "https://a.b/c=d");
    assert_eq!(tips.pages[1].text, "Two\nSay \"x\"");
    tips.turn(true);
    assert_eq!(tips.page, 1);
    tips.turn(false);
    assert_eq!(tips.page, 0);
}
