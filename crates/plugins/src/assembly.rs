use std::path::{Path, PathBuf};

use kelvin_engine::assembly::{self, Assembly, Loaded, Report, Shape, revision, wiring};
use kelvin_render::model3d::assembly::{caches, fit};

#[derive(Clone, Copy, PartialEq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Scope { Wiring, Fit, Changes }

pub fn check(product: &Loaded) -> Report {
    scoped(product, None)
}

fn scoped(product: &Loaded, scope: Option<Scope>) -> Report {
    let mut report = wiring::check(product);
    for finding in &product.missing {
        if !report.findings.contains(finding) {
            report.findings.push(finding.clone());
        }
    }
    if scope == Some(Scope::Wiring) { return report; }
    let geometric = fit(product, &mut caches(product));
    if scope == Some(Scope::Fit) {
        report.findings.retain(|finding| product.missing.contains(finding));
    }
    report.findings.extend(geometric.findings.into_iter().filter(|finding| !product.missing.contains(finding)));
    if scope != Some(Scope::Fit) {
        let changes = revision::changes(product, &report);
        if scope == Some(Scope::Changes) { report.findings.retain(|finding| product.missing.contains(finding)); }
        report.findings.extend(changes);
    }
    report
}

pub fn trace(product: &Loaded, query: &str) -> Vec<wiring::Trace> {
    wiring::traces(product).into_iter().filter(|row| {
        row.pins.iter().any(|pin| pin.to_string() == query)
            || row.nets.iter().any(|(board, net)| net == query || format!("{board}:{net}") == query)
    }).collect()
}

pub fn is_file(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == assembly::EXTENSION)
}

pub fn confined(root: &Path, path: &Path) -> Result<PathBuf, String> {
    let resolved = path.canonicalize().map_err(|error| format!("Cannot open {}. Check the path. {error}", path.display()))?;
    if !resolved.starts_with(root) || !resolved.is_file() {
        return Err(format!("{} resolves to {} outside the allowed files in {}. Choose a file inside that folder.", path.display(), resolved.display(), root.display()));
    }
    Ok(resolved)
}

pub fn validate(root: &Path, product: &Assembly) -> Result<(), String> {
    for board in &product.boards {
        let path = Path::new(&board.project);
        if path.is_absolute() || path.extension().is_none_or(|ext| ext != "kicad_pro") {
            return Err(format!("Use a relative .kicad_pro path for {}. Got {}.", board.id, board.project));
        }
        let project = root.join(path);
        confined(root, &project)?;
        confined(root, &project.with_extension("kicad_pcb"))?;
        let sheet = project.with_extension("kicad_sch");
        if sheet.exists() || sheet.is_symlink() { confined(root, &sheet)?; }
    }
    for thing in &product.things {
        if let Some(Shape::Step { file }) = &thing.shape {
            if Path::new(file).is_absolute() { return Err(format!("Use a relative STEP path for {}.", thing.id)); }
            confined(root, &root.join(file))?;
        }
    }
    Ok(())
}

mod script;
pub(crate) use script::{begin, Pending};

pub fn locate(dir: &Path) -> Result<PathBuf, String> {
    let files = std::fs::read_dir(dir).map_err(|e| e.to_string())?;
    let mut found = None;
    for entry in files {
        let path = entry.map_err(|e| e.to_string())?.path();
        if is_file(&path) && found.replace(path).is_some() {
            return Err("Several assemblies share this folder. Give the file name.".into());
        }
    }
    found.ok_or_else(|| "Open a .kelvin-assembly file first.".into())
}

pub fn session(path: &Path) -> Result<kelvin_engine::core::Engine, String> {
    if !is_file(path) { return kelvin_engine::core::Engine::open(path).map_err(|e| e.to_string()); }
    let path = path.canonicalize().map_err(|e| e.to_string())?;
    let dir = path.parent().ok_or("Choose an assembly in a folder.")?;
    validate(dir, &assembly::read(&path).map_err(|e| e.to_string())?)?;
    Ok(kelvin_engine::core::Engine::in_folder(dir.to_owned()))
}
