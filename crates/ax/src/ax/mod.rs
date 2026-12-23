mod clients;
mod diff;
#[cfg(test)]
mod help_tests;
mod install;
pub mod ipc_docs;
mod picture;
mod query;
mod reply;
mod search_names;
mod session_help;
pub mod shell;
mod surface;
mod xray;
#[cfg(test)]
pub(crate) mod tests;

use std::path::Path;

use kelvin_engine::ax::{self as facade, AxError, CheckArgs, Compared, DEFAULT_RADIUS_MM, Doc, DocArg, Fault, Hint, Query, Report, ReviewArgs, SaveArgs, mm, sch_mm, Need};
use kelvin_engine::vcs::{HistoryConfig, LocalHistory};
use kelvin_render::diff::StripOptions;
use kelvin_engine::core::{Author, CREATE_PROJECT_CALL, Call, CommandError, Engine, project_op};
use kelvin_engine::project::create::new_project_file;
use kelvin_engine::sch::items::base64_encode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub use clients::{Client, Link, Machine, Os, Seen, find_program, search_dirs, survey};
pub use install::{Preview, connect, disconnect, preview};
pub use picture::{Drawing, Framed, MarkDraw, MarkKind, Picture, RenderArgs, Views};
use picture::Look;
use reply::trimmed;
pub use reply::{Format, Out, Syntax, format_of, parse, syntax_of};
pub use session_help::session_search;
pub use surface::{SCRIPTED, TOOLS, ToolDef, attached_do_args, attached_open_args, constrain_do, constrain_open, constrain_render};

const DEFAULT_SEARCH_LIMIT: usize = 5;
const SEARCH_LIMIT_MOST: usize = 10;
const AROUND_LIMIT: usize = 10;
const DEFAULT_QUERY_LIMIT: usize = 50;

#[derive(Debug, Default)]
pub struct Reply {
    pub text: String,
    pub images: Vec<Vec<u8>>,
}

impl Reply {
    fn text(text: String) -> Reply {
        Reply { text, images: Vec::new() }
    }
}

pub type Job = Box<dyn FnOnce(&mut Views) -> Result<Reply, String> + Send>;

pub enum Started {
    Done(Result<Reply, String>),
    Away(Job),
}

pub fn call(engine: Option<&mut Engine>, views: &mut Views, docs: &[Doc], tool: &str, args: Value, syntax: Syntax) -> Result<Reply, String> {
    match start(engine, views, docs, tool, args, syntax) {
        Started::Done(reply) => reply,
        Started::Away(job) => job(views),
    }
}

pub fn start(engine: Option<&mut Engine>, views: &mut Views, docs: &[Doc], tool: &str, mut args: Value, syntax: Syntax) -> Started {
    let syntax = syntax_of(&mut args, syntax);
    let format = match format_of(&mut args) {
        Ok(format) => format,
        Err(error) => return Started::Done(Err(Out { format: Format::Toon, syntax }.error(&error))),
    };
    let out = Out { format, syntax };
    if tool == "check" && args.get("review") == Some(&Value::Bool(false)) {
        args.as_object_mut().map(|map| map.remove("review"));
    }
    let given = args.clone();
    let answer = match (tool, engine) {
        ("search", _) => search(docs, &mut views.search, args, out).map(Started::done),
        (_, None) => Err(no_design(syntax)),
        ("summary", Some(engine)) => summary(engine, args, out).map(Started::done),
        ("find", Some(engine)) => find(engine, args, out).map(Started::done),
        ("check", Some(engine)) if args.get("review").is_some() => review(engine, args, out).map(Started::done),
        ("review", Some(engine)) => review(engine, args, out).map(Started::done),
        ("check", Some(engine)) => check(engine, args, out),
        ("render", Some(engine)) => render(engine, views, args, out),
        ("edit", Some(engine)) => edit(engine, args, out).map(Started::done),
        ("query", Some(engine)) => query::query(engine, args, out).map(Started::done),
        ("save", Some(engine)) => save(engine, args, out).map(Started::done),
        ("undo", Some(engine)) => undo(engine, args, out).map(Started::done),
        _ => Err(AxError::new(Fault::NotFound, Some(tool), "no tool has this name", "tools/list names the tools")),
    };
    answer.unwrap_or_else(|error| Started::Done(Err(out.error(&with_choices(tool, &given, error)))))
}

const ARG_NAMES: [&str; 43] = [
    "of", "kind", "ref", "value", "net", "layer", "near", "radius", "box", "fields", "limit", "erc", "parts", "per_rule", "view", "focus", "violation", "sheet", "annotate", "size", "calls", "preview", "name", "args",
    "query", "detail", "prose", "redo", "review", "checks", "pin", "marks", "save", "overwrite", "show", "save_size", "changes", "from", "finding", "field", "text", "side", "layers",
];
const LISTED_CHOICES: usize = 4;

fn with_choices(tool: &str, given: &Value, mut error: AxError) -> AxError {
    let (Some(target), Some(def)) = (error.target.clone(), TOOLS.iter().find(|def| def.name == tool)) else { return error };
    for choice in error.choices.iter().take(LISTED_CHOICES) {
        let swapped = swapped(given, &target, choice);
        let Value::Object(args) = &swapped else { continue };
        let args: Option<Vec<(&'static str, Value)>> = args.iter().map(|(name, value)| ARG_NAMES.iter().find(|known| *known == name).map(|known| (*known, value.clone()))).collect();
        if let (Some(args), true) = (args, &swapped != given) {
            error.next.push(Hint { tool: def.name, why: "the same call with one of them", args });
        }
    }
    error
}

fn swapped(value: &Value, target: &str, choice: &str) -> Value {
    match value {
        Value::String(text) if text == target || text.strip_prefix("pcb:") == Some(target) => Value::String(choice.to_owned()),
        Value::Array(items) => Value::Array(items.iter().map(|item| swapped(item, target, choice)).collect()),
        Value::Object(map) => Value::Object(map.iter().map(|(key, item)| (key.clone(), swapped(item, target, choice))).collect()),
        other => other.clone(),
    }
}

impl Started {
    fn done(reply: Reply) -> Started {
        Started::Done(Ok(reply))
    }
}

fn no_design(syntax: Syntax) -> AxError {
    let hint = match syntax {
        Syntax::Mcp | Syntax::Do => "open {path: \"board.kicad_pro\"} opens a project, a schematic or a board",
        Syntax::Shell => "run in a folder that holds one .kicad_pro, or pass --project PATH",
    };
    AxError::new(Fault::NoDesign, None, "no design is open", hint)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenArgs {
    path: String,
}

fn design_choices(path: &Path) -> std::io::Result<Vec<std::path::PathBuf>> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(path)? {
        let path = entry?.path();
        if path.is_file() {
            files.push(path);
        }
    }
    for wanted in ["kicad_pro", "kicad_pcb", "kicad_sch"] {
        let mut found: Vec<_> = files.iter().filter(|file| file.extension().is_some_and(|ext| ext == wanted)).cloned().collect();
        if !found.is_empty() {
            found.sort();
            return Ok(found);
        }
    }
    Ok(Vec::new())
}

pub fn design_file(path: &Path) -> Option<std::path::PathBuf> {
    if !path.is_dir() {
        if path.extension().is_none() && path.file_name().is_some()
            && path.symlink_metadata().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        {
            let project = path.with_extension("kicad_pro");
            return project.is_file().then_some(project);
        }
        return None;
    }
    let mut files = design_choices(path).ok()?;
    if files.len() == 1 { files.pop() } else { None }
}

pub fn open(mut args: Value, syntax: Syntax) -> Result<(Engine, Reply), String> {
    let format = format_of(&mut args).map_err(|error| Out { format: Format::Toon, syntax }.error(&error))?;
    let out = Out { format, syntax };
    let mut args: OpenArgs = parse("open", args).map_err(|error| out.error(&error))?;
    if Path::new(&args.path).is_dir() {
        let choices = design_choices(Path::new(&args.path))
            .map_err(|error| out.error(&AxError::new(Fault::Refused, Some(&args.path), error.to_string(), "pass a readable design file")))?;
        match choices.as_slice() {
            [file] => args.path = file.to_string_lossy().into_owned(),
            [] => return Err(out.error(&AxError::new(Fault::NotFound, Some(&args.path), "no design in this folder", "pass a .kicad_pro, .kicad_pcb or .kicad_sch path, or create a new project"))),
            _ => {
                let names = choices.iter().take(8).filter_map(|file| file.file_name()).map(|name| name.to_string_lossy()).collect::<Vec<_>>().join(", ");
                return Err(out.error(&AxError::new(Fault::Refused, Some(&args.path), format!("{} designs in this folder: {names}", choices.len()), "pass the intended file as path")));
            }
        }
    }
    if !Path::new(&args.path).exists() {
        return Err(out.error(&AxError::new(Fault::NotFound, Some(&args.path), format!("{} does not exist", args.path), "do {path, create: true} makes a new project there")));
    }
    let engine = Engine::open(Path::new(&args.path))
        .map_err(|error| out.error(&AxError::new(Fault::Refused, Some(&args.path), error.to_string(), "pass the path of a .kicad_pro, .kicad_sch or .kicad_pcb file")))?;
    let ax = engine.ax();
    ax.prepare_check();
    let mut summary = ax.summary();
    shown_intent(&engine, &mut summary);
    let text = out.text(&summary, &[]);
    Ok((engine, Reply::text(text)))
}

fn shown_intent(engine: &Engine, summary: &mut facade::Summary) {
    let dir = &engine.design().dir;
    if !dir.as_os_str().is_empty() {
        kelvin_plugins::intent::shown(dir, summary);
    }
}

pub fn create_project(mut args: Value, syntax: Syntax) -> Result<(Engine, Reply), String> {
    let format = format_of(&mut args).map_err(|error| Out { format: Format::Toon, syntax }.error(&error))?;
    let out = Out { format, syntax };
    let args: OpenArgs = parse("open", args).map_err(|error| out.error(&error))?;
    let chosen = Path::new(&args.path);
    let last = args.path.split(std::path::is_separator).rfind(|part| !part.is_empty()).unwrap_or_default();
    if matches!(last.strip_suffix(".kicad_pro").unwrap_or(last).trim(), "" | "." | "..") {
        return Err(out.error(&AxError::argument("path", format!("{:?} names no project", args.path), "end the path with the project's name, such as node or node.kicad_pro, with create: true")));
    }
    let create_folder = match chosen.extension() {
        None => true,
        Some(extension) if extension == "kicad_pro" => false,
        Some(_) => {
            return Err(out.error(&AxError::argument("path", format!("{} is not a .kicad_pro path or a name with no extension", args.path), "pass a .kicad_pro path, or a new folder name with no extension, with create: true")));
        }
    };
    let project_file = new_project_file(chosen, create_folder);
    let files: Vec<std::path::PathBuf> = ["kicad_pro", "kicad_sch", "kicad_pcb"].into_iter().map(|extension| project_file.with_extension(extension)).collect();
    let mut existing = Vec::new();
    for file in &files {
        match std::fs::symlink_metadata(file) {
            Ok(_) => existing.push(shown_path(file)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(out.error(&AxError::new(Fault::Refused, Some(&args.path), format!("cannot check {}: {error}", shown_path(file)), "check folder permissions before creating the project"))),
        }
    }
    if !existing.is_empty() {
        return Err(out.error(&AxError::new(Fault::Refused, Some(&args.path), format!("{} already exists", existing.join(", ")), "open it without create")));
    }
    let made = project_op("project.new", &json!({ "path": args.path, "create_folder": create_folder }))
        .map_err(|error| out.error(&AxError::new(Fault::Refused, Some(&args.path), error.to_string(), "check that the folder can be written")))?;
    let project = made["project"].as_str().map(Path::new).unwrap_or(&project_file);
    let engine = Engine::open(project)
        .map_err(|error| out.error(&AxError::new(Fault::Refused, Some(&args.path), error.to_string(), "pass the path of a .kicad_pro, .kicad_sch or .kicad_pcb file")))?;
    let ax = engine.ax();
    ax.prepare_check();
    let mut summary = ax.summary();
    summary.created = files.iter().map(|file| shown_path(file)).collect();
    let text = out.text(&summary, &[]);
    Ok((engine, Reply::text(text)))
}

fn shown_path(file: &Path) -> String {
    file.strip_prefix(".").unwrap_or(file).to_string_lossy().replace('\\', "/")
}

pub fn base64(bytes: &[u8]) -> String {
    base64_encode(bytes)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SummaryArgs {
    #[serde(default)]
    of: Option<String>,
}

fn summary(engine: &Engine, args: Value, out: Out) -> Result<Reply, AxError> {
    let args: SummaryArgs = parse("summary", args)?;
    let ax = engine.ax();
    match args.of {
        Some(name) => {
            let (facts, next) = ax.inspect(&name)?;
            Ok(Reply::text(out.text(&facts, &out.hints(&next, |_| false))))
        }
        None => {
            let mut summary = ax.summary();
            shown_intent(engine, &mut summary);
            Ok(Reply::text(out.text(&summary, &out.hints(&summary.next, |_| false))))
        }
    }
}

fn find(engine: &Engine, args: Value, out: Out) -> Result<Reply, AxError> {
    let query: Query = parse("find", facade::facade_lengths(args)?)?;
    let ax = engine.ax();
    let only_near = Query { near: None, radius: None, limit: None, from: None, ..query.clone() } == Query::default();
    if let (Some(place), true) = (&query.near, only_near) {
        if query.from.is_some() {
            return Err(AxError::argument("from", "from pages one kind of a near search", "pass kind with near and from, such as kind: \"part\""));
        }
        let around = ax.near(place, query.radius.unwrap_or(DEFAULT_RADIUS_MM), query.limit.unwrap_or(AROUND_LIMIT))?;
        return Ok(Reply::text(out.text(&around, &around.next)));
    }
    let found = ax.find(&query)?;
    Ok(Reply::text(out.text(&found, &found.next)))
}

fn check(engine: &Engine, args: Value, out: Out) -> Result<Started, AxError> {
    let args: CheckArgs = parse("check", facade::facade_lengths(args)?)?;
    let job = engine.ax().check(&args)?;
    let pages: Vec<String> = match (out.syntax, &engine.design().schematic) {
        (Syntax::Shell, Some(schematic)) => schematic.hierarchy.iter().map(|path| path.page_number.clone()).collect(),
        _ => Vec::new(),
    };
    Ok(Started::Away(Box::new(move |_| {
        let mut report = job.run();
        if out.syntax == Syntax::Shell {
            shell_render_hints(&pages, &mut report);
        } else if out.format == Format::Toon {
            report.took_ms = None;
        }
        let next = out.hints(&report.next, |hint| hint.tool == "check" && hint.args.iter().any(|(name, _)| *name == "box"));
        Ok(Reply::text(out.text(&report, &next)))
    })))
}

fn review(engine: &Engine, mut args: Value, out: Out) -> Result<Reply, AxError> {
    if let Some(map) = args.as_object_mut() {
        match map.remove("review") {
            None | Some(Value::Bool(true)) => {}
            Some(other) => return Err(AxError::argument("review", format!("review is {other}; it takes true or false"), "pass review: true for the design review, false or nothing for DRC")),
        }
    }
    let args: ReviewArgs = parse("check", facade::facade_lengths(args)?)?;
    let review = engine.ax().review(&args)?;
    Ok(Reply::text(out.text(&review, &review.next)))
}

fn shell_render_hints(pages: &[String], report: &mut Report) {
    let Report { next, spots, .. } = report;
    for hint in next.iter_mut().filter(|hint| hint.tool == "render") {
        let n = hint.args.iter().find(|(name, _)| *name == "violation").and_then(|(_, n)| n.as_u64()).unwrap_or(0) as usize;
        let Some(spot) = spots.get(n.wrapping_sub(1)) else { continue };
        let (sheet, at) = (spot.sheet, spot.at);
        let (x, y, span) = match sheet {
            Some(_) => (sch_mm(i64::from(at.x)), sch_mm(i64::from(at.y)), 10.0),
            None => (mm(i64::from(at.x)), mm(i64::from(at.y)), 3.0),
        };
        let area = json!([x - span, y - span, x + span, y + span]);
        *hint = match sheet.and_then(|index| pages.get(index)) {
            Some(page) => Hint::new("render", hint.why).arg("view", "schematic").arg("sheet", page.as_str()).arg("box", area),
            None => Hint::new("render", hint.why).arg("box", area).arg("annotate", json!(["drc"])),
        };
    }
}

fn render(engine: &Engine, views: &mut Views, args: Value, out: Out) -> Result<Started, AxError> {
    let args: RenderArgs = parse("render", facade::facade_lengths(args)?)?;
    if args.changes {
        return render_changes(engine, out, args.long_side()?);
    }
    if let Some((look, area)) = args.text_look() {
        let text = match look {
            Look::Text => out.text(&engine.ax().spatial(&area)?, &[]),
            Look::Grid => {
                let grid = engine.ax().grid(&area)?;
                if out.format == Format::Json { out.text(&grid, &[]) } else { grid.text() }
            }
        };
        return Ok(Started::done(Reply::text(text)));
    }
    let reply = move |(picture, png): (Picture, Vec<u8>)| Reply { text: out.text(&picture, &[]), images: if png.is_empty() { Vec::new() } else { vec![png] } };
    Ok(match picture::start(engine, views, args)? {
        Drawing::Done(picture, png) => Started::done(reply((picture, png))),
        board => Started::Away(Box::new(move |views| board.finish(views).map(reply).map_err(|error| out.error(&error)))),
    })
}

pub fn show_in_window(engine: &Engine, views: &mut Views, mut args: Value) -> Result<(Framed, Out), String> {
    let syntax = syntax_of(&mut args, Syntax::Mcp);
    let format = format_of(&mut args).map_err(|error| Out { format: Format::Toon, syntax }.error(&error))?;
    let out = Out { format, syntax };
    let framed = facade::facade_lengths(args).and_then(|args| parse("render", args)).and_then(|args| picture::show(engine, views, args)).map_err(|error| out.error(&error))?;
    Ok((framed, out))
}

const CHANGE_CROPS: usize = 6;

fn render_changes(engine: &Engine, out: Out, size: u32) -> Result<Started, AxError> {
    let compared = facade::changes::compared(engine, None, None)?;
    Ok(Started::Away(Box::new(move |_| {
        let (mut images, mut shown) = (Vec::new(), Vec::new());
        for target in compared {
            let Compared::Both(pair) = target else { continue };
            let (_, picture) = crate::diff::compare(&pair, |diff| (!diff.is_empty()).then_some(StripOptions { dark: false, crops: CHANGE_CROPS, longest: Some(size) }))
                .map_err(|error| out.error(&facade::diff_fault(error)))?;
            if let Some(picture) = picture {
                images.push(picture.map_err(|failure| out.error(&AxError::new(Fault::Refused, None, format!("no GPU device for rendering: {failure}"), "kelvin.changes() lists the changes as text")))?);
                shown.push(pair.name());
            }
        }
        let text = match shown.is_empty() {
            true => out.text(&json!({ "changes": "nothing differs from the saved files" }), &[]),
            false => out.text(&json!({ "changes": shown, "pictures": "before and after, one per document" }), &[]),
        };
        Ok(Reply { text, images })
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EditArgs {
    calls: Vec<Call>,
    #[serde(default)]
    preview: bool,
}

fn edit(engine: &mut Engine, args: Value, out: Out) -> Result<Reply, AxError> {
    let args: EditArgs = parse("edit", args)?;
    if args.calls.is_empty() {
        return Err(AxError::argument("calls", "the batch is empty", "pass at least one {command, args}"));
    }
    let author = Author::Agent { name: crate::codemode::agent_name() };
    let edited = facade::edit(engine, &args.calls, args.preview, author)?;
    let next = out.hints(&edited.next, |hint| !edited.applied && hint.tool == "edit");
    Ok(Reply::text(out.text(&briefly(&edited), &next)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SearchArgs {
    query: String,
    #[serde(default)]
    limit: Option<usize>,
    #[serde(default)]
    from: Option<usize>,
    #[serde(default)]
    detail: bool,
    #[serde(default)]
    prose: bool,
}

const DETAIL_HITS: usize = 3;
const DETAIL_HITS_MOST: usize = 6;
const DETAIL_BYTES_PER_HIT: usize = 500;
const DETAIL_ENVELOPE_BYTES: usize = 100;

#[derive(Serialize)]
struct Searched {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    needs: Vec<String>,
    matches: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    showing: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    recipe: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_from: Option<usize>,
    results: Vec<String>,
}

#[derive(Serialize)]
struct Explained {
    name: String,
    via: &'static str,
    about: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    read: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    example: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    effect: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    call: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    returns: Option<&'static str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    args: Vec<String>,
}

#[derive(Serialize)]
struct Detailed {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    needs: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    recipe: Option<String>,
    matches: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    showing: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_from: Option<usize>,
    results: Vec<Explained>,
}

pub const KEYWORDS: &str = " Also found by:";

fn shown(about: &str) -> &str {
    about.split(KEYWORDS).next().unwrap_or(about)
}

fn first_sentence(text: &str) -> &str {
    let text = shown(text);
    text.find(". ").map_or(text, |end| &text[..=end])
}

const GIST_CHARS: usize = 100;

fn gist(about: &str) -> String {
    let sentence = first_sentence(about).trim_end_matches('.');
    let quoted = |at: usize| sentence[..at].matches('"').count() % 2 == 1 || sentence[..at].matches('{').count() > sentence[..at].matches('}').count();
    let end = [", as KiCad", " as KiCad", ": "].iter().flat_map(|cut| sentence.match_indices(cut)).map(|(at, _)| at).filter(|&at| !quoted(at)).min().unwrap_or(sentence.len());
    let short = &sentence[..end];
    if short.chars().count() <= GIST_CHARS {
        return format!("{short}.");
    }
    let cut: String = short.chars().take(GIST_CHARS).collect();
    format!("{}...", cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head))
}

const SIGNATURE_OPTIONALS: usize = 6;

fn signature(doc: &Doc) -> String {
    if doc.args.is_empty() {
        return doc.name.clone();
    }
    let required = doc.args.iter().filter(|arg| arg.need == "required").map(|arg| format!("{}: {}", arg.name, arg.kind));
    let optional: Vec<String> = doc.args.iter().filter(|arg| arg.need != "required").map(|arg| format!("{}?: {}", arg.name, arg.kind)).collect();
    let mut args: Vec<String> = required.chain(optional.iter().take(SIGNATURE_OPTIONALS).cloned()).collect();
    if optional.len() > SIGNATURE_OPTIONALS {
        args.push(format!("+{} more", optional.len() - SIGNATURE_OPTIONALS));
    }
    format!("{}({})", doc.name, args.join(", "))
}

fn access_hint(doc: &Doc) -> &'static str {
    if doc.name == "kelvin.sim.run" {
        return "Requires level all. Shell alternative for trusted input: kelvin sch sim --command '.tran 1u 5m' --signal 'V(/out)' --brief FILE.kicad_sch. ";
    }
    if matches!(doc.via, "plan" | "edit" | "query")
        && kelvin_plugins::operation(&doc.name).is_some_and(|op| kelvin_plugins::level_for(&op, &Value::Null) == kelvin_plugins::Level::All)
    {
        return "Requires level all. ";
    }
    ""
}

fn explained(doc: &Doc) -> Explained {
    let args = doc
        .args
        .iter()
        .map(|arg| {
            let default = if arg.need == "has default" { arg.about.rsplit_once(" Default ").map(|(_, default)| format!(" Default {default}")).unwrap_or_default() } else { String::new() };
            let optional = if arg.need == "required" { "" } else { "?" };
            format!("{}{optional}: {}. {}{default}", arg.name, arg.kind, gist(&arg.about))
        })
        .collect();
    let about = if doc.args.is_empty() { shown(&doc.about).to_owned() } else { first_sentence(&doc.about).to_owned() };
    let about = format!("{}{about}", access_hint(doc));
    Explained { name: doc.name.clone(), via: doc.via, about, read: None, example: None, effect: None, call: None, returns: None, args }
}

fn compact(doc: &Doc) -> Explained {
    Explained { name: doc.name.clone(), via: doc.via, about: format!("{}{}", access_hint(doc), gist(&doc.about)), read: None, example: None, effect: None, call: None, returns: None, args: vec![format!("{}; search {:?} explains each argument", signature(doc), doc.name)] }
}

fn within_detail_budget(docs: &[&Doc], needs: usize, spent: usize) -> Vec<Explained> {
    let hits = needs.clamp(DETAIL_HITS, DETAIL_HITS_MOST);
    let budget = (hits * DETAIL_BYTES_PER_HIT - DETAIL_ENVELOPE_BYTES).saturating_sub(spent);
    let size = |one: &Explained| serde_json::to_string(one).map_or(0, |text| text.len());
    let docs = &docs[..hits.min(docs.len())];
    let mut kept: Vec<(Explained, bool)> = docs.iter().map(|doc| (explained(doc), false)).collect();
    while kept.iter().map(|(one, _)| size(one)).sum::<usize>() > budget {
        let Some(largest) = kept.iter().enumerate().filter(|(_, (_, compacted))| !compacted).max_by_key(|(_, (one, _))| size(one)).map(|(index, _)| index) else { break };
        kept[largest] = (compact(docs[largest]), true);
    }
    kept.into_iter().map(|(one, _)| one).collect()
}

const EDITOR_GROUPS: [&str; 18] = [
    "footprint.", "footprint_item.", "footprint_library.", "lib_symbol.", "lib_pin.", "lib_item.", "lib_shape.", "lib_field.", "symbol_library.", "library.", "ds_item.", "ds_settings.", "design_block.", "vcs.", "pcm.", "sim.",
    "viewports_", "calc.",
];
const EDITOR_WORDS: [&str; 24] = ["ipc", "kiapi", "pcbnew", "library", "pad table", "edit pads", "editor", "lib_", "symbol library", "footprint library", "library footprint", "library table", "libraries", "design block", "worksheet", "drawing sheet", "commit", "vcs", "pcm", "simulat", "spice", "viewport", "calc", "impedance"];

fn in_scope(doc: &Doc, clause: &str) -> bool {
    !EDITOR_GROUPS.iter().any(|group| doc.name.starts_with(group)) || EDITOR_WORDS.iter().any(|word| clause.contains(word))
        || (doc.name.starts_with("calc.") && clause.split_whitespace().any(|word| matches!(word, "compute" | "estimate" | "sizing" | "ampacity" | "amps" | "watts" | "resistance" | "ohms" | "farads" | "e3" | "e6" | "e12" | "e24" | "e48" | "e96" | "e192")))
        || (doc.name.starts_with("footprint") && clause.contains("land pattern"))
        || (doc.name.starts_with("vcs.") && clause.split(|c: char| !c.is_alphanumeric()).any(|word| matches!(word, "git" | "branch" | "branches" | "repository" | "stash" | "rebase")))
}

fn best_of(need: &Need, short: bool) -> String {
    let text = &need.text;
    if need.limit {
        return format!("{text}: a limit on the other calls, not a call");
    }
    let Some(best) = need.hits.first() else { return format!("{text}: no match") };
    if best.name == "kelvin.sim.run" && text.to_lowercase().split_whitespace().any(|word| word == "netlist" || word.ends_with(".cir")) {
        return format!("{text}: run kelvin sim netlist FILE --signal 'V(out)' in the shell. kelvin.sim.run uses the open schematic and takes no netlist file.");
    }
    let read_as = need.read_as.as_ref().map(|meant| format!(" (read {meant})")).unwrap_or_default();
    if !need.choices.is_empty() {
        let choices: Vec<String> = need.choices.iter().map(|(name, what)| format!("{name}: {what}")).collect();
        return format!("{text}{read_as}: choose one: {}", choices.join("; "));
    }
    let mut line = format!("{text}{read_as}: {} [{}]", best.name, best.via);
    if !short && let Some(example) = need.lookup_example() {
        line.push_str(&format!(" -> {example}"));
        return line;
    }
    if let Some(guide) = facade::operation_guide(&best.name).filter(|_| !short) {
        if let Some(example) = guide.example {
            line.push_str(&format!(" -> {example}"));
        }
        if let Some(read) = guide.read {
            line.push_str(&format!("; read: {read}"));
        }
        if let Some(effect) = guide.effect {
            line.push_str(&format!("; {effect}"));
        }
    }
    line
}

fn bests(needs: &[Need], short: bool) -> Vec<String> {
    let has_example = |need: &Need| need.guided && need.hits.first().and_then(|doc| facade::operation_guide(&doc.name)).is_some_and(|guide| guide.example.is_some());
    let worth = needs.len() > 1 || needs.iter().any(|need| !need.choices.is_empty() || need.read_as.is_some() || has_example(need) || need.lookup_example().is_some());
    if !worth {
        return Vec::new();
    }
    needs.iter().map(|need| best_of(need, short)).collect()
}

const SETUP_AREAS: [&[&str]; 4] = [&["text variable", "project variable"], &["title block", "board title"], &["net class", "netclass"], &["stackup", "stack up", "layer stack"]];

fn combined_setup<'d>(docs: &'d [Doc], query: &str, needs: &[Need]) -> Option<&'d Doc> {
    let query = query.to_lowercase().replace(['_', '-'], " ");
    let areas = SETUP_AREAS.iter().filter(|names| names.iter().any(|name| query.contains(name))).count();
    let writes = !needs.is_empty() && needs.iter().all(|need| need.wants_edit);
    docs.iter().find(|doc| doc.name == "kelvin.setup").filter(|_| areas > 1 && writes)
}

fn showing_for(matches: usize, shown_count: usize) -> Option<String> {
    (matches > shown_count).then(|| format!("matches: {matches}, shown: {shown_count}; add words, or search an exact name"))
}

fn showing_for_page(matches: usize, from: usize, shown_count: usize, next_from: Option<usize>) -> Option<String> {
    if from == 0 {
        return showing_for(matches, shown_count);
    }
    Some(match next_from {
        Some(next) => format!("matches: {matches}, shown: {from}..{}; search with from: {next} reads on", from + shown_count),
        None => format!("matches: {matches}, shown: {from}..{matches}"),
    })
}

fn next_from_of(matches: usize, from: usize, shown_count: usize) -> Option<usize> {
    (from + shown_count < matches).then_some(from + shown_count)
}

fn block_of(text: &str) -> String {
    let text = shown(text);
    if text.len() <= 1200 {
        return text.to_owned();
    }
    let ellipsis = '\u{2026}';
    let end = text.floor_char_boundary(1200 - ellipsis.len_utf8());
    let cut = text[..end].rfind([' ', ';']).unwrap_or(end);
    format!("{}{ellipsis}", &text[..cut])
}

fn typed_block(doc: &Doc, detail: bool) -> Explained {
    let body = if detail { block_of(&doc.about) } else { gist(&doc.about) };
    Explained { name: doc.name.clone(), via: doc.via, about: format!("{}{body}", access_hint(doc)), read: None, example: None, effect: None, call: None, returns: None, args: Vec::new() }
}

const WIDE_ARGS: usize = 8;
const BULKY_ABOUT_CHARS: usize = 700;
const RETURNS_CHARS: usize = 300;
const STANDARD_RETURN: &str = "kelvin.apply: {revision,description,diff:";

fn bulky(doc: &Doc) -> bool {
    matches!(doc.via, "edit" | "query") && (doc.args.len() > WIDE_ARGS || doc.about.chars().count() > BULKY_ABOUT_CHARS)
}

fn compact_arg(arg: &DocArg) -> String {
    let required = arg.need == "required";
    let line = format!("{}{}: {}", arg.name, if required { "" } else { "?" }, arg.kind);
    if required || arg.kind == "json" { format!("{line}. {}", gist(&arg.about)) } else { line }
}

fn exact_entry_for(doc: &Doc, prose: bool) -> Explained {
    if prose || !bulky(doc) {
        return exact_entry(doc);
    }
    let args = doc.args.iter().map(compact_arg).collect();
    let (read, example, effect, call, returns) = facade::operation_guide(&doc.name).map_or((None, None, None, None, None), |guide| {
        (guide.read, guide.example, guide.effect, guide.call, guide.returns.filter(|returns| returns.len() < RETURNS_CHARS && !returns.starts_with(STANDARD_RETURN)))
    });
    Explained { name: doc.name.clone(), via: doc.via, about: format!("{}{}", access_hint(doc), gist(&doc.about)), read, example, effect, call, returns, args }
}

fn exact_entry(doc: &Doc) -> Explained {
    let args = doc.args.iter().map(|arg| format!("{}{}: {}. {}", arg.name, if arg.need == "required" { "" } else { "?" }, arg.kind, arg.about)).collect();
    let (read, example, effect, call, returns) = facade::operation_guide(&doc.name)
        .map_or((None, None, None, None, None), |guide| (guide.read, guide.example, guide.effect, guide.call, guide.returns));
    Explained { name: doc.name.clone(), via: doc.via, about: format!("{}{}", access_hint(doc), shown(&doc.about)), read, example, effect, call, returns, args }
}

fn typed(docs: &[Doc], query: &str, out: Out, from: usize, limit: usize, detail: bool, prose: bool) -> Option<Result<Reply, AxError>> {
    let name = query.trim().strip_prefix("api:").map_or(query.trim(), str::trim);
    if from > 0 && (!name.starts_with("kelvin.") || search_names::exact(docs, name).is_some()) {
        return None;
    }
    if name == "types" {
        let mut names: Vec<&str> = docs.iter().map(|doc| doc.name.as_str()).filter(|name| name.chars().next().is_some_and(|c| c.is_ascii_uppercase())).collect();
        names.sort_unstable();
        names.dedup();
        return Some(Ok(Reply::text(out.text(&json!({ "types": names }), &[]))));
    }
    if let Some(want) = name.strip_prefix("type:") {
        let want = want.trim();
        let found: Vec<&Doc> = docs.iter().filter(|doc| doc.name.starts_with(char::is_uppercase) && doc.name.eq_ignore_ascii_case(want)).collect();
        if found.is_empty() {
            return Some(Err(AxError::new(Fault::NotFound, Some(want), "no type has this name", "search {query: \"types\"} lists the type names")));
        }
        let results: Vec<Explained> = found.iter().map(|doc| exact_entry(doc)).collect();
        return Some(Ok(Reply::text(out.text(&Detailed { needs: Vec::new(), recipe: None, matches: found.len(), showing: None, next_from: None, results }, &[]))));
    }
    if let Some(doc) = search_names::exact(docs, name) {
        let showing = (!prose && bulky(doc)).then(|| "arguments are listed by name and type; search again with prose: true for the full text".to_owned());
        return Some(Ok(Reply::text(out.text(&Detailed { needs: Vec::new(), recipe: None, matches: 1, showing, next_from: None, results: vec![exact_entry_for(doc, prose)] }, &[]))));
    }
    if name.starts_with("kelvin.") {
        let prefix = if name.ends_with('.') { name.to_owned() } else { format!("{name}.") };
        let members: Vec<&Doc> = docs.iter().filter(|doc| doc.name.starts_with(&prefix)).collect();
        if !members.is_empty() {
            let count = members.len();
            if from >= count {
                return Some(Err(AxError::argument("from", format!("{name} has {count} members"), "leave from out for the first page")));
            }
            let results: Vec<Explained> = members.iter().skip(from).take(limit).map(|doc| typed_block(doc, detail)).collect();
            let next_from = next_from_of(count, from, results.len());
            let showing = showing_for_page(count, from, results.len(), next_from);
            return Some(Ok(Reply::text(out.text(&Detailed { needs: Vec::new(), recipe: None, matches: count, showing, next_from, results }, &[]))));
        }
    }
    None
}

fn python_batch_rows(docs: &[Doc], query: &str) -> Vec<Doc> {
    if !query.contains([';', ',', '\n']) {
        return Vec::new();
    }
    let words = query.split([';', ',', '\n']).map(|clause| clause.trim().strip_prefix("api:").unwrap_or(clause).trim());
    words
        .filter(|word| search_names::exact(docs, word).is_none())
        .filter_map(|word| {
            let mut rows = ipc_docs::python::named(word)?.ok()?;
            let count = rows.len();
            let mut row = rows.swap_remove(0);
            if count > 1 {
                row.about = format!("Python plugin class with {count} methods. Search {word:?} alone to page them.");
            }
            row.name = word.strip_suffix("()").unwrap_or(word).to_owned();
            Some(row)
        })
        .collect()
}

fn python_page(docs: &[Doc], args: &SearchArgs, out: Out) -> Option<Result<Reply, AxError>> {
    let query = args.query.trim();
    let name = query.strip_prefix("api:").map_or(query, str::trim);
    if search_names::exact(docs, name).is_some() {
        return None;
    }
    let rows = match ipc_docs::python::named(name)? {
        Ok(rows) => rows,
        Err(unknown) => return Some(Err(AxError::new(Fault::NotFound, Some(&args.query), unknown.cause, unknown.hint).choices(unknown.choices))),
    };
    let (matches, from) = (rows.len(), args.from.unwrap_or(0));
    if from >= matches {
        return Some(Err(AxError::argument("from", format!("{name} has {matches} rows; from {from} is past the end"), "leave from out for the first page")));
    }
    let limit = args.limit.unwrap_or(SEARCH_LIMIT_MOST).min(SEARCH_LIMIT_MOST);
    let results: Vec<Explained> = rows.iter().skip(from).take(limit).map(exact_entry).collect();
    let next_from = next_from_of(matches, from, results.len());
    let showing = (results.len() < matches).then(|| match next_from {
        Some(next) => format!("matches: {matches}, shown: {from}..{next}; search with from: {next} reads on"),
        None => format!("matches: {matches}, shown: {from}..{matches}"),
    });
    Some(Ok(Reply::text(out.text(&Detailed { needs: Vec::new(), recipe: None, matches, showing, next_from, results }, &[]))))
}

fn search(docs: &[Doc], index: &mut facade::SearchIndex, args: Value, out: Out) -> Result<Reply, AxError> {
    let args: SearchArgs = parse("search", args)?;
    if args.limit == Some(0) {
        return Err(AxError::argument("limit", "the limit is 1 or more", format!("leave it out for {DEFAULT_SEARCH_LIMIT}")));
    }
    let limit = if args.detail { args.limit.unwrap_or(SEARCH_LIMIT_MOST).min(SEARCH_LIMIT_MOST) } else { args.limit.unwrap_or(DEFAULT_SEARCH_LIMIT).min(SEARCH_LIMIT_MOST) };
    let from = args.from.unwrap_or(0);
    if let Some(guide) = shell::guide(&args.query, out) {
        return guide;
    }
    let python = python_batch_rows(docs, &args.query);
    let widened: Vec<Doc>;
    let named = if python.is_empty() {
        docs
    } else {
        widened = docs.iter().cloned().chain(python).collect();
        &widened
    };
    if let Some(batch) = search_names::batch(named, &args.query, from, limit, args.prose) {
        return Ok(Reply::text(out.text(&batch, &[])));
    }
    if let Some(reply) = typed(docs, &args.query, out, from, args.limit.unwrap_or(SEARCH_LIMIT_MOST).min(SEARCH_LIMIT_MOST), args.detail, args.prose) {
        return reply;
    }
    if let Some(reply) = python_page(docs, &args, out) {
        return reply;
    }
    let pool: Vec<&Doc> = docs.iter().collect();
    let asked = index.needs(&pool, &args.query, in_scope);
    let preview = asked.iter().any(Need::requests_preview);
    let restricted = preview || asked.iter().any(|need| need.limit);
    let topics = restricted.then(|| asked.iter().filter(|n| !n.limit).map(|n| n.text.as_str()).collect::<Vec<_>>().join("; "));
    let mut found = ipc_docs::beside(docs, topics.as_deref().unwrap_or(&args.query), facade::merged(&asked));
    let export = docs.iter().find(|doc| !restricted && doc.name == crate::cli::bounded::NAME)
        .and_then(|doc| crate::cli::bounded::example(&args.query).map(|args| (doc, args)));
    if let Some((doc, _)) = &export {
        let direct = found.first().is_some_and(|hit| hit.name.eq_ignore_ascii_case(args.query.trim()));
        found.retain(|hit| hit.name != doc.name);
        found.insert(usize::from(direct), doc);
    }
    let setup = (!restricted).then(|| combined_setup(docs, &args.query, &asked)).flatten();
    if let Some(setup) = setup {
        found.retain(|doc| doc.name != setup.name);
        found.insert(0, setup);
    }
    let matches = found.len();
    let results: Vec<&Doc> = found.into_iter().skip(from).take(limit).collect();
    if matches == 0 {
        return Err(AxError::new(Fault::NotFound, Some(&args.query), format!("no command or query of {} matches these words", docs.len()), "try other words, such as the object (track, zone, symbol) and the action (move, set, add)"));
    }
    let mut needs = if from == 0 { bests(&asked, preview || args.detail && asked.len() > 1) } else { Vec::new() };
    if let Some(guide) = setup.filter(|_| from == 0).and_then(|doc| facade::operation_guide(&doc.name))
        && let (Some(example), Some(read), Some(effect)) = (guide.example, guide.read, guide.effect)
    {
        needs.insert(0, format!("combined setup, one call: {example}; read: {read}; {effect}"));
    }
    let recipe = export.filter(|_| from == 0).map(|(_, example)| example).or_else(|| {
        (from == 0 && !restricted).then(|| facade::recipe_for(&args.query)).flatten().map(|(title, calls)| format!("{title}: {calls}"))
    });
    if args.detail {
        let count = asked.iter().filter(|need| !need.limit).count();
        let spent = serde_json::to_string(&(&needs, &recipe)).expect("search text serializes").len();
        let results = within_detail_budget(&results, count, spent);
        let next_from = next_from_of(matches, from, results.len());
        let showing = showing_for_page(matches, from, results.len(), next_from);
        return Ok(Reply::text(out.text(&Detailed { needs, recipe, matches, showing, next_from, results }, &[])));
    }
    let next_from = next_from_of(matches, from, results.len());
    let showing = showing_for_page(matches, from, results.len(), next_from);
    let lines = results
        .iter()
        .map(|doc| {
            let line = format!("{} [{}] {}{}", signature(doc), doc.via, access_hint(doc), gist(&doc.about));
            if doc.via == "plan" && !restricted { format!("{line}; run it as a plan step: do {{plan: [{{command: {:?}, args: {{...}}}}]}}", doc.name) } else { line }
        })
        .collect();
    Ok(Reply::text(out.text(&Searched { needs, matches, showing, recipe, next_from, results: lines }, &[])))
}

#[derive(Serialize)]
struct Saved {
    written: Vec<String>,
    revision: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    upgraded: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    warning: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    not_written: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    history: Option<String>,
}

fn record_in_history(engine: &Engine, title: String) -> String {
    let config = HistoryConfig::load();
    if !config.enabled {
        return "not recorded: the project's local history is switched off".to_owned();
    }
    match LocalHistory::with_config(&engine.design().dir, config).mark_the_files_on_disk_as_saved(&title) {
        true => title,
        false => "not recorded: Git committed nothing".to_owned(),
    }
}

fn older_schematic_format(engine: &Engine) -> Option<i32> {
    let schematic = engine.design().schematic.as_ref()?;
    let version = schematic.screens[schematic.top_levels[0].screen].screen.version;
    (version < kelvin_engine::sch::SEXPR_SCHEMATIC_FILE_VERSION).then_some(version)
}

fn read_again(engine: &Engine, changed: &[std::path::PathBuf]) -> String {
    let design = engine.project.as_ref().map(|project| &project.path).or_else(|| changed.first());
    let design = design.map(|file| file.display().to_string()).unwrap_or_default();
    format!("open {design} with discard: true to read the files from disk again, then repeat the change")
}

fn save(engine: &mut Engine, args: Value, out: Out) -> Result<Reply, AxError> {
    let SaveArgs { checked, author } = parse("save", args)?;
    if let Some(checked) = checked {
        engine.checked_save_holds(&checked).map_err(|why| {
            let changed = engine.disk_changes();
            let next = if changed.is_empty() { "save again, which checks what is there now".to_owned() } else { read_again(engine, &changed) };
            AxError::new(Fault::Refused, None, format!("nothing was written: {why}"), next)
        })?;
    }
    let older = older_schematic_format(engine);
    let written = match engine.save() {
        Ok(written) => written,
        Err(error) => {
            return Err(match error.changed_on_disk() {
                Some(changed) => AxError::new(Fault::Refused, None, format!("nothing was written: {error}"), read_again(engine, changed)),
                None => AxError::new(Fault::Refused, None, error.to_string(), "the files written before the error stay written; fix the cause and save again"),
            });
        }
    };
    let upgraded = older.filter(|_| written.iter().any(|path| path.extension().is_some_and(|ext| ext == "kicad_sch"))).map(|version| {
        format!("the schematic was in the older file format {version}; as in KiCad 10, a changed schematic writes every sheet in format {}", kelvin_engine::sch::SEXPR_SCHEMATIC_FILE_VERSION)
    });
    let warning = engine.save_warning(&written);
    let history = author.and_then(|author| engine.run_title(&author)).map(|title| record_in_history(engine, title));
    let next: Vec<Hint> = warning.iter().map(|_| Hint::new("edit", "create the project file, then save again").arg("calls", json!([{ "command": CREATE_PROJECT_CALL }]))).collect();
    let dir = engine.design().dir.clone();
    let written = written.iter().map(|path| path.strip_prefix(&dir).unwrap_or(path).to_string_lossy().replace('\\', "/")).collect();
    let not_written = engine.kept_sheets().to_vec();
    Ok(Reply::text(out.text(&Saved { written, revision: engine.revision(), upgraded, warning, not_written, history }, &next)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UndoArgs {
    #[serde(default)]
    redo: bool,
    #[serde(default)]
    all: bool,
    #[serde(default)]
    to: Option<String>,
}

fn undo(engine: &mut Engine, args: Value, out: Out) -> Result<Reply, AxError> {
    let args: UndoArgs = parse("undo", args)?;
    let (edited, _) = match args.all || args.to.is_some() {
        true => facade::undo_run(engine, args.to.as_deref())?,
        false => facade::undo(engine, args.redo, None, out.syntax != Syntax::Do)?,
    };
    Ok(Reply::text(out.text(&briefly(&edited), &out.hints(&edited.next, |_| false))))
}

const WARNINGS_SHOWN: usize = 3;
const CHANGES_SHOWN: usize = 8;

fn briefly<T: Serialize>(reply: &T) -> Value {
    let mut value = serde_json::to_value(reply).expect("replies serialize");
    let Some(fields) = value.as_object_mut() else { return value };
    if let Some(Value::Array(warnings)) = fields.get_mut("warnings")
        && warnings.len() > WARNINGS_SHOWN + 1
    {
        let total = warnings.len();
        warnings.truncate(WARNINGS_SHOWN);
        warnings.push(json!(format!("+{} more of {total}", total - WARNINGS_SHOWN)));
    }
    let total: usize = ["added", "changed", "removed"].iter().filter_map(|name| fields.get(*name)).filter_map(Value::as_u64).map(|count| count as usize).sum();
    if let Some(Value::Array(items)) = fields.get_mut("items")
        && items.len() > CHANGES_SHOWN + 1
    {
        let more = if total > 0 { total.saturating_sub(CHANGES_SHOWN) } else { items.len() - CHANGES_SHOWN };
        items.truncate(CHANGES_SHOWN);
        fields.insert("items_more".to_owned(), json!(more));
    }
    value
}
