//! PhysicalPrinter and PhysicalPrinterCollection from Preset.cpp. Local storage only.
use super::*;

const OPTIONS: &[&str] = &[
    "preset_name",
    "preset_names",
    "printer_technology",
    "bbl_use_printhost",
    "host_type",
    "printer_agent",
    "print_host",
    "print_host_webui",
    "printhost_apikey",
    "flashforge_serial_number",
    "printhost_cafile",
    "printhost_port",
    "printhost_authorization_type",
    "printhost_user",
    "printhost_password",
    "printhost_ssl_ignore_revoke",
];

#[derive(Clone)]
pub struct PhysicalPrinter {
    pub config: DynamicConfig,
    pub preset_names: BTreeSet<String>,
}

impl std::fmt::Debug for PhysicalPrinter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The configuration can contain host credentials.
        f.debug_struct("PhysicalPrinter").field("preset_names", &self.preset_names).finish_non_exhaustive()
    }
}

impl Default for PhysicalPrinter {
    fn default() -> Self {
        let mut config = DynamicConfig::default();
        for key in OPTIONS {
            config.get_or_create(key).expect("physical printer option");
        }
        Self { config, preset_names: BTreeSet::new() }
    }
}

impl PhysicalPrinter {
    pub fn update_from_preset(&mut self, preset: &Preset) -> Result<()> {
        if preset.kind != Kind::Machine {
            return Err("expected machine preset".into());
        }
        self.config.apply_only(&preset.config, OPTIONS.iter().copied(), true)?;
        self.preset_names.insert(preset.name.clone());
        self.sync_names();
        Ok(())
    }

    fn sync_names(&mut self) {
        let names: Vec<_> = self.preset_names.iter().cloned().collect();
        self.config.insert("preset_name", Value::String(names.join(";")));
        self.config.insert("preset_names", Value::Strings(names));
    }

    fn read(path: &Path, ctx: &mut SubstitutionContext) -> Result<Self> {
        let mut delta = DynamicConfig::default();
        delta.load_json_file(path, ctx, false)?;
        let mut printer = Self::default();
        printer.config.apply_only(&delta, OPTIONS.iter().copied(), false)?;
        if let Some(names) = printer.config.strings("preset_names").filter(|v| !v.is_empty()) {
            printer.preset_names.extend(names.iter().cloned());
            let sorted: Vec<_> = printer.preset_names.iter().cloned().collect();
            printer.config.insert("preset_name", Value::String(sorted.join(";")));
        }
        Ok(printer)
    }
}

#[derive(Clone, Default, Debug)]
pub struct PhysicalPrinters {
    printers: BTreeMap<String, PhysicalPrinter>,
    selected: Option<String>,
    selected_preset: String,
}

impl PhysicalPrinters {
    pub fn printers(&self) -> &BTreeMap<String, PhysicalPrinter> {
        &self.printers
    }

    pub fn load(&mut self, dir: &Path, ctx: &mut SubstitutionContext) -> Result<Vec<String>> {
        let mut errors = vec![];
        if !dir.try_exists()? {
            return Ok(errors);
        }
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            let Some(name) = path.file_name().and_then(|s| s.to_str()).and_then(|s| s.strip_suffix(".json")) else {
                continue;
            };
            if !valid_name(name) || self.printers.keys().any(|n| n.eq_ignore_ascii_case(name)) {
                continue;
            }
            match PhysicalPrinter::read(&path, ctx) {
                Ok(p) => {
                    self.printers.insert(name.into(), p);
                }
                Err(e) => errors.push(format!("{}: {e}", path.display())),
            }
        }
        Ok(errors)
    }

    pub fn select(&mut self, full_name: &str) {
        let (name, preset) = full_name.split_once(" * ").map_or((full_name, None), |(n, p)| (n, Some(p)));
        let Some(printer) = self.printers.get(name) else {
            self.unselect();
            return;
        };
        self.selected = Some(name.into());
        self.selected_preset = match preset {
            Some(p) => p.strip_prefix(" (modified)").unwrap_or(p).to_owned(),
            None => printer.preset_names.first().cloned().unwrap_or_default(),
        };
    }

    pub fn unselect(&mut self) {
        self.selected = None;
        self.selected_preset.clear();
    }

    pub fn selected_full_name(&self) -> String {
        self.selected.as_ref().map(|n| format!("{n} * {}", self.selected_preset)).unwrap_or_default()
    }

    pub fn save(
        &mut self,
        dir: &Path,
        name: &str,
        mut printer: PhysicalPrinter,
        renamed_from: Option<&str>,
    ) -> Result<()> {
        if !valid_name(name) || name.contains(" * ") || printer.preset_names.is_empty() {
            return Err("expected a physical printer name and linked presets".into());
        }
        let path = dir.join(format!("{name}.json"));
        let old = renamed_from.filter(|old| *old != name);
        if old.is_some_and(|n| !self.printers.contains_key(n) || self.printers.contains_key(name))
            || (!self.printers.contains_key(name) && path.try_exists()?)
        {
            return Err("unknown source or duplicate physical printer".into());
        }
        printer.sync_names();
        // PhysicalPrinter::save uses SLIC3R_VERSION, distinct from the application version.
        let data = printer.config.to_json("Physical_Printer", "User", "02.08.01.55")?;
        collection::write_atomic(&path, data.as_bytes())?;
        if let Some(old) = old {
            if let Err(e) = fs::remove_file(dir.join(format!("{old}.json"))) {
                let _ = fs::remove_file(path);
                return Err(e.into());
            }
            self.printers.remove(old);
        }
        self.printers.insert(name.into(), printer);
        self.selected = Some(name.into());
        Ok(())
    }

    pub fn delete(&mut self, dir: &Path, name: &str) -> Result<()> {
        if !self.printers.contains_key(name) {
            return Err("unknown physical printer".into());
        }
        fs::remove_file(dir.join(format!("{name}.json")))?;
        self.printers.remove(name);
        if self.selected.as_deref() == Some(name) {
            self.unselect();
        }
        Ok(())
    }

    pub fn remove_preset(&mut self, dir: &Path, preset: &str) -> Result<()> {
        let affected: Vec<_> =
            self.printers.iter().filter(|(_, p)| p.preset_names.contains(preset)).map(|(n, _)| n.clone()).collect();
        for name in affected {
            let mut p = self.printers[&name].clone();
            p.preset_names.remove(preset);
            if p.preset_names.is_empty() {
                self.delete(dir, &name)?;
            } else {
                self.save(dir, &name, p, None)?;
            }
        }
        self.unselect();
        Ok(())
    }
}
