use std::path::{Component, Path, PathBuf};

use kelvin_engine::core::{ArgDef, COMMANDS, Diff, Effect, Engine, FileArg, PROJECT_OPS, QUERIES, ReadScope, VCS_COMMANDS, VCS_QUERIES, import_stays_inside};
use kelvin_engine::project::create::new_project_file;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::Failure;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Permission {
    #[serde(rename = "board.read")]
    BoardRead,
    #[serde(rename = "board.write")]
    BoardWrite,
    #[serde(rename = "schematic.read")]
    SchematicRead,
    #[serde(rename = "schematic.write")]
    SchematicWrite,
    #[serde(rename = "project.write")]
    ProjectWrite,
    #[serde(rename = "files.read")]
    FilesRead,
    #[serde(rename = "files.write")]
    FilesWrite,
    #[serde(rename = "network")]
    Network,
    #[serde(rename = "programs.open")]
    ProgramsOpen,
}

impl Permission {
    pub fn name(self) -> &'static str {
        match self {
            Permission::BoardRead => "board.read",
            Permission::BoardWrite => "board.write",
            Permission::SchematicRead => "schematic.read",
            Permission::SchematicWrite => "schematic.write",
            Permission::ProjectWrite => "project.write",
            Permission::FilesRead => "files.read",
            Permission::FilesWrite => "files.write",
            Permission::Network => "network",
            Permission::ProgramsOpen => "programs.open",
        }
    }

    pub fn is_reach(self) -> bool {
        matches!(self, Permission::FilesRead | Permission::FilesWrite | Permission::Network | Permission::ProgramsOpen)
    }
}

const GATE: &str = include_str!("policy_gate.txt");

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Read,
    Design,
    #[default]
    Project,
    All,
}

impl Level {
    const EVERY: [Level; 4] = [Level::Read, Level::Design, Level::Project, Level::All];

    pub fn name(self) -> &'static str {
        match self {
            Level::Read => "read",
            Level::Design => "design",
            Level::Project => "project",
            Level::All => "all",
        }
    }

    pub fn parse(word: &str) -> Result<Level, String> {
        Level::EVERY.into_iter().find(|level| level.name() == word).ok_or_else(|| format!("{word:?} is not a level; the levels are read, design, project and all"))
    }

    pub fn permissions(self) -> Permissions {
        use Permission::{BoardRead, BoardWrite, FilesRead, FilesWrite, Network, ProgramsOpen, ProjectWrite, SchematicRead, SchematicWrite};
        let mut list = vec![BoardRead, SchematicRead, FilesRead];
        if self >= Level::Design {
            list.extend([BoardWrite, SchematicWrite]);
        }
        if self >= Level::Project {
            list.extend([ProjectWrite, FilesWrite]);
        }
        if self >= Level::All {
            list.extend([Network, ProgramsOpen]);
        }
        Permissions { list, level: Some(self), task: None, task_output: None }
    }

    pub fn require(self, needed: Level, target: &str) -> Result<(), Failure> {
        if self >= needed {
            return Ok(());
        }
        let error = match needed {
            Level::Read => "needs level read",
            Level::Design => "needs level design",
            Level::Project => "needs level project",
            Level::All => "needs level all",
        };
        Err(Failure::new(
            error,
            target,
            format!("this session runs at level {}", self.name()),
            format!("ask the user to start the server with `kelvin mcp --level {}`; a project's .kelvin/agent-level can hold it lower", needed.name()),
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Job {
    Read,
    Brief,
    Schematic,
    Parts,
    Layout,
    Case,
    Firmware,
    Design,
    Whole,
}

impl Job {
    pub fn name(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Brief => "brief",
            Self::Schematic => "schematic",
            Self::Parts => "parts",
            Self::Layout => "layout",
            Self::Case => "case",
            Self::Firmware => "firmware",
            Self::Design => "design",
            Self::Whole => "whole",
        }
    }

    pub fn parse(word: &str) -> Result<Self, String> {
        Self::deserialize(Value::String(word.to_owned())).map_err(|error| format!("invalid job: {error}"))
    }

    pub fn narrow(self, helper: Self) -> Self {
        match (self, helper) {
            (Self::Whole, _) => helper,
            (_, Self::Whole) => self,
            (Self::Design, Self::Schematic | Self::Layout) => helper,
            (Self::Schematic | Self::Layout, Self::Design) => self,
            _ if self == helper => self,
            _ => Self::Read,
        }
    }

    pub fn folder(self) -> Option<&'static str> {
        match self {
            Self::Parts => Some(".kelvin/parts"),
            Self::Brief | Self::Whole => Some(".kelvin/brief"),
            Self::Case => Some("case"),
            Self::Firmware => Some("firmware"),
            _ => None,
        }
    }

    pub fn allows_document(self, doc: kelvin_engine::core::DocId) -> bool {
        use kelvin_engine::core::DocId;
        match doc {
            DocId::Board => matches!(self, Self::Layout | Self::Design | Self::Whole),
            DocId::Screen(_) => matches!(self, Self::Schematic | Self::Design | Self::Whole),
            _ => false,
        }
    }

    pub fn sets_project(self) -> bool {
        matches!(self, Self::Layout | Self::Schematic | Self::Design | Self::Whole)
    }

    pub fn ceiling(self) -> Level {
        if self == Self::Read { Level::Read } else { Level::Project }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Caller {
    User,
    Server(Level),
    Task(Level, Job),
    Attached(Level),
}

impl Caller {
    pub fn level(self) -> Level {
        match self {
            Caller::User => Level::All,
            Caller::Task(level, job) => level.min(job.ceiling()),
            Caller::Server(level) | Caller::Attached(level) => level,
        }
    }

    pub fn permissions(self) -> Permissions {
        match self {
            Caller::User => Permissions::all(),
            Caller::Task(_, job) => {
                let mut permissions = self.level().permissions();
                if self.level() == Level::Design && job.sets_project() {
                    permissions.list.push(Permission::ProjectWrite);
                }
                permissions.task = Some(job);
                permissions.task_output = job.folder();
                permissions.list.retain(|permission| match permission {
                    Permission::BoardWrite => matches!(job, Job::Layout | Job::Design | Job::Whole),
                    Permission::SchematicWrite => matches!(job, Job::Schematic | Job::Design | Job::Whole),
                    Permission::ProjectWrite => job.sets_project(),
                    Permission::FilesWrite => matches!(job, Job::Design | Job::Whole),
                    _ => true,
                });
                permissions
            }
            Caller::Server(level) | Caller::Attached(level) => level.permissions(),
        }
    }

    pub(crate) fn plugin_permissions(self, listed: &[Permission]) -> Permissions {
        if matches!(self, Caller::Task(..)) {
            return Permissions::of(listed).within(&self.permissions());
        }
        match self.level() {
            Level::All => Permissions::of(listed),
            level => Permissions::of(listed).within(&level.permissions()),
        }
    }
}

pub fn level_for(op: &Operation, args: &Value) -> Level {
    let row = GATE.lines().find(|line| line.split(" | ").next() == Some(op.name));
    let listed = row.and_then(|line| line.rsplit(" | ").next()).and_then(|word| Level::parse(word).ok());
    let level = listed.unwrap_or(if op.command { Level::Design } else { Level::Read });
    let touches_files = op.args.iter().any(|def| matches!(def.file, Some(FileArg::Reads | FileArg::Path)) && given(args, def).is_some()) || args["copy_models"] == Value::Bool(true);
    if touches_files { level.max(Level::Project) } else { level }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Permissions {
    list: Vec<Permission>,
    level: Option<Level>,
    pub(crate) task: Option<Job>,
    pub(crate) task_output: Option<&'static str>,
}

impl Permissions {
    pub fn all() -> Permissions {
        use Permission::{BoardRead, BoardWrite, FilesRead, FilesWrite, Network, ProgramsOpen, ProjectWrite, SchematicRead, SchematicWrite};
        Permissions::of(&[BoardRead, BoardWrite, SchematicRead, SchematicWrite, ProjectWrite, FilesRead, FilesWrite, Network, ProgramsOpen])
    }

    pub fn of(list: &[Permission]) -> Permissions {
        Permissions { list: list.to_vec(), level: None, task: None, task_output: None }
    }

    pub fn level(&self) -> Option<Level> {
        self.level
    }

    pub(crate) fn simulates_strictly(&self) -> bool {
        self.level == Some(Level::Project) && !self.has(Permission::ProgramsOpen)
    }

    pub fn within(&self, outer: &Permissions) -> Permissions {
        let task = match (self.task, outer.task) {
            (Some(inside), Some(outside)) => Some(outside.narrow(inside)),
            _ => self.task.or(outer.task),
        };
        let level = self.level.into_iter().chain(outer.level).min();
        let allowed = |scope: &Self, folder| scope.task_output == Some(folder) || scope.has(Permission::FilesWrite);
        let task_output = task.and_then(Job::folder).filter(|folder| allowed(self, *folder) && allowed(outer, *folder));
        Permissions { list: self.list.iter().copied().filter(|permission| outer.has(*permission)).collect(), level, task, task_output }
    }

    pub fn has(&self, wanted: Permission) -> bool {
        use Permission::{BoardRead, BoardWrite, SchematicRead, SchematicWrite};
        self.list.contains(&wanted)
            || match wanted {
                BoardRead => self.list.contains(&BoardWrite),
                SchematicRead => self.list.contains(&SchematicWrite),
                _ => false,
            }
    }

    pub fn require(&self, wanted: Permission, target: &str) -> Result<(), Failure> {
        if self.has(wanted) { Ok(()) } else { Err(self.denied(target, wanted)) }
    }

    pub fn require_any_read(&self, target: &str) -> Result<(), Failure> {
        if self.has(Permission::SchematicRead) { Ok(()) } else { self.require(Permission::BoardRead, target) }
    }

    pub fn require_writes(&self, engine: &Engine, target: &str, diff: &Diff) -> Result<(), Failure> {
        let design = engine.design();
        let documents = design.documents();
        for change in diff.added.iter().chain(&diff.modified).chain(&diff.removed) {
            let doc = documents.iter().find(|doc| design.name(**doc) == change.document);
            let needed = match doc {
                Some(kelvin_engine::core::DocId::Board) if change.kind != "settings" => Permission::BoardWrite,
                Some(kelvin_engine::core::DocId::Screen(_)) if change.kind != "settings" => Permission::SchematicWrite,
                _ => Permission::ProjectWrite,
            };
            if !self.has(needed) {
                return Err(self.denied(target, needed));
            }
        }
        Ok(())
    }

    fn denied(&self, target: &str, needed: Permission) -> Failure {
        if let Some(job) = self.task {
            return Failure::new("permission denied", target, format!("{} job lacks {}", job.name(), needed.name()), "stay within the assigned job and level");
        }
        let by_level = self.level.and_then(|level| {
            let lowest = Level::EVERY.into_iter().find(|lowest| lowest.permissions().has(needed))?;
            level.require(lowest, target).err()
        });
        by_level.unwrap_or_else(|| {
            Failure::new(
                "permission denied",
                target,
                format!("the plugin does not have the permission {:?}", needed.name()),
                format!("add {:?} to permissions in kelvin-plugin.toml", needed.name()),
            )
        })
    }

    pub fn require_reads(&self, engine: &Engine, target: &str, diff: &Diff) -> Result<(), Failure> {
        let design = engine.design();
        let documents = design.documents();
        for change in diff.added.iter().chain(&diff.modified).chain(&diff.removed) {
            match documents.iter().find(|doc| design.name(**doc) == change.document) {
                Some(kelvin_engine::core::DocId::Board) => self.require(Permission::BoardRead, target)?,
                Some(kelvin_engine::core::DocId::Screen(_)) => self.require(Permission::SchematicRead, target)?,
                _ => {}
            }
        }
        Ok(())
    }
}

fn given<'a>(args: &'a Value, def: &ArgDef) -> Option<&'a Value> {
    args.get(def.name).filter(|value| match value {
        Value::Null => false,
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        _ => true,
    })
}

fn named(op: &Operation, args: &Value, role: FileArg) -> Option<&'static str> {
    op.args.iter().find(|def| def.file == Some(role) && given(args, def).is_some()).map(|def| def.name)
}

pub fn read_argument(op: &Operation, args: &Value) -> Option<&'static str> {
    named(op, args, FileArg::Reads)
}

pub fn wire_file_argument(op: &Operation, args: &Value) -> Option<&'static str> {
    named(op, args, FileArg::Path).or_else(|| read_argument(op, args))
}

pub(crate) fn worksheet_outside(op: &Operation, args: &Value) -> Option<&'static str> {
    let leaves = |name: &str| {
        if name.starts_with("kicad-embed://") {
            return false;
        }
        let relative = name.strip_prefix("${KIPRJMOD}/").unwrap_or(name);
        let inside = |part: Component| matches!(part, Component::Normal(_) | Component::CurDir);
        relative.contains(['$', '%', ':']) || relative.starts_with('\\') || relative.split(['/', '\\']).any(|part| part == "..") || !Path::new(relative).components().all(inside)
    };
    let worksheet = |def: &&ArgDef| def.file == Some(FileArg::Worksheet) && given(args, def).and_then(Value::as_str).is_some_and(leaves);
    op.args.iter().find(worksheet).map(|def| def.name)
}

pub fn file_arguments<'a>(command: &str, args: &'a Value) -> Vec<(&'static str, &'a Value)> {
    let Some(op) = operation(command) else { return Vec::new() };
    op.args.iter().filter(|def| def.file.is_some()).filter_map(|def| given(args, def).map(|value| (def.name, value))).collect()
}

pub use kelvin_engine::ax::{runs_outside, script_refusal as refusal};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Interactive,
    Script,
    Step { needs: Level },
    Project,
}

pub fn route_of(command: &str) -> Route {
    if PROJECT_OPS.iter().any(|def| def.name == command) {
        return Route::Project;
    }
    if kelvin_engine::core::find_route_step(command).is_some() {
        return Route::Interactive;
    }
    match operation(command) {
        Some(op) if kelvin_engine::ax::needs_plan(op.name, op.effects, op.args) => {
            let mut needs = level_for(&op, &Value::Null);
            if op.args.iter().any(|arg| arg.required && arg.file == Some(FileArg::Reads)) {
                needs = needs.max(Level::Project);
            }
            Route::Step { needs }
        }
        _ => Route::Script,
    }
}

fn resolved(path: &Path) -> std::path::PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let Some((ancestor, mut real)) = absolute.ancestors().find_map(|ancestor| Some((ancestor, std::fs::canonicalize(ancestor).ok()?))) else { return absolute };
    for part in absolute.strip_prefix(ancestor).expect("an ancestor is a prefix").components() {
        match part {
            Component::ParentDir => {
                real.pop();
            }
            Component::CurDir => {}
            other => real.push(other.as_os_str()),
        }
    }
    real
}

pub fn inside_project(project: &Path, path: &Path) -> bool {
    if project.as_os_str().is_empty() {
        return false;
    }
    let joined;
    let named = match path.strip_prefix("${KIPRJMOD}/") {
        Ok(rest) => {
            joined = project.join(rest);
            &joined
        }
        Err(_) => path,
    };
    resolved(named).starts_with(resolved(project))
}

fn project_level(name: &str) -> Level {
    match name {
        "pcm.install" | "pcm.install_file" | "pcm.uninstall" | "pcm.pin" | "project.remember" | "project.forget" | "project.new" | "project.from_template" | "project.unarchive" => Level::All,
        _ => Level::Project,
    }
}

fn project_file_args(name: &str) -> &'static [&'static str] {
    match name {
        "project.archive" => &["project", "output"],
        "project.tree" => &["project", "dir"],
        "project.backup" => &["project"],
        "project.lock" => &["file"],
        "project.import_schematic" | "project.import_board" => &["project", "input"],
        "project.import_board_layers" => &["input"],
        "project.templates" => &["browsed"],
        _ => &[],
    }
}

pub(crate) fn boundary(project: &Path) -> Option<PathBuf> {
    if !project.as_os_str().is_empty() {
        return Some(project.to_path_buf());
    }
    let here = std::env::current_dir().ok()?;
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from);
    (here.parent().is_some() && home.as_deref() != Some(here.as_path())).then_some(here)
}

fn import_needs(args: &Value, project: &Path) -> Level {
    let (Some(input), Some(path), Some(limit)) = (args["input"].as_str(), args["path"].as_str(), boundary(project)) else { return Level::All };
    let target = new_project_file(Path::new(path), args["create_folder"] == Value::Bool(true));
    if import_stays_inside(Path::new(input), &target, &limit).is_ok() { Level::Project } else { Level::All }
}

pub fn project_needs(name: &str, args: &Value, project: &Path) -> Level {
    if name == "project.import" {
        return import_needs(args, project);
    }
    let level = project_level(name);
    if level == Level::All {
        return level;
    }
    for arg in project_file_args(name) {
        let Some(named) = args.get(arg).and_then(Value::as_str).filter(|named| !named.is_empty()) else { continue };
        let base = match (name, *arg) {
            ("project.tree", "dir") => args["project"].as_str().and_then(|file| Path::new(file).parent()),
            _ => None,
        };
        if !inside_project(project, &base.map_or_else(|| PathBuf::from(named), |base| base.join(named))) {
            return Level::All;
        }
    }
    level
}

pub struct Operation {
    pub name: &'static str,
    pub command: bool,
    pub title: &'static str,
    pub description: &'static str,
    pub args: &'static [ArgDef],
    pub effects: &'static [Effect],
    pub scope: ReadScope,
}

impl Operation {
    pub fn refusal(&self) -> Option<&'static str> {
        if self.command { runs_outside(self.effects) } else { refusal(self.effects, self.args) }
    }

    pub fn also_reads(&self) -> Option<Permission> {
        (self.scope == ReadScope::Both).then_some(Permission::SchematicRead)
    }

    pub fn reads(&self) -> Option<Permission> {
        if self.effects.contains(&Effect::SearchesParts) {
            return Some(Permission::Network);
        }
        match self.scope {
            ReadScope::Board | ReadScope::Both => Some(Permission::BoardRead),
            ReadScope::Schematic => Some(Permission::SchematicRead),
            ReadScope::Any => None,
        }
    }
}

pub fn operations() -> impl Iterator<Item = Operation> {
    let commands = COMMANDS.iter().map(|def| Operation { name: def.name, command: true, title: def.title, description: def.description, args: def.args, effects: def.effects, scope: ReadScope::Any });
    let queries = QUERIES.iter().chain(VCS_QUERIES).map(|def| Operation { name: def.name, command: false, title: def.title, description: def.description, args: def.args, effects: def.effects, scope: def.scope });
    let vcs = VCS_COMMANDS.iter().map(|def| Operation { name: def.name, command: true, title: def.title, description: def.description, args: def.args, effects: &[Effect::RunsGit], scope: ReadScope::Any });
    commands.chain(queries).chain(vcs)
}

pub fn operation(name: &str) -> Option<Operation> {
    operations().find(|op| op.name == name)
}

pub fn similar(name: &str, limit: usize, command: Option<bool>) -> Vec<&'static str> {
    let name = name.to_lowercase();
    let (scope, asked) = name.split_once('.').unwrap_or(("", &name));
    let words: Vec<&str> = asked.split(['.', '_', ' ']).filter(|word| word.len() > 2).collect();
    let mut scored: Vec<(usize, &'static str)> = operations()
        .filter(|op| command.is_none_or(|write| op.command == write) && op.refusal().is_none())
        .filter_map(|op| {
            let own: Vec<&str> = op.name.split(['.', '_']).filter(|word| word.len() > 2).collect();
            let shared = |word: &&str| own.iter().filter(|one| one.starts_with(*word) || word.starts_with(*one) || word.ends_with(*one)).map(|one| one.len().min(word.len())).max();
            let score = words.iter().filter_map(shared).sum::<usize>();
            (score > 0).then_some((2 * score + usize::from(op.name.starts_with(scope)), op.name))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.len().cmp(&b.1.len())).then(a.1.cmp(b.1)));
    scored.into_iter().take(limit).map(|(_, name)| name).collect()
}

pub(crate) fn plan_hint(name: &str) -> String {
    let args = operation(name)
        .and_then(|op| op.args.iter().find(|def| def.required).map(|def| def.name))
        .map_or_else(|| "{...}".to_owned(), |arg| format!("{{{arg}: ...}}"));
    format!("run it as a plan step: do {{plan: [{{command: {name:?}, args: {args}}}]}}")
}

pub(crate) fn no_file_read(op: &Operation, args: &Value, target: &str) -> Result<(), Failure> {
    match read_argument(op, args) {
        Some(arg) => {
            let required = op.args.iter().any(|def| def.name == arg && def.required);
            let hint = if required { plan_hint(op.name) } else { format!("leave `{arg}` out") };
            Err(Failure::new("not allowed in a script", target, format!("`{arg}` names a file, and scripts have no file system"), hint))
        }
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::json;

    use super::*;

    #[test]
    fn every_engine_doc_says_the_route_the_policy_decides() {
        for doc in kelvin_engine::ax::engine_docs() {
            match (route_of(&doc.name), doc.via) {
                (Route::Step { .. } | Route::Project, "plan") => {}
                (Route::Interactive, "full") | (Route::Script, "query" | "edit") | (Route::Step { .. }, "edit") => {}
                (route, via) => panic!("{}: route {route:?} but the docs say via {via}", doc.name),
            }
        }
        assert_eq!(route_of("vcs.commit"), Route::Step { needs: Level::All });
        assert_eq!(route_of("vcs.log"), Route::Step { needs: Level::Project });
        assert_eq!(route_of("project.templates"), Route::Project);
        assert_eq!(route_of("route.start"), Route::Interactive);
        assert!(matches!(route_of("board.import_netlist"), Route::Step { needs: Level::Project | Level::All }));
        assert!(matches!(route_of("project.create"), Route::Step { .. }));
        assert_eq!(route_of("item.move"), Route::Script);
        assert_eq!(route_of("no.such.thing"), Route::Script);
    }

    #[test]
    fn a_path_leaves_the_project_through_dots_or_a_link() {
        let dir = std::env::temp_dir().join(format!("kelvin-inside-{}", std::process::id()));
        let inner = dir.join("proj");
        let outer = dir.join("outer");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::create_dir_all(&outer).unwrap();
        std::fs::write(outer.join("x.net"), "x").unwrap();
        assert!(inside_project(&inner, &inner.join("a/b.net")));
        assert!(!inside_project(&inner, &inner.join("../outer/x.net")));
        assert!(!inside_project(&inner, &outer.join("x.net")));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outer, inner.join("link")).unwrap();
            assert!(!inside_project(&inner, &inner.join("link/x.net")));
        }
        assert_eq!(project_needs("project.templates", &json!({}), &inner), Level::Project);
        assert_eq!(project_needs("project.tree", &json!({ "project": inner.join("p.kicad_pro"), "dir": "sub" }), &inner), Level::Project);
        assert_eq!(project_needs("project.templates", &json!({ "browsed": outer.display().to_string() }), &inner), Level::All);
        assert_eq!(project_needs("pcm.install", &json!({}), &inner), Level::All);
        let import = |input: &Path, path: &Path| project_needs("project.import", &json!({ "format": "eagle", "input": input, "path": path }), &inner);
        assert_eq!(import(&inner.join("a.brd"), &inner.join("a.kicad_pro")), Level::Project);
        assert_eq!(import(&outer.join("a.brd"), &inner.join("a.kicad_pro")), Level::All);
        assert_eq!(import(&inner.join("a.brd"), &inner.join("../outer.kicad_pro")), Level::All);
        #[cfg(unix)]
        assert_eq!(import(&inner.join("a.brd"), &inner.join("link/a.kicad_pro")), Level::All);
        assert!(inside_project(&inner, Path::new("${KIPRJMOD}/a.net")));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
