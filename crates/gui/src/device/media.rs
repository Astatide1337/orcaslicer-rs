//! PrinterFileSystem::SendRequest, MediaFilePanel and MediaPlayCtrl.
use super::*;
use serde_json::{Value, json};
use std::{collections::BTreeSet, io::Write};

#[derive(Default)]
pub(super) struct Media {
    sequence: u32,
    selected: usize,
    pending: Option<(u32, usize)>,
    files: Vec<(i64, String, u64, String)>,
    selected_files: BTreeSet<usize>,
    delete: Option<Vec<usize>>,
    deleting: Vec<usize>,
    save: Option<Download>,
    print: Option<usize>,
    plate: i32,
    group: usize,
    pub frame: Option<Vec<u8>>,
    texture: Option<TextureHandle>,
    custom: bool,
    paused: bool,
    message: String,
}
struct Download {
    file: tempfile::NamedTempFile,
    destination: PathBuf,
    written: u64,
    total: u64,
    hash: md5::Context,
}
impl Download {
    fn new(destination: PathBuf, total: u64) -> Result<Self, String> {
        let dir = destination.parent().ok_or("Invalid destination")?;
        let file = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        Ok(Self { file, destination, written: 0, total, hash: md5::Context::new() })
    }
    fn chunk(&mut self, r: &Value, data: &[u8], last: bool) -> Result<(), String> {
        let end = self.written.checked_add(data.len() as u64).ok_or("Download too large")?;
        if r["offset"] != self.written
            || r["total"] != self.total
            || r["size"] != data.len()
            || end > self.total
            || last != (end == self.total)
        {
            return Err("Invalid file chunk".into());
        }
        self.file.write_all(data).map_err(|e| e.to_string())?;
        self.hash.consume(data);
        self.written = end;
        if last
            && !format!("{:x}", self.hash.clone().finalize())
                .eq_ignore_ascii_case(r["file_md5"].as_str().unwrap_or_default())
        {
            return Err("File checksum error".into());
        }
        Ok(())
    }
}
impl Media {
    /// A picture of the user's own camera instead of the printer's.
    pub fn custom(&mut self, ui: &mut Ui, cat: &Language, frame: Result<Option<Vec<u8>>, &str>) {
        self.frame = None;
        self.custom = true;
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
        match frame {
            Ok(frame) => {
                self.frame = frame;
                self.camera(ui, cat);
            }
            Err(e) => {
                self.texture = None;
                ui.allocate_ui(vec2(ui.available_width(), 165.), |ui| ui.label(e));
            }
        }
    }
    /// The printer's own picture. The last one of the user's camera must not stand in for it.
    pub fn printer(&mut self, ui: &mut Ui, cat: &Language) {
        if std::mem::take(&mut self.custom) {
            self.texture = None;
        }
        self.camera(ui, cat);
    }
    fn camera(&mut self, ui: &mut Ui, cat: &Language) {
        if !self.paused
            && let Some(bytes) = self.frame.take()
        {
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(4096);
            limits.max_image_height = Some(4096);
            limits.max_alloc = Some(64 << 20);
            if let Ok(mut reader) = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format() {
                reader.limits(limits);
                self.texture = reader.decode().ok().map(|im| {
                    let rgba = im.to_rgba8();
                    ui.ctx().load_texture(
                        "LAN live view",
                        ColorImage::from_rgba_unmultiplied(
                            [rgba.width() as usize, rgba.height() as usize],
                            rgba.as_raw(),
                        ),
                        TextureOptions::LINEAR,
                    )
                });
            }
        }
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 165.), Sense::click());
        if let Some(t) = &self.texture {
            let size = t.size_vec2();
            let scale = (rect.width() / size.x).min(rect.height() / size.y);
            ui.painter().image(
                t.id(),
                Rect::from_center_size(rect.center(), size * scale),
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color32::WHITE,
            );
            if response.clicked() {
                self.paused = !self.paused;
            }
            ui.painter().text(
                rect.left_bottom(),
                Align2::LEFT_BOTTOM,
                cat.tr(if self.paused { "Play" } else { "Playing..." }),
                FontId::default(),
                Color32::WHITE,
            );
        } else {
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                cat.tr("LAN Connection Failed (Failed to start liveview)"),
                FontId::default(),
                ui.visuals().text_color(),
            );
        }
    }
    fn send(&mut self, agent: &mut dyn LanAgent, cmd: u32, req: Value) -> Result<(), String> {
        let seq = self.sequence;
        self.sequence = seq.wrapping_add(1);
        agent.media(&json!({"cmdtype":cmd,"sequence":seq,"req":req}).to_string())?;
        self.pending = Some((seq, self.selected));
        Ok(())
    }
    pub fn receive(&mut self, header: Value) -> Result<(), String> {
        self.packet(header, &[])
    }
    pub fn packet(&mut self, root: Value, body: &[u8]) -> Result<(), String> {
        let Some((seq, kind)) = self.pending else { return Ok(()) };
        if root["sequence"] != seq {
            return Ok(());
        }
        self.pending = None;
        let mut download = self.save.take();
        let deleting = std::mem::take(&mut self.deleting);
        if kind != self.selected {
            return Ok(());
        }
        let r = &root["reply"];
        if root["result"] != 0 && root["result"] != 1 {
            return Err(format!("Media error {}", root["result"]));
        }
        if let Some(mut d) = download.take() {
            let last = root["result"] == 0;
            d.chunk(r, body, last)?;
            if last {
                d.file.persist_noclobber(&d.destination).map_err(|e| e.error.to_string())?;
                self.message = d.destination.display().to_string();
            } else {
                self.pending = Some((seq, kind));
                self.save = Some(d);
            }
        } else if !deleting.is_empty() {
            if root["result"] != 0 {
                return Err("Incomplete delete reply".into());
            }
            for i in deleting.into_iter().rev() {
                self.files.remove(i);
            }
            self.selected_files.clear();
        } else {
            let rows = r["file_lists"].as_array().ok_or("Missing file list")?;
            let mut files = Vec::new();
            for f in rows {
                let path = f["path"].as_str().unwrap_or_default();
                if kind > 0 && path.is_empty() {
                    return Err("Unexpected file type".into());
                }
                let name = f["name"].as_str().ok_or("Missing file name")?;
                if name.is_empty() || name.contains(['\\', '/', '\0']) || matches!(name, "." | "..") {
                    return Err("Invalid file name".into());
                }
                files.push((
                    f["time"].as_i64().unwrap_or_default(),
                    name.to_owned(),
                    f["size"].as_u64().ok_or("Missing size")?,
                    path.into(),
                ));
            }
            self.files.extend(files);
            if root["result"] == 1 {
                self.pending = Some((seq, kind));
            } else {
                self.files.sort_by_key(|row| std::cmp::Reverse(row.0));
            }
        }
        Ok(())
    }
    fn download(&mut self, i: usize, destination: PathBuf, agent: &mut dyn LanAgent) -> Result<(), String> {
        let (_, name, size, path) = &self.files[i];
        let d = Download::new(destination, *size)?;
        self.send(agent, 4, if path.is_empty() { json!({"file":name}) } else { json!({"path":path}) })?;
        self.save = Some(d);
        Ok(())
    }
    fn remove(&mut self, indices: Vec<usize>, agent: &mut dyn LanAgent) -> Result<(), String> {
        let paths = !self.files[indices[0]].3.is_empty();
        let mut names = vec![];
        for &i in &indices {
            let f = &self.files[i];
            if paths == f.3.is_empty() {
                return Err("Select files from the same storage".into());
            }
            names.push(if paths { &f.3 } else { &f.1 });
        }
        self.send(agent, 3, if paths { json!({"paths":names}) } else { json!({"delete":names}) })?;
        self.deleting = indices;
        Ok(())
    }
    pub fn show(
        &mut self,
        ui: &mut Ui,
        cat: &Language,
        agent: &mut dyn LanAgent,
        printer: &Discovery,
        idle: bool,
    ) -> Result<bool, String> {
        let mut request = false;
        if self.delete.is_some() || self.print.is_some() {
            ui.disable();
        }
        ui.add_enabled_ui(self.pending.is_none(), |ui| {
            ui.horizontal(|ui| {
                for (i, label) in ["Timelapse", "Video", "Model"].iter().enumerate() {
                    request |= ui.selectable_value(&mut self.selected, i, cat.tr(label)).clicked();
                }
                request |= ui.button(cat.tr("Refresh")).clicked();
            })
        });
        if request {
            self.files.clear();
            self.selected_files.clear();
            self.delete = None;
            self.print = None;
            self.message.clear();
            let kind = ["timelapse", "video", "model"][self.selected];
            self.send(agent, 1, json!({"type":kind,"api_version":2,"notify":"DETAIL"}))?;
        }
        if let Some((seq, _)) = self.pending {
            if let Some(d) = &self.save {
                ui.add(ProgressBar::new(d.written as f32 / d.total.max(1) as f32).show_percentage());
            } else {
                ui.spinner();
            }
            if ui.button(cat.tr("Cancel")).clicked() {
                self.send(agent, 4096, json!({"tasks":[seq]}))?;
                self.pending = None;
                self.save = None;
                self.deleting.clear();
                self.delete = None;
                self.print = None;
                self.files.clear();
                self.selected_files.clear();
            }
            return Ok(false);
        }
        ui.horizontal(|ui| {
            if self.selected != 2 {
                for (i, label) in ["Year", "Month", "All Files"].iter().enumerate() {
                    ui.selectable_value(&mut self.group, i, cat.tr(label));
                }
            }
            if ui.button(cat.tr("Select All")).clicked() {
                self.selected_files = (0..self.files.len().min(64)).collect();
            }
            if ui.add_enabled(!self.selected_files.is_empty(), Button::new(cat.tr("Delete"))).clicked() {
                self.delete = Some(self.selected_files.iter().copied().collect());
            }
        });
        let mut group = String::new();
        for i in 0..self.files.len() {
            let (time, name, size, _) = &self.files[i];
            if self.selected != 2
                && self.group < 2
                && let Some(dt) = chrono::DateTime::from_timestamp(*time, 0)
            {
                let title =
                    dt.with_timezone(&chrono::Local).format(if self.group == 0 { "%Y" } else { "%Y-%m" }).to_string();
                if group != title {
                    ui.strong(&title);
                    group = title;
                }
            }
            let mut download = None;
            ui.horizontal(|ui| {
                let mut on = self.selected_files.contains(&i);
                if ui.add_enabled(on || self.selected_files.len() < 64, Checkbox::new(&mut on, name)).changed() {
                    if on {
                        self.selected_files.insert(i);
                    } else {
                        self.selected_files.remove(&i);
                    }
                }
                ui.label(format!("{size} B"));
                if ui.button(cat.tr("Download")).clicked() {
                    download =
                        Some(dialog::save(name, Path::new(name).extension().and_then(|x| x.to_str()).unwrap_or("bin")));
                }
                if ui.button(cat.tr("Delete")).clicked() {
                    self.delete = Some(vec![i]);
                }
                if self.selected == 2 && ui.add_enabled(idle, Button::new(cat.tr("Print"))).clicked() {
                    self.print = Some(i);
                    self.plate = 1;
                }
            });
            if let Some(path) = download
                && let Some(path) = path?
            {
                self.download(i, path, agent)?;
                return Ok(false);
            }
        }
        ui.label(&self.message);
        if let Some(indices) = self.delete.take() {
            let mut answer = None;
            Window::new(cat.tr("Delete files")).collapsible(false).show(ui.ctx(), |ui| {
                for &i in &indices {
                    ui.label(
                        cat.tr("Do you want to delete the file '%s' from printer?").replace("%s", &self.files[i].1),
                    );
                }
                if ui.button(cat.tr("Yes")).clicked() {
                    answer = Some(true);
                }
                if ui.button(cat.tr("No")).clicked() {
                    answer = Some(false);
                }
            });
            match answer {
                Some(true) => self.remove(indices, agent)?,
                None => self.delete = Some(indices),
                _ => {}
            }
        } else if let Some(i) = self.print.take().filter(|_| idle) {
            let (_, name, _, path) = &self.files[i];
            let mut yes = false;
            let mut open = true;
            Window::new(cat.tr("Print plate")).open(&mut open).show(ui.ctx(), |ui| {
                ui.label(name);
                ui.add(DragValue::new(&mut self.plate).range(1..=100));
                yes = ui.button(cat.tr("Print")).clicked();
            });
            if yes {
                agent.start_storage_print(&PrintParams {
                    dev_id: printer.dev_id.clone(),
                    dev_ip: printer.dev_ip.clone(),
                    dev_name: printer.dev_name.clone(),
                    connection_type: "lan".into(),
                    print_type: "from_sdcard_view".into(),
                    dst_file: path.clone(),
                    task_name: name.clone(),
                    plate_index: self.plate,
                    ..Default::default()
                })?;
                return Ok(true);
            }
            if open {
                self.print = Some(i);
            }
        }
        Ok(false)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn list_reply() {
        let mut media = Media { pending: Some((3, 0)), ..Default::default() };
        media.receive(json!({"sequence":2,"result":0})).unwrap();
        assert!(media.pending.is_some());
        media.receive(json!({"sequence":3,"result":0,"reply":{"file_lists":[{"time":3,"size":9,"name":"old"},{"time":4,"size":11,"name":"new"}]}})).unwrap();
        assert_eq!(media.files[0].1, "new");
    }
    #[test]
    fn loopback_transfer_and_delete() {
        use std::io::{BufRead, BufReader, Read};
        use std::net::{TcpListener, TcpStream};
        struct Tunnel(TcpStream);
        impl LanAgent for Tunnel {
            fn media(&mut self, request: &str) -> Result<(), String> {
                writeln!(self.0, "{request}").map_err(|e| e.to_string())
            }
            fn set_bed(&mut self, _: i32, _: i32) -> Result<(), String> {
                unreachable!()
            }
        }
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut tunnel = Tunnel(TcpStream::connect(listener.local_addr().unwrap()).unwrap());
        let mut server = BufReader::new(listener.accept().unwrap().0);
        let mut reader = BufReader::new(tunnel.0.try_clone().unwrap());
        let mut writer = server.get_ref().try_clone().unwrap();
        let mut request = |expected: Value| {
            let mut line = String::new();
            server.read_line(&mut line).unwrap();
            assert_eq!(line.trim_end(), expected.to_string());
        };
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("job.gcode");
        let bytes = include_bytes!("../../../gcode-viewer/tests/small.gcode");
        let mut m = Media {
            files: vec![(1, "job.gcode".into(), bytes.len() as u64, "/sdcard/job.gcode".into())],
            ..Default::default()
        };
        m.download(0, path.clone(), &mut tunnel).unwrap();
        request(json!({"cmdtype":4,"sequence":0,"req":{"path":"/sdcard/job.gcode"}}));
        for (offset, part) in [(0, &bytes[..10]), (10, &bytes[10..])] {
            let header = json!({"result":i32::from(offset==0),"sequence":0,"reply":{"offset":offset,"size":part.len(),"total":bytes.len(),"file_md5":format!("{:X}",md5::compute(bytes))}});
            writeln!(writer, "{header}").unwrap();
            writer.write_all(part).unwrap();
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let mut body = vec![0; part.len()];
            reader.read_exact(&mut body).unwrap();
            assert!(!path.exists());
            m.packet(serde_json::from_str(&line).unwrap(), &body).unwrap();
        }
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        let bad = root.path().join("bad");
        m.download(0, bad.clone(), &mut tunnel).unwrap();
        request(json!({"cmdtype":4,"sequence":1,"req":{"path":"/sdcard/job.gcode"}}));
        assert!(m.packet(json!({"result":0,"sequence":1,"reply":{"offset":0,"size":bytes.len(),"total":bytes.len(),"file_md5":"invalid"}}),bytes).is_err());
        assert!(!bad.exists());
        m.remove(vec![0], &mut tunnel).unwrap();
        request(json!({"cmdtype":3,"sequence":2,"req":{"paths":["/sdcard/job.gcode"]}}));
        assert!(!m.files.is_empty());
        m.receive(json!({"result":0,"sequence":2,"reply":{}})).unwrap();
        assert!(m.files.is_empty());
    }
}
