use kelvin_engine::ax::{Detail, Effects, Reason};
use kelvin_engine::core::{Applied, COMMANDS, Call, CommandError, Draft, DraftMark, Engine, Problem, ProblemKind, args::schema, autoroute_digest, call_problems, problem_sentences};
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::board_outline::board_polygon_outlines;
use serde::Deserialize;
use serde_json::{Value, json};

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use kelvin_engine::progress_reporter::ProgressReporter;

use crate::clock::{Clock, Limits};
use crate::datasheet;
use crate::error::{Failure, detail_of};
use crate::export;
use crate::facade;
use crate::logs::LogSink;
use crate::outputs::{Outputs, Reach};
use crate::outside;
use crate::panel;
use crate::policy::{self, Caller, Level, Permission, Permissions};
use crate::parts;
use crate::reads::{self, Check, PartKind};
use crate::reference;
use crate::registry::Plugin;
use crate::run::{Mode, Script};
use crate::stitch;

mod savepoint;
mod try_copper;

pub(crate) use savepoint::Savepoint;

struct Prepared {
    given: Vec<Call>,
    calls: Vec<Call>,
    nets: Vec<Option<String>>,
}

pub(crate) struct HostState {
    pub(crate) draft: Draft,
    pub(crate) permissions: Permissions,
    pub(crate) selection: Vec<String>,
    pub(crate) marks: Vec<Savepoint>,
    pub(crate) auto_refill: bool,
    pub(crate) refilled: Vec<(kelvin_engine::kiid::Kiid, String)>,
    pub(crate) reports: Vec<crate::run::Report>,
    pub(crate) callable: Vec<Plugin>,
    pub(crate) logs: LogSink,
    pub(crate) depth: u32,
    pub(crate) limits: Limits,
    pub(crate) calls: usize,
    pub(crate) changes: usize,
    pub(crate) reach: Reach,
    pub(crate) datasheets: crate::check::Datasheets,
    pub(crate) outputs: Outputs,
    pub(crate) clock: Arc<Clock>,
    pub(crate) interrupt: Option<Arc<ProgressReporter>>,
    mode: Mode,
    pub(crate) by_user: bool,
    pub(crate) attached: bool,
    pub(crate) app: Option<Value>,
    pub(crate) doubtful: bool,
    clean: DraftMark,
    sdk: std::cell::OnceCell<Vec<kelvin_engine::ax::Doc>>,
    external_help: std::cell::OnceCell<Vec<kelvin_engine::ax::Doc>>,
    shell_docs: Option<fn() -> Vec<kelvin_engine::ax::Doc>>,
}

impl HostState {
    pub(crate) fn new(engine: &mut Engine, script: &Script, mode: Mode, logs: LogSink, clock: Arc<Clock>) -> Result<HostState, Failure> {
        let draft = engine.begin_draft().map_err(|busy| Failure::new("the design is busy", &script.label, busy.to_string(), "run it again when the other run ends"))?;
        let clean = draft.mark();
        Ok(HostState {
            draft,
            permissions: script.permissions.clone(),
            selection: script.selection.clone(),
            marks: Vec::new(),
            auto_refill: script.refill && matches!(script.author, kelvin_engine::core::Author::Agent { .. }),
            refilled: Vec::new(),
            reports: Vec::new(),
            callable: script.callable.clone(),
            logs,
            depth: 0,
            limits: script.limits,
            calls: 0,
            changes: 0,
            reach: Reach { external: script.external, dry: mode == Mode::Preview, reads: script.reads.clone() },
            datasheets: Default::default(),
            outputs: Outputs::default(),
            clock,
            interrupt: None,
            mode,
            by_user: false,
            attached: matches!(script.caller, Caller::Attached(_)),
            app: script.app.clone(),
            doubtful: false,
            clean,
            sdk: Default::default(),
            external_help: Default::default(),
            shell_docs: script.shell_docs,
        })
    }

    pub(crate) fn review_target(&self, op: &str) -> Option<&'static str> {
        if self.draft.edited_since(&self.clean) || !self.permissions.has(Permission::FilesWrite) {
            return None;
        }
        writes_or_starts(op)
    }

    pub(crate) fn for_agent(&self) -> bool {
        !self.by_user && (self.mode == Mode::Park || self.attached)
    }
}

pub(crate) struct Host<'a> {
    pub(crate) engine: &'a mut Engine,
    pub(crate) state: &'a mut HostState,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mark {
    mark: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Apply {
    calls: Vec<Call>,
    #[serde(default)]
    preview: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Since {
    since: Option<String>,
}

#[derive(Deserialize)]
struct PartsOf {
    kind: PartKind,
    refs: Option<Value>,
}

#[derive(Deserialize)]
struct ZonesAt {
    points: Vec<[i64; 2]>,
}

#[derive(Deserialize)]
struct ReportOf {
    check: Check,
    #[serde(default)]
    options: Value,
}

#[derive(Deserialize)]
struct Query {
    name: String,
    #[serde(default)]
    args: Value,
}

pub(crate) fn bad_arguments(op: &str, error: &serde_json::Error) -> Failure {
    let name = reference::kelvin_name(op);
    let target = if name.is_empty() { format!("kelvin.{op}") } else { name.to_string() };
    unreadable(&target, reference::signature_of(name), error)
}

pub(crate) fn unreadable(target: &str, signature: Option<String>, error: &serde_json::Error) -> Failure {
    let said = error.to_string();
    let said = without_text(said.split(" at line ").next().unwrap_or(&said));
    let mut problem = None;
    let cause = match said.strip_prefix("missing field ") {
        Some(field) => {
            problem = Some(Problem::new(field.trim_matches('`'), ProblemKind::Missing, "the argument is required"));
            format!("{field} is missing")
        }
        None => match said.strip_prefix("unknown field ") {
            Some(field) => {
                let field = field.split(',').next().unwrap_or(field);
                problem = Some(Problem::new(field.trim_matches('`'), ProblemKind::UnknownKey, "the command has no argument of this name"));
                format!("{field} is not an argument of {target}")
            }
            None => said.to_string(),
        },
    };
    let hint = match signature {
        Some(signature) => format!("{signature}; kelvin.help({target:?}) describes each argument"),
        None => "kelvin.commands(\"words\") lists the calls and kelvin.help(name) describes each argument".to_string(),
    };
    let detail = Detail::new(Reason::BadArgument, target, Effects::UNTOUCHED).problems(problem.into_iter().collect());
    Failure::new("bad arguments", target, cause, hint).with(detail)
}

fn without_text(said: &str) -> String {
    match (said.find("string \""), said.rfind("\", expected")) {
        (Some(start), Some(end)) if end > start => format!("{}a string{}", &said[..start], &said[end + 1..]),
        _ => said.to_string(),
    }
}

pub(crate) fn parse<T: serde::de::DeserializeOwned>(op: &str, args: Value) -> Result<T, Failure> {
    T::deserialize(&args).map_err(|error| {
        let mut failure = bad_arguments(op, &error);
        if let Some(object) = args.as_object() {
            let culprit = object.keys().find(|name| {
                let mut rest = object.clone();
                rest.remove(*name);
                serde_json::from_value::<T>(Value::Object(rest)).is_ok()
            });
            if let Some(name) = culprit && !failure.cause.starts_with(&format!("`{name}`")) {
                failure.cause = format!("`{name}`: {}", failure.cause);
                if let Some(detail) = failure.detail.as_mut()
                    && detail.problems.is_empty()
                {
                    detail.total = Some(1);
                    detail.problems.push(Problem::new(name, ProblemKind::InvalidValue, failure.cause.clone()));
                }
            }
        }
        failure
    })
}

fn writes_or_starts(op: &str) -> Option<&'static str> {
    Some(match op {
        "export_fab" => "kelvin.export.fab",
        "fab_check" => "kelvin.fab.check",
        "export_ibom" => "kelvin.export.ibom",
        "export_model" => "kelvin.export.model",
        "export_render3d" => "kelvin.export.render3d",
        "export_layers" => "kelvin.export.layers",
        "panel_write" => "kelvin.panel.write",
        "part_import" => "kelvin.parts.import",
        "part_create" => "kelvin.parts.create",
        "blender_open" => "kelvin.blender.open",
        _ => return None,
    })
}

fn no_preview_download(target: &str) -> Failure {
    Failure::new(
        "preview cannot download a part",
        target,
        "an import downloads the part and keeps it in the parts cache before it can say what it would write",
        "run it without preview: true",
    )
}

fn stoppable<T>(engine: &mut Engine, stop: impl Fn() -> bool + Sync, run: impl FnOnce(&mut Engine) -> T) -> T {
    let job = engine.run_job();
    let done = AtomicBool::new(false);
    let ran = std::thread::scope(|scope| {
        let watcher = scope.spawn(|| {
            loop {
                if stop() {
                    job.cancel();
                    break;
                }
                if done.load(Ordering::Acquire) {
                    break;
                }
                std::thread::park_timeout(std::time::Duration::from_millis(5));
            }
        });
        let ran = run(engine);
        done.store(true, Ordering::Release);
        watcher.thread().unpark();
        ran
    });
    if stop() {
        engine.set_run_job(Default::default());
    }
    ran
}

pub(crate) fn plan_hint(name: &str) -> String {
    let args = policy::operation(name)
        .and_then(|op| op.args.iter().find(|def| def.required).map(|def| def.name))
        .map_or_else(|| "{...}".to_owned(), |arg| format!("{{{arg}: ...}}"));
    format!("run it as a plan step: do {{plan: [{{command: {name:?}, args: {args}}}]}}")
}

fn no_file_read(op: &policy::Operation, args: &Value, target: &str) -> Result<(), Failure> {
    match policy::read_argument(op, args) {
        Some(arg) => {
            let required = op.args.iter().any(|def| def.name == arg && def.required);
            let hint = if required { plan_hint(op.name) } else { format!("leave `{arg}` out") };
            Err(Failure::new("not allowed in a script", target, format!("`{arg}` names a file, and scripts have no file system"), hint))
        }
        None => Ok(()),
    }
}

fn unknown(name: &str, kind: &str) -> Failure {
    if let Some(doc) = kelvin_engine::ax::external_operation(name) {
        let hint = if doc.via == "plan" { plan_hint(name) } else { format!("Use {} in a standalone kelvin mcp --full-tools session.", name.replace('.', "_")) };
        return Failure::new("not allowed in a script", name, "this operation runs outside JavaScript", hint);
    }
    let command = match kind {
        "command" => Some(true),
        "query" => Some(false),
        _ => None,
    };
    if command == Some(true) && let Some((scope, noun)) = name.split_once('.') {
        let scope = match scope {
            "pcb" => "board",
            "sch" => "schematic",
            other => other,
        };
        for item in noun.strip_suffix('s').into_iter().chain(std::iter::once(noun)) {
            for verb in ["add", "place"] {
                let candidate = format!("{scope}.{verb}_{item}");
                if let Some(op) = policy::operation(&candidate)
                    && op.command && op.refusal().is_none()
                {
                    let hint = format!("To create one, use kelvin.apply({:?}, args). {}", op.name, reference::usage_hint(op.name));
                    return Failure::new("unknown command", name, "no command has this name", hint);
                }
            }
        }
    }
    let redirect = kelvin_engine::core::instead_of(name);
    if !redirect.is_empty() {
        return Failure::new(&format!("unknown {kind}"), name, format!("no {kind} has this name"), redirect.trim().to_owned());
    }
    if command.is_some() && let Some(doc) = reference::sdk(name.strip_suffix("()").unwrap_or(name))
        && doc.name.starts_with("kelvin.")
    {
        let hint = format!("{} is a script API. {}", doc.name, doc.about);
        let mut failure = Failure::new(&format!("unknown {kind}"), name, format!("no {kind} has this name"), hint).detailed(if command == Some(true) { "kelvin.apply" } else { "kelvin.query" }, Effects::UNTOUCHED);
        if let Some(detail) = &mut failure.detail {
            detail.next = Some(format!("kelvin.help({:?})", doc.name));
        }
        return failure;
    }
    let near = policy::similar(name, 5, command);
    let hint = match near.is_empty() {
        true => "kelvin.commands(\"words\") searches the names".to_string(),
        false => format!("did you mean {}? kelvin.commands(\"words\") searches the names", near.join(", ")),
    };
    Failure::new(&format!("unknown {kind}"), name, format!("no {kind} has this name"), hint)
}

impl Host<'_> {
    fn gate(&self, op: &str) -> Result<(), Failure> {
        let Some(target) = writes_or_starts(op) else { return Ok(()) };
        if self.state.mode == Mode::Preview {
            return if op == "part_import" { Err(no_preview_download(target)) } else { Ok(()) };
        }
        if self.state.for_agent() && self.state.draft.edited_since(&self.state.clean) {
            return Err(Failure::new(
                "the design changes of this run are not accepted",
                target,
                "a file written now would show a design the user has not accepted",
                "leave this call out of the run; when the user has accepted the proposal, call execute again with only this call",
            ));
        }
        Ok(())
    }

    pub fn call(&mut self, op: &str, args: Value) -> Result<Value, Failure> {
        let name = reference::kelvin_name(op);
        let operation = if name.is_empty() { op } else { name };
        self.gate(op).map_err(|failure| failure.detailed(operation, Effects::UNTOUCHED))?;
        let effects = if writes_or_starts(op).is_some() { Effects::UNKNOWN_OUTPUT } else { Effects::UNTOUCHED };
        self.dispatch(op, args).map_err(|failure| {
            let failure = failure.detailed(operation, effects);
            self.state.doubtful |= failure.detail.as_ref().is_some_and(|detail| detail.effects == Effects::UNKNOWN_OUTPUT);
            failure
        })
    }

    fn dispatch(&mut self, op: &str, args: Value) -> Result<Value, Failure> {
        let permissions = &self.state.permissions;
        match op {
            "query" => self.query(parse(op, args)?),
            "apply" => self.apply(parse(op, args)?),
            "try_copper" => self.try_candidates(try_copper::Trial::Copper, parse(op, args)?),
            "label_positions" => self.label_positions(parse(op, args)?),
            "try_labels" => self.try_candidates(try_copper::Trial::Labels, parse(op, args)?),
            "items" => {
                let filter = parse(op, args)?;
                for (_, kind) in reads::item_documents(self.engine, &filter)? {
                    permissions.require(if kind == "schematic" { Permission::SchematicRead } else { Permission::BoardRead }, "kelvin.items")?;
                }
                reads::items(self.engine, filter).map(Value::Array)
            }
            "parts" => {
                let PartsOf { kind, refs } = parse(op, args)?;
                match kind {
                    PartKind::Footprint => permissions.require(Permission::BoardRead, "kelvin.footprints")?,
                    PartKind::Symbol => permissions.require(Permission::SchematicRead, "kelvin.symbols")?,
                }
                let refs = refs.as_ref().map(reads::wanted).transpose()?;
                reads::parts(self.engine, kind, refs.as_deref()).map(Value::Array)
            }
            "pads" => {
                permissions.require(Permission::BoardRead, "kelvin.pads")?;
                let refs = args.get("refs").filter(|refs| !refs.is_null()).map(reads::wanted).transpose()?;
                reads::pads(self.engine, refs.as_deref()).map(Value::Array)
            }
            "properties" => {
                permissions.require_any_read("kelvin.properties")?;
                let resolved = self.engine.ax().resolve_query("item.properties", &args).map_err(|error| script_failure(error, "kelvin.properties"))?;
                let id = resolved["id"].as_str().unwrap_or_default();
                permissions.require(reads::document_of(self.engine, id), "kelvin.properties")?;
                reads::properties(self.engine, id)
            }
            "report" => {
                let ReportOf { check, options } = parse(op, args)?;
                match check {
                    Check::Drc => permissions.require(Permission::BoardRead, "kelvin.drc")?,
                    Check::Erc => permissions.require(Permission::SchematicRead, "kelvin.erc")?,
                }
                self.state.checked_report(self.engine, check, options)
            }
            "routing" => {
                permissions.require(Permission::BoardRead, "kelvin.inspect")?;
                reads::routing(self.engine, parse::<usize>(op, args)?.min(20))
            }
            "summary" => {
                permissions.require_any_read("kelvin.summary")?;
                facade::summary(self.engine, permissions, self.state.app.as_ref(), parse(op, args)?)
            }
            "connections" => facade::trace(self.engine, permissions, args),
            "find" => {
                if args["kind"] == "field" && self.engine.design().schematic.is_some() {
                    permissions.require(Permission::SchematicRead, "kelvin.find")?;
                }
                if args["kind"] != "field" || self.engine.design().board.is_some() {
                    permissions.require(facade::find_needs(&args), "kelvin.find")?;
                }
                facade::find(self.engine, facade::lengths("kelvin.find", args)?)
            }
            "item" => {
                permissions.require_any_read("kelvin.item")?;
                facade::item(self.engine, permissions, parse(op, args)?)
            }
            "near" => {
                permissions.require(Permission::BoardRead, "kelvin.near")?;
                facade::near(self.engine, parse(op, facade::lengths("kelvin.near", args)?)?)
            }
            "measure" => {
                permissions.require(Permission::BoardRead, "kelvin.measure")?;
                facade::measure(self.engine, parse(op, facade::lengths("kelvin.measure", args)?)?)
            }
            "measure_neck" => {
                permissions.require(Permission::BoardRead, "kelvin.measure.neck")?;
                facade::neck(self.engine, parse(op, args)?)
            }
            "measure_coverage" => {
                permissions.require(Permission::BoardRead, "kelvin.measure.coverage")?;
                facade::coverage(self.engine, parse(op, facade::lengths("kelvin.measure.coverage", args)?)?)
            }
            "lib_find" => {
                permissions.require_any_read("kelvin.lib.find")?;
                facade::lib_find(self.engine, parse(op, args)?)
            }
            "lib_symbol" => {
                permissions.require_any_read("kelvin.lib.symbol")?;
                facade::lib_symbol(self.engine, parse(op, args)?)
            }
            "lib_footprint" => {
                permissions.require_any_read("kelvin.lib.footprint")?;
                facade::lib_footprint(self.engine, parse(op, args)?)
            }
            "lib_pick" => {
                permissions.require_any_read("kelvin.lib.pick")?;
                facade::lib_pick(self.engine, parse(op, args)?)
            }
            "lib_libraries" => {
                permissions.require_any_read("kelvin.lib.libraries")?;
                facade::lib_libraries(self.engine, parse(op, args)?)
            }
            "rules" => {
                permissions.require(Permission::BoardRead, "kelvin.rules")?;
                facade::rules(self.engine, parse(op, args)?)
            }
            "drc_local" => {
                permissions.require(Permission::BoardRead, "kelvin.drc.local")?;
                facade::drc_local(self.engine, parse(op, facade::lengths("kelvin.drc.local", args)?)?)
            }
            "review" => {
                permissions.require(Permission::BoardRead, "kelvin.review")?;
                facade::review(self.engine, parse(op, facade::lengths("kelvin.review", args)?)?)
            }
            "stitch_plan" => {
                permissions.require(Permission::BoardRead, "kelvin.board.stitchPlan")?;
                stitch::stitch_plan(self.engine, parse(op, args)?)
            }
            "pours" => {
                permissions.require(Permission::BoardRead, "kelvin.board.pours")?;
                let net = args["net"].as_str().unwrap_or_default().to_string();
                stitch::pours(self.engine, &net)
            }
            "export_fab" => {
                permissions.require(Permission::BoardRead, "kelvin.export.fab")?;
                permissions.require(Permission::FilesWrite, "kelvin.export.fab")?;
                let args = parse(op, args)?;
                export::fab(self.engine, &self.state.reach, &mut self.state.outputs, args)
            }
            "fab_check" => {
                let args: export::FabCheckArgs = parse(op, args)?;
                permissions.require(Permission::BoardRead, "kelvin.fab.check")?;
                permissions.require(Permission::FilesRead, "kelvin.fab.check")?;
                if args.picture {
                    permissions.require(Permission::FilesWrite, "kelvin.fab.check")?;
                }
                export::fab_check(self.engine, &self.state.reach, &mut self.state.outputs, args)
            }
            "export_ibom" => {
                permissions.require(Permission::BoardRead, "kelvin.export.ibom")?;
                permissions.require(Permission::FilesWrite, "kelvin.export.ibom")?;
                let args = parse(op, args)?;
                export::ibom(self.engine, &self.state.reach, &mut self.state.outputs, args)
            }
            "export_model" => {
                permissions.require(Permission::BoardRead, "kelvin.export.model")?;
                permissions.require(Permission::FilesWrite, "kelvin.export.model")?;
                let args = parse(op, args)?;
                export::model(self.engine, &self.state.reach, &mut self.state.outputs, args)
            }
            "export_layers" => {
                permissions.require(Permission::BoardRead, "kelvin.export.layers")?;
                permissions.require(Permission::FilesWrite, "kelvin.export.layers")?;
                let args = parse(op, args)?;
                export::layers(self.engine, &self.state.reach, &mut self.state.outputs, args)
            }
            "export_render3d" => {
                permissions.require(Permission::BoardRead, "kelvin.export.render3d")?;
                permissions.require(Permission::FilesWrite, "kelvin.export.render3d")?;
                let args = parse(op, args)?;
                export::render3d(self.engine, &self.state.reach, &mut self.state.outputs, args)
            }
            "panel_plan" => {
                permissions.require(Permission::BoardRead, "kelvin.panel.plan")?;
                if args["also"].as_str().is_some_and(|also| !also.is_empty()) {
                    permissions.require(Permission::FilesRead, "kelvin.panel.plan")?;
                }
                panel::planned(self.engine, &self.state.reach, parse(op, args)?)
            }
            "panel_write" => {
                permissions.require(Permission::BoardRead, "kelvin.panel.write")?;
                permissions.require(Permission::FilesWrite, "kelvin.panel.write")?;
                if args["also"].as_str().is_some_and(|also| !also.is_empty()) {
                    permissions.require(Permission::FilesRead, "kelvin.panel.write")?;
                }
                let args = parse(op, args)?;
                panel::write(self.engine, &self.state.reach, &mut self.state.outputs, args)
            }
            "datasheet" => {
                permissions.require(Permission::FilesRead, "kelvin.parts.specFromDatasheet")?;
                let args = parse(op, args)?;
                parts::datasheet(self.engine, &self.state.reach, &mut self.state.datasheets.pages, permissions, args)
            }
            "datasheet_read" => {
                permissions.require(Permission::FilesRead, "kelvin.datasheet")?;
                let args = parse(op, args)?;
                datasheet::datasheet(self.engine, &self.state.reach, &mut self.state.datasheets.pages, permissions, args)
            }
            "part_import" => {
                permissions.require(Permission::Network, "kelvin.parts.import")?;
                permissions.require(Permission::FilesWrite, "kelvin.parts.import")?;
                let args = parse(op, args)?;
                parts::import(self.engine, &mut self.state.outputs, args)
            }
            "editor_sheet" => {
                permissions.require(Permission::BoardRead, "kelvin.lib.create")?;
                permissions.require(Permission::SchematicRead, "kelvin.lib.create")?;
                Ok(parts::editor_sheet(self.engine, &mut self.state.outputs, parse(op, args)?))
            }
            "part_create" => {
                permissions.require(Permission::FilesWrite, "kelvin.parts.create")?;
                let args = parse(op, args)?;
                parts::create(self.engine, &self.state.reach, &mut self.state.outputs, args)
            }
            "sim_run" => {
                permissions.require(Permission::SchematicRead, "kelvin.sim.run")?;
                permissions.require(Permission::ProgramsOpen, "kelvin.sim.run")?;
                let args: crate::sim::SimRun = parse(op, args)?;
                let (clock, interrupt, job) = (self.state.clock.clone(), self.state.interrupt.clone(), self.engine.run_job());
                crate::sim::run(self.engine, args, move || job.cancelled() || interrupt.as_ref().is_some_and(|reporter| reporter.is_cancelled()) || clock.must_interrupt())
            }
            "blender_open" => {
                permissions.require(Permission::ProgramsOpen, "kelvin.blender.open")?;
                permissions.require(Permission::FilesWrite, "kelvin.blender.open")?;
                let args = parse(op, args)?;
                let may_start = !self.state.for_agent();
                export::blender(self.engine, &self.state.reach, may_start, &mut self.state.outputs, args)
            }
            "intent" => crate::intent::run(permissions, self.engine, &self.state.reach, &mut self.state.outputs, args),
            "commands" => Ok(self.commands(args["filter"].as_str().unwrap_or_default())),
            "help" => help(args["name"].as_str().unwrap_or_default(), self.state),
            "outline" => self.outline(),
            "selection" => Ok(json!(self.state.selection)),
            "plugins" => Ok(json!(self.state.callable.iter().map(|plugin| json!({ "id": plugin.manifest.id, "name": plugin.manifest.name, "description": plugin.manifest.description, "params": plugin.manifest.params })).collect::<Vec<_>>())),
            "zones_at" => {
                permissions.require(Permission::BoardRead, "kelvin.board.zonesAt")?;
                let ZonesAt { points } = parse(op, args)?;
                reads::zones_at(self.engine, &points)
            }
            "build_failure" => {
                self.state.outputs.build_failure.get_or_insert(parse(op, args)?);
                Ok(Value::Null)
            }
            "mark" => {
                self.state.marks.push(self.state.savepoint());
                Ok(json!(self.state.marks.len() - 1))
            }
            "release" => {
                self.mark_index(parse(op, args)?)?;
                self.state.marks.pop();
                Ok(Value::Null)
            }
            "checkpoint" => {
                permissions.require_any_read("kelvin.checkpoint")?;
                let Named { name } = parse(op, args)?;
                self.engine.checkpoint_draft(&mut self.state.draft, &name);
                Ok(Value::Null)
            }
            "changes" => {
                for (needed, held) in [(Permission::BoardRead, self.engine.design().board.is_some()), (Permission::SchematicRead, self.engine.design().schematic.is_some())] {
                    if held {
                        permissions.require(needed, "kelvin.changes")?;
                    }
                }
                let Since { since } = parse(op, args)?;
                kelvin_engine::ax::changes::since(self.engine, since.as_deref(), Some(&self.state.draft)).map_err(|error| script_failure(error, "kelvin.changes"))
            }
            "rewind" => {
                let index = self.mark_index(parse(op, args)?)?;
                let mark = self.state.marks.remove(index);
                self.state.rewind(self.engine, mark);
                Ok(Value::Null)
            }
            other => crate::check::call(other, self.engine, &mut self.state, args).unwrap_or_else(|| Err(Failure::choices("unknown operation", other, "the kelvin object has no such operation", "call an operation of the kelvin object; kelvin.commands(\"words\") searches them by words", &policy::similar(other, 8, None)))),
        }
    }

    fn mark_index(&self, Mark { mark }: Mark) -> Result<usize, Failure> {
        if mark.checked_add(1) != Some(self.state.marks.len()) {
            return Err(Failure::example("bad savepoint", "kelvin.attempt", "attempts must end in the reverse order of their start", "end the newest attempt first", "kelvin.attempt(() => { /* the work */ })"));
        }
        Ok(mark)
    }

    fn query(&mut self, query: Query) -> Result<Value, Failure> {
        let Some(op) = policy::operation(&query.name) else { return Err(unknown(&query.name, "query")) };
        if op.command {
            return Err(Failure::new("not a query", op.name, "it is a command that changes the design", format!("use kelvin.apply({{command: {:?}, args: {{...}}}})", op.name)));
        }
        match op.reads() {
            Some(permission) => self.state.permissions.require(permission, op.name)?,
            None => self.state.permissions.require_any_read(op.name)?,
        }
        if let Some(permission) = op.also_reads() {
            self.state.permissions.require(permission, op.name)?;
        }
        if let Some(reason) = op.refusal() {
            return Err(Failure::new("not allowed in a script", op.name, reason, &plan_hint(op.name)));
        }
        let given = if query.args.is_null() { json!({}) } else { query.args };
        let args = self.engine.ax().resolve_query(op.name, &given).map_err(|error| script_failure(error, "kelvin.query"))?;
        no_file_read(&op, &args, op.name)?;
        for permission in reads::query_needs(self.engine, op.name, &args)? {
            self.state.permissions.require(permission, op.name)?;
        }
        let value = self.engine.query(op.name, &args).map_err(|error| {
            let cause = error.to_string();
            let hint = argument_hint(&cause, &args).unwrap_or_else(|| reference::usage_hint(op.name));
            Failure::new("query failed", op.name, cause, hint).with(Detail::command(&error, op.name))
        })?;
        Ok(kelvin_engine::ax::answer(op.name, &args, reads::within(&self.state.permissions, op.name, value)))
    }

    fn prepare(&mut self, mut apply: Apply) -> Result<Prepared, Failure> {
        for (index, call) in apply.calls.iter().enumerate() {
            let target = format!("calls[{index}] {}", call.command);
            let Some(def) = COMMANDS.iter().find(|def| def.name == call.command) else {
                return Err(match policy::operation(&call.command) {
                    Some(op) if !op.command => Failure::new("not a command", target, "it is a query", format!("use kelvin.query({:?}, {{...}})", op.name)),
                    Some(op) => Failure::new("not allowed in a script", target, op.refusal().unwrap_or("it works outside the design"), &plan_hint(op.name)),
                    None => Failure { target, ..unknown(&call.command, "command") },
                });
            };
            if let Some(reason) = policy::refusal(def.effects, def.args) {
                return Err(Failure::new("not allowed in a script", target, reason, &plan_hint(def.name)));
            }
        }
        let mut asked_nets = crate::sugar::rewrite(&mut apply.calls);
        crate::anchors::named_pads(self.engine, &mut apply.calls)?;
        crate::sugar::expand_routes(&mut apply.calls, &mut asked_nets)?;
        let calls = self.engine.ax().resolve(&apply.calls).map_err(|error| script_failure(error, "kelvin.apply"))?;
        for (index, call) in calls.iter().enumerate() {
            if let Some(op) = policy::operation(&call.command) {
                let target = format!("calls[{index}] {}", call.command);
                let needed = policy::level_for(&op, &call.args);
                if let Some(level) = self.state.permissions.level()
                    && !(apply.preview && needed <= Level::Design)
                {
                    level.require(needed, &target)?;
                }
                no_file_read(&op, &call.args, &target)?;
                if self.state.for_agent() {
                    outside::worksheet_inside(&op, &call.args, &target)?;
                }
            }
        }
        if let Some(failure) = invalid_calls(&calls, &apply.calls) {
            return Err(failure);
        }
        Ok(Prepared { given: apply.calls, calls, nets: asked_nets })
    }

    fn extend(&mut self, given: &[Call], calls: &[Call], preview: bool) -> Result<Applied, Failure> {
        let mark = self.state.draft.mark();
        let (clock, interrupt) = (self.state.clock.clone(), self.state.interrupt.clone());
        let stop = || interrupt.as_ref().is_some_and(|interrupt| interrupt.is_cancelled()) || clock.must_interrupt();
        let draft = &mut self.state.draft;
        self.engine.run_job().set_previewing(preview);
        let applied = stoppable(self.engine, || clock.stopped(), |engine| engine.extend_draft_until(draft, calls, &stop)).map_err(|error| {
            let cause = error.error.to_string();
            let given = given.get(error.index).map_or(&Value::Null, |call| &call.args);
            let hint = argument_hint(&cause, given).unwrap_or_else(|| match &error.error {
                _ if cause.contains("the pair does not fit") => "the pair router starts straight or at 45 degrees from a pad: give waypoints that lie on those lines, or route each net with board.route {from, to, net}".to_string(),
                CommandError::UnknownItem(_) => "ids come from kelvin.footprints(), kelvin.items() or the diff of an earlier apply".to_string(),
                _ => reference::usage_hint(&error.command),
            });
            let mut detail = Detail::command(&error.error, &error.command);
            detail.problems = detail.problems.into_iter().map(|problem| problem.under(&format!("calls[{}].args", error.index))).collect();
            Failure::new("command failed", format!("calls[{}] {}", error.index, error.command), cause, hint).with(detail)
        })?;
        let allowed = if preview {
            self.state.permissions.require_reads(self.engine, "kelvin.apply", &applied.diff)
        } else {
            self.state.permissions.require_writes(self.engine, "kelvin.apply", &applied.diff)
        };
        if let Err(denied) = allowed {
            self.engine.rewind_draft(&mut self.state.draft, mark);
            return Err(denied);
        }
        Ok(applied)
    }

    fn apply(&mut self, apply: Apply) -> Result<Value, Failure> {
        let limit = self.state.limits.changes;
        if self.state.changes + apply.calls.len() > limit {
            return Err(Failure::new(
                "too many changes",
                "kelvin.apply",
                format!("this apply would bring the run to {} commands; a run applies at most {limit}", self.state.changes + apply.calls.len()),
                "split the work into several runs",
            ));
        }
        self.state.changes += apply.calls.len();
        if apply.calls.is_empty() {
            return Err(Failure::example("nothing to apply", "kelvin.apply", "the list of calls is empty", "pass at least one call in the list", "kelvin.apply([{command: \"item.move\", args: {ids: [\"R1\"], dx: mm(1)}}])"));
        }
        let preview = apply.preview;
        let Prepared { given, calls, nets } = self.prepare(apply)?;
        let mark = self.state.draft.mark();
        let old = self.engine.design().board.as_ref().map(|(_, board)| board.clone());
        let applied = self.extend(&given, &calls, preview)?;
        if let Err(wrong) = crate::sugar::check_nets(self.engine, &given, &nets, &applied) {
            self.engine.rewind_draft(&mut self.state.draft, mark);
            return Err(wrong);
        }
        let warnings = old.as_ref().map_or_else(Vec::new, |old| kelvin_engine::ax::net_warnings(old, self.engine, &applied.diff, &calls));
        let touched = old.as_ref().and_then(|old| kelvin_engine::ax::touched_box(old, self.engine, &applied.diff));
        if preview {
            self.engine.rewind_draft(&mut self.state.draft, mark);
        }
        if !preview {
            let mut cursor = 0;
            for call in &calls {
                if !crate::digest::reports(&call.command) {
                    continue;
                }
                let hit = applied
                    .output
                    .iter()
                    .enumerate()
                    .skip(cursor)
                    .find_map(|(index, output)| crate::digest::digest(&call.command, output).map(|(name, value)| (index, name, value, output.clone())));
                if let Some((index, name, value, output)) = hit {
                    cursor = index + 1;
                    self.state.reports.push(crate::run::Report { command: name.to_string(), digest: value, output });
                }
            }
        }
        let mut cursor = 0;
        for call in &calls {
            if call.command != "board.autoroute" {
                continue;
            }
            let hit = applied.output.iter().enumerate().skip(cursor).find_map(|(index, output)| output.get("connections").map(|_| (index, output)));
            if let Some((index, output)) = hit {
                cursor = index + 1;
                self.state.outputs.autoroute.push(autoroute_digest(output, crate::report::AUTOROUTE_ROWS));
            }
        }
        let mut value = serde_json::to_value(applied).expect("engine results serialize");
        if !warnings.is_empty() {
            value["warnings"] = json!(warnings);
        }
        if let Some(area) = touched {
            let mm = |nm: i32| kelvin_engine::ax::mm(nm.into());
            value["touched"] = json!([mm(area.left()), mm(area.top()), mm(area.right()), mm(area.bottom())]);
        }
        Ok(value)
    }

    fn commands(&self, filter: &str) -> Value {
        match filter.trim() {
            "" => json!(reference::groups()),
            filter => json!(reference::operations(filter)),
        }
    }

    fn outline(&mut self) -> Result<Value, Failure> {
        self.state.permissions.require(Permission::BoardRead, "kelvin.board.outline")?;
        let Some((_, board)) = self.engine.design().board.as_ref() else {
            return Err(Failure::example("no board", "kelvin.board.outline", "the open design has no board", "open a design with a board first; kelvin.summary() shows what is open", "kelvin.summary()"));
        };
        let (closed, set) = board_polygon_outlines(board, false);
        let points = |chain: &kelvin_engine::geom::shape_line_chain::ShapeLineChain| -> Vec<[i32; 2]> { chain.cpoints().iter().map(|&V2 { x, y }| [x, y]).collect() };
        let polygons: Vec<Value> = set
            .cpolygons()
            .iter()
            .map(|polygon| {
                let mut chains = polygon.iter();
                json!({
                    "outline": chains.next().map(&points).unwrap_or_default(),
                    "holes": chains.map(&points).collect::<Vec<_>>(),
                })
            })
            .collect();
        Ok(json!({ "closed": closed, "polygons": polygons }))
    }
}

fn script_failure(error: kelvin_engine::ax::AxError, call: &str) -> Failure {
    let fault = serde_json::to_value(error.error).ok().and_then(|fault| fault.as_str().map(str::to_owned)).unwrap_or_else(|| "bad argument".to_owned());
    let detail = detail_of(&error, call);
    Failure::new(&fault, error.target.unwrap_or_else(|| call.to_owned()), error.cause, error.hint).with(detail)
}

fn invalid_calls(calls: &[Call], given: &[Call]) -> Option<Failure> {
    let mut first = None;
    let mut flawed = 0;
    let mut problems = Vec::new();
    for (index, call) in calls.iter().enumerate() {
        let found = call_problems(call);
        if found.is_empty() {
            continue;
        }
        first.get_or_insert_with(|| (index, CommandError::from_problems(found.clone())));
        flawed += 1;
        problems.extend(found.into_iter().map(|problem| problem.under(&format!("calls[{index}].args"))));
    }
    let (index, error) = first?;
    let command = &calls[index].command;
    let cause = if flawed == 1 { error.to_string() } else { problem_sentences(&problems) };
    let hint = argument_hint(&cause, given.get(index).map_or(&Value::Null, |call| &call.args)).unwrap_or_else(|| reference::usage_hint(command));
    let detail = Detail::new(Reason::BadArgument, command, Effects::UNTOUCHED).problems(problems);
    Some(Failure::new("command failed", format!("calls[{index}] {command}"), cause, hint).with(detail))
}

fn argument_hint(cause: &str, args: &Value) -> Option<String> {
    if cause.contains("expected an integer, found") && cause.rsplit("found ").next().is_some_and(|found| found.contains('.')) {
        return Some("kelvin.query and kelvin.apply take lengths and positions in whole nanometres: write mm(117.5) or \"117.5mm\", not 117.5".to_string());
    }
    if cause.contains("is already on the board at (") {
        let reference = args.get("reference").and_then(Value::as_str).map(str::to_owned).unwrap_or_else(|| cause.rsplit("The argument 'reference': ").next().unwrap_or_default().split(" is already").next().unwrap_or_default().to_string());
        return Some(format!("kelvin.apply([{{command: \"item.move\", args: {{ids: [{reference:?}], dx: mm(1)}}}}]) moves the part that is there; or place this one with another reference"));
    }
    if !(cause.contains("is not an item id") || cause.contains("is no longer in the design")) {
        return None;
    }
    let is_uuid = |text: &str| text.len() == 36 && text.bytes().filter(|&b| b == b'-').count() == 4;
    let named = args.as_object()?.values().flat_map(|value| value.as_array().cloned().unwrap_or_else(|| vec![value.clone()])).find_map(|value| value.as_str().filter(|text| !is_uuid(text)).map(str::to_string))?;
    Some(format!("a name is not read in this place, which takes a UUID: kelvin.footprint({named:?}).id gives a footprint's id, kelvin.items({{kind, box}}) any item's"))
}

fn help(name: &str, state: &HostState) -> Result<Value, Failure> {
    let name = name.trim();
    let name = name.strip_suffix("()").unwrap_or(name);
    let Some(op) = policy::operation(name) else {
        if let Some(doc) = kelvin_engine::ax::external_operation(name) {
            let refused = if doc.via == "plan" { "Use a do plan outside the script." } else { "Requires a standalone MCP session started with --full-tools." };
            return Ok(json!({"name":name, "kind":doc.via, "about":doc.about, "args":doc.args, "refused":refused, "guide":kelvin_engine::ax::operation_guide(name)}));
        }
        if (name.starts_with("kelvin ") || name == "job.run" || name.starts_with("ipc.") || name.starts_with("pcbnew."))
            && let Some(docs) = state.shell_docs
            && let Some(doc) = state.external_help.get_or_init(docs).iter().find(|doc| doc.name == name)
        {
            let refused = match doc.via {
                "plan" => "Use a standalone do plan outside the script.",
                "ipc" => "Use the IPC API outside the script.",
                "python" => "Use this function in a Python plugin with import pcbnew.",
                _ => "Run this in the shell outside the script.",
            };
            return Ok(json!({"name":name, "kind":doc.via, "about":doc.about, "args":doc.args, "refused":refused}));
        }
        if name.starts_with("pcbnew.") {
            return Err(Failure::new("unknown Python function", name, "Class members use the Python index.", "Search for pcbnew.Class.method or run kelvin plugin api --python NAME."));
        }
        if matches!(name, "kelvin.parts.datasheet" | "parts.datasheet") {
            let mut entry = help("kelvin.parts.specFromDatasheet", state)?;
            entry["deprecated"] = json!("kelvin.parts.datasheet is a deprecated alias; call kelvin.parts.specFromDatasheet. kelvin.datasheet reads the text of a PDF.");
            return Ok(entry);
        }
        return match reference::sdk_entry(state.sdk.get_or_init(reference::docs), name) {
            Some(doc) => {
                let kind = if doc.name.starts_with(char::is_uppercase) { "type" } else { "script api" };
                let mut entry = json!({"name":doc.name,"kind":kind,"about":doc.about});
                if let Some(guide) = kelvin_engine::ax::operation_guide(&doc.name) {
                    entry["guide"] = json!(guide);
                }
                if let Some(fields) = reference::spec_fields(&doc.name) {
                    entry["spec"] = json!(fields);
                }
                if kind == "script api" && let Some(signature) = reference::doc_signature(doc) {
                    entry["signature"] = json!(signature);
                }
                Ok(entry)
            }
            None => Err(unknown(name, "command or query")),
        };
    };
    let mut help = json!({
        "name": op.name,
        "kind": if op.command { "command" } else { "query" },
        "title": op.title,
        "description": op.description,
        "args": schema(op.args),
    });
    if let Some(reason) = op.refusal() {
        help["refused"] = json!(format!("scripts cannot call it: {reason}"));
    } else if let Some(file) = op.args.iter().find(|arg| arg.required && arg.file == Some(kelvin_engine::core::FileArg::Reads)) {
        help["refused"] = json!(format!("{} reads a file. {}", file.name, plan_hint(name)));
    } else if kelvin_engine::ax::stages_files(name, op.effects) {
        help["refused"] = json!(format!("Scripts cannot commit file writes. {}", plan_hint(name)));
    }
    if let Some(text) = crate::sugar::text_for(op.name) {
        help["description"] = json!(format!("{} {text}", op.description));
    }
    if let Some(guide) = kelvin_engine::ax::operation_guide(op.name) {
        help["guide"] = json!(guide);
    }
    Ok(help)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_plugin_stop_cancels_the_running_job_and_leaves_the_next_call_a_fresh_one() {
        let mut engine = crate::tests_agent::engine("plugin-stop-job");
        let running = stoppable(&mut engine, || true, |engine| engine.run_job());
        assert_eq!(running.stopped_because(), Some("stopped"));
        assert!(!engine.run_job().cancelled());
    }

    #[test]
    fn an_argument_hint_names_only_calls_the_script_api_declares() {
        let hints = [
            argument_hint("The argument 'x': expected an integer, found 117.5.", &json!({})).unwrap(),
            argument_hint("The argument 'id': 'U1' is not an item id.", &json!({ "id": "U1" })).unwrap(),
        ];
        assert!(hints[0].contains("kelvin.apply") && hints[0].contains("mm(117.5)"), "{}", hints[0]);
        assert!(hints[1].contains("kelvin.footprint(\"U1\").id"), "{}", hints[1]);
        let declared: Vec<String> = reference::docs().into_iter().map(|doc| doc.name).collect();
        let named: Vec<&str> = hints.iter().flat_map(|hint| hint.match_indices("kelvin.").map(|(at, _)| hint[at..].split(|c: char| !(c.is_alphanumeric() || c == '.')).next().unwrap())).collect();
        assert_eq!(named.len(), 4, "{named:?}");
        for name in named {
            assert!(declared.iter().any(|known| known == name), "{name}");
        }
        assert_eq!(argument_hint("no net has this name", &json!({ "net": "GND" })), None);
        let duplicate = argument_hint("The argument 'reference': U3 is already on the board at (12, 8.5) mm; item.move moves it, or give another reference", &json!({ "reference": "U3" })).unwrap();
        assert!(duplicate.contains("item.move") && duplicate.contains("\"U3\""), "{duplicate}");
    }
}
