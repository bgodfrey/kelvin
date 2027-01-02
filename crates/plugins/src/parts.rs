use std::collections::HashMap;
use std::path::{Path, PathBuf};

use kelvin_engine::core::Engine;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::parse_footprint;
use kelvin_engine::sch::{SymbolLib, parse_symbol_lib};
use kelvin_engine::parts::archive::{Pick, plan_archive, read_archive};
use kelvin_engine::parts::datasheet::text::Page;
use kelvin_engine::parts::datasheet::{Hint, interpret};
use kelvin_engine::parts::{Fetcher, FileWrite, ImportOptions, PartError, PartLibrary, PartNumber, parse_spec, plan_import, plan_part, prepare_import, write_all};
use kelvin_render::library::{Preview, footprint_preview, symbol_preview};
use kelvin_render::pcb::Palette;
use kelvin_render::try_render_rgba;
use serde::Deserialize;
use serde_json::Value;

use crate::datasheet::{load, resolve};
use crate::error::Failure;
use crate::outputs::{self, Outputs, Reach};
use crate::picture::{self, Image};
use crate::policy::Permissions;

const OP: &str = "kelvin.parts.specFromDatasheet";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DatasheetArgs {
    file: String,
    #[serde(default)]
    package: String,
    #[serde(default)]
    mpn: String,
}

pub(crate) fn datasheet(engine: &Engine, reach: &Reach, cache: &mut HashMap<PathBuf, Vec<Page>>, permissions: &Permissions, args: DatasheetArgs) -> Result<Value, Failure> {
    let (path, pages) = load(OP, &args.file, engine, reach, cache, permissions)?;
    let stem = outputs::stem(&path).to_ascii_uppercase();
    let mpn = if args.mpn.trim().is_empty() { stem.as_str() } else { args.mpn.trim() };
    let reading = interpret(pages, &Hint { package: &args.package, mpn }).map_err(|error| Failure::new("cannot read a part from the datasheet", OP, error.to_string(), "choose another package column, or write the part spec by hand and apply part.create"))?;
    Ok(serde_json::to_value(reading).expect("a reading serializes"))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ImportArgs {
    number: String,
    #[serde(default)]
    replace: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ZipArgs {
    file: String,
    part: Option<String>,
    footprint: Option<String>,
    name: Option<String>,
    #[serde(default)]
    replace: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateArgs {
    spec: Value,
    #[serde(default)]
    checked: bool,
    picture: Option<bool>,
    #[serde(default)]
    replace: bool,
    #[serde(default)]
    brief: bool,
}

fn refused(op: &str, error: PartError) -> Failure {
    Failure::new("the part was not added", op, error.to_string(), "fix what the part named in the cause, then call again")
}

fn library(engine: &Engine, op: &str) -> Result<PartLibrary, Failure> {
    if engine.parts_library_has_unsaved_edits() {
        return Err(Failure::new("the library has unsaved edits", op, "libs/kelvin-parts is open with changes", "save or revert it in the symbol editor first"));
    }
    PartLibrary::open(&outputs::project_dir(engine, op)?).map_err(|error| refused(op, error))
}

fn confined(engine: &Engine, op: &str, writes: &[FileWrite]) -> Result<(), Failure> {
    writes.iter().try_for_each(|write| outputs::confined(engine, op, &write.path))
}

fn added<T: serde::Serialize>(engine: &mut Engine, written: &mut Outputs, report: &T, files: &[PathBuf], picture: bool) -> Value {
    written.added_pair(engine, kelvin_engine::parts::LIBRARY_NICKNAME, files);
    let report = serde_json::to_value(report).expect("a part report serializes");
    let id = |key: &str| report.get(key).and_then(Value::as_str);
    if picture && !written.asked_to_show && let Some((symbol, footprint)) = id("symbol_id").zip(id("footprint_id")) {
        written.picture = sheet(&engine.design().dir, symbol, footprint);
    }
    report
}

pub(crate) fn import(engine: &mut Engine, written: &mut Outputs, args: ImportArgs) -> Result<Value, Failure> {
    const OP: &str = "kelvin.parts.import";
    let library = library(engine, OP)?;
    let number = PartNumber::parse(&args.number).map_err(|error| refused(OP, error))?;
    library.check_tables().map_err(|error| refused(OP, error))?;
    let prepared = prepare_import(&Fetcher::for_user(), &number).map_err(|error| refused(OP, error))?;
    let planned = plan_import(&library, prepared, ImportOptions { replace: args.replace }).map_err(|error| refused(OP, error))?;
    confined(engine, OP, &planned.writes)?;
    for write in &planned.writes {
        written.provisional(OP, &write.path)?;
    }
    let files = write_all(&planned.writes).map_err(|error| refused(OP, error))?;
    let mut report = planned.report;
    report.written = files.clone();
    Ok(added(engine, written, &report, &files, true))
}

pub(crate) fn import_zip(engine: &mut Engine, reach: &Reach, written: &mut Outputs, permissions: &Permissions, args: ZipArgs) -> Result<Value, Failure> {
    const OP: &str = "kelvin.parts.importZip";
    let library = library(engine, OP)?;
    let archive = read_archive(&resolve(OP, &args.file, engine, reach, permissions)?).map_err(|error| refused(OP, error))?;
    let pick = Pick { part: args.part, footprint: args.footprint, name: args.name, replace: args.replace };
    let planned = plan_archive(&library, &archive, &pick).map_err(|error| refused(OP, error))?;
    confined(engine, OP, &planned.writes)?;
    if reach.dry {
        return Ok(serde_json::to_value(planned.report).expect("a part report serializes"));
    }
    for write in &planned.writes {
        written.provisional(OP, &write.path)?;
    }
    let files = write_all(&planned.writes).map_err(|error| refused(OP, error))?;
    let mut report = planned.report;
    report.written = files.clone();
    Ok(added(engine, written, &report, &files, true))
}

pub(crate) fn create_loose(engine: &mut Engine, folder: Option<&Path>, reach: &Reach, written: &mut Outputs, args: CreateArgs) -> Result<Value, Failure> {
    const OP: &str = "kelvin.lib.create";
    let folder = crate::policy::boundary(folder.unwrap_or(Path::new("")))
        .ok_or_else(|| Failure::new("no design", OP, "no design is open and this session was not started in a project folder", "pass path, the folder for the library files"))?;
    if args.spec.get("library").is_none() {
        return Err(Failure::new("no design", OP, "without a project the part needs a library name", "give library and register:true; the files are <library>.kicad_sym and <library>.pretty in this folder"));
    }
    named::create(engine, reach, written, &args, Some(&folder))
}

pub(crate) fn create(engine: &mut Engine, reach: &Reach, written: &mut Outputs, args: CreateArgs) -> Result<Value, Failure> {
    const OP: &str = "kelvin.parts.create";
    if args.spec.get("library").is_some() {
        return named::create(engine, reach, written, &args, None);
    }
    let library = library(engine, OP)?;
    let spec = parse_spec(&args.spec.to_string()).map_err(|error| refused(OP, error))?;
    let planned = plan_part(&library, &spec, args.replace).map_err(|error| refused(OP, error))?;
    confined(engine, OP, &planned.writes)?;
    if args.checked && !planned.report.verification.clean() {
        let check = &planned.report.verification;
        return Err(Failure::new("the generated part failed verification", OP, serde_json::to_string(check).expect("a check serializes"), "correct the listed pins, pads or geometry before registering the part"));
    }
    let picture = args.picture.unwrap_or(reach.dry || !args.checked);
    if (picture && reach.dry) || args.checked {
        if let Some(png) = planned_sheet(&library, &planned.writes, &planned.report.symbol_id, &planned.report.footprint_id) {
            if picture {
                written.picture = Some(png);
                written.asked_to_show = true;
            }
        } else if args.checked {
            return Err(Failure::new("no preview could be drawn", OP, "the planned symbol or footprint could not be rendered", "check the part dimensions and pin numbers before retrying"));
        }
    }
    if reach.dry {
        let mut report = planned.report;
        report.notes.push(unseen_in_preview(&report.symbol_id));
        return Ok(serde_json::to_value(report).expect("a part report serializes"));
    }
    for write in &planned.writes {
        written.provisional(OP, &write.path)?;
    }
    let mut report = planned.report;
    report.written = write_all(&planned.writes).map_err(|error| refused(OP, error))?;
    let mut shown = added(engine, written, &report, &report.written, picture);
    if args.brief && let Ok(project) = outputs::project_dir(engine, OP) {
        relative(&mut shown, &project);
    }
    Ok(shown)
}

fn unseen_in_preview(id: &str) -> String {
    format!("preview writes nothing, so {id} is not in the libraries for kelvin.build or kelvin.lib later in this script; run the library call without preview first, then build")
}

fn relative(report: &mut Value, project: &Path) {
    let Some(Value::Array(files)) = report.get_mut("written") else { return };
    for file in files {
        if let Some(inside) = file.as_str().and_then(|text| Path::new(text).strip_prefix(project).ok()) {
            *file = Value::from(inside.to_string_lossy().replace('\\', "/"));
        }
    }
}

fn pane(preview: Preview, size: (u32, u32)) -> Option<Image> {
    Some(Image { size, rgba: try_render_rgba(&preview.scene, &preview.camera, size).ok()? })
}

fn item(id: &str) -> Option<&str> {
    id.split_once(':').map(|(_, name)| name)
}

pub(crate) fn sheet(project: &Path, symbol_id: &str, footprint_id: &str) -> Option<Vec<u8>> {
    let library = PartLibrary::open(project).ok()?;
    let footprint = library.footprint(item(footprint_id)?)?;
    drawn(library.symbols().ok()?, footprint, symbol_id, footprint_id)
}

fn planned_sheet(library: &PartLibrary, writes: &[FileWrite], symbol_id: &str, footprint_id: &str) -> Option<Vec<u8>> {
    let text = |path: PathBuf| writes.iter().find(|write| write.path == path).and_then(|write| std::str::from_utf8(&write.bytes).ok());
    let symbols = parse_symbol_lib(text(library.symbol_file())?).ok()?;
    let footprint = parse_footprint(text(library.footprint_dir().join(format!("{}.kicad_mod", item(footprint_id)?)))?).ok()?;
    drawn(symbols, footprint, symbol_id, footprint_id)
}

fn drawn(symbols: SymbolLib, footprint: Footprint, symbol_id: &str, footprint_id: &str) -> Option<Vec<u8>> {
    let (symbol_name, footprint_name) = (item(symbol_id)?, item(footprint_id)?);
    let symbol = symbols.symbols.into_iter().find(|symbol| symbol.name == symbol_name)?;
    paired(&symbol, footprint, symbol_name, footprint_name)
}

pub(crate) fn editor_sheet(engine: &Engine, outputs: &mut Outputs, ids: [String; 2]) -> Value {
    let draw = || {
        let (lib, symbol_name) = ids[0].split_once(':')?;
        let (pretty, footprint_name) = ids[1].split_once(':')?;
        let symbol = engine.design().editor_symbol(lib, symbol_name)??;
        let footprint = engine.design().editor_footprint(pretty, footprint_name)??;
        paired(&symbol, footprint.clone(), symbol_name, footprint_name)
    };
    if outputs.asked_to_show {
        return Value::from("another picture was requested");
    }
    let Some(png) = draw() else { return Value::from("preview unavailable, render the returned IDs separately") };
    outputs.picture = Some(png);
    outputs.asked_to_show = true;
    Value::from("symbol unit 1 and footprint")
}

fn paired(symbol: &kelvin_engine::sch::lib_symbol::LibSymbol, mut footprint: Footprint, symbol_name: &str, footprint_name: &str) -> Option<Vec<u8>> {
    footprint.fields.iter_mut().for_each(|field| field.text.base.visible = false);
    footprint.drawings.retain(|drawing| !matches!(drawing, Drawing::Text(_)));
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let size = if footprint.pads.len() <= 8 { (380, 300) } else { (720, 560) };
        let left = pane(symbol_preview(symbol, 1, 1, size, |_| {})?, size)?;
        let right = pane(footprint_preview(&footprint, Palette::Kelvin, size)?, size)?;
        let title = format!("{symbol_name}: symbol and footprint {footprint_name}");
        picture::beside(&title, &left, &right).ok()
    }))
    .ok()
    .flatten()
}

mod named;
#[cfg(test)]
mod named_tests;
#[cfg(test)]
mod tests;
