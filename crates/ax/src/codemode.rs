use std::path::{Path, PathBuf};

use kelvin_engine::ax::{AxError, Detail, Doc, Fault, engine_docs};
use kelvin_engine::core::{Author, DocId, Engine};
use kelvin_plugins::{Caller, Failure, Invocation, Level, Limits, Logs, Mode, Mount, Outcome, Plugin, Registry, Runner, Runtime, Script, scope_of};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::ax::{Format, Out, Reply, Syntax, format_of};
use crate::plugin;

pub const TESTS_AT_ONCE: usize = 2;
const SLOW: std::time::Duration = std::time::Duration::from_secs(1);

pub const INSTRUCTIONS: &str = "Kelvin edits KiCad 10 designs: open, execute (one script per job: read, change, check, return a short answer), save.\n\
In execute, kelvin.* calls are synchronous (no await). find kinds: part, symbol, power, pad, hole, net, track, via, zone, shape (graphic), pin, wire, label, sheet, field, text. Names: R1, U3.14, +3V3, F.Cu. find, summary and drc take mm; apply and query nm or mm(1.27). Names in one apply are read before it runs: place in one, route in the next.\n\
One call does each of these (search \"name\" shows the arguments); write no algorithm of your own:\n\
- board.place_footprint {footprint, near:\"U7.3\" or at, reference, value, nets:{\"1\":\"SIG\"}, side}; board.route {from:\"R4.1\", to:\"U7.3\", net}; board.route_diff_pair {from:\"J1:2\", to:\"U1:30\", gap}; then zone.fill\n\
- board.stitch_vias {net, spacing, offset}; board.exchange_footprints {mode:\"change\", match:\"reference\", pattern, footprint}\n\
- schematic.annotate, wire.add, field.set; board.update_from_schematic; copy a channel: board.repeat_layout\n\
- board-house package: kelvin.export.fab({house, folder}); check a change: kelvin.drc.local({parts:[\"Q2\"]})";

pub const EXECUTE: &str = "Synchronous JS. Return a short result. kelvin.find, summary and drc take mm. kelvin.apply(calls) and kelvin.query(name,args) take references or ids and whole nm, mm(1.27) or \"1.27mm\". Use kelvin.help(name) for fields and units. One design undo step. Uncaught errors roll back edits. Limits: 5 s of script, 120 s in all. Lists over 6 KB may be cut.";

pub const PLUGIN: &str = "list, scaffold {id}, test {id or dir, params} on a copy, run or reload. Python runs unsandboxed with your permissions even in tests. Trust project plugins using Python, files, network or programs in the app or with kelvin plugin trust DIR.";

pub fn execute_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "code": { "type": "string", "description": "The body of a function; `return` the answer." },
            "preview": { "type": "boolean", "description": "Report the changes and keep none." },
        },
        "required": ["code"],
    })
}

pub fn plugin_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "action": { "enum": ["list", "scaffold", "test", "run", "reload"] },
            "id": { "type": "string" },
            "dir": { "type": "string" },
            "params": { "type": "object" },
            "preview": { "type": "boolean" },
            "board": { "type": "string" },
            "selection": { "type": "array", "items": { "type": "string" } },
            "name": { "type": "string" },
            "description": { "type": "string" },
            "runtime": { "enum": ["js", "python"] },
        },
        "required": ["action"],
    })
}

const SYNONYMS: [(&str, &str); 21] = [
    ("kelvin.patch", "bulk many batch edit set change values resistors capacitors width diameter net lock move rotate several at once layer size text label pad pin shape zone via track sheet library delete remove"),
    ("kelvin.add", "add new text label shape line circle zone keepout via hole sheet wire junction pad pin"),
    ("board.place_footprint", "add put place part component capacitor resistor decoupling bypass flip bottom back side"),
    ("board.route", "route connect wire trace track pad to pad"),
    ("board.route_diff_pair", "route differential pair usb diff pair length match"),
    ("board.fanout", "fanout power ground pad pads local via vias plane stub"),
    ("kelvin.tryCopper", "try copper track via alternatives crossing"),
    ("board.stitch_vias", "stitching stitch via vias ground gnd ring perimeter edge fence plane"),
    ("board.exchange_footprints", "replace swap change update footprint library package"),
    ("zone.fill", "refill fill pour copper zones"),
    ("board.place_tuning_pattern", "length match matching tune tuning skew serpentine meander delay"),
    ("schematic.annotate", "annotate renumber reannotate number references resistors"),
    ("board.update_from_schematic", "sync netlist update pcb from schematic footprints references forward annotate"),
    ("board.repeat_layout", "copy replicate channel layout multichannel repeat sheet"),
    ("field.set", "move text reference value field silkscreen position size"),
    ("wire.add", "wire connect schematic draw"),
    ("item.delete", "delete remove erase item"),
    ("board.add_via", "add via place"),
    ("kelvin.export.fab", "gerber gerbers drill excellon bom cpl position placement fabrication package jlcpcb pcbway manufacturing export"),
    ("kelvin.export.model", "3d model glb"),
    ("kelvin.drc.local", "check drc region touched part new violations after a change"),
];

pub fn external_docs() -> Vec<Doc> {
    let mut docs = crate::cli::shell_docs();
    docs.push(crate::cli::bounded::doc());
    docs.push(Doc { name: "hardware".to_owned(), via: "guide", about: include_str!("hardware.md").trim().to_owned(), args: Vec::new() });
    docs.extend(crate::ax::ipc_docs::docs());
    docs
}

const RAW: [&str; 9] = ["documents", "footprint", "footprints", "item", "items", "near", "nets", "pads", "symbols"];

pub fn unlisted_functions() -> &'static str {
    static NAMES: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let mut groups: std::collections::BTreeMap<String, Vec<String>> = std::collections::BTreeMap::new();
        for doc in kelvin_plugins::reference::docs() {
            let Some((group, name)) = doc.name.rsplit_once('.') else { continue };
            if !group.starts_with("kelvin") || RAW.contains(&name) || crate::do_tool::SCRIPT.contains(&format!("{name}(")) {
                continue;
            }
            groups.entry(group.to_owned()).or_default().push(name.to_owned());
        }
        groups.into_iter().map(|(group, names)| format!("{group}: {}", names.join(" "))).collect::<Vec<_>>().join("\n")
    });
    &NAMES
}

pub fn docs() -> Vec<Doc> {
    let mut docs = engine_docs();
    docs.extend(kelvin_plugins::reference::docs());
    docs.extend(external_docs());
    for (name, words) in SYNONYMS {
        if let Some(doc) = docs.iter_mut().find(|doc| doc.name == name) {
            doc.about.push_str(&format!("{} {words}.", crate::ax::KEYWORDS));
        }
    }
    for (name, _, text) in kelvin_plugins::sugar::SUGAR {
        if let Some(doc) = docs.iter_mut().find(|doc| doc.name == name) {
            doc.about.push(' ');
            doc.about.push_str(text);
        }
    }
    docs
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecuteArgs {
    pub code: String,
    pub snapshot: Option<Value>,
    #[serde(default)]
    pub keep_build: bool,
    #[serde(default)]
    pub preview: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    List,
    Scaffold,
    Test,
    Run,
    Reload,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Where {
    Project,
    User,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginArgs {
    pub action: Action,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub dir: Option<PathBuf>,
    #[serde(default)]
    pub params: Map<String, Value>,
    #[serde(default)]
    pub preview: bool,
    #[serde(default)]
    pub board: Option<PathBuf>,
    #[serde(default)]
    pub selection: Vec<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub runtime: Option<Runtime>,
    #[serde(default)]
    pub scope: Option<Where>,
}

impl PluginArgs {
    fn id(&self) -> Result<&str, AxError> {
        self.id.as_deref().ok_or_else(|| AxError::argument("id", "this action needs the plugin's id", "plugin {action: list} lists the ids"))
    }

    pub fn mode(&self, live: Mode) -> Mode {
        if self.preview { Mode::Preview } else { live }
    }
}

pub fn parse<T: serde::de::DeserializeOwned>(tool: &str, mut args: Value) -> Result<(T, Out), String> {
    let mut out = Out { format: Format::Toon, syntax: Syntax::Mcp };
    out.format = format_of(&mut args).map_err(|error| out.error(&error))?;
    let parsed = crate::ax::parse(tool, args).map_err(|error| out.error(&error))?;
    Ok((parsed, out))
}

#[derive(Serialize)]
struct Failed<'a> {
    error: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    target: &'a str,
    cause: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    hint: &'a str,
    changed: &'static str,
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    detail: Option<&'a Detail>,
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    logs: &'a [String],
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    warnings: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    warnings_dropped: Option<usize>,
}

pub fn failed(failure: &Failure, logs: &[String], out: Out) -> String {
    said_of(failure, logs, &[], 0, out)
}

pub fn failed_run(failure: &Failure, logs: &Logs, out: Out) -> String {
    said_of(failure, &logs.lines, &logs.warnings, logs.warnings_dropped, out)
}

fn said_of(failure: &Failure, logs: &[String], warnings: &[String], warnings_dropped: usize, out: Out) -> String {
    let changed = match failure.detail.as_deref().map(|detail| detail.effects) {
        Some(effects) if effects.exports == kelvin_engine::ax::Touch::Written => "export files written",
        Some(effects) if effects != kelvin_engine::ax::Effects::UNTOUCHED => "inspect effects",
        _ => "nothing",
    };
    let failed = Failed { error: &failure.error, target: &failure.target, cause: &failure.cause, hint: &failure.hint, changed, detail: failure.detail.as_deref(), logs, warnings, warnings_dropped: (warnings_dropped > 0).then_some(warnings_dropped) };
    out.text(&failed, &[])
}

pub fn answer(ran: &Outcome, preview: bool, since_start: Option<(usize, usize)>, out: Out) -> Result<String, String> {
    if let Err(failure) = &ran.result {
        return Err(failed_run(failure, &ran.logs, out));
    }
    let mut report = kelvin_plugins::reply(ran);
    let object = report.as_object_mut().expect("an outcome is an object");
    object.remove("ok");
    if let Some(failure) = &ran.outputs.build_failure {
        object.insert("build_failed".into(), json!(failure.reason));
        if out.syntax == Syntax::Do && out.format == Format::Json
            && let Some(spec) = &failure.spec
            && spec.len() <= 256 * 1024
        {
            object.insert("build_spec_kept".into(), json!(spec));
        }
    }
    if out.format != Format::Json {
        object.remove("result_kept");
    }
    if ran.timing.script + ran.timing.engine < SLOW {
        object.remove("ms");
    }
    if !ran.diff.is_empty() {
        object.insert(if preview { "preview" } else { "applied" }.into(), json!(true));
        object.insert("revision".into(), json!(ran.revision));
        if let (false, Some((documents, items))) = (preview, since_start) {
            let plural = |count: usize, word: &str| format!("{count} {word}{}", if count == 1 { "" } else { "s" });
            object.insert("session_changes".into(), json!(format!("{}, {}", plural(documents, "document"), plural(items, "item"))));
        }
    }
    Ok(out.text(&report, &[]))
}

fn said(out: Out) -> impl Fn(Failure) -> String {
    move |failure| failed(&failure, &[], out)
}

fn refused(out: Out, error: AxError) -> String {
    out.error(&error)
}

pub fn listing(registry: &Registry, out: Out) -> String {
    out.text(&kelvin_plugins::listing(registry), &[])
}

pub fn scaffold(project: Option<&Path>, args: &PluginArgs, out: Out) -> Result<String, String> {
    let id = args.id().map_err(|error| refused(out, error))?;
    if args.scope == Some(Where::User) {
        return Err(refused(out, AxError::new(Fault::Refused, Some("scope"), "an agent writes plugins into the project only; the user folder is for plugins you installed yourself", "leave scope out")));
    }
    let project = project.ok_or_else(|| refused(out, AxError::new(Fault::NoDesign, Some("scope"), "no project is open", "open one first")))?;
    let root = kelvin_plugins::project_plugins(project);
    let runtime = args.runtime.unwrap_or_default();
    let made = kelvin_plugins::scaffold(&root, id, args.name.as_deref(), args.description.as_deref().unwrap_or_default(), runtime).map_err(said(out))?;
    let entry = made.dir.join(made.files[1]);
    let mut next = vec![
        format!("overwrite {} (and kelvin-plugin.toml for a description)", entry.display()),
        format!("plugin {{action: test, id: {id}, params: {{refs: \"R*\"}}}} checks it on a copy of the board"),
        format!("plugin {{action: run, id: {id}, params: {{...}}}} applies it"),
    ];
    if Plugin::load(&made.dir, scope_of(&made.dir)).is_ok_and(|plugin| kelvin_plugins::needs_trust(&plugin)) {
        next.insert(1, format!("the user reads it and runs `kelvin plugin trust {}`; until then test and run refuse it", made.dir.display()));
    }
    let content: Map<String, Value> = made.files.iter().take(2).filter_map(|name| Some(((*name).to_owned(), json!(std::fs::read_to_string(made.dir.join(name)).ok()?)))).collect();
    Ok(out.text(&json!({ "dir": made.dir.display().to_string(), "files": made.files, "content": content, "next": next }), &[]))
}

pub fn runnable(registry: &Registry, args: &PluginArgs, out: Out) -> Result<Plugin, String> {
    let found = match &args.dir {
        Some(dir) => registry
            .plugins()
            .into_iter()
            .find(|plugin| plugin.dir == *dir)
            .ok_or_else(|| refused(out, AxError::argument("dir", "no installed plugin is in this folder", "the app runs and tests installed plugins; the kelvin command line tests any folder")))?,
        None => registry.get(args.id().map_err(|error| refused(out, error))?).map_err(said(out))?,
    };
    if !found.manifest.mounts.contains(&Mount::Mcp) {
        return Err(refused(out, AxError::new(Fault::Refused, Some(&found.manifest.id), "the plugin does not mount mcp", "add \"mcp\" to mounts in its kelvin-plugin.toml")));
    }
    Ok(found.clone())
}

pub fn callable(registry: &Registry) -> Vec<Plugin> {
    registry.plugins().into_iter().filter(|plugin| plugin.manifest.mounts.contains(&Mount::Mcp)).cloned().collect()
}

pub fn tested(registry: &Registry, args: &PluginArgs, out: Out) -> Result<Plugin, String> {
    match &args.dir {
        Some(dir) => Plugin::load(dir, scope_of(dir)).map_err(said(out)),
        None => Ok(registry.get(args.id().map_err(|error| refused(out, error))?).map_err(said(out))?.clone()),
    }
}

pub fn open_design(engine: Option<&Engine>, out: Out) -> Result<(PathBuf, bool), String> {
    let missing = |cause: &str| refused(out, AxError::new(Fault::NoDesign, Some("board"), cause, "open a design, or pass board"));
    let engine = engine.ok_or_else(|| missing("no design is open"))?;
    let design = engine.design();
    let documents = design.documents();
    let doc = documents.iter().find(|doc| matches!(doc, DocId::Board)).or_else(|| documents.iter().find(|doc| matches!(doc, DocId::Screen(_))));
    let doc = doc.ok_or_else(|| missing("the open design has no board and no schematic"))?;
    Ok((design.file(*doc).to_path_buf(), !engine.modified().is_empty()))
}

pub fn test(runner: &Runner, found: &Plugin, board: &Path, unsaved: bool, args: &PluginArgs, out: Out) -> Result<Reply, String> {
    let tested = plugin::test(runner, found, board, &args.params, &args.selection).map_err(said(out))?;
    let mut report = tested.report;
    if unsaved {
        report["note"] = json!("the open design has unsaved changes; the test used the files on disk");
    }
    if tested.png.is_some() {
        report["picture"] = json!("before | after, attached");
    }
    Ok(Reply { text: out.text(&report, &[]), images: tested.png.into_iter().collect() })
}

#[derive(Default)]
pub struct Plugins {
    pub job: Option<crate::access::Job>,
    pub folder: Option<PathBuf>,
    pub imported: Option<PathBuf>,
    known: Option<(Option<PathBuf>, Registry)>,
}

impl Plugins {
    pub fn reset_project(&mut self) {
        *self = Self { job: self.job, ..Self::default() };
    }

    pub fn refresh(&mut self, project: Option<PathBuf>) -> &Registry {
        if self.known.as_ref().is_none_or(|(known, _)| *known != project) {
            let registry = Registry::new(project.as_deref());
            self.known = Some((project, registry));
        }
        let (_, registry) = self.known.as_mut().expect("the registry was made above");
        registry.refresh();
        registry
    }
}

fn project_folder(engine: Option<&Engine>) -> Option<PathBuf> {
    engine.map(|engine| engine.design().dir.clone()).filter(|dir| !dir.as_os_str().is_empty())
}

pub fn agent_name() -> String {
    std::env::var("KELVIN_AGENT_NAME").unwrap_or_else(|_| "Agent".to_owned())
}

const REPORTING: std::time::Duration = std::time::Duration::from_secs(15);

pub fn execute(plugins: &mut Plugins, engine: Option<&mut Engine>, args: Value, level: Level) -> Result<Reply, String> {
    let (args, mut out): (ExecuteArgs, Out) = parse("execute", args)?;
    if args.keep_build { out.syntax = Syntax::Do; }
    let callable = if plugins.job.is_some() { Vec::new() } else { callable(plugins.refresh(project_folder(engine.as_deref()))) };
    let nothing_open = engine.is_none();
    let mut unopened = nothing_open.then(Engine::empty);
    let engine = engine.or(unopened.as_mut()).expect("one of the two exists");
    let caller = plugins.job.map_or(Caller::Server(level), |job| Caller::Task(level, job));
    let mut script = Script::agent(args.code, caller);
    if !script.permissions.has(kelvin_plugins::Permission::BoardWrite) && plugins.job.is_some() {
        script.refill = false;
    }
    script.nothing_open = nothing_open;
    script.folder = plugins.folder.take();
    script.shell_docs = Some(external_docs);
    if let Some(value) = args.snapshot { script.params = serde_json::json!({"snapshot":value}); }
    script.author = Author::Agent { name: agent_name() };
    script.callable = callable;
    script.external = true;
    script.limits = Limits::agent();
    if let Some(left) = engine.run_job().time_left() {
        script.limits.wall = left + std::time::Duration::from_secs(1);
        script.limits.cpu = script.limits.cpu.max(left / 10);
        script.limits.grace = REPORTING;
    }
    let ran = kelvin_plugins::run(engine, script, if args.preview { Mode::Preview } else { Mode::Apply });
    plugins.imported = ran.outputs.imported.clone().filter(|_| ran.result.is_ok());
    let images = ran.outputs.picture.iter().filter(|_| ran.outputs.asked_to_show).cloned().collect();
    answer(&ran, args.preview, engine.run_changes(), out).map(|text| Reply { text, images })
}

pub fn plugin(plugins: &mut Plugins, engine: Option<&mut Engine>, args: Value, level: Level) -> Result<Reply, String> {
    let (args, out): (PluginArgs, Out) = parse("plugin", args)?;
    let project = project_folder(engine.as_deref());
    let text = |text: String| Reply { text, images: Vec::new() };
    match args.action {
        Action::List | Action::Reload => Ok(text(listing(plugins.refresh(project), out))),
        Action::Scaffold => {
            level.require(Level::Project, "plugin scaffold").map_err(|failure| failed(&failure, &[], out))?;
            let made = scaffold(project.as_deref(), &args, out)?;
            plugins.refresh(project);
            Ok(text(made))
        }
        Action::Test => {
            let found = tested(plugins.refresh(project), &args, out)?;
            let (board, unsaved) = match &args.board {
                Some(board) => (board.clone(), false),
                None => open_design(engine.as_deref(), out)?,
            };
            test(&Runner::new(Caller::Server(level)), &found, &board, unsaved, &args, out)
        }
        Action::Run => {
            let registry = plugins.refresh(project);
            let (found, callable) = (runnable(registry, &args, out)?, callable(registry));
            let engine = engine.ok_or_else(|| refused(out, AxError::new(Fault::NoDesign, None, "no design is open", "pass path in the same call: do {path: \"board.kicad_pro\", code}")))?;
            let invocation = Invocation { params: &args.params, selection: &args.selection, callable, mode: args.mode(Mode::Apply), limits: None, external: kelvin_plugins::asks_to_open(&args.params) };
            let ran = Runner::new(Caller::Server(level)).run(engine, &found, invocation).map_err(said(out))?;
            answer(&ran, args.preview, engine.run_changes(), out).map(text)
        }
    }
}

#[cfg(test)]
mod tests {
    
    
    use serde_json::json;

    use super::{PluginArgs, scaffold};
    use crate::ax::{Format, Out, Syntax};

    #[test]
    fn an_agent_cannot_scaffold_into_the_user_folder() {
        kelvin_engine::project::protect_user_settings();
        let id = format!("scaffold-refused-{}", std::process::id());
        let args: PluginArgs = serde_json::from_value(json!({ "action": "scaffold", "id": id, "scope": "user" })).unwrap();
        let refused = scaffold(None, &args, Out { format: Format::Json, syntax: Syntax::Mcp }).unwrap_err();
        assert!(refused.contains("into the project only"), "{refused}");
        assert!(!kelvin_plugins::user_plugins().join(&id).exists());
    }

}
