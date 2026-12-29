//! TextureDisplacementBakeJob. Work on an isolated scene. Only the GUI thread
//! can commit a finished bake into the undo history.
use super::{Texture, texture};
use crate::scene::Editor;
use eframe::egui::Context;
use orca_model::ModelObject;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, TryRecvError},
};

pub(super) struct Job {
    revision: u64,
    object: usize,
    cancelled: Arc<AtomicBool>,
    result: Receiver<Result<ModelObject, String>>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}
impl Job {
    pub fn start(ctx: Context, editor: &Editor, png: Vec<u8>, depth: f32, settings: Texture) -> Result<Self, String> {
        let mut scene = editor.scene.clone();
        let object = *scene.selected.first().ok_or("Select an object")?;
        let (tx, result) = mpsc::sync_channel(1);
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        std::thread::Builder::new()
            .name("texture-bake".into())
            .spawn(move || {
                let result = texture(&mut scene, &png, depth, &settings, || !stop.load(Ordering::Relaxed))
                    .map(|()| scene.model.objects.swap_remove(object));
                let _ = tx.send(result);
                ctx.request_repaint();
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { revision: editor.revision, object, cancelled, result })
    }
    pub fn poll(&self, editor: &mut Editor) -> Option<Result<(), String>> {
        let output = match self.result.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => return Some(Err("Texture bake worker stopped".into())),
            Ok(v) => v,
        };
        Some(output.and_then(|object| {
            if editor.revision != self.revision
                || editor.scene.model.objects.get(self.object).is_none_or(|o| o.id != object.id)
            {
                return Err("Model changed while baking the texture".into());
            }
            editor.edit(|scene| {
                scene.model.objects[self.object] = object;
                Ok(())
            })
        }))
    }
}
