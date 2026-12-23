// Port of KiCad 10.0.8 pcbnew/tools/board_editor_control.cpp (ExportIDF, ExportHyperlynx, ExportVRML, ExportSpecctraDSN): the file dialog of File > Export and its output file, as the output field of the argument form of the export's query.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use kelvin_engine::atomic_file;
use kelvin_engine::core::args::schema;
use kelvin_engine::core::{Call, Engine, find_query};
use rune::{El, FileDialogOptions, Key, TextEdit, Tx, col, edit_access, row, text, text_input};
use serde_json::{Map, Value};

use super::super::State;
use super::super::path_field::{PathKind, path_field};
use super::super::job_run;
use super::super::keymap::Action;
use super::form::{Export, ExportSpec, Field, Form, Input, JobSpec, Outcome, Pick, Runner, Running, Task, Then, Written};
use crate::theme::{Colors, text as ty};
use crate::shell::feedback::Kind;

const OUTPUT_KEY: &str = "arg-output";
const OUTPUT_STACK: usize = 8 << 20;

fn files_of(spec: &ExportSpec, first: &Path) -> Vec<PathBuf> {
    spec.files.iter().map(|(extension, _)| first.with_extension(extension)).collect()
}

fn near_end(target: &Path) -> String {
    let parts: Vec<String> = target.components().filter_map(|part| if let std::path::Component::Normal(name) = part { Some(name.to_string_lossy().into_owned()) } else { None }).collect();
    let keep = parts.len().saturating_sub(2);
    if keep == 0 {
        return target.display().to_string();
    }
    let separator = std::path::MAIN_SEPARATOR_STR;
    format!("…{separator}{}", parts[keep..].join(separator))
}

fn names(paths: &[PathBuf]) -> String {
    let names: Vec<String> = paths.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).collect();
    match names.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

impl Form {
    pub fn of_export(s: &State, spec: &'static ExportSpec) -> Option<Form> {
        let engine = s.engine.as_ref()?;
        let (name, title, args, output, notice) = match spec.job {
            Some(job) => (job.name, job.title, job.args, (job.default_output)(engine)?, (job.notice)(engine)),
            None => {
                let query = find_query(spec.query)?;
                let (board, _) = engine.design().board.as_ref()?;
                (query.name, query.title, query.args, board.with_extension(spec.files.first()?.0).to_string_lossy().into_owned(), None)
            }
        };
        let properties = schema(args)["properties"].clone();
        let options = spec.job.map(|job| (job.options)(engine)).unwrap_or_default();
        let fields: Vec<Field> = args
            .iter()
            .filter(|def| def.name != "path")
            .map(|def| {
                let mut field = Field::new(def, properties[def.name].clone());
                if let Some((_, label)) = spec.labels.iter().find(|(name, _)| *name == def.name) {
                    field.label = s.tr(label).to_owned();
                }
                if let Some((_, labels)) = spec.choices.iter().find(|(name, _)| *name == def.name) {
                    field.choice_labels = labels.iter().map(|label| s.tr(label).to_owned()).collect();
                }
                field
            })
            .filter_map(|mut field| match options.iter().find(|option| option.arg == field.def.name) {
                Some(option) if option.values.is_empty() => None,
                Some(option) => {
                    match &option.ticked {
                        Some(ticked) => {
                            let picks = option
                                .values
                                .iter()
                                .map(|value| {
                                    let layer = kelvin_engine::pcb::layer::PcbLayerId::name_to_layer(value).map(|layer| super::super::LayerId(layer.0 as u8));
                                    let label = layer.and_then(|id| s.doc.layers.iter().find(|row| row.id == id)).map_or_else(|| value.clone(), |row| row.name.clone());
                                    Pick { value: value.clone(), label, color: layer.map(|id| s.layer_color(id)) }
                                })
                                .collect();
                            let ticked = if name == "pcb.plot" && field.def.name == "layers" {
                                option.values.iter().map(|value| super::form_many::is_fab_layer(value)).collect()
                            } else {
                                ticked.clone()
                            };
                            field.set_many(picks, ticked);
                            field.movable = spec.job.and_then(|job| job.extras).is_some_and(|extras| extras.movable.contains(&field.def.name));
                            field.layer_commands = field.def.name == "layers" && matches!(name, "pcb.plot" | "pcb.print");
                            if let Some(order) = s.palette.list_orders.get(field.def.name).filter(|_| field.movable) {
                                super::form_many::arrange(&mut field, order);
                            }
                        }
                        None => field.set_choices(&option.values, option.chosen),
                    }
                    field.follows = option.follows.clone();
                    Some(field)
                }
                None => Some(field),
            })
            .collect();
        let mut form = Form {
            name,
            title,
            description: spec.about,
            fields,
            units: s.doc.cursor.units,
            outcome: Outcome::Ready(String::new()),
            subject: String::new(),
            effect: true,
            dialog: None,
            ids: Vec::new(),
            document: None,
            page: super::form::sheet_of(s).1,
            messages: Vec::new(),
            summary: None,
            pool: Vec::new(),
            filter: 0,
            changed: None,
            import: None,
            table: None,
            alternates: None,
            creating: None,
            cursor: None,
            rows: Vec::new(),
            zone_names: Default::default(),
            picker: None,
            details: None,
            targets: Vec::new(),
            checker: None,
            own_steps: Vec::new(),
            applying: false,
            help: None,
            export: Some(Box::new(Export { spec, path: TextEdit::new(&output), replace: false, notice, log: None, suffix: None, running: None })),
        };
        for (name, value) in spec.initial {
            if !form.fill(name, value) {
                form.choose(name, value);
                if let Ok(on) = value.parse::<bool>() {
                    form.toggle(name, on);
                }
            }
        }
        check(&mut form, engine);
        Some(form)
    }

    fn query_args(&self, first: &Path) -> Value {
        let mut args: Map<String, Value> = self.fields.iter().filter_map(|f| Some((f.def.name.to_owned(), f.value(self.units)?))).collect();
        if find_query(self.name).is_some_and(|query| query.args.iter().any(|def| def.name == "path")) {
            args.insert("path".into(), Value::String(first.to_string_lossy().into_owned()));
        }
        if let Some(page) = &self.page {
            args.insert("current_page".into(), Value::String(page.clone()));
        }
        Value::Object(args)
    }
}

pub(super) fn format_select(form: &Form, index: usize, kit: &rune_kit::Kit, layer: &mut Vec<El>) -> Option<El> {
    let field = &form.fields[index];
    let name = field.def.name;
    if !matches!(name, "format" | "units" | "compression" | "map_format" | "zero_format" | "version") {
        return None;
    }
    let Input::Choice(chosen) = field.input else { return None };
    let labels: Vec<String> = field.choices().iter().enumerate().map(|(at, value)| super::form_names::choice(field, at, value)).collect();
    let select = rune_kit::Select::new(format!("arg-{name}"), &labels)
        .label(field.label.clone())
        .appearance(rune_kit::SelectAppearance::Field)
        .width(super::WIDTH / 2.0)
        .current(chosen.and_then(|at| labels.get(at)).map(String::as_str))
        .open(form.picker == Some(index))
        .on_toggle(move |s: &mut State| {
            if let Some(form) = s.palette.form.as_mut() {
                form.picker = (form.picker != Some(index)).then_some(index);
            }
        })
        .on_close(|s: &mut State| {
            if let Some(form) = s.palette.form.as_mut() {
                form.picker = None;
            }
        })
        .on_choose(move |s: &mut State, choice, _| {
            let Some(form) = s.palette.form.as_mut() else { return };
            let Some(at) = labels.iter().position(|label| label == choice) else { return };
            form.fields[index].input = Input::Choice(Some(at));
            form.picker = None;
            super::form::changed(s, name);
        })
        .build(kit, layer);
    Some(select)
}

fn output_units(form: &Form, values: &Value) -> Option<&'static str> {
    let gerber = values.get("format").and_then(Value::as_str) == Some("gerber");
    match form.name {
        "pcb.export_gencad" => Some("in"),
        "pcb.export_3d" => match form.export.as_ref()?.suffix? {
            "glb" => Some("m"),
            "step" | "stpz" | "brep" | "xao" | "stl" | "ply" => Some("mm"),
            _ => None,
        },
        "pcb.position" | "pcb.drill" if gerber => Some("mm"),
        "pcb.position" | "pcb.drill" | "pcb.export_ipc2581" | "pcb.export_odb" | "board.export_idf" | "board.export_vrml" => match values.get("units")?.as_str()? {
            "thou" => Some("mils"),
            "tenths" => Some("0.1 in"),
            "mm" => Some("mm"),
            "m" => Some("m"),
            "in" => Some("in"),
            _ => None,
        },
        _ => None,
    }
}

fn format_label(form: &Form) -> Option<String> {
    form.values().get("format").and_then(Value::as_str).map(str::to_owned)
}

fn listing(job: &JobSpec, engine: &Engine, values: &Value) -> String {
    let files = (job.preview)(engine, values);
    match files.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [first, second, third, rest @ ..] if rest.len() > 1 => format!("{first}, {second}, {third} and {} more files", rest.len()),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

fn follow_choices(form: &mut Form) {
    let hints: Vec<(&'static str, Option<String>)> = form
        .fields
        .iter()
        .filter(|field| !field.follows.is_empty())
        .flat_map(|field| {
            let chosen = match field.input {
                Input::Choice(chosen) => chosen,
                _ => None,
            };
            field.follows.iter().map(move |(name, texts)| (*name, chosen.and_then(|at| texts.get(at).cloned())))
        })
        .collect();
    for (name, hint) in hints {
        if let Some(field) = form.fields.iter_mut().find(|field| field.def.name == name) {
            field.hint = hint;
        }
    }
}

fn follow_suffix(form: &mut Form, values: &Value) {
    let Some(job) = form.export.as_ref().and_then(|export| export.spec.job) else { return };
    let Some(suffix) = (job.suffix)(values) else { return };
    let Some(export) = form.export.as_mut() else { return };
    if export.suffix.replace(suffix) == Some(suffix) {
        return;
    }
    let path = export.path.text.trim();
    if !path.is_empty() {
        export.path = TextEdit::new(&Path::new(path).with_extension(suffix).to_string_lossy().into_owned());
        export.replace = false;
    }
}

fn replacement_words(engine: &Engine, export: &Export, values: &Value, target: &Path) -> Option<String> {
    let spec = export.spec;
    if spec.job.is_some_and(|job| job.opens) {
        return None;
    }
    let existing: Vec<PathBuf> = known_files(engine, spec, values, target)?.into_iter().filter(|file| file.is_file()).collect();
    let confirms = spec.job.and_then(|job| job.asks_before_replacing).is_some_and(|flag| values[flag].as_bool() != Some(true) && !export.replace);
    Some(match existing.as_slice() {
        [] => "Nothing is overwritten.".to_owned(),
        [_] if confirms => format!("{} exists: you confirm before it is replaced.", names(&existing)),
        [_] => format!("Replaces {}.", names(&existing)),
        many => format!("Replaces {} existing files.", many.len()),
    })
}

fn source_words(engine: &Engine, spec: &ExportSpec, values: &Value) -> Option<String> {
    let job = spec.job?;
    let name_of = |path: &Path| path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let board = || engine.design().board.as_ref().map(|(path, _)| name_of(path));
    match job.name {
        "pcb.plot" | "pcb.print" | "pcb.drill" | "pcb.position" => Some(if (job.notice)(engine).is_some() { format!("From {}, without its unsaved edits.", board()?) } else { format!("From {}, as saved.", board()?) }),
        "pcb.export_3d" if super::super::export_studio::Studio::chosen(values).is_some() => Some(format!("From {} as it is open now.", board()?)),
        "sch.plot" | "sch.print" => Some(format!("From {} as it is open now.", name_of(&super::super::plot::root_file(engine)?))),
        _ => None,
    }
}

pub fn check(form: &mut Form, engine: &Engine) {
    follow_choices(form);
    for field in &mut form.fields {
        field.error = None;
    }
    let values = Value::Object(form.values());
    follow_suffix(form, &values);
    let Some(export) = form.export.as_ref() else { return };
    let mut missing = form.missing();
    if export.path.text.trim().is_empty() {
        missing.push(export.spec.job.map_or("Output file", |job| job.output).to_owned());
    }
    form.outcome = if missing.is_empty() {
        let target = Path::new(export.path.text.trim());
        let preview = export.spec.job.map(|job| listing(job, engine, &values)).unwrap_or_default();
        let words = match export.spec.job {
            Some(job) if job.name == "sch.netlist" && values.get("format").and_then(Value::as_str) == Some("plugin") => "The plugin chooses the output extension.".to_owned(),
            Some(job) if matches!(job.name, "pcb.position" | "pcb.drill") && !preview.is_empty() => format!("Writes {preview} into {}.", near_end(target)),
            Some(job) if job.name == "sch.netlist" && !preview.is_empty() => format!("Writes {preview}."),
            Some(_) if !preview.is_empty() => format!("Writes into {}: {preview}.", near_end(target)),
            Some(job) if job.opens => format!("Imports {} and reloads the project.", target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
            Some(job) if job.file => format!("Writes {}.", near_end(target)),
            Some(_) => format!("Writes into {}.", near_end(target)),
            None => format!("Writes {}.", names(&files_of(export.spec, target))),
        };
        let words = match output_units(form, &values) {
            Some(units) => format!("{} ({units}).", words.trim_end_matches('.')),
            None => words,
        };
        let before_writing = [replacement_words(engine, export, &values, target), super::super::print_board::destination(&values, export.spec.job), source_words(engine, export.spec, &values)];
        Outcome::Ready(before_writing.into_iter().flatten().fold(words, |all, part| format!("{all} {part}")))
    } else {
        Outcome::Missing(missing)
    };
}

pub(in crate::shell) fn remembered(s: &State) -> Option<Call> {
    let form = s.palette.form.as_ref()?;
    let export = form.export.as_ref()?;
    let extras = export.spec.job?.extras?;
    (extras.remember)(s.engine.as_ref()?, &Value::Object(form.values()), Path::new(export.path.text.trim()))
}

pub fn run(s: &mut State) {
    run_form(s, false);
}

fn run_form(s: &mut State, guarded: bool) {
    if s.palette.form.as_ref().and_then(|form| form.export.as_ref()).is_some_and(|export| export.log.is_some()) {
        super::form::close(s);
        return;
    }
    if s.palette.form.as_ref().is_some_and(|form| is_running(&s.palette.exports, form)) {
        return;
    }
    if s.palette.form.as_ref().and_then(|form| form.export.as_ref()).and_then(|export| export.spec.job).is_some_and(|job| job.name == "sch.netlist") {
        s.netlist_remember_edits();
    }
    s.remember_printer();
    if let Some(call) = remembered(s)
        && let Err(message) = s.engine_apply(call)
    {
        if let Some(form) = s.palette.form.as_mut() {
            form.outcome = Outcome::Failed(plain(&message));
        }
        return;
    }
    let (Some(form), Some(engine)) = (s.palette.form.as_mut(), s.engine.as_ref()) else { return };
    check(form, engine);
    if !matches!(form.outcome, Outcome::Ready(_)) {
        return;
    }
    if crate::shell::import_board::wants_layer_dialog(s) {
        return;
    }
    let reloads = s.palette.form.as_ref().and_then(|form| form.export.as_ref()).and_then(|export| export.spec.job).is_some_and(|job| job.opens);
    if reloads && !guarded {
        s.before_leaving_the_project(|s| run_form(s, true));
        return;
    }
    let (Some(form), Some(engine)) = (s.palette.form.as_mut(), s.engine.as_ref()) else { return };
    let Some(export) = form.export.as_ref() else { return };
    let (spec, replace) = (export.spec, export.replace);
    let first = PathBuf::from(export.path.text.trim());
    let mut args = form.query_args(&first);
    if let (Value::Object(map), Some(_)) = (&mut args, spec.job) {
        map.insert("selection".into(), s.selected.iter().map(|id| Value::String(id.to_string())).collect());
    }
    if spec.job.is_some_and(|job| job.name == "project.import_board") {
        crate::shell::import_board::add_layer_mapping(&mut s.palette.import_layers, &first, &mut args, s.ui.pcbnew.import_keep_kicad_layer_names);
    }
    let mut opens = None;
    if let (Some(job), Value::Object(map)) = (spec.job, &mut args)
        && let Some(overwrite) = job.asks_before_replacing
        && !map.get(overwrite).and_then(Value::as_bool).unwrap_or(false)
    {
        if replace {
            map.insert(overwrite.into(), Value::Bool(true));
        } else if first.exists() {
            if let Some(export) = form.export.as_mut() {
                export.replace = true;
            }
            form.outcome = Outcome::Failed(format!("File '{}' already exists. Do you want to overwrite this file? Press Enter again to replace it.", first.display()));
            return;
        }
    }
    let claimed = claimed(engine, spec, &args, &first);
    if let Some(refusal) = busy(&s.palette.exports, &claimed) {
        form.outcome = Outcome::Failed(refusal);
        return;
    }
    let written = match spec.job {
        Some(job) => match job.run {
            Runner::Now(run) => run(engine, &args, &first),
            Runner::Worker(prepare) => match prepare(engine, &args, &first) {
                Err(message) => Err(message),
                Ok(task) if threaded(s) => {
                    let id = beside(s, job.title, first, !job.report.is_empty(), claimed, task, job_run::wants_notice(job.name, args["format"].as_str()), None);
                    attach(s, id);
                    return;
                }
                Ok(task) => task(),
            },
        }
        .map(|(files, notes)| {
            if job.opens {
                opens = files.first().map(PathBuf::from);
            }
            let wrote = if job.opens { format!("Imported into {} and reloaded it.", count(&files)) } else { wrote_into(&files, &first) };
            (wrote, notes)
        }),
        None => {
            let paths = files_of(spec, &first);
            let board_directory = engine.design().board.as_ref().and_then(|(board, _)| board.parent().map(Path::to_path_buf));
            if !replace
                && let Some(existing) = paths.iter().find(|p| p.exists() && p.parent().map(Path::to_path_buf) != board_directory)
            {
                if let Some(export) = form.export.as_mut() {
                    export.replace = true;
                }
                let name = existing.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                form.outcome = Outcome::Failed(format!("{name} exists outside the project. Press Enter again to replace it."));
                return;
            }
            let (title, target) = (form.title, paths[0].clone());
            let task = query_task(engine, spec, args, paths);
            if threaded(s) {
                let id = beside(s, title, target, false, claimed, task, false, None);
                attach(s, id);
                return;
            }
            task().map(|(files, notes)| (wrote_into(&files, &target), notes))
        }
    };
    conclude(s, written, opens);
}

fn known_files(engine: &Engine, spec: &ExportSpec, args: &Value, first: &Path) -> Option<Vec<PathBuf>> {
    let files = match spec.job {
        None => {
            let mut files = files_of(spec, first);
            if let Some(models) = args["models_dir"].as_str().filter(|models| !models.is_empty() && args["copy_models"].as_bool() != Some(false)) {
                files.push(first.parent().unwrap_or(Path::new("")).join(models));
            }
            files
        }
        Some(job) if job.file => vec![first.to_path_buf()],
        Some(job) => {
            let sheet_pdf = matches!(job.name, "sch.plot" | "sch.print") && args["format"].as_str().is_none_or(|format| format == "pdf");
            let names: Vec<String> = match engine.design().schematic.as_ref() {
                Some(_) if sheet_pdf => engine.design().file(kelvin_engine::core::DocId::Screen(0)).with_extension("pdf").file_name().map(|name| name.to_string_lossy().into_owned()).into_iter().collect(),
                _ => (job.preview)(engine, args),
            };
            if names.is_empty() {
                return None;
            }
            names.iter().map(|name| first.join(name)).collect()
        }
    };
    Some(in_the_project(engine, files))
}

fn claimed(engine: &Engine, spec: &ExportSpec, args: &Value, first: &Path) -> Vec<PathBuf> {
    known_files(engine, spec, args, first).unwrap_or_else(|| in_the_project(engine, vec![first.join(spec.job.map_or("", |job| job.name))]))
}

pub(crate) fn in_the_project(engine: &Engine, files: Vec<PathBuf>) -> Vec<PathBuf> {
    files.into_iter().map(|file| engine.design().dir.join(file)).collect()
}

pub(crate) fn busy(exports: &[Running], files: &[PathBuf]) -> Option<String> {
    let same = |a: &Path, b: &Path| a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase();
    let running = exports.iter().find(|running| running.files.iter().any(|held| files.iter().any(|file| same(held, file))))?;
    Some(format!("{} is still writing {}. Wait until it is done, or type another output.", running.title, running.target.display()))
}

fn query_task(engine: &Engine, spec: &'static ExportSpec, args: Value, paths: Vec<PathBuf>) -> Task {
    let board = engine.board_aside();
    Box::new(move || {
        let out = board.query(spec.query, &args).map_err(|error| error.to_string())?;
        for ((_, field), path) in spec.files.iter().zip(&paths) {
            atomic_file::write(path, out[*field].as_str().unwrap_or_default().as_bytes()).map_err(|error| format!("Failed to create file '{}': {}. Type another output file.", path.display(), plain(&error.to_string()).trim_end_matches('.')))?;
        }
        let notes: Vec<String> = out["errors"].as_array().into_iter().chain(out["messages"].as_array()).flatten().filter_map(|e| e.as_str().map(str::to_owned)).collect();
        Ok((paths.iter().map(|path| path.to_string_lossy().into_owned()).collect(), notes))
    })
}

pub(crate) fn beside(s: &mut State, title: &'static str, target: PathBuf, has_report: bool, files: Vec<PathBuf>, task: Task, drc_notice: bool, then: Option<Then>) -> u64 {
    let (send, done) = channel();
    let waker = s.waker.clone();
    std::thread::Builder::new()
        .name("kelvin-output".into())
        .stack_size(OUTPUT_STACK)
        .spawn(move || {
            let _ = send.send(task());
            if let Some(waker) = waker {
                waker();
            }
        })
        .expect("the output thread starts");
    track(s, title, target, has_report, files, done, drc_notice, then)
}

pub(crate) fn off_the_frame<T: Send + 'static>(s: &mut State, title: &'static str, file: PathBuf, work: impl FnOnce() -> T + Send + 'static, then: impl FnOnce(&mut State, T) + 'static) -> Result<(), String> {
    let claimed = vec![file.clone()];
    if let Some(refusal) = busy(&s.palette.exports, &claimed) {
        return Err(refusal);
    }
    if !threaded(s) {
        let done = work();
        then(s, done);
        return Ok(());
    }
    let (send, result) = channel();
    let task: Task = Box::new(move || {
        let _ = send.send(work());
        Ok(Written::default())
    });
    let taken: Then = Box::new(move |s, ended| match result.try_recv() {
        Ok(done) => then(s, done),
        Err(_) => s.say(Kind::Refusal { near: None }, title, ended.err().unwrap_or_else(|| "The job stopped.".to_owned())),
    });
    beside(s, title, file, false, claimed, task, false, Some(taken));
    Ok(())
}

fn threaded(s: &State) -> bool {
    s.waker.is_some() && !rune::is_headless()
}

fn track(s: &mut State, title: &'static str, target: PathBuf, has_report: bool, files: Vec<PathBuf>, done: Receiver<Result<Written, String>>, drc_notice: bool, then: Option<Then>) -> u64 {
    s.palette.exports_started += 1;
    let id = s.palette.exports_started;
    let job = s.background_jobs.create(title);
    job.report(&format!("{title}: {}", target.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()));
    s.palette.exports.push(Running { id, title, target, has_report, drc_notice, done, files, then, job });
    id
}

fn attach(s: &mut State, id: u64) {
    let Some(form) = s.palette.form.as_mut() else { return };
    let Some(export) = form.export.as_mut() else { return };
    export.running = Some(id);
    let title = export.spec.job.map_or(form.title, |job| job.title);
    form.outcome = Outcome::Ready(format!("{title} is working. Closing this dialog does not stop the files that are written."));
}

pub fn is_running(exports: &[Running], form: &Form) -> bool {
    form.export.as_ref().and_then(|export| export.running).is_some_and(|id| exports.iter().any(|running| running.id == id))
}

pub fn follow(s: &mut State, done: Receiver<Result<Written, String>>) {
    let Some(form) = s.palette.form.as_ref() else { return };
    let Some(export) = form.export.as_ref() else { return };
    let job = export.spec.job;
    let title = job.map_or(form.title, |job| job.title);
    let target = PathBuf::from(export.path.text.trim());
    let drc_notice = job.is_some_and(|job| job_run::wants_notice(job.name, format_label(form).as_deref()));
    let id = track(s, title, target, job.is_some_and(|job| !job.report.is_empty()), Vec::new(), done, drc_notice, None);
    attach(s, id);
}

pub fn poll(s: &mut State) -> bool {
    let mut ended = Vec::new();
    let mut at = 0;
    while at < s.palette.exports.len() {
        match s.palette.exports[at].done.try_recv() {
            Ok(result) => ended.push((s.palette.exports.remove(at), result)),
            Err(TryRecvError::Empty) => at += 1,
            Err(TryRecvError::Disconnected) => ended.push((s.palette.exports.remove(at), Err("The job stopped.".to_owned()))),
        }
    }
    let any = !ended.is_empty();
    for (running, result) in ended {
        s.background_jobs.remove(&running.job);
        settle(s, running, result);
    }
    if any && s.palette.exports.is_empty() {
        crate::shell::leaving::after_the_exports(s);
    }
    any
}

fn settle(s: &mut State, running: Running, result: Result<Written, String>) {
    if let Some(then) = running.then {
        return then(s, result);
    }
    let written = result.map(|(files, notes)| (wrote_into(&files, &running.target), notes));
    match s.palette.form.as_mut().and_then(|form| form.export.as_mut()).filter(|export| export.running == Some(running.id)) {
        Some(export) => {
            export.running = None;
            conclude(s, written, None);
        }
        None => match written {
            Ok((wrote, notes)) => {
                let mut said = if notes.is_empty() {
                    wrote
                } else if running.has_report {
                    format!("{wrote} It reported {} messages.", notes.len())
                } else {
                    format!("{wrote} {}", notes.join(" "))
                };
                let notice = running.drc_notice.then(|| job_run::notice_for(s)).flatten();
                let run_drc = notice.as_ref().is_some_and(|notice| notice.run_drc);
                if let Some(notice) = notice {
                    said = format!("{said} {}", notice.sentence);
                }
                if run_drc {
                    s.say_with_action(running.title, said, ("Run DRC", Action::RunDrc));
                } else {
                    s.say(Kind::Info, running.title, said);
                }
            }
            Err(message) => s.say(Kind::Info, running.title, plain(&message)),
        },
    }
}

pub(crate) fn finish(s: &mut State) {
    for running in std::mem::take(&mut s.palette.exports) {
        let _ = running.done.recv();
        s.background_jobs.remove(&running.job);
    }
}

fn conclude(s: &mut State, written: Result<(String, Vec<String>), String>, opens: Option<PathBuf>) {
    let Some(form) = s.palette.form.as_mut() else { return };
    let Some(spec) = form.export.as_ref().map(|export| export.spec) else { return };
    let title = form.title;
    match written {
        Ok((wrote, notes)) => {
            let report = spec.job.is_some_and(|job| !job.report.is_empty());
            let notice = spec.job.filter(|job| job_run::wants_notice(job.name, format_label(form).as_deref())).and_then(|_| job_run::notice_for(s));
            let run_drc = notice.as_ref().is_some_and(|notice| notice.run_drc);
            let wrote = match &notice {
                Some(notice) => format!("{wrote} {}", notice.sentence),
                None => wrote,
            };
            let mut kept = if report && !notes.is_empty() { s.palette.form.take() } else { None };
            s.palette.form = None;
            s.ui.palette_open = false;
            if kept.is_none() {
                let detail = if report || notes.is_empty() { wrote.clone() } else { format!("{wrote} {}", notes.join(" ")) };
                if run_drc {
                    s.say_with_action(title, detail, ("Run DRC", Action::RunDrc));
                } else {
                    s.say(Kind::Info, title, detail);
                }
            }
            let report = move |s: &mut State| {
                if let Some(mut form) = kept.take() {
                    form.outcome = Outcome::Ready(wrote);
                    if let Some(export) = form.export.as_mut() {
                        export.log = Some(notes);
                    }
                    s.palette.form = Some(form);
                    s.ui.palette_open = true;
                }
            };
            let Some(project) = opens else { return report(s) };
            let imported_schematic = spec.job.is_some_and(|job| job.name == "project.import_schematic");
            if s.manager.project() == Some(project.as_path()) {
                let view = s.ui.view;
                s.switch_project(Some(project));
                s.keep_view = Some(view);
            } else {
                crate::project_manager::open_in_place(s, crate::project_manager::project_of(&project), false);
            }
            s.empty_drawing_sheet_pending = imported_schematic;
            report(s);
        }
        Err(message) => {
            form.outcome = Outcome::Failed(plain(&message));
            if let Some(choices) = crate::shell::import::project_choices(&message) {
                crate::shell::import::choose_project(s, choices);
            }
        }
    }
}

fn wrote_into(files: &[String], target: &Path) -> String {
    let beside: Vec<PathBuf> = files.iter().map(PathBuf::from).filter(|file| file != target).collect();
    match (beside.len() < files.len(), beside.is_empty()) {
        (true, true) => format!("Wrote {}.", target.display()),
        (true, false) => format!("Wrote {} and {}.", target.display(), names(&beside)),
        (false, _) => format!("Wrote {} into {}.", count(files), target.display()),
    }
}

fn count(files: &[String]) -> String {
    match files {
        [one] => Path::new(one).file_name().map_or_else(|| one.clone(), |n| n.to_string_lossy().into_owned()),
        many => format!("{} files", many.len()),
    }
}

fn plain(message: &str) -> String {
    let mut words = message.to_owned();
    while let Some(start) = words.find(" (os error ") {
        let Some(length) = words[start..].find(')') else { break };
        words.replace_range(start..=start + length, "");
    }
    words
}

fn export_path(s: &mut State) -> &mut TextEdit {
    match s.palette.form.as_mut().and_then(|form| form.export.as_mut()) {
        Some(export) => &mut export.path,
        None => &mut s.palette.spare,
    }
}

fn target_kind(form: &Form, export: &Export) -> PathKind {
    match export.spec.job {
        Some(job) if job.opens => PathKind::Open,
        Some(job) if !job.file => PathKind::Folder,
        Some(job) if job.name == "pcb.export_odb" && form.values().get("compression").is_some_and(|v| v == "none") => PathKind::Folder,
        _ => PathKind::Save,
    }
}

fn browse_output(s: &mut State, tx: &mut Tx) {
    let Some(form) = &s.palette.form else { return };
    let Some(export) = &form.export else { return };
    let kind = target_kind(form, export);
    let current = Path::new(export.path.text.trim());
    let directory = if current.is_dir() { Some(current) } else { current.parent().filter(|parent| parent.is_dir()) };
    let mut options = FileDialogOptions {
        title: export.spec.job.map_or("Select output file", |job| job.output).into(),
        directory: directory.map(Path::to_path_buf),
        ..FileDialogOptions::default()
    };
    if kind == PathKind::Save {
        options.file_name = current.file_name().map(|name| name.to_string_lossy().into_owned());
        if let Some(extension) = export.suffix.or_else(|| export.spec.files.first().map(|pair| pair.0)) {
            options = options.filter(form.title, &[extension]);
        }
    }
    let selected = |s: &mut State, result: rune::FileDialogResult, _: &mut Tx| {
        if let Ok(Some(path)) = result {
            if let Some(export) = s.palette.form.as_mut().and_then(|form| form.export.as_mut()) {
                export.path.replace_text(path.to_string_lossy().into_owned());
                export.replace = false;
            }
            super::form::check(s);
        }
    };
    match kind {
        PathKind::Open => tx.open_file(options, selected),
        PathKind::Folder => tx.open_folder(options, selected),
        PathKind::Save => tx.save_file(options, selected),
    }
}

pub fn output_field(form: &Form, c: &Colors) -> Option<El> {
    let export = form.export.as_ref()?;
    let (label, about) = match export.spec.job {
        Some(job) => (job.output, job.output_note.to_owned()),
        None => ("Output file", String::new()),
    };
    let input = text_input(&export.path, ty::BODY).color(c.ink)
        .key(OUTPUT_KEY)
        .label(label)
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .placeholder(export.spec.job.map_or("Path of the file to write", |job| job.placeholder), c.ink_muted)
        .caret(c.accent, c.accent_wash)
        .on_edit(edit_access(export_path))
        .on_input_change(|s: &mut State, _| {
            if let Some(form) = s.palette.form.as_mut() {
                if let Some(export) = form.export.as_mut() {
                    export.replace = false;
                }
            }
            super::form::check(s);
        })
        .on_input_key(|s: &mut State, ev, tx| match ev.key {
            Key::Enter => {
                tx.instant();
                super::form::enter(s);
                true
            }
            Key::Escape => {
                tx.instant();
                super::dismiss(s);
                true
            }
            _ => false,
        });
    let boxed = path_field(c, OUTPUT_KEY, input, &export.path, target_kind(form, export), export_path, browse_output);
    let also = export.spec.files.get(1..).unwrap_or_default();
    let note = if !about.is_empty() {
        about
    } else if also.is_empty() {
        String::new()
    } else {
        format!("Also writes {} beside it.", also.iter().map(|(extension, _)| format!(".{extension}")).collect::<Vec<_>>().join(" and "))
    };
    let head = row().gap(crate::theme::step::S1H).items_center().child(text(label).font(ty::LABEL_STRONG).color(c.ink));
    Some(
        col().key("field-output")
            .gap(crate::theme::step::S1H)
            .w_full()
            .child(head)
            .child(boxed)
            .children((!note.is_empty()).then(|| text(note).font(ty::LABEL).color(c.ink_muted).wrap()))
            .children(export.notice.as_ref().map(|notice| text(notice.clone()).font(ty::LABEL).color(c.warning).wrap())),
    )
}
