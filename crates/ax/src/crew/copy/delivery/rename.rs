use super::*;

pub(super) struct Rename {
    old: String,
    name: String,
}

impl Rename {
    pub(super) fn new(entry: &Path, name: &str) -> Result<Self, String> {
        let old = entry.file_stem().and_then(|s| s.to_str()).ok_or("The project has no name.")?;
        if entry.components().count() != 1 || !matches!(entry.components().next(), Some(Component::Normal(_)))
            || entry.extension().is_none_or(|e| e != "kicad_pro") {
            return Err("Choose a standalone Kelvin project to save under a new name.".into());
        }
        let upper = name.to_ascii_uppercase();
        let reserved = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || ["COM", "LPT"].iter().any(|prefix| upper.strip_prefix(prefix).is_some_and(|s| s.len() == 1 && s.as_bytes()[0].is_ascii_digit()));
        if name.len() > 160 || name.trim() != name || !name.chars().any(char::is_alphanumeric)
            || !name.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_')) || reserved {
            return Err("Use a project name with letters, numbers, spaces, hyphens or underscores. Omit the folder and extension.".into());
        }
        if old.eq_ignore_ascii_case(name) {
            return Err("Choose a different project name or omit --name to keep the current name.".into());
        }
        Ok(Self { old: old.to_owned(), name: name.to_owned() })
    }

    fn path(&self, path: &Path) -> PathBuf {
        if path == Path::new(".kelvin").join(format!("{}.distances.json", self.old)) {
            return path.with_file_name(format!("{}.distances.json", self.name));
        }
        if path.parent() == Some(Path::new("")) && path.file_stem().is_some_and(|n| n == self.old.as_str())
            && matches!(path.extension().and_then(|x| x.to_str()), Some("kicad_sch" | "kicad_pcb" | "kicad_pro" | "kicad_dru" | "kicad_prl")) {
            return Path::new(&self.name).with_extension(path.extension().unwrap());
        }
        path.to_owned()
    }

    fn design(&self, text: &str) -> Result<String, String> {
        let root = sexpr::parse(text).map_err(|e| e.to_string())?;
        let mut stack = vec![&root];
        let mut edits = Vec::new();
        let root_sheet = format!("{}.kicad_sch", self.old);
        while let Some(list) = stack.pop() {
            if let Some(atom) = list.atom(0) {
                let value = match list.name() {
                    "project" if atom.text() == self.old => Some(self.name.clone()),
                    "sheetfile" if atom.text() == root_sheet => Some(format!("{}.kicad_sch", self.name)),
                    _ => None,
                };
                if let Some(value) = value {
                    edits.push((atom.span(), format!("\"{value}\"")));
                }
            }
            stack.extend(list.children());
        }
        let mut out = text.to_owned();
        edits.sort_by_key(|(span, _)| span.start);
        for (span, value) in edits.into_iter().rev() {
            out.replace_range(span, &value);
        }
        Ok(out)
    }

    fn rewrite(&self, file: &Path, text: &str) -> Result<String, String> {
        match file.extension().and_then(|x| x.to_str()) {
            Some("kicad_pcb" | "kicad_sch") => self.design(text),
            Some("kicad_pro" | "kicad_prl") => {
                let mut data: Value = serde_json::from_str(text).map_err(|e| words("read", file, e))?;
                if let Some(filename) = data.pointer_mut("/meta/filename") {
                    *filename = json!(self.path(file).to_string_lossy());
                }
                if let Some(sheets) = data.pointer_mut("/schematic/top_level_sheets").and_then(Value::as_array_mut) {
                    for sheet in sheets {
                        if sheet["filename"] == format!("{}.kicad_sch", self.old) {
                            sheet["filename"] = json!(format!("{}.kicad_sch", self.name));
                            if sheet["name"] == self.old { sheet["name"] = json!(self.name); }
                        }
                    }
                }
                serde_json::to_string_pretty(&data).map_err(|e| words("write", file, e))
            }
            _ => Ok(text.to_owned()),
        }
    }

    fn snapshot(&self, files: &Snapshot) -> Result<Snapshot, String> {
        let mut out = Snapshot::new();
        for (path, text) in files {
            if out.insert(self.path(path), self.rewrite(path, text)?).is_some() {
                return Err(format!("The new name conflicts with {}.", path.display()));
            }
        }
        Ok(out)
    }

    pub(super) fn stage(&self, stage: &Path, task: &Path, base: &Basis, saved: &mut Saved) -> Result<Vec<(PathBuf, Option<String>)>, String> {
        let design = task.join("design");
        let entry = self.path(&base.entry);
        let mut writes = Vec::new();
        let mut files: BTreeSet<_> = saved.docs.keys().cloned().collect();
        files.extend(saved.settings.iter().flat_map(|settings| settings.keys().cloned()));
        for file in [base.entry.with_extension("kicad_prl"), base.entry.with_extension("kicad_dru")] {
            if stage.join(&file).is_file() { files.insert(file); }
        }
        for ext in ["kicad_pro", "kicad_prl", "kicad_pcb", "kicad_sch", "kicad_dru", "pro", "sch", "brd"] {
            let target = design.join(entry.with_extension(ext));
            if target.symlink_metadata().is_ok() {
                return Err(format!("{} already exists. Choose another name.", target.display()));
            }
        }
        for file in files {
            if !file.components().all(|part| matches!(part, Component::Normal(_))) {
                return Err("The project contains files outside its folder.".into());
            }
            let path = stage.join(&file);
            let target = self.path(&file);
            if !path.try_exists().map_err(|e| words("check", &path, e))? && file.extension().is_some_and(|ext| ext == "json") { continue; }
            let old = fs::read_to_string(&path).map_err(|e| words("read", &path, e))?;
            let text = self.rewrite(&file, &old)?;
            if target == file && old == text { continue; }
            if !local_input(&design, &design.join(&file))? || fs::read(&design.join(&file)).map_err(|e| words("read", &file, e))? != old.as_bytes() {
                return Err(format!("{} changed while saving.", file.display()));
            }
            if target != file {
                if design.join(&target).symlink_metadata().is_ok() { return Err(format!("{} already exists.", target.display())); }
                fs::remove_file(&path).map_err(|e| words("remove", &path, e))?;
            }
            let dest = stage.join(&target);
            kelvin_engine::atomic_file::write_text(&dest, &text).map_err(|e| words("write", &dest, e))?;
            writes.push((design.join(&target), Some(text)));
            if target != file { writes.push((design.join(file), None)); }
        }
        let (_, docs, settings) = opened(&stage.join(&entry))?;
        if docs != self.snapshot(&saved.docs)? {
            return Err("The renamed project no longer matches the reviewed board and schematic.".into());
        }
        saved.docs = docs;
        saved.settings = Some(settings);
        let updated = Basis {
            from: design.join(&entry), entry, docs: self.snapshot(&base.docs)?, extra: self.snapshot(&base.extra)?, made: base.made.clone(),
        };
        let path = task.join("base.json");
        writes.push((path.clone(), Some(serde_json::to_string(&updated).map_err(|e| words("write", &path, e))?)));
        Ok(writes)
    }
}
