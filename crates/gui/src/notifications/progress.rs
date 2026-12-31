//! SlicingProgressNotification.cpp and the daily tips below it. Its sizes are for a font of 15, and the window uses 18.
use super::*;

const SCALE: f32 = 1.2;
const LINE: f32 = 18.;
const WIDTH: f32 = 450.;
const PADDING: f32 = 15. * SCALE;
const HEIGHT: f32 = 58. * SCALE;
const BUTTON: f32 = 38. * SCALE;
const FOOTER: f32 = 30. * SCALE;
const TIPS: f32 = 125. * SCALE;
/// `font_icons_large` are twice as large as the font.
const PICTURE: f32 = 2. * LINE;
const BAR: Color32 = Color32::from_rgb(217, 217, 217);
const GREY: Color32 = Color32::from_rgb(144, 144, 144);

pub(super) enum State<'a> {
    Running(&'a (usize, u32, String)),
    Done(&'a str),
}

/// The pictures of the notice, from the same files as in the original.
pub(super) struct Pictures(HashMap<&'static str, Image<'static>>);
impl Pictures {
    pub fn load(app: &mut App) -> Self {
        let names = [
            "notification_cancel",
            "notification_cancel_hover",
            "notification_slicing_complete",
            "notification_close",
            "notification_close_dark",
            "notification_close_hover",
            "notification_close_hover_dark",
            "notification_expand",
            "notification_collapse",
            "notification_arrow_left:white",
            "notification_arrow_right:white",
        ];
        Self(names.into_iter().filter_map(|name| Some((name, app.icon(name)?))).collect())
    }
    pub fn paint(&self, ui: &Ui, name: &str, center: Pos2, size: Vec2, tint: Color32) {
        if let Some(picture) = self.0.get(name) {
            picture.clone().tint(tint).paint_at(ui, Rect::from_center_size(center, size));
        }
    }
}

#[derive(Default)]
pub(super) struct Clicked {
    pub close: bool,
    pub hovered: bool,
    /// The tips were unfolded or folded.
    pub fold: Option<bool>,
}

/// The words of a running slice. The layer is not part of the translated text.
fn message(cat: &Language, (plate, _, step): &(usize, u32, String)) -> String {
    let step = match step.strip_prefix("Generating G-code: layer ") {
        Some(layer) => cat.tr("Generating G-code: layer %1%").replacen("%1%", layer, 1),
        None => cat.tr(step).into(),
    };
    let text = cat.tr("Slicing plate %1%: %2%").replacen("%1%", &plate.to_string(), 1).replacen("%2%", &step, 1);
    format!("{text}.")
}

pub(super) fn card(
    ui: &mut Ui,
    cat: &Language,
    state: State<'_>,
    pictures: &Pictures,
    tips: &mut hints::Tips,
    unfolded: bool,
) -> Clicked {
    let look = Look::of(ui);
    let mut clicked = Clicked::default();
    let tips_height = if unfolded { TIPS + 10. * SCALE } else { FOOTER };
    let (rect, _) = ui.allocate_exact_size(vec2(WIDTH, HEIGHT + tips_height), Sense::hover());
    clicked.hovered = ui.rect_contains_pointer(rect);
    let paint = ui.painter().clone();
    paint.rect_filled(rect, 4., look.panel);
    let at = |x: f32, y: f32| rect.min + vec2(x, y);
    let font = FontId::proportional(crate::look::CANVAS);
    let bold = crate::look::bold(ui, crate::look::CANVAS);

    let bar = Rect::from_min_size(
        at(PADDING, HEIGHT - 11. * SCALE - 1.2 * LINE),
        vec2(WIDTH - 2. * PADDING - BUTTON - 8. * SCALE, 4. * SCALE),
    );
    let button = Rect::from_center_size(at(413., 32.), Vec2::splat(BUTTON));
    let press = |ui: &Ui, name: &str| {
        let r = ui.interact(button, ui.id().with(name), Sense::click());
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
        r
    };
    match state {
        State::Running(progress) => {
            let percent = progress.1.min(100);
            let text = message(cat, progress);
            let words = text::LayoutJob::simple(text, font.clone(), look.text, bar.width());
            let words = ui.fonts_mut(|f| f.layout_job(words));
            paint.galley(pos2(bar.left(), bar.top() - 0.2 * LINE - words.size().y), words, look.text);
            paint.rect_filled(bar, 0., BAR);
            paint.rect_filled(bar.with_max_x(bar.left() + bar.width() * percent as f32 / 100.), 0., TEAL);
            let place = bar.left_bottom() + vec2(0., 0.2 * LINE);
            paint.text(place, Align2::LEFT_TOP, format!("{percent}%"), font.clone(), look.text);
            let r = press(ui, "Cancel");
            let name = if r.hovered() { "notification_cancel_hover" } else { "notification_cancel" };
            pictures.paint(ui, name, button.center(), Vec2::splat(PICTURE), Color32::WHITE);
            clicked.close = r.clicked();
        }
        State::Done(text) => {
            let mut left = PADDING;
            if text == "Slice complete" {
                let center = at(PADDING + BUTTON / 2., 13.2 + BUTTON / 2.);
                pictures.paint(ui, "notification_slicing_complete", center, Vec2::splat(PICTURE), Color32::WHITE);
                left += BUTTON;
            }
            paint.text(at(left + 4., 13.2 + BUTTON / 2.), Align2::LEFT_CENTER, cat.tr(text), bold.clone(), look.text);
            let r = press(ui, "×");
            let name = match (r.hovered(), ui.visuals().dark_mode) {
                (false, false) => "notification_close",
                (false, true) => "notification_close_dark",
                (true, false) => "notification_close_hover",
                (true, true) => "notification_close_hover_dark",
            };
            pictures.paint(ui, name, button.center(), Vec2::splat(PICTURE), Color32::WHITE);
            clicked.close = r.clicked();
        }
    }

    paint.hline(
        rect.left() + PADDING..=rect.right() - PADDING,
        rect.top() + HEIGHT,
        Stroke::new(1., Color32::from_gray(238).gamma_multiply(if ui.visuals().dark_mode { 0.25 } else { 1. })),
    );
    let middle = rect.bottom() - FOOTER / 2.;
    let (label, icon, colour, font) = if unfolded {
        ("Collapse", "notification_collapse", GREY, font)
    } else {
        ("Daily Tips", "notification_expand", look.text, bold)
    };
    let words = paint.layout_no_wrap(cat.tr(label).into(), font, colour);
    let place = Rect::from_min_size(pos2(rect.left() + PADDING + 1., middle - words.size().y / 2.), words.size());
    let r = ui.interact(place.with_max_x(place.right() + 23.), ui.id().with("tips"), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Link, true, words.text()));
    if r.hovered() {
        paint.hline(r.rect.x_range(), place.bottom() - 2., Stroke::new(1., colour));
    }
    pictures.paint(ui, icon, pos2(place.right() + 12., middle), vec2(14., 16.), colour);
    paint.galley(place.min, words, colour);
    clicked.fold = r.clicked().then_some(!unfolded);
    if unfolded {
        let body =
            Rect::from_min_max(at(PADDING, HEIGHT + 10. * SCALE), pos2(rect.right() - PADDING, middle - FOOTER / 2.));
        let mut inner = ui.new_child(UiBuilder::new().max_rect(body).id_salt("tip"));
        inner.spacing_mut().item_spacing.y = 0.;
        ScrollArea::vertical().show(&mut inner, |ui| tips.text(ui, cat));
        let (page, pages) = tips.place();
        let line = format!("{page}/{pages}");
        let end = pos2(rect.right() - PADDING - 2. * BUTTON - 16. * SCALE, middle);
        paint.text(end, Align2::RIGHT_CENTER, line, FontId::proportional(crate::look::CANVAS), look.text);
        for (x, name, back) in
            [(351.5, "notification_arrow_left:white", true), (405.5, "notification_arrow_right:white", false)]
        {
            let place = Rect::from_center_size(pos2(rect.left() + x, middle), Vec2::splat(PICTURE));
            let r = ui.interact(place, ui.id().with(name), Sense::click());
            r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, if back { "‹" } else { "›" }));
            let colour = if r.hovered() { TEAL } else { look.text };
            pictures.paint(ui, name, place.center(), place.size(), colour);
            if r.clicked() {
                tips.turn(back);
            }
        }
    }
    clicked
}

#[test]
fn words_of_a_running_slice() {
    let cat = Language::load(Path::new("/none"), "en").unwrap();
    let text = |step: &str| message(&cat, &(2, 80, step.into()));
    assert_eq!(text("Generating walls"), "Slicing plate 2: Generating walls.");
    assert_eq!(text("Generating G-code: layer 37"), "Slicing plate 2: Generating G-code: layer 37.");
}
