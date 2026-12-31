//! `PopNotification`: how a notice breaks its text and where its link stands.
use super::*;

const LINE: f32 = 18.;

/// `PopNotification::count_lines`: breaks at a space, or inside a word when the line would be short.
pub(super) fn wrap(text: &str, room: f32, wide: &impl Fn(&str) -> f32) -> Vec<String> {
    let mut out = vec![];
    let (mut start, mut cut) = (0, false);
    while start < text.len() {
        let rest = &text[start..];
        let hard = rest.find('\n');
        let (end, next) = if let Some(end) = hard.filter(|&end| wide(&rest[..end]) < room) {
            (end, end + 1)
        } else if rest.lines().map(wide).fold(0., f32::max) < room {
            (rest.len(), rest.len())
        } else {
            let space = |from: usize| rest.get(from..).and_then(|s| s.find(' ')).map(|i| i + from);
            let mut end = space(0).unwrap_or(rest.len());
            while let Some(next) =
                space(end + 1).filter(|&next| rest[..next].lines().map(wide).fold(0., f32::max) < room)
            {
                end = next;
            }
            if (room / 4. * 3. ..=room).contains(&wide(&rest[..end])) {
                (end, end + 1)
            } else {
                let ends = rest.char_indices().map(|(i, c)| i + c.len_utf8());
                let end = ends.take_while(|&i| wide(&rest[..i]) <= room).last();
                // One letter always fits, so that the text goes on.
                let end = end.unwrap_or_else(|| rest.chars().next().map_or(rest.len(), char::len_utf8));
                (end, end)
            }
        };
        let row = &rest[..end];
        out.push(if cut { row.strip_prefix([' ', '\n']).unwrap_or(row) } else { row }.to_owned());
        cut = end == next;
        start += next;
    }
    out
}

/// The lines of a notice, the place of its link and the height of its card.
pub(super) struct Words {
    rows: Vec<(String, Color32)>,
    link: Option<(usize, String)>,
    /// It shows two lines, and the link shows the others.
    pub compact: bool,
    /// How many lines it has when it shows them all.
    pub count: usize,
}
impl Words {
    /// The coloured lines follow the others.
    pub fn new(
        ui: &Ui,
        n: &mut Notice,
        texts: [(&str, Color32); 2],
        room: f32,
        link: Option<String>,
        more: &str,
    ) -> Self {
        let wide = |s: &str| width(ui, s);
        let mut rows: Vec<_> = texts
            .iter()
            .flat_map(|(text, color)| wrap(text, room, &wide).into_iter().map(|row| (row, *color)))
            .collect();
        // The original measures the line break before the last line as the two letters `\n`.
        let inline = |rows: &[(String, Color32)], link: &str| {
            let lead = if rows.len() > 1 { "\\n" } else { "" };
            rows.last().is_none_or(|(last, _)| wide(&format!("{lead}{last}{link}")) <= room)
        };
        let below = link.as_ref().is_some_and(|link| !inline(&rows, link));
        let count = rows.len() + usize::from(below);
        let compact = n.is_short(count) && count > 2;
        let link = if compact {
            rows.truncate(2);
            if let Some((last, _)) = rows.last_mut() {
                while wide(last) > room - wide(&format!("..{more}")) && last.pop().is_some() {}
                last.push_str("..");
            }
            Some((1, more.to_owned()))
        } else {
            link.map(|link| (count - 1, link))
        };
        Self { rows, link, compact, count }
    }
    fn shown(&self) -> f32 {
        let lines = if self.compact { 2 } else { self.count };
        lines as f32 * LINE
    }
    pub fn height(&self) -> f32 {
        self.shown().max(2. * LINE) + LINE
    }
    /// Draws the text in a card, and tells whether the link was clicked.
    pub fn show(&self, ui: &Ui, card: Rect, left: f32, colors: [Color32; 2]) -> bool {
        let top = pos2(card.left() + left, card.center().y - self.shown() / 2.);
        let font = FontId::proportional(crate::look::CANVAS);
        let line = |text: &str| ui.painter().layout_no_wrap(text.to_owned(), font.clone(), Color32::PLACEHOLDER);
        for (i, (row, color)) in self.rows.iter().enumerate() {
            ui.painter().galley(top + vec2(0., i as f32 * LINE), line(row), *color);
        }
        let Some((i, link)) = &self.link else { return false };
        let lead = self.rows.get(*i).map_or(0., |(row, _)| width(ui, &format!("{row} ")));
        link_at(ui, top + vec2(lead, *i as f32 * LINE), link, colors)
    }
}

pub(super) fn width(ui: &Ui, text: &str) -> f32 {
    let font = FontId::proportional(crate::look::CANVAS);
    ui.painter().layout_no_wrap(text.to_owned(), font, Color32::PLACEHOLDER).size().x
}

/// `PopNotification::render_hypertext`: the link and its colour below the pointer.
pub(super) fn link_at(ui: &Ui, at: Pos2, text: &str, [color, hovered]: [Color32; 2]) -> bool {
    let font = FontId::proportional(crate::look::CANVAS);
    let words = ui.painter().layout_no_wrap(text.to_owned(), font, Color32::PLACEHOLDER);
    let place = Rect::from_min_size(at, words.size());
    let r = ui.interact(place.expand(3.), ui.id().with(("link", text)), Sense::click());
    let color = if r.hovered() { hovered } else { color };
    ui.painter().hline(place.x_range(), place.bottom() - 2., Stroke::new(1., color));
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Link, true, text));
    ui.painter().galley(at, words, color);
    r.clicked()
}

/// The colours of a link on a card with the colours of the window.
pub(super) fn teal(ui: &Ui) -> [Color32; 2] {
    let hovered = Look::of(ui).pick(0x008172, 0x26A69A);
    [TEAL, hovered]
}

#[test]
fn text_breaks_like_the_original() {
    let wide = |s: &str| s.chars().count() as f32;
    assert_eq!(wrap("Warning:\nbreaks at the last space", 18., &wide), ["Warning:", "breaks at the last", "space"]);
    // A line that would fill less than three quarters is filled with a part of the next word.
    assert_eq!(wrap("a overlongwordthatgoeson", 10., &wide), ["a overlong", "wordthatgo", "eson"]);
    assert_eq!(wrap("ää\n\nöö", 10., &wide), ["ää", "", "öö"]);
    assert!(wrap("", 10., &wide).is_empty());
    assert_eq!(wrap("wide", 0.5, &wide), ["w", "i", "d", "e"]);
}
