//! `PrintHostUploadNotification`: a file on its way to a printer.
use super::*;

const LINE: f32 = 18.;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Sent {
    Running(u8),
    Completed,
    Canceled,
    Error,
}
#[derive(Clone, PartialEq)]
pub(crate) struct Upload {
    pub id: u64,
    state: Sent,
    megabytes: f32,
}
#[derive(Default)]
pub(super) struct Clicked {
    pub cancel: bool,
    pub close: bool,
    pub hovered: bool,
}
impl Upload {
    pub fn stays(&self) -> bool {
        self.state != Sent::Completed
    }
}
impl Manager {
    pub fn upload(&mut self, id: u64, megabytes: f32, text: String) {
        let upload = Upload { id, state: Sent::Running(0), megabytes };
        self.push(Level::Upload, text, Action::Upload(upload), None);
    }
    pub fn uploaded(&mut self, id: u64, state: Sent) {
        for n in &mut self.items {
            if let Action::Upload(upload) = &mut n.action
                && upload.id == id
            {
                upload.state = state;
                n.age = 0.;
            }
        }
    }
}
pub(super) fn card(ui: &mut Ui, cat: &Language, text: &str, upload: &Upload, pictures: &progress::Pictures) -> Clicked {
    let look = Look::of(ui);
    let font = FontId::proportional(crate::look::CANVAS);
    let mut job = text::LayoutJob::simple(text.into(), font.clone(), look.text, 450. - 7. * LINE);
    job.sections.iter_mut().for_each(|s| s.format.line_height = Some(LINE));
    let words = ui.fonts_mut(|f| f.layout_job(job));
    let height = words.size().y + 2. * LINE;
    let (rect, _) = ui.allocate_exact_size(vec2(450., height), Sense::hover());
    let mut fill = look.panel;
    if upload.state == Sent::Error {
        fill = Color32::from_rgb(fill.r().saturating_add(77), fill.g(), fill.b());
    }
    let paint = ui.painter().clone();
    paint.rect_filled(rect, 4., fill);
    let round = CornerRadius { nw: 4, sw: 4, ..Default::default() };
    paint.rect_filled(rect.with_max_x(rect.left() + 8.), round, TEAL);
    paint.rect_stroke(rect, 4., Stroke::new(1., TEAL), StrokeKind::Inside);
    let left = rect.left() + LINE;
    paint.galley(pos2(left, rect.top() + LINE / 4.), words, look.text);
    let mut clicked = Clicked { hovered: ui.rect_contains_pointer(rect), ..Default::default() };
    // Where the state is written, below the bar or in its place.
    let mut low = rect.bottom() - LINE;
    let state = match upload.state {
        Sent::Running(percent) => {
            low = rect.bottom() - 13.5;
            let y = rect.bottom() - 27.;
            let bar = Rect::from_min_max(pos2(left, y - 1.8), pos2(rect.right() - 6. * LINE, y + 1.8));
            let part = f32::from(percent) / 100.;
            paint.rect_filled(bar, 0., Color32::from_gray(179));
            paint.rect_filled(bar.with_max_x(bar.left() + bar.width() * part), 0., TEAL);
            let place = Rect::from_center_size(pos2(rect.right() - 67.5, rect.center().y), Vec2::splat(36.));
            let r = ui.interact(place, ui.id().with("cancel"), Sense::click());
            r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, cat.tr("Cancel upload")));
            let name = if r.hovered() { "notification_cancel_hover" } else { "notification_cancel" };
            pictures.paint(ui, name, place.center(), place.size(), Color32::WHITE);
            clicked.cancel = r.on_hover_text(cat.tr("Cancel upload")).clicked();
            cat.tr("%d%% - %.2f of %.2fMB uploaded")
                .replacen("%d%%", &format!("{percent}%"), 1)
                .replacen("%.2f", &format!("{:.2}", upload.megabytes * part), 1)
                .replacen("%.2f", &format!("{:.2}", upload.megabytes), 1)
        }
        Sent::Completed => cat.tr("COMPLETED").into(),
        Sent::Canceled => cat.tr("CANCELED").into(),
        Sent::Error => cat.tr("ERROR").into(),
    };
    paint.text(pos2(left, low), Align2::LEFT_CENTER, state, font, look.text);
    let place = Rect::from_center_size(pos2(rect.right() - 22., rect.center().y), Vec2::splat(22.));
    clicked.close = corner_button(ui, place, "×");
    clicked
}

#[test]
fn a_finished_upload_fades_and_a_failed_one_stays() {
    let mut m = Manager::default();
    m.upload(3, 0.24, "a.gcode -> printer".into());
    m.upload(4, 0.24, "b.gcode -> printer".into());
    m.uploaded(3, Sent::Running(40));
    assert_eq!(m.items[0].lifetime(), None);
    m.uploaded(3, Sent::Completed);
    m.uploaded(4, Sent::Error);
    assert_eq!((m.items[0].lifetime(), m.items[1].lifetime()), (Some(10.), None));
}
