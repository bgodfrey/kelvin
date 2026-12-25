use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use kelvin_engine::core::{Author, Engine};
use serde_json::{Map, Value, json};

use crate::clock::{Clock, Limits, Stopper};
use crate::error::Failure;
use crate::guest::Guest;
use crate::heap::Heap;
use crate::host::HostState;
use crate::logs::LogSink;
use crate::manifest::{Manifest, Param, ParamKind, Runtime};
use crate::policy::{Caller, Level};
use crate::preview::Preview;
use crate::python;
use crate::reads::{self, PartKind};
use crate::registry::{Plugin, Scope};
use crate::run::{Mode, Outcome, Script, Session};
use crate::trust;

pub const SELECTION: &str = "@selection";

fn names(engine: &Engine, query: &str, list: &str, keys: &[&str]) -> Option<Vec<String>> {
    engine.design().board.as_ref()?;
    let listed = engine.query(query, &json!({})).ok()?;
    let rows = listed[list].as_array()?;
    Some(rows.iter().flat_map(|row| keys.iter().filter_map(|key| row[*key].as_str())).filter(|name| !name.is_empty()).map(str::to_string).collect())
}

fn known(engine: &Engine, param: &Param, name: &str) -> Result<(), Failure> {
    let (query, list, keys, what): (_, _, &[&str], _) = match param.kind {
        ParamKind::Net => ("nets", "nets", &["name"], "net"),
        ParamKind::Layer => ("layers", "layers", &["name", "user_name"], "layer"),
        _ => return Ok(()),
    };
    let Some(names) = names(engine, query, list, keys) else { return Ok(()) };
    if names.iter().any(|known| known == name) {
        return Ok(());
    }
    let wanted = name.to_lowercase();
    let mut near: Vec<&str> = names.iter().filter(|known| known.to_lowercase().contains(&wanted)).map(String::as_str).take(8).collect();
    if near.is_empty() {
        near = names.iter().map(String::as_str).take(8).collect();
    }
    Err(Failure::new("bad parameter", param.name.clone(), format!("the board has no {what} {name:?}"), format!("such as {}", near.join(", "))))
}

fn references(engine: &Engine, param: &Param, value: &Value, selection: &[String]) -> Result<Value, Failure> {
    let selected = value.as_str() == Some(SELECTION);
    let patterns = if selected { selection.to_vec() } else { reads::wanted(value)? };
    let kind = if engine.design().board.is_some() { PartKind::Footprint } else { PartKind::Symbol };
    let found = if patterns.is_empty() { Vec::new() } else { reads::parts(engine, kind, Some(&patterns))? };
    if found.is_empty() {
        let (cause, hint) = match selected {
            true => ("no part is selected".to_string(), format!("select parts, or set {} to references such as R1,C*", param.name)),
            false => (format!("{value} names no part"), "references such as R1, a list R1,C3, or globs R*".to_string()),
        };
        return Err(Failure::new("bad parameter", param.name.clone(), cause, hint));
    }
    Ok(Value::Array(found.iter().map(|part| part["reference"].clone()).collect()))
}

fn chosen_file(engine: &Engine, param: &Param, value: &Value) -> Result<Value, Failure> {
    let typed = value.as_str().unwrap_or_default().trim();
    if typed.is_empty() {
        return Ok(Value::String(String::new()));
    }
    let path = PathBuf::from(typed);
    let project = engine.design().dir.join(&path);
    let found = match path.is_absolute() || !project.is_file() {
        true => std::path::absolute(&path).unwrap_or(path),
        false => project,
    };
    if !found.is_file() {
        return Err(Failure::new("bad parameter", param.name.clone(), format!("there is no file at {}", found.display()), "give the path of a file that exists"));
    }
    Ok(Value::String(found.display().to_string()))
}

pub fn files_of_project(plugin: &Plugin, given: &Map<String, Value>, project: &Path) -> Result<Map<String, Value>, Failure> {
    let root = std::fs::canonicalize(project).ok();
    let mut named = given.clone();
    for param in plugin.manifest.params.iter().filter(|param| param.kind == ParamKind::File) {
        let value = given.get(&param.name).filter(|value| !value.is_null()).or(param.default.as_ref());
        let typed = value.and_then(Value::as_str).unwrap_or_default().trim();
        if typed.is_empty() {
            continue;
        }
        let path = project.join(typed);
        let inside = root.as_ref().zip(std::fs::canonicalize(&path).ok()).is_some_and(|(root, file)| file.starts_with(root));
        let Some(path) = std::path::absolute(&path).ok().filter(|_| inside) else {
            return Err(Failure::new(
                "not allowed for an attached agent",
                param.name.clone(),
                format!("{typed} is not a file inside the project folder"),
                "copy the file into the project folder and name it there, or ask the user to run the plugin from its panel",
            ));
        };
        named.insert(param.name.clone(), Value::String(path.display().to_string()));
    }
    Ok(named)
}

pub fn params(engine: &Engine, manifest: &Manifest, given: &Map<String, Value>, selection: &[String]) -> Result<Value, Failure> {
    if let Some(unknown) = given.keys().find(|name| !manifest.params.iter().any(|param| &param.name == *name)) {
        let known: Vec<&str> = manifest.params.iter().map(|param| param.name.as_str()).collect();
        let hint = match known.is_empty() {
            true => "the plugin takes no parameters".to_string(),
            false => format!("its parameters are {}", known.join(", ")),
        };
        return Err(Failure::new("unknown parameter", unknown.clone(), format!("{} has no parameter of this name", manifest.id), hint));
    }
    let mut out = Map::new();
    for param in &manifest.params {
        let selection_default = (param.kind == ParamKind::Ref).then(|| json!(SELECTION));
        let value = given.get(&param.name).filter(|value| !value.is_null()).or(param.default.as_ref()).or(selection_default.as_ref());
        let Some(value) = value else {
            let filled = match param.kind {
                ParamKind::Net => "\"GND\"".to_string(),
                ParamKind::Layer => "\"F.Cu\"".to_string(),
                ParamKind::LengthMm => "1.5".to_string(),
                ParamKind::Int => "1".to_string(),
                ParamKind::Bool => "true".to_string(),
                ParamKind::Choice => param.choices.first().map_or_else(|| "\"a\"".to_string(), |choice| format!("{choice:?}")),
                ParamKind::String => "\"text\"".to_string(),
                ParamKind::Ref => "\"R1\"".to_string(),
                ParamKind::File => "\"file.txt\"".to_string(),
            };
            return Err(match param.choices.is_empty() {
                true => Failure::example("missing parameter", param.name.clone(), format!("it is a {} without a default", param.kind.name()), format!("pass `{}` (a {}) in the plugin params", param.name, param.kind.name()), format!("{{{}: {filled}}}", param.name)),
                false => Failure::choices("missing parameter", param.name.clone(), format!("it is a {} without a default", param.kind.name()), format!("pass `{}` (a {}) in the plugin params", param.name, param.kind.name()), &param.choices),
            });
        };
        let mut value = param.coerce(value)?;
        if let Some(name) = value.as_str() {
            known(engine, param, name)?;
        }
        if param.kind == ParamKind::Ref {
            value = references(engine, param, &value, selection)?;
        }
        if param.kind == ParamKind::File {
            value = chosen_file(engine, param, &value)?;
        }
        out.insert(param.name.clone(), value);
    }
    Ok(Value::Object(out))
}

pub struct Runner {
    caller: Caller,
    pub(crate) stop: Stopper,
}

pub(crate) fn checked(plugin: &Plugin) -> Result<Cow<'_, Plugin>, Failure> {
    if plugin.scope != Scope::Project {
        return Ok(Cow::Borrowed(plugin));
    }
    let current = Plugin::load(&plugin.dir, Scope::Project)?;
    trust::check(&current)?;
    Ok(Cow::Owned(current))
}

pub fn asks_to_open(params: &Map<String, Value>) -> bool {
    params.get("open").is_some_and(|open| open == &Value::Bool(true) || open == "true")
}

pub struct Invocation<'a> {
    pub params: &'a Map<String, Value>,
    pub selection: &'a [String],
    pub callable: Vec<Plugin>,
    pub mode: Mode,
    pub limits: Option<Limits>,
    pub external: bool,
}

impl Runner {
    pub fn new(caller: Caller) -> Runner {
        Runner { caller, stop: Stopper::default() }
    }

    pub fn stopped_by(caller: Caller, stop: Stopper) -> Runner {
        Runner { caller, stop }
    }

    pub fn going(&self) -> Result<(), Failure> {
        match self.stop.stopped() {
            true => Err(Failure::new("cancelled", "plugin", "the run was stopped before it finished", "run it again")),
            false => Ok(()),
        }
    }

    pub fn run(&self, engine: &mut Engine, plugin: &Plugin, invocation: Invocation<'_>) -> Result<Outcome, Failure> {
        Ok(self.start(engine, plugin, invocation)?.drive(engine))
    }

    pub fn start_preview(&self, engine: &mut Engine, plugin: &Plugin, given: &Map<String, Value>, selection: &[String]) -> Result<Session, Failure> {
        let plugin = checked(plugin)?;
        let source = plugin.preview.clone().ok_or_else(|| Failure::new("no preview", plugin.manifest.id.clone(), "this plugin has no preview script", "give the plugin a preview script, or run it without preview"))?;
        let invocation = Invocation { params: given, selection, callable: Vec::new(), mode: Mode::Preview, limits: None, external: false };
        let mut script = self.script(engine, &plugin, invocation)?;
        script.source = source;
        script.file = plugin.manifest.preview.clone().unwrap_or_default();
        self.session(engine, &plugin, script, Mode::Preview)
    }

    pub fn preview(&self, engine: &mut Engine, plugin: &Plugin, given: &Map<String, Value>, selection: &[String]) -> Result<Preview, Failure> {
        let ran = self.start_preview(engine, plugin, given, selection)?.drive(engine);
        crate::preview::of(&plugin.manifest.id, &ran)
    }

    pub fn start(&self, engine: &mut Engine, plugin: &Plugin, invocation: Invocation<'_>) -> Result<Session, Failure> {
        let plugin = checked(plugin)?;
        let mode = invocation.mode;
        let script = self.script(engine, &plugin, invocation)?;
        self.session(engine, &plugin, script, mode)
    }

    fn session(&self, engine: &mut Engine, plugin: &Plugin, script: Script, mode: Mode) -> Result<Session, Failure> {
        match plugin.manifest.runtime {
            Runtime::Js => Session::start(engine, script, mode),
            Runtime::Python => {
                let logs = LogSink::new(script.limits.log_bytes);
                let clock = Arc::new(Clock::start(script.limits, script.stop.clone()));
                let state = HostState::new(engine, &script, mode, logs.clone(), clock.clone())?;
                let heap = Heap::new(script.limits.memory);
                let start = if mode == Mode::Preview { python::preview_guest } else { python::guest };
                let guest = start(plugin, &script.params, logs).map(|guest| Box::new(guest) as Box<dyn Guest>);
                Ok(Session::over(state, script, mode, clock, heap, guest))
            }
        }
    }

    fn script(&self, engine: &Engine, plugin: &Plugin, invocation: Invocation<'_>) -> Result<Script, Failure> {
        self.going()?;
        sandboxed(self.caller.level(), plugin)?;
        let manifest = &plugin.manifest;
        let params = params(engine, manifest, invocation.params, invocation.selection)?;
        let default_limits = match (manifest.runtime, plugin.scope) {
            (Runtime::Python, _) => python::limits(),
            (Runtime::Js, Scope::BuiltIn) => Limits { wall: Duration::from_secs(900), ..Limits::default() },
            (Runtime::Js, _) => Limits::default(),
        };
        let reads = manifest
            .params
            .iter()
            .filter(|param| param.kind == ParamKind::File)
            .filter_map(|param| params[&param.name].as_str().filter(|path| !path.is_empty()).map(PathBuf::from))
            .collect();
        Ok(Script {
            source: plugin.source.clone(),
            file: manifest.entry.clone(),
            params,
            label: manifest.name.clone(),
            author: Author::Agent { name: manifest.name.clone() },
            caller: self.caller,
            permissions: self.caller.plugin_permissions(&manifest.permissions),
            selection: invocation.selection.to_vec(),
            limits: invocation.limits.unwrap_or(default_limits),
            stop: self.stop.clone(),
            callable: invocation.callable,
            external: invocation.external,
            shell_docs: None,
            reads,
            refill: false,
            app: None,
        })
    }
}

pub(crate) fn sandboxed(level: Level, plugin: &Plugin) -> Result<(), Failure> {
    match plugin.manifest.runtime {
        Runtime::Python => level.require(Level::All, &plugin.manifest.id),
        Runtime::Js => Ok(()),
    }
}
