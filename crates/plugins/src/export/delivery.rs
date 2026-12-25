use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use kelvin_engine::core::Engine;
use kelvin_engine::fab::assembly::{Part, parts};
use kelvin_engine::pcb::footprint::FP_BOARD_ONLY;
use kelvin_engine::project::backup::sha256_hex;
use serde_json::{Map, Value, json};

use super::fab::{FabArgs, bom};
use super::fab_check::receipt;
use super::{FabCheckArgs, fab, fab_check};
use crate::error::Failure;
use crate::outputs::{self, Outputs, Reach};
use crate::policy::{Level, Permission};

const OP: &str = "deliver";
pub(super) const MANIFEST: &str = "delivery.json";
const HOUSES: [&str; 4] = ["kicad", "jlcpcb", "pcbway", "oshpark"];

pub(super) type Files = BTreeMap<String, (u64, String)>;

struct Staging(PathBuf);

impl Drop for Staging {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn failed(cause: impl Into<String>) -> Failure {
    Failure::new("delivery failed", OP, cause, "fix what is named, then retry; nothing was replaced")
}

fn io_failed(path: &Path, error: std::io::Error) -> Failure {
    failed(format!("{}: {error}", path.display()))
}

fn collect(root: &Path, dir: &Path, files: &mut Files) -> Result<(), Failure> {
    for entry in std::fs::read_dir(dir).map_err(|error| io_failed(dir, error))? {
        let entry = entry.map_err(|error| io_failed(dir, error))?;
        let path = entry.path();
        let kind = entry.file_type().map_err(|error| io_failed(&path, error))?;
        if kind.is_dir() {
            collect(root, &path, files)?;
        } else if kind.is_file() {
            let name = path.strip_prefix(root).map_err(|_| failed("a package file left its folder"))?.to_string_lossy().replace('\\', "/");
            if name != MANIFEST {
                let bytes = std::fs::read(&path).map_err(|error| io_failed(&path, error))?;
                files.insert(name, (bytes.len() as u64, sha256_hex(&bytes)));
            }
        } else {
            return Err(failed(format!("{} is a link, which a package never holds", path.display())));
        }
    }
    Ok(())
}

pub(super) fn package(folder: &Path) -> Result<Files, Failure> {
    let mut files = Files::new();
    collect(folder, folder, &mut files)?;
    Ok(files)
}

fn content_digest(files: &Files) -> String {
    sha256_hex(files.iter().map(|(name, (_, hash))| format!("{name}\0{hash}\n")).collect::<String>().as_bytes())
}

fn listed(files: &Files) -> Value {
    files.iter().map(|(name, (bytes, _))| json!({ "path": name, "bytes": bytes })).collect()
}

fn hashes(files: &Files) -> Value {
    files.iter().map(|(name, (_, hash))| (name.clone(), json!(hash))).collect::<Map<_, _>>().into()
}

fn published(status: &str, folder: &str, files: &Files, manifest: &Value) -> Value {
    json!({
        "readiness": manifest["readiness"],
        "export": { "status": status, "folder": folder, "files": listed(files), "content_digest": content_digest(files), "warnings": manifest["warnings"] },
    })
}

fn verified(folder: &Path, shown: &str, source: &str, options: &Value) -> Result<(Files, Value), Failure> {
    let differs = || failed(format!("{shown} exists and does not match its delivery record; move it away, or pass layout: \"stamped\" to deliver into a new folder inside it, then retry"));
    let record = std::fs::read(folder.join(MANIFEST)).map_err(|_| differs())?;
    let manifest: Value = serde_json::from_slice(&record).map_err(|_| differs())?;
    let files = package(folder)?;
    if manifest["source_digest"] != source || manifest["options"] != *options || manifest["readiness"]["status"] != "ready" || files.is_empty() || manifest["files"] != hashes(&files) {
        return Err(differs());
    }
    Ok((files, manifest))
}

pub(super) fn recorded_args(folder: &Path) -> Option<Result<FabArgs, String>> {
    let path = folder.join(MANIFEST);
    path.symlink_metadata().ok()?;
    let read = || -> Result<FabArgs, String> {
        let manifest: Value = serde_json::from_slice(&std::fs::read(&path).map_err(|error| error.to_string())?).map_err(|error| error.to_string())?;
        let option = |index: usize| manifest["options"][index].clone();
        let mut args: FabArgs = serde_json::from_value(json!({ "house": option(0), "smd_only": option(1), "refill": option(2), "layers": option(4) })).map_err(|error| error.to_string())?;
        let columns = manifest["options"][5]["bom_fields"].clone();
        if !columns.is_null() {
            args.bom_fields = serde_json::from_value(columns).map_err(|error| error.to_string())?;
        }
        Ok(args)
    };
    Some(read())
}

fn proven(engine: &Engine, folder: &Path, shown: &str, manifest: &mut Value) -> Result<(), Failure> {
    let stale = |why: String| failed(format!("{shown} exists and no longer verifies against the saved files ({why}); move it away, then retry"));
    let proof = receipt::prove(engine, folder).ok_or_else(|| stale("it has no delivery record".to_owned()))?;
    if proof.status != "passed" {
        return Err(stale(proof.why));
    }
    manifest["warnings"] = warned(&proof.preflight).into();
    manifest["readiness"] = json!({ "status": "ready", "preflight": proof.preflight });
    Ok(())
}

fn warned(preflight: &[Value]) -> Vec<Value> {
    preflight.iter().filter(|row| row["status"].as_str().is_some_and(|status| status.eq_ignore_ascii_case("warn"))).cloned().collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Layout {
    Stamped,
    Flat,
    Renewed,
}

fn as_delivered(folder: &Path) -> bool {
    let record = std::fs::read(folder.join(MANIFEST)).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    !folder.is_symlink() && record.is_some_and(|manifest| package(folder).is_ok_and(|files| !files.is_empty() && files.iter().all(|(name, (_, hash))| manifest["files"][name] == *hash)))
}

fn layout(engine: &Engine, args: &mut Map<String, Value>) -> Result<Layout, Failure> {
    match args.remove("layout") {
        None | Some(Value::Null) => Ok(Layout::Stamped),
        Some(layout) if layout == "flat" => Ok(Layout::Flat),
        Some(layout) if layout == "stamped" => Ok(Layout::Stamped),
        Some(layout) if layout == "auto" => {
            let asked = args.get("folder").and_then(Value::as_str).unwrap_or_default().trim_end_matches('/');
            let folder = outputs::inside(engine, OP, if asked.is_empty() { "fab" } else { asked })?;
            Ok(match folder.symlink_metadata() {
                Err(_) => Layout::Flat,
                Ok(_) if empty_folder(&folder) => Layout::Flat,
                Ok(_) if as_delivered(&folder) => Layout::Renewed,
                Ok(_) if folder.join(MANIFEST).is_file() => Layout::Flat,
                Ok(_) => Layout::Stamped,
            })
        }
        Some(layout) => Err(failed(format!("unknown layout {layout}; layout is \"flat\", \"stamped\", \"auto\" or left out"))),
    }
}

fn chosen_columns(engine: &Engine, args: &mut Map<String, Value>, house: &str) -> Result<Vec<String>, Failure> {
    let Some(asked) = args.remove("bom_fields").filter(|value| !value.is_null()) else { return Ok(Vec::new()) };
    let chosen: Vec<String> = serde_json::from_value(asked).map_err(|error| failed(format!("bom_fields is a list of column names: {error}")))?;
    if house != "kicad" {
        return Err(failed(format!("bom_fields applies to house kicad; {house} has its own BOM columns")));
    }
    match bom::refused_columns(engine, &chosen) {
        Some(why) => Err(failed(why)),
        None => Ok(chosen),
    }
}

fn sibling_names(engine: &Engine, folder: &str, staging: &str) -> Result<(String, String), Failure> {
    outputs::inside(engine, OP, folder)?;
    let mut names: Vec<String> = Path::new(folder)
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    if names.is_empty() {
        return Err(failed("a flat delivery needs its own folder inside the project, such as \"fab\""));
    }
    let final_name = names.join("/");
    names.pop();
    names.push(staging.to_owned());
    Ok((final_name, names.join("/")))
}

pub(super) fn resolve_package(engine: &Engine, op: &str, name: String) -> Result<(String, PathBuf), Failure> {
    let folder = outputs::inside(engine, op, &name)?;
    let read_error = |error: std::io::Error| Failure::new("cannot list package", op, format!("{name}: {error}"), "name the folder that holds the gerbers; kelvin.files() lists the project, and kelvin.export.fab({folder:\"fab\"}) writes a new package");
    let mut choices = Vec::new();
    for entry in std::fs::read_dir(&folder).map_err(read_error)? {
        let entry = entry.map_err(read_error)?;
        if !entry.file_type().map_err(read_error)?.is_dir() {
            return Ok((name, folder));
        }
        let child = entry.file_name().to_string_lossy().into_owned();
        let keyed = child.split_once('-').is_some_and(|(house, key)| HOUSES.contains(&house) && key.len() == 12 && key.bytes().all(|b| b.is_ascii_hexdigit()));
        if keyed {
            let relative = format!("{name}/{child}");
            let path = outputs::inside(engine, op, &relative)?;
            if path.join(MANIFEST).is_file() {
                choices.push((relative, path));
            }
        }
    }
    match choices.len() {
        0 => Ok((name, folder)),
        1 => Ok(choices.remove(0)),
        n => {
            choices.sort();
            let examples = choices.iter().take(3).map(|(child, _)| child.as_str()).collect::<Vec<_>>().join(", ");
            Err(Failure::new("ambiguous package", op, format!("{name} has {n} deliveries"), format!("name the exact folder from deliver, such as {examples}")))
        }
    }
}

fn empty_folder(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|data| data.is_dir()) && std::fs::read_dir(path).is_ok_and(|mut entries| entries.next().is_none())
}

fn not_published(readiness: Value, why: &str, problems: Value) -> Value {
    json!({ "readiness": readiness, "export": { "status": "not_published", "why": why, "problems": problems } })
}

fn fitted_parts(engine: &Engine) -> Result<Vec<Part>, Failure> {
    let Some((board_path, board)) = engine.design().board.as_ref() else { return Err(failed("the saved project has no board")) };
    kelvin_engine::fab::bundle::refuse_unread(board).map_err(|error| failed(error.to_string()))?;
    Ok(parts(board, board_path).into_iter().filter(|part| !part.dnp && !part.excluded_from_bom && part.has_pads).collect())
}

fn wrong_columns(engine: &Engine, folder: &Path, chosen: &[String]) -> Result<Vec<String>, Failure> {
    let path = folder.join("bom.csv");
    let text = std::fs::read_to_string(&path).map_err(|error| io_failed(&path, error))?;
    let board = engine.design().pcb();
    let references: Vec<String> = fitted_parts(engine)?.into_iter().filter(|part| board.footprints[part.index].attributes & FP_BOARD_ONLY == 0).map(|part| part.reference).collect();
    Ok(bom::column_problems(&text, chosen, &references))
}

fn missing_rows(engine: &Engine, folder: &Path, names: &Files, house: &str, smd_only: bool) -> Result<Vec<String>, Failure> {
    let fitted = fitted_parts(engine)?;
    let wants = [("bom", !fitted.is_empty()), ("cpl", !smd_only && fitted.iter().any(|part| !part.excluded_from_pos))];
    let mut missing = Vec::new();
    for (kind, wanted) in wants {
        let end = if house == "kicad" { format!("{kind}.csv") } else { format!("-{kind}.csv") };
        let Some(name) = names.keys().find(|name| name.ends_with(&end)) else {
            missing.push(format!("no {kind} file"));
            continue;
        };
        let path = folder.join(name);
        let text = std::fs::read_to_string(&path).map_err(|error| io_failed(&path, error))?;
        let rows = text.lines().filter(|line| !line.trim().is_empty()).count();
        if rows == 0 || wanted && rows < 2 {
            missing.push(format!("{name} lists no part, but the board has parts for it"));
        }
    }
    Ok(missing)
}

pub fn publish_package(engine: &Engine, level: Level, args: &Map<String, Value>, source: &str, unchanged: impl Fn() -> Result<(), String>) -> Result<Value, Failure> {
    let permissions = level.permissions();
    for wanted in [Permission::BoardRead, Permission::FilesRead, Permission::FilesWrite] {
        permissions.require(wanted, OP)?;
    }
    let mut args = args.clone();
    let asked = args.get("folder").and_then(Value::as_str).unwrap_or_default().trim_end_matches('/').to_owned();
    let folder = if asked.is_empty() { "fab".to_owned() } else { asked };
    let house = args.get("house").and_then(Value::as_str).unwrap_or_default().to_ascii_lowercase().replace(' ', "");
    let house = if house.is_empty() { "kicad".to_owned() } else { house };
    if !HOUSES.contains(&house.as_str()) {
        return Err(failed(format!("unknown board house {house:?}; house is kicad, jlcpcb, pcbway or oshpark")));
    }
    if args.get("drc") == Some(&Value::Bool(false)) {
        return Err(failed("drc: false makes a draft, which is never delivered; use kelvin.export.fab for one"));
    }
    let layout = layout(engine, &mut args)?;
    let flat = layout != Layout::Stamped;
    let chosen = chosen_columns(engine, &mut args, &house)?;
    let flag = |name: &str, unset: bool| args.get(name).and_then(Value::as_bool).unwrap_or(unset);
    let smd_only = flag("smd_only", false);
    let mut options = vec![json!(house), json!(smd_only), json!(flag("refill", true)), json!(flag("view3d", true)), args.get("layers").cloned().unwrap_or_else(|| json!([]))];
    if flat || !chosen.is_empty() {
        options.push(json!({ "flat": flat, "bom_fields": chosen }));
    }
    let options = Value::Array(options);
    let key = sha256_hex(format!("{source}\n{options}").as_bytes());

    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let staging_name = format!(".delivering-{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed));
    let (final_name, staged_name) = if flat {
        sibling_names(engine, &folder, &staging_name)?
    } else {
        (format!("{folder}/{house}-{}", &key[..12]), format!("{folder}/{staging_name}"))
    };
    let final_path = outputs::inside(engine, OP, &final_name)?;
    if final_path.symlink_metadata().is_ok() && !(flat && empty_folder(&final_path)) {
        unchanged().map_err(failed)?;
        if flat && final_path.is_symlink() {
            return Err(failed(format!("{final_name} is a link; name a real folder")));
        }
        let current = verified(&final_path, &final_name, source, &options).and_then(|(files, mut manifest)| {
            proven(engine, &final_path, &final_name, &mut manifest)?;
            Ok((files, manifest))
        });
        match current {
            Ok((files, manifest)) => {
                unchanged().map_err(failed)?;
                return Ok(published("reused", &final_name, &files, &manifest));
            }
            Err(_) if layout == Layout::Renewed => {}
            Err(error) => return Err(error),
        }
    }

    let staged = outputs::inside(engine, OP, &staged_name)?;
    let parent = staged.parent().ok_or_else(|| failed("the delivery folder has no parent"))?;
    std::fs::create_dir_all(parent).map_err(|error| io_failed(parent, error))?;
    std::fs::create_dir(&staged).map_err(|error| io_failed(&staged, error))?;
    let staging = Staging(staged);

    args.insert("folder".to_owned(), json!(staged_name));
    let mut fab_args: FabArgs = serde_json::from_value(Value::Object(args)).map_err(|error| failed(format!("bad arguments: {error}")))?;
    fab_args.bom_fields.clone_from(&chosen);
    let reach = Reach { external: false, dry: false, reads: Vec::new() };
    let mut written = Outputs::default();
    let built = fab(engine, &reach, &mut written, fab_args)?;
    let preflight = built["preflight"].as_array().cloned().unwrap_or_default();
    let ready = built["ready"] == true;
    let readiness = json!({ "status": if ready { "ready" } else { "blocked" }, "preflight": preflight });
    if !ready {
        return Ok(not_published(readiness, "a preflight row failed", json!([])));
    }

    let check_args: FabCheckArgs = serde_json::from_value(json!({ "folder": staged_name })).map_err(|error| failed(error.to_string()))?;
    let checked = fab_check(engine, &reach, &mut written, check_args)?;
    let packaged = house != "kicad";
    if checked["ok"] != true || packaged && (checked["folder_check"] != "passed" || checked["zip_check"] != "passed") {
        return Ok(not_published(readiness, "the written files do not match the saved board", checked["problems"].clone()));
    }
    let files = package(&staging.0)?;
    let missing = missing_rows(engine, &staging.0, &files, &house, smd_only)?;
    if !missing.is_empty() {
        return Ok(not_published(readiness, "the BOM or placement output is incomplete", json!(missing)));
    }
    if !chosen.is_empty() {
        let wrong = wrong_columns(engine, &staging.0, &chosen)?;
        if !wrong.is_empty() {
            return Ok(not_published(readiness, "the BOM does not hold the asked columns for every part", json!(wrong)));
        }
    }

    let mut warnings = warned(&preflight);
    if let Some(note) = built.get("note") {
        warnings.push(note.clone());
    }
    let manifest = json!({
        "source": "saved files",
        "source_digest": source,
        "options": options,
        "files": hashes(&files),
        "readiness": readiness,
        "warnings": warnings,
    });
    outputs::write_staged(OP, &staging.0.join(MANIFEST), format!("{manifest:#}\n").as_bytes())?;
    unchanged().map_err(failed)?;
    if flat && empty_folder(&final_path) {
        std::fs::remove_dir(&final_path).map_err(|error| io_failed(&final_path, error))?;
    }
    if layout == Layout::Renewed {
        if !as_delivered(&final_path) {
            return Err(failed(format!("{final_name} changed during the delivery; look at it, then retry")));
        }
        let old = Staging(staging.0.with_extension("old"));
        std::fs::rename(&final_path, &old.0).map_err(|error| io_failed(&final_path, error))?;
        if let Err(error) = std::fs::rename(&staging.0, &final_path) {
            std::fs::rename(&old.0, &final_path).map_err(|error| io_failed(&final_path, error))?;
            return Err(io_failed(&final_path, error));
        }
    } else {
        std::fs::rename(&staging.0, &final_path).map_err(|error| io_failed(&final_path, error))?;
    }
    let (files, manifest) = verified(&final_path, &final_name, source, &options)?;
    Ok(published("published", &final_name, &files, &manifest))
}
