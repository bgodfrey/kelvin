use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kelvin_engine::core::Engine;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::model3d::cache::ModelCache;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{Error, Measurements, Request, SAVED, Saved, build, case_hits, install_tools, measure, tools_ready};
use crate::check::{Made, Work};
use crate::error::Failure;
use crate::host::{HostState, parse};
use crate::outputs::{Outputs, inside, target};
use crate::policy::{Level, Permission, Permissions};
use crate::testing::Scratch;

const FOLDER: &str = "case";
const DOWNLOAD: Duration = Duration::from_secs(70);

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Measure {
    #[serde(default)]
    refs: Option<Value>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Check {
    #[serde(default)]
    files: Option<Vec<String>>,
    #[serde(default, rename = "move")]
    shift: [f64; 3],
    #[serde(default)]
    turn: f64,
}

pub(super) struct Table {
    pub board: Arc<Board>,
    pub cache: ModelCache,
}

impl Table {
    pub fn of(engine: &Engine, op: &str) -> Result<Table, Failure> {
        let (path, board) = engine.design().board.as_ref().ok_or_else(|| Failure::new("no board", op, "the open design has no board file", "a case is measured from the placed board"))?;
        let cache = ModelCache::new(engine.project.as_ref(), path.parent().unwrap_or(Path::new("")));
        Ok(Table { board: board.clone(), cache })
    }

    pub fn measured(self) -> (Self, Measurements) {
        let mut cache = self.cache.with_installed_libraries().substituting_missing_wrl();
        cache.preload_footprints(&self.board);
        let measured = measure(&self.board, &mut cache);
        (Self { board:self.board, cache }, measured)
    }
}

fn saved(engine: &Engine) -> Option<Saved> {
    super::saved(&engine.design().dir)
}

fn own(name: &str) -> bool {
    Path::new(name).file_name().is_some_and(|only| only == name) && (name.ends_with(".step") || name.ends_with(".stl"))
}

fn steps(saved: &Saved) -> impl Iterator<Item = String> {
    saved.files.iter().filter(|name| own(name) && name.ends_with(".step")).map(|name| format!("{FOLDER}/{name}"))
}

pub(super) fn refused(op: &str, cause: impl Into<String>) -> Failure {
    Failure::new("the case cannot be made", op, cause, "change the request; kelvin.case.measure() gives sizes and positions")
}

fn failed(op: &str, error: Error) -> Failure {
    match error {
        Error::Measure(cause) => refused(op, cause),
        Error::Tool(cause) => Failure::new("the case tools stopped", op, cause, "read the message and call again"),
        Error::Io(cause) => Failure::new("the case tools stopped", op, cause.to_string(), "check disk space, then call again"),
    }
}

fn may_write(permissions: &Permissions, op: &str) -> Result<(), Failure> {
    match permissions.level() {
        Some(level) if permissions.task_output == Some(FOLDER) => level.require(Level::Project, op),
        _ => permissions.require(Permission::FilesWrite, op),
    }
}

fn overlaid(mut kept: Value, given: Map<String, Value>) -> Value {
    for (key, value) in given {
        match (kept[&key].as_object_mut(), value) {
            (Some(named), Value::Object(new)) if matches!(key.as_str(), "pieces" | "heights" | "colors" | "materials" | "process" | "place") => {
                for (name, value) in new {
                    if value.is_null() { named.remove(&name); } else { named.insert(name, value); }
                }
            }
            (_, Value::Null) => { kept.as_object_mut().map(|kept| kept.remove(&key)); }
            (_, value) => kept[key] = value,
        }
    }
    kept
}

fn asked(op: &str, args: Value, before: Option<&Saved>) -> Result<Request, Failure> {
    let Value::Object(mut args) = args else { return parse(op, args) };
    if args.remove("keep") != Some(Value::Bool(true)) {
        return parse(op, Value::Object(args));
    }
    let before = before.ok_or_else(|| refused(op, "keep needs a case that Kelvin built here before"))?;
    parse(op, overlaid(before.request.clone(), args))
}

fn fetch_tools(op: &str, allowed: bool, stop: &AtomicBool) -> Result<(), Failure> {
    if tools_ready() { return Ok(()); }
    if !allowed {
        return Err(Failure::new("the case tools are missing", op, "this caller may not download them", "press Download case tools in Kelvin's Case panel once"));
    }
    let (sender, done) = channel();
    std::thread::spawn(move || sender.send(install_tools()));
    let started = Instant::now();
    loop {
        match done.recv_timeout(Duration::from_millis(100)) {
            Ok(result) => return result.map_err(|error| failed(op, error)),
            Err(RecvTimeoutError::Disconnected) => return Err(failed(op, Error::Tool("The download ended early."))),
            Err(RecvTimeoutError::Timeout) if stop.load(Ordering::Relaxed) => return Err(failed(op, Error::Tool("Stopped."))),
            Err(RecvTimeoutError::Timeout) if started.elapsed() > DOWNLOAD => {
                return Err(Failure::new("the case tools are still downloading", op, "the first case needs about 250 MB once; the download goes on", "do something else, then make the same call again in a minute"));
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

pub(super) fn hits(op: &str, board: &Board, cache: &mut ModelCache, files: &[PathBuf], (shift, turn): ([f64; 3], f64), boxes: &[(String, [[f64; 3]; 2])]) -> Result<Vec<Value>, Failure> {
    let fits = case_hits(board, cache, files, shift, turn, boxes).map_err(|cause| refused(op, cause))?;
    Ok(fits.into_iter().map(|fit| {
        let bounds = fit.bounds.map(|corner| corner.map(super::measure::short));
        json!({ "file": fit.file, "box": bounds.concat(), "hits": fit.hits })
    }).collect())
}

fn measuring(engine: &Engine, permissions: &Permissions, args: Value) -> Result<Work, Failure> {
    const OP: &str = "kelvin.case.measure";
    permissions.require(Permission::BoardRead, OP)?;
    let args: Measure = parse("case_measure", args)?;
    let refs = args.refs.as_ref().map(crate::reads::wanted).transpose()?;
    let table = super::product::Input::of(engine, permissions, OP)?;
    let saved = saved(engine);
    Ok(Box::new(move |_| {
        super::start_early();
        kelvin_render::compile_studio_early();
        let scene = table.measured(OP)?;
        let measured = &scene.measured;
        let mut reply = measured.told(refs.as_deref());
        scene.describe(&mut reply);
        if let Some(saved) = saved {
            reply["saved"] = json!({ "request": saved.request, "changed": scene.changed(&saved) });
        }
        Ok(Made::said(reply))
    }))
}

fn building(engine: &Engine, state: &HostState, args: Value) -> Result<Work, Failure> {
    const OP: &str = "kelvin.case.build";
    let permissions = &state.permissions;
    permissions.require(Permission::BoardRead, OP)?;
    if !state.reach.dry { may_write(permissions, OP)?; }
    let before = saved(engine);
    let request = asked("case_build", args, before.as_ref())?;
    let table = super::product::Input::of(engine, permissions, OP)?;
    let folder = engine.design().dir.join(FOLDER);
    let allowed = permissions.level().is_some() || permissions.has(Permission::Network);
    Ok(Box::new(move |stop| {
        let mut scene = table.measured(OP)?;
        let plan = scene.plan(&request, OP)?;
        fetch_tools(OP, allowed, stop)?;
        let built = build(&plan, stop).map_err(|error| failed(OP, error))?;
        let known = before.as_ref().map_or(&[][..], |saved| saved.files.as_slice());
        for (name, _) in &built.files {
            if !known.contains(name) && folder.join(name).symlink_metadata().is_ok() {
                return Err(refused(OP, format!("case/{name} exists and is not from an earlier case build; name the piece differently")));
            }
        }
        let scratch = Scratch::empty().map_err(|error| failed(OP, error.into()))?;
        let mut models = Vec::new();
        for (name, data) in built.files.iter().filter(|(name, _)| name.ends_with(".step")) {
            let path = scratch.path().join(name);
            std::fs::write(&path, data).map_err(|error| failed(OP, error.into()))?;
            models.push(path);
        }
        std::fs::write(scratch.path().join(SAVED), "{}").map_err(|error| failed(OP, error.into()))?;
        let mut problems = built.report.problems.clone();
        for fit in scene.hits(OP, &models, [0.0; 3], 0.0, &request.heights)? {
            for part in fit["hits"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                problems.push(format!("{part} hits {}", fit["file"].as_str().unwrap_or_default().trim_end_matches(".step")));
            }
        }
        let measured = &scene.measured;
        let pieces: Map<String, Value> = built.report.pieces.iter().map(|(name, piece)| {
            let mut told = json!({ "box": piece.bounds, "grams": piece.grams });
            if let Some(copies) = piece.copies { told["copies"] = json!(copies); }
            if !request.bought.iter().flatten().any(|one| one == name) {
                let material = request.materials.get(name).copied().unwrap_or(super::Material::Plastic);
                told["make"] = json!(request.made_by(name).map_or_else(|| "not chosen: give process".to_owned(), |process| material.made(process)));
            }
            (name.clone(), told)
        }).collect();
        let mut reply = json!({ "pieces": pieces, "problems": problems });
        if !built.report.hooks.is_empty() { reply["hooks"] = json!(built.report.hooks); }
        if let Some(levels) = &built.report.levels {
            reply["outside"] = json!(plan.outside().map(super::measure::short));
            reply["join"] = json!(plan.shell.join);
            reply["levels"] = json!(levels);
            reply["openings"] = json!(plan.opened);
            let closed = measured.closed(&plan.opened);
            if !closed.is_empty() { reply["closed"] = json!(closed); }
        }
        let mut notes = built.report.notes.clone();
        if request.materials.values().any(|material| material.is_metal()) {
            notes.push("Metal conducts and blocks radio: keep pads and leads off it, and leave a plastic window over any antenna.".to_owned());
            if plan.shell.join == super::Join::Screws && plan.on() { notes.push("Tap the screw holes in a metal lid: they are drilled to size.".to_owned()); }
        }
        for (key, words) in [("screws", &built.report.screws), ("notes", &notes)] {
            if !words.is_empty() { reply[key] = json!(words); }
        }
        if !measured.missing_models.is_empty() { reply["no_model"] = measured.guessed(); }
        let mut saved = measured.saved(&request, &built);
        let assembly = scene.attach(&built, before.as_ref(), &mut saved, &mut reply, OP)?;
        let gone = known.iter().filter(|name| own(name) && !saved.files.contains(name)).cloned().collect();
        let mut files = built.files;
        files.push((SAVED.to_owned(), json!(saved).to_string().into_bytes()));
        Ok(Made { assembly, reply, files, gone })
    }))
}

fn checking(engine: &Engine, permissions: &Permissions, args: Value) -> Result<Work, Failure> {
    const OP: &str = "kelvin.case.check";
    permissions.require(Permission::BoardRead, OP)?;
    permissions.require(Permission::FilesRead, OP)?;
    let args: Check = parse("case_check", args)?;
    let saved = saved(engine);
    let own_case = args.files.is_none();
    let names = match (args.files, &saved) {
        (Some(files), _) => files,
        (None, Some(saved)) => steps(saved).collect(),
        (None, None) => return Err(refused(OP, "there is no case in this project; name STEP files inside the project folder")),
    };
    if names.is_empty() || !own_case && names.len() > 16 || names.iter().any(|name| !matches!(name.rsplit('.').next().map(str::to_lowercase).as_deref(), Some("step" | "stp"))) {
        return Err(refused(OP, "files takes 1 to 16 .step or .stp files"));
    }
    let files = names.iter().map(|name| inside(engine, OP, name)).collect::<Result<Vec<_>, _>>()?;
    let table = super::product::Input::of(engine, permissions, OP)?;
    Ok(Box::new(move |_| {
        let mut scene = table.measured(OP)?;
        let heights = saved.as_ref().filter(|_| own_case).and_then(|saved| serde_json::from_value(saved.request["heights"].clone()).ok()).unwrap_or_default();
        let mut reply = json!({ "files": scene.hits(OP, &files, args.shift, args.turn, &heights)? });
        let measured = &scene.measured;
        scene.describe(&mut reply);
        if let Some(saved) = saved.filter(|_| own_case) { reply["changed"] = json!(scene.changed(&saved)); }
        if !measured.missing_models.is_empty() { reply["no_model"] = measured.guessed(); }
        Ok(Made::said(reply))
    }))
}

pub(crate) fn begin(op: &str, engine: &Engine, state: &HostState, args: Value) -> Option<Result<Work, Failure>> {
    Some(match op {
        "case_measure" => measuring(engine, &state.permissions, args),
        "case_build" => state.gate(op).and_then(|()| building(engine, state, args)),
        "case_check" => checking(engine, &state.permissions, args),
        _ => return None,
    })
}

pub(crate) fn keep(engine: &Engine, dry: bool, outputs: &mut Outputs, made: Made) -> Result<Value, Failure> {
    const OP: &str = "kelvin.case.build";
    let Made { mut reply, files, gone, .. } = made;
    if files.is_empty() { return Ok(reply); }
    let names: Vec<String> = files.iter().map(|(name, _)| format!("{FOLDER}/{name}")).collect();
    if !dry {
        for (name, (_, data)) in names.iter().zip(&files) {
            let path = target(engine, OP, name, name.rsplit('.').next().unwrap_or_default())?;
            outputs.write(OP, &path, data)?;
        }
        for name in gone {
            let path = inside(engine, OP, &format!("{FOLDER}/{name}"))?;
            outputs.provisional(OP, &path)?;
            std::fs::remove_file(&path).or_else(|error| if error.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(failed(OP, error.into())) })?;
        }
    }
    reply[if dry { "would_write" } else { "files" }] = json!(names);
    Ok(reply)
}
