use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use kelvin_engine::core::Engine;
use kelvin_engine::progress_reporter::ProgressReporter;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::error::Failure;
use crate::invoke::{Invocation, Runner};
use crate::reads::{self, Check};
use crate::registry::Plugin;
use crate::run::{Mode, Outcome};

#[cfg(test)]
pub fn scratch(name: &str) -> PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let folder = scratch_root().join(format!("{name}-{}", NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

#[cfg(test)]
pub(crate) fn write_plugin(dir: &Path, manifest: &str, entry: &str, source: &str) {
    std::fs::write(dir.join("kelvin-plugin.toml"), manifest).unwrap();
    std::fs::write(dir.join(entry), source).unwrap();
}

#[cfg(test)]
fn scratch_root() -> &'static Path {
    static ROOT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    unsafe extern "C" {
        fn atexit(run: extern "C" fn()) -> std::ffi::c_int;
    }
    extern "C" fn remove() {
        if let Some(root) = ROOT.get() {
            let _ = std::fs::remove_dir_all(root);
        }
        let python = std::env::temp_dir().join("kelvin-plugins-tests");
        let _ = std::fs::remove_dir_all(python.join(format!("cache-{}", std::process::id())));
        let _ = std::fs::remove_dir(python);
    }
    ROOT.get_or_init(|| {
        assert_eq!(unsafe { atexit(remove) }, 0, "the scratch folder would be left behind");
        std::env::temp_dir().join(format!("kelvin-plugins-test-{}", std::process::id()))
    })
}

const COPY_LIMIT: u64 = 200 << 20;
const ENTRY_LIMIT: usize = 5_000;
const NEW_LISTED: usize = 20;

pub struct Scratch(PathBuf);

impl Scratch {
    fn named() -> Scratch {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        Scratch(std::env::temp_dir().join(format!("kelvin-plugin-test-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed))))
    }

    pub(crate) fn empty() -> std::io::Result<Scratch> {
        let scratch = Scratch::named();
        std::fs::create_dir_all(scratch.path())?;
        Ok(scratch)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn copy_design(design: &Path) -> Result<(Scratch, PathBuf), Failure> {
    let failed = |path: &Path, error: std::io::Error| Failure::new("cannot copy the design", path.display().to_string(), error.to_string(), "free space for the copy of the design, then run again");
    let design = std::path::absolute(design).map_err(|error| failed(design, error))?;
    if !design.is_file() {
        return Err(Failure::new("no such design", design.display().to_string(), "there is no file at this path", "--board takes a .kicad_pcb, .kicad_sch or .kicad_pro file"));
    }
    let (Some(folder), Some(file)) = (design.parent(), design.file_name()) else {
        return Err(Failure::new("no such design", design.display().to_string(), "the path names no file in a folder", "--board takes a .kicad_pcb, .kicad_sch or .kicad_pro file"));
    };
    let scratch = Scratch::named();
    let mut budget = Budget { bytes: COPY_LIMIT, entries: ENTRY_LIMIT };
    copy_folder(folder, scratch.path(), 0, &mut budget).map_err(|error| match error.kind() {
        std::io::ErrorKind::FileTooLarge => Failure::new(
            "the design folder is too large to copy",
            folder.display().to_string(),
            format!("a test copies the folder of the design, and this one holds more than {} MB of KiCad files or {ENTRY_LIMIT} entries", COPY_LIMIT >> 20),
            "move the project into a folder of its own",
        ),
        _ => failed(folder, error),
    })?;
    let copy = scratch.path().join(file);
    Ok((scratch, copy))
}

struct Budget {
    bytes: u64,
    entries: usize,
}

fn copy_folder(from: &Path, to: &Path, depth: u32, budget: &mut Budget) -> std::io::Result<()> {
    let too_large = || std::io::Error::from(std::io::ErrorKind::FileTooLarge);
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        budget.entries = budget.entries.checked_sub(1).ok_or_else(too_large)?;
        let name = entry.file_name();
        let kind = entry.file_type()?;
        if kind.is_dir() {
            let text = name.to_string_lossy();
            if depth < 4 && !text.starts_with('.') && !text.ends_with("-backups") {
                copy_folder(&entry.path(), &to.join(&name), depth + 1, budget)?;
            }
            continue;
        }
        let path = entry.path();
        let size = std::fs::metadata(&path).map_or(0, |data| data.len());
        let design_file = path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.starts_with("kicad_")) || name.to_string_lossy().ends_with("-lib-table");
        if size > budget.bytes {
            if design_file {
                return Err(too_large());
            }
            continue;
        }
        if path.is_file() {
            budget.bytes -= size;
            std::fs::copy(&path, to.join(&name))?;
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Delta {
    pub rules: Vec<RuleCount>,
    pub new: Vec<String>,
    pub new_total: usize,
    pub fixed_total: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct RuleCount {
    pub rule: String,
    pub severity: String,
    pub before: usize,
    pub after: usize,
}

type Findings = BTreeMap<(String, String, String), usize>;

fn findings(engine: &Engine, check: Check) -> Result<Findings, Failure> {
    let report = reads::report(engine, check, Value::Null)?;
    let mut found = Findings::new();
    for page in ["violations", "unconnected"] {
        for violation in report[page].as_array().into_iter().flatten() {
            let text = |key: &str| violation[key].as_str().unwrap_or_default().to_owned();
            let items: Vec<&str> = violation["items"].as_array().into_iter().flatten().filter_map(|item| item["text"].as_str()).collect();
            let described = format!("{} [{}]", text("text"), items.join("; "));
            *found.entry((text("rule"), text("severity"), described)).or_default() += 1;
        }
    }
    Ok(found)
}

impl Runner {
    fn findings(&self, engine: &mut Engine, check: Check) -> Result<Findings, Failure> {
        self.going()?;
        let stop = self.stop.clone();
        engine.set_interrupt(Some(Arc::new(ProgressReporter::watching(move || stop.stopped()))));
        let found = findings(engine, check);
        engine.set_interrupt(None);
        self.going()?;
        found
    }
}

fn delta(before: &Findings, after: &Findings) -> Delta {
    let mut rules: BTreeMap<(&str, &str), (usize, usize)> = BTreeMap::new();
    for ((rule, severity, _), count) in before {
        rules.entry((rule, severity)).or_default().0 += count;
    }
    for ((rule, severity, _), count) in after {
        rules.entry((rule, severity)).or_default().1 += count;
    }
    let beyond = |these: &Findings, others: &Findings| -> Vec<(String, usize)> {
        these.iter().filter_map(|(key, count)| count.checked_sub(others.get(key).copied().unwrap_or(0)).filter(|&extra| extra > 0).map(|extra| (key.2.clone(), extra))).collect()
    };
    let new = beyond(after, before);
    Delta {
        rules: rules.into_iter().map(|((rule, severity), (before, after))| RuleCount { rule: rule.to_owned(), severity: severity.to_owned(), before, after }).collect(),
        new_total: new.iter().map(|(_, count)| count).sum(),
        fixed_total: beyond(before, after).iter().map(|(_, count)| count).sum(),
        new: new.into_iter().take(NEW_LISTED).map(|(text, _)| text).collect(),
    }
}

pub struct Test {
    pub plugin: Plugin,
    pub engine: Engine,
    pub outcome: Outcome,
    pub drc: Option<Delta>,
    pub erc: Option<Delta>,
    _scratch: Scratch,
}

pub fn test(runner: &Runner, plugin: &Plugin, design: &Path, params: &Map<String, Value>, selection: &[String], before: impl FnOnce(&Engine)) -> Result<Test, Failure> {
    let plugin = plugin.clone();
    let (scratch, copy) = copy_design(design)?;
    runner.going()?;
    let mut engine = Engine::open(&copy).map_err(|error| Failure::new("cannot open the design", design.display().to_string(), error.to_string(), "pass a .kicad_pcb, .kicad_sch or .kicad_pro that exists"))?;
    runner.going()?;
    before(&engine);
    let drc_before = engine.design().board.is_some().then(|| runner.findings(&mut engine, Check::Drc)).transpose()?;
    let uses_schematic = plugin.manifest.permissions.iter().any(|permission| permission.name().starts_with("schematic"));
    let erc_before = (engine.design().schematic.is_some() && (uses_schematic || engine.design().board.is_none())).then(|| runner.findings(&mut engine, Check::Erc)).transpose()?;
    let outcome = runner.run(&mut engine, &plugin, Invocation { params, selection, callable: Vec::new(), mode: Mode::Apply, limits: None, external: false })?;
    let drc = drc_before.map(|before| runner.findings(&mut engine, Check::Drc).map(|after| delta(&before, &after))).transpose()?;
    let erc = erc_before.map(|before| runner.findings(&mut engine, Check::Erc).map(|after| delta(&before, &after))).transpose()?;
    Ok(Test { plugin, engine, outcome, drc, erc, _scratch: scratch })
}
