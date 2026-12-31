//! Project.cpp, Auxiliary.cpp and AuxiliaryDataViewModel.cpp.
use super::*;
use std::io::Write;
const FOLDERS: [&str; 5] = ["Model Pictures", "Bill of Materials", "Assembly Guide", "Others", "Profile Pictures"];
const LICENSES: [&str; 6] =
    ["BSD License", "Apache License", "GPL License", "LGPL License", "MIT License", "CC License"];

impl Details {
    pub fn apply(&self, p: &mut orca_project::Project) {
        for (key, value) in &self.fields {
            // The 3MF writer unescapes the source metadata before writing these fields.
            p.metadata.insert(key.clone(), value.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;"));
        }
        for (name, value) in &self.changes {
            if let Some(bytes) = value {
                p.parts.insert(name.clone(), bytes.to_vec());
            } else {
                p.parts.remove(name);
            }
        }
    }
}
impl scene::Scene {
    fn field(&self, key: &str) -> String {
        self.details.fields.get(key).cloned().unwrap_or_else(|| {
            self.original
                .as_ref()
                .and_then(|p| p.metadata.get(key))
                .map(|s| s.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&"))
                .unwrap_or_default()
        })
    }
    fn attachments(&self, folder: &str) -> BTreeMap<String, &[u8]> {
        let prefix = format!("Auxiliaries/{folder}/");
        let mut files = BTreeMap::new();
        if let Some(orig) = &self.original {
            for (key, bytes) in &orig.parts {
                if key.starts_with(&prefix) && !key.ends_with('/') {
                    files.insert(key.clone(), bytes.as_slice());
                }
            }
        }
        for (key, bytes) in &self.details.changes {
            if key.starts_with(&prefix) {
                if let Some(bytes) = bytes {
                    files.insert(key.clone(), bytes.as_ref());
                } else {
                    files.remove(key);
                }
            }
        }
        files
    }
    fn attach(&mut self, folder: &str, path: &Path) -> Result<(), String> {
        let name = path.file_name().and_then(|s| s.to_str()).filter(|s| !s.contains('\\')).ok_or("Invalid filename")?;
        let key = format!("Auxiliaries/{folder}/{name}");
        if !FOLDERS.contains(&folder) || self.attachments(folder).contains_key(&key) {
            return Err("Invalid folder or duplicate filename".into());
        }
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        self.details.changes.insert(key, Some(bytes.into()));
        Ok(())
    }
}
impl Pages {
    fn open(&mut self, ctx: &Context, key: &str, bytes: &[u8], preview: bool) -> Result<(), String> {
        let name = Path::new(key).file_name().and_then(|v| v.to_str()).ok_or("Invalid filename")?;
        if preview {
            self.preview = Some((name.into(), picture(ctx, bytes)?));
        } else {
            let ext = name.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
            if !matches!(
                ext.as_str(),
                "txt" | "csv" | "pdf" | "png" | "jpg" | "jpeg" | "webp" | "md" | "stl" | "obj" | "3mf"
            ) {
                return Err("Unsupported file type".into());
            }
            let mut file = tempfile::Builder::new().suffix(&format!(".{ext}")).tempfile().map_err(|e| e.to_string())?;
            file.write_all(bytes).map_err(|e| e.to_string())?;
            open_path(file.path())?;
            self.opened.push(file);
        }
        Ok(())
    }
}
impl App {
    pub(crate) fn project_page(&mut self, ui: &mut Ui) {
        ScrollArea::vertical().show(ui, |ui| {
            ui.heading(self.tr("Model Information"));
            Grid::new("information").min_col_width(125.).spacing(vec2(16., 10.)).show(ui, |ui| {
                for (key, label) in [
                    ("Title", "Model name"),
                    ("Designer", "Created by"),
                    ("Description", "Model description"),
                    ("License", "License"),
                ] {
                    ui.label(self.tr(label));
                    let mut text = self.editor.scene.field(key);
                    let before = text.clone();
                    if key == "License" {
                        ComboBox::from_id_salt("License").selected_text(&text).show_ui(ui, |ui| {
                            for value in LICENSES {
                                crate::controls::row_value(ui, &mut text, value.to_owned(), value);
                            }
                        });
                    } else {
                        let edit = if key == "Description" {
                            TextEdit::multiline(&mut text).desired_rows(4)
                        } else {
                            TextEdit::singleline(&mut text)
                        };
                        ui.add(
                            edit.desired_width(470.)
                                .hint_text(self.tr(label))
                                .background_color(ui.visuals().faint_bg_color),
                        );
                    }
                    if before != text
                        && let Err(e) = self.editor.edit(|scene| {
                            scene.details.fields.insert(key.into(), text);
                            Ok(())
                        })
                    {
                        self.message = e;
                    }
                    ui.end_row();
                }
            });
            ui.separator();
            ui.heading(self.tr("Accessories"));
            for folder in FOLDERS {
                ui.horizontal(|ui| {
                    ui.strong(self.tr(folder));
                    if ui.button(self.tr("Add File")).clicked() {
                        let filter = if folder.ends_with("Pictures") { "*.png *.jpeg *.jpg *.webp" } else { "*" };
                        match dialog::pick(filter) {
                            Ok(Some(path)) => {
                                if let Err(e) = self.editor.edit(|s| s.attach(folder, &path)) {
                                    self.message = e;
                                }
                            }
                            Err(e) => self.message = e,
                            Ok(None) => {}
                        }
                    }
                });
                let mut remove = None;
                for (key, bytes) in self.editor.scene.attachments(folder) {
                    ui.push_id(&key, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(key.splitn(3, '/').nth(2).unwrap_or(&key));
                            ui.weak(format!("{} B", bytes.len()));
                            if ui.button(self.cat.tr("Open")).clicked()
                                && let Err(e) = self.pages.open(ui.ctx(), &key, bytes, false)
                            {
                                self.message = e;
                            }
                            if folder.ends_with("Pictures")
                                && ui.button(self.cat.tr("Preview")).clicked()
                                && let Err(e) = self.pages.open(ui.ctx(), &key, bytes, true)
                            {
                                self.message = e;
                            }
                            if ui.button(self.cat.tr("Remove")).clicked() {
                                remove = Some(key.clone());
                            }
                        })
                    });
                }
                if let Some(key) = remove
                    && let Err(e) = self.editor.edit(|s| {
                        s.details.changes.insert(key, None);
                        Ok(())
                    })
                {
                    self.message = e;
                }
                ui.separator();
            }
        });
        if let Some((name, image)) = &self.pages.preview {
            let mut open = true;
            Window::new(name).open(&mut open).show(ui.ctx(), |ui| ui.add(Image::new(image).max_size(vec2(660., 480.))));
            if !open {
                self.pages.preview = None;
            }
        }
    }
}

#[test]
fn project_details_and_auxiliaries() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input.3mf");
    let output = dir.path().join("edited.3mf");
    let file = dir.path().join("parts.csv");
    let bytes = b"count,part\n2,pin\n";
    std::fs::write(&file, bytes).unwrap();
    let mut editor = Editor::default();
    editor.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj")).unwrap();
    editor.command("arrange").unwrap();
    let base = dir.path().join("base.3mf");
    job::save_new(&base, &editor.scene.project().unwrap()).unwrap();
    editor.load(&base).unwrap();
    job::save_new(&input, &editor.scene.project().unwrap()).unwrap();
    let fields = [
        ("Title", "Parts & <tools>"),
        ("Designer", "A & B"),
        ("Description", "First line\nSecond line"),
        ("License", "MIT License"),
    ];
    editor
        .edit(|s| {
            for (key, value) in fields {
                s.details.fields.insert(key.into(), value.into());
            }
            s.attach("Bill of Materials", &file)
        })
        .unwrap();
    job::save_new(&output, &editor.scene.project().unwrap()).unwrap();
    let mut reopened = Editor::default();
    reopened.load(&output).unwrap();
    let name = "Auxiliaries/Bill of Materials/parts.csv";
    for (key, value) in fields {
        assert_eq!(reopened.scene.field(key), value);
    }
    assert_eq!(reopened.scene.attachments("Bill of Materials")[name], bytes);
    reopened
        .edit(|s| {
            s.details.changes.insert(name.into(), None);
            Ok(())
        })
        .unwrap();
    assert!(reopened.scene.attachments("Bill of Materials").is_empty());
    reopened.command("undo").unwrap();
    assert_eq!(reopened.scene.attachments("Bill of Materials")[name], bytes);
    if let Some(probe) = std::env::var_os("ORCA_PAGES_REF") {
        let expected = dir.path().join("expected.3mf");
        assert!(
            std::process::Command::new(probe)
                .current_dir(dir.path())
                .args([&input, &expected])
                .status()
                .unwrap()
                .success()
        );
        let parts = |path: &Path| {
            let mut zip = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
            let mut parts = BTreeMap::new();
            for i in 0..zip.len() {
                let mut item = zip.by_index(i).unwrap();
                if item.is_dir() {
                    continue;
                }
                let mut data = vec![];
                item.read_to_end(&mut data).unwrap();
                parts.insert(item.name().unwrap().into_owned(), data);
            }
            parts
        };
        let actual = parts(&output);
        let reference = parts(&expected);
        assert_eq!(actual.keys().collect::<Vec<_>>(), reference.keys().collect::<Vec<_>>());
        for (key, value) in reference {
            assert!(actual[&key] == value, "{key} differs from C++");
        }
    }
}
