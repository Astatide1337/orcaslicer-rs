//! GUI_ObjectList.cpp and ObjectDataViewModel.cpp. Track rows by model ID across frames.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Row {
    Object(ObjectId),
    Part(ObjectId, ObjectId),
}
pub(super) fn visible(o: &ModelObject, j: usize) -> bool {
    o.cut_id.is_none() || o.volumes[j].cut_info.is_none()
}
fn compatible(a: Kind, b: Kind) -> bool {
    a == b
        || a.is_precise_seam_strong() && b.is_precise_seam_strong()
        || a.is_precise_seam_weak() && b.is_precise_seam_weak()
}
enum Move {
    Object(usize, usize),
    Part(usize, usize, usize),
}
impl Scene {
    fn movement(&self, from: Row, to: Row) -> Option<Move> {
        if from == to {
            return None;
        }
        let index = |id| self.model.objects.iter().position(|o| o.id == id);
        match (from, to) {
            (Row::Object(a), Row::Object(b)) => {
                let (i, j) = (index(a)?, index(b)?);
                (self.plates.find_instance((i, 0))? == self.plates.find_instance((j, 0))?).then_some(Move::Object(i, j))
            }
            (Row::Part(a, v), Row::Part(b, w)) if a == b => {
                let i = index(a)?;
                let o = &self.model.objects[i];
                let part = |id| o.volumes.iter().position(|p| p.id == id);
                let (j, k) = (part(v)?, part(w)?);
                if !visible(o, j) || !visible(o, k) || !compatible(o.volumes[j].kind, o.volumes[k].kind) {
                    return None;
                }
                if o.volumes[j].is_model_part() && k != 0 && !o.volumes[usize::from(j == 0)].is_model_part() {
                    return None;
                }
                Some(Move::Part(i, j, k))
            }
            _ => None,
        }
    }
    pub(super) fn move_row(&mut self, from: Row, to: Row) -> Result<(), String> {
        match self.movement(from, to).ok_or("Invalid drop target")? {
            Move::Object(i, j) => {
                let obj = self.model.objects.remove(i);
                self.model.objects.insert(j, obj);
                self.selected = [j].into();
                self.focus = None;
            }
            Move::Part(i, j, k) => {
                let o = &mut self.model.objects[i];
                let mut prev = j;
                for step in 1..=j.abs_diff(k) {
                    let next = if j < k { j + step } else { j - step };
                    if visible(o, next) {
                        o.volumes.swap(prev, next);
                        prev = next;
                    }
                }
                self.selected = [i].into();
                self.focus = Some(o.volumes[k].id);
            }
        }
        Ok(())
    }
    pub(crate) fn printable_target(&self) -> Option<bool> {
        let o = self.model.objects.get(*self.selected.first()?)?;
        let instance = match self.focus() {
            Some(id) => o.instances.iter().find(|v| v.id == id)?,
            None => o.instances.first()?,
        };
        Some(!instance.printable)
    }
}
pub(crate) fn printed(o: &ModelObject) -> bool {
    o.printable && o.instances.iter().any(|v| v.printable)
}
pub(crate) fn rename(o: &mut ModelObject, part: Option<ObjectId>, name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Ok(());
    }
    if let Some(id) = part {
        let v = o.volumes.iter_mut().find(|v| v.id == id).ok_or("Missing part")?;
        name.clone_into(&mut v.name);
    } else if o.name != name {
        name.clone_into(&mut o.name);
        if let [only] = o.volumes.as_mut_slice() {
            name.clone_into(&mut only.name);
        }
    }
    Ok(())
}
pub(crate) fn invalid(name: &str) -> bool {
    name.contains(['<', '>', ':', '/', '\\', '|', '?', '*', '"'])
}
pub(crate) fn warning(cat: &Language) -> String {
    format!("{} {}", cat.tr("Invalid name, the following characters are not allowed:"), r#"<>:/\|?*""#)
}
impl Choices {
    pub(crate) fn drag_row(&mut self, ui: &Ui, r: &Response, row: Row, s: &Scene) {
        r.dnd_set_drag_payload(row);
        if let Some(from) = r.dnd_hover_payload::<Row>()
            && s.movement(*from, row).is_some()
        {
            ui.painter().hline(r.rect.x_range(), r.rect.bottom(), Stroke::new(2., ui.visuals().selection.bg_fill));
            if r.dnd_release_payload::<Row>().is_some() {
                self.0 = Some(Action::Move(*from, row));
            }
        }
    }
}
