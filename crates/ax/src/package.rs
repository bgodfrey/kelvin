use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Component, Path, PathBuf};

use kelvin_engine::core::Engine;
use kelvin_engine::project::backup::sha256_hex;
use serde_json::{Value, json};

#[derive(Debug)]
pub struct Receipt {
    pub design: PathBuf,
    pub fab: PathBuf,
    pub drawing: PathBuf,
    pub parts: PathBuf,
    pub gerbers: u64,
    pub drills: u64,
    pub holes: u64,
    pub placements: u64,
    pub bom_rows: u64,
}

fn plain(path: &Path) -> Result<(), String> {
    let mut current = PathBuf::new();
    for component in path.components() {
        if component == Component::ParentDir {
            return Err(format!("Parent traversal in {}", path.display()));
        }
        current.push(component);
        let metadata = current.symlink_metadata().map_err(|e| format!("{}: {e}", current.display()))?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes() & 0x400 != 0 {
                return Err(format!("Reparse point at {}", current.display()));
            }
        }
        if metadata.is_symlink() {
            return Err(format!("Link at {}", current.display()));
        }
    }
    Ok(())
}

fn save(path: &Path, bytes: &[u8]) -> Result<(), String> {
    File::create_new(path).and_then(|mut file| file.write_all(bytes)).map_err(|e| format!("{}: {e}", path.display()))
}

fn snapshot(project: &Path, output: Option<&Path>) -> Result<(Vec<PathBuf>, String), String> {
    let mut files = Vec::new();
    let mut digest = String::new();
    for ext in ["kicad_dru", "kicad_pcb", "kicad_pro", "kicad_sch"] {
        let path = project.with_extension(ext);
        match path.symlink_metadata() {
            Err(e) if ext == "kicad_dru" && e.kind() == ErrorKind::NotFound => continue,
            Ok(m) if m.is_file() => plain(&path)?,
            _ => return Err(format!("Expected a regular file at {}", path.display())),
        }
        let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if bytes.is_empty() {
            return Err(format!("Empty file at {}", path.display()));
        }
        if ext == "kicad_pro" {
            let settings: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            let root = project.with_extension("kicad_sch");
            if let Some(sheets) = settings.pointer("/schematic/top_level_sheets").and_then(Value::as_array)
                && !sheets.is_empty()
                && (sheets.len() != 1 || sheets[0]["filename"].as_str() != root.file_name().and_then(|n| n.to_str()))
            {
                return Err("Only a single same-name root schematic can be packaged".into());
            }
        }
        if ext == "kicad_sch" {
            let text = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
            let sheet = kelvin_engine::sexpr::parse(text).map_err(|e| e.to_string())?;
            if sheet.name() != "kicad_sch" || sheet.child("sheet").is_some() {
                return Err("Expected a single schematic without subsheets".into());
            }
        }
        let name = path.file_name().and_then(|n| n.to_str()).ok_or("Invalid design filename")?;
        if let Some(output) = output {
            let dest = output.join(name);
            save(&dest, &bytes)?;
            files.push(dest);
        }
        digest.push_str(&format!("{name}\0{}\n", sha256_hex(&bytes)));
    }
    Ok((files, sha256_hex(digest.as_bytes())))
}

pub fn case_files(folder: &Path, copy_to: Option<&Path>) -> Result<String, String> {
    let mut entries = Vec::new();
    if let Some(dest) = copy_to {
        plain(dest.parent().ok_or("Missing package folder.")?)?;
        fs::create_dir(dest).map_err(|e| e.to_string())?;
    }
    for name in ["base.step", "base.stl", "lid.step", "lid.stl", "measurements.json"] {
        let source = folder.join(name);
        plain(&source)?;
        let data = fs::read(&source).map_err(|e| format!("Could not read {name}. {e}"))?;
        if data.is_empty() { return Err(format!("The case file {name} is empty.")); }
        if let Some(dest) = copy_to { save(&dest.join(name), &data)?; }
        entries.push(sha256_hex(&data));
    }
    Ok(sha256_hex(entries.concat().as_bytes()))
}

pub fn contents(output: &Path) -> Result<String, String> {
    let mut files = Vec::new();
    let mut directories = vec!["", "design", "fab"];
    if output.join("case").try_exists().map_err(|e| e.to_string())? { directories.push("case"); }
    for name in directories {
        let dir = output.join(name);
        plain(&dir)?;
        for entry in fs::read_dir(&dir).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let path = entry.path();
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            if kind.is_dir() && name.is_empty() && matches!(entry.file_name().to_str(), Some("design" | "fab" | "case")) {
                continue;
            }
            if !kind.is_file() {
                return Err(format!("Unexpected file in the package. {}", path.display()));
            }
            plain(&path)?;
            let file = entry.file_name().into_string().map_err(|_| "Invalid package filename")?;
            let bytes = fs::read(&path).map_err(|e| e.to_string())?;
            files.push((format!("{name}/{file}"), sha256_hex(&bytes)));
        }
    }
    files.sort_unstable();
    Ok(sha256_hex(&serde_json::to_vec(&files).map_err(|e| e.to_string())?))
}

pub(crate) fn revision(project: &Path) -> Result<String, String> {
    snapshot(project, None).map(|(_, digest)| digest)
}

fn build(project: &Path, output: &Path, bom_csv: &str) -> Result<Receipt, String> {
    let (files, digest) = snapshot(project, Some(output))?;
    let saved = output.join(project.file_name().ok_or("Missing project filename")?);
    let engine = Engine::open(&saved).map_err(|e| e.to_string())?;
    let errors = engine.load_errors();
    if !errors.is_empty() || engine.design().board.is_none() || engine.design().schematic.is_none() || !engine.modified().is_empty() {
        return Err(format!("Could not reopen the complete saved design. {}", errors.join(" ")));
    }
    let args = [("folder".into(), json!("fab")), ("layout".into(), json!("flat")), ("view3d".into(), json!(false))].into_iter().collect();
    let published = crate::publish_package(&engine, crate::access::Level::Project, &args, &digest, || {
        if engine.disk_changes().is_empty() { Ok(()) } else { Err("Design changed during export".into()) }
    })
    .map_err(|e| e.to_string())?;
    if published["export"]["status"] != "published" || published["readiness"]["status"] != "ready" {
        return Err(format!("Factory export blocked. {published}"));
    }
    let checked = kelvin_plugins::check_fab_package(&engine, "fab", false).map_err(|e| e.to_string())?;
    if checked["ok"] != true
        || checked["folder_check"] != "passed"
        || checked["board_preflight"] != "passed"
        || checked["export_drc_run"] != true
        || checked["zip_check"] != "not_applicable"
        || checked.get("unverified").is_some()
    {
        return Err(format!("Incomplete factory verification. {checked}"));
    }
    let count = |key: &str| checked["other_files"][key].as_u64().ok_or_else(|| format!("Missing {key} count"));
    let rows = |file: &str| {
        checked["assembly_files"]
            .as_array()
            .and_then(|entries| entries.iter().find(|entry| entry["file"] == file))
            .and_then(|entry| entry["rows"].as_u64())
            .filter(|n| *n > 0)
            .ok_or_else(|| format!("Missing assembly rows for {file}"))
    };
    let receipt = Receipt {
        design: output.join("design"),
        fab: output.join("fab"),
        drawing: output.join("factory.pdf"),
        parts: output.join("parts.csv"),
        gerbers: count("gerber")?,
        drills: count("excellon")?,
        holes: count("holes")?,
        placements: rows("cpl.csv")?,
        bom_rows: rows("bom.csv")?,
    };
    if receipt.gerbers == 0 || receipt.drills == 0 || count("job")? != 1 {
        return Err("Missing Gerbers, drills or job file".into());
    }
    crate::factory_drawing::write(&engine, &receipt.drawing)?;
    if !fs::read(&receipt.drawing).map_err(|e| e.to_string())?.starts_with(b"%PDF-") {
        return Err("Missing factory drawing PDF".into());
    }
    save(&receipt.parts, bom_csv.as_bytes())?;
    fs::create_dir(&receipt.design).map_err(|e| e.to_string())?;
    for path in files {
        let name = path.file_name().ok_or("Missing design filename")?;
        let source = project.with_file_name(name);
        plain(&source)?;
        if fs::read(&source).map_err(|e| e.to_string())? != fs::read(&path).map_err(|e| e.to_string())? {
            return Err(format!("{} changed during export", source.display()));
        }
        let dest = receipt.design.join(name);
        fs::hard_link(&path, dest).and_then(|()| fs::remove_file(&path)).map_err(|e| e.to_string())?;
    }
    Ok(receipt)
}

pub fn generate(project: &Path, output: &Path, bom_csv: &str) -> Result<Receipt, String> {
    if project.extension().is_none_or(|ext| ext != "kicad_pro") {
        return Err("Choose a saved .kicad_pro project".into());
    }
    if !bom_csv.lines().skip(1).any(|line| !line.trim().is_empty()) {
        return Err("The priced parts list has no data rows".into());
    }
    plain(project)?;
    plain(output.parent().ok_or("Missing output parent")?)?;
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(output).map_err(|e| format!("{}: {e}", output.display()))?;
    match build(project, output, bom_csv) {
        Ok(receipt) => Ok(receipt),
        Err(error) => match fs::remove_dir_all(output) {
            Ok(()) => Err(error),
            Err(e) => Err(format!("{error}. Could not remove incomplete output: {e}")),
        },
    }
}
