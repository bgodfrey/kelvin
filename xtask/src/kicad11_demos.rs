use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{ExitCode, Stdio};
use std::time::Duration;

use kelvin_engine::sexpr;
use serde_json::{Map, Value};

use crate::fs_util::{copy_tree, files_under, oracle_dir, ref_dir};

const RUNS: usize = 3;
const LIMIT: Duration = Duration::from_secs(1800);

#[derive(Clone, Copy, PartialEq)]
enum Check {
    Drc,
    Erc,
}

impl Check {
    fn folder(self) -> &'static str {
        match self {
            Check::Drc => "drc",
            Check::Erc => "erc",
        }
    }

    fn arguments(self) -> &'static [&'static str] {
        match self {
            Check::Drc => &["pcb", "drc", "--format", "json", "--severity-all", "--schematic-parity", "--output"],
            Check::Erc => &["sch", "erc", "--format", "json", "--severity-all", "--output"],
        }
    }
}

struct Design {
    check: Check,
    name: String,
}

fn work() -> PathBuf {
    oracle_dir("kicad11-demos")
}

fn designs(demos: &Path) -> Vec<Design> {
    let mut found = Vec::new();
    for path in files_under(demos) {
        let name = path.strip_prefix(demos).expect("below the demos").to_string_lossy().replace('\\', "/");
        match path.extension().and_then(|e| e.to_str()) {
            Some("kicad_pcb") => found.push(Design { check: Check::Drc, name }),
            Some("kicad_pro") if path.with_extension("kicad_sch").is_file() => {
                found.push(Design { check: Check::Erc, name: name.replace(".kicad_pro", ".kicad_sch") });
            }
            _ => {}
        }
    }
    found
}

fn project_root(name: &str) -> &str {
    name.split('/').next().expect("a demo lies in a folder")
}

fn kicad(arguments: &[&str], last: &[&Path]) -> Result<(), String> {
    let mut command = crate::kicad_cli::command();
    command.args(arguments).args(last).stdout(Stdio::null()).stderr(Stdio::null());
    crate::oracle_run::run_oracle(&mut command, LIMIT, &[0])
}

// Forced by KiCad: `sch upgrade` drops the bus aliases of a sheet and does not save them in the project file.
fn keep_bus_aliases(project: &Path) -> Result<(), String> {
    let mut aliases = Map::new();
    for sheet in files_under(project.parent().expect("a project has a folder")) {
        if sheet.extension().is_none_or(|e| e != "kicad_sch") {
            continue;
        }
        let text = fs::read_to_string(&sheet).map_err(|e| e.to_string())?;
        let root = sexpr::parse(&text).map_err(|e| format!("{}: {e}", sheet.display()))?;
        for alias in root.children().filter(|list| list.name() == "bus_alias") {
            let Some(name) = alias.atom(0) else { continue };
            let members: Vec<Value> = alias.child("members").into_iter().flat_map(|m| m.args()).filter_map(|n| Some(Value::from(n.as_atom()?.text().into_owned()))).collect();
            aliases.insert(name.text().into_owned(), Value::from(members));
        }
    }
    if aliases.is_empty() {
        return Ok(());
    }
    let text = fs::read_to_string(project).map_err(|e| e.to_string())?;
    let mut file: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let held = file["schematic"]["bus_aliases"].as_object().cloned().unwrap_or_default();
    aliases.extend(held);
    println!("{}: {} bus aliases kept", project.display(), aliases.len());
    file["schematic"]["bus_aliases"] = Value::Object(aliases);
    fs::write(project, serde_json::to_string_pretty(&file).expect("a JSON value prints")).map_err(|e| e.to_string())
}

fn upgrade(demos: &Path) -> Vec<String> {
    let mut faults = Vec::new();
    let files = files_under(demos);
    let with = |extension: &str| files.iter().filter(|path| path.extension().is_some_and(|e| e == extension)).cloned().collect::<Vec<_>>();
    for project in with("kicad_pro") {
        if let Err(error) = keep_bus_aliases(&project) {
            faults.push(format!("{}: {error}", project.display()));
        }
    }
    for design in designs(demos) {
        let path = demos.join(&design.name);
        let words: [&str; 3] = if design.check == Check::Drc { ["pcb", "upgrade", "--force"] } else { ["sch", "upgrade", "--force"] };
        if let Err(error) = kicad(&words, &[&path]) {
            faults.push(format!("upgrade {}: {error}", design.name));
        }
    }
    for path in with("kicad_sch").into_iter().chain(with("kicad_pcb")) {
        if crate::kicad11::newer(&path).is_none() {
            println!("not in a KiCad 11 format after the upgrade: {}", path.strip_prefix(demos).unwrap_or(&path).display());
        }
    }
    faults
}

fn private_copy(demos: &Path, design: &Design, to: &Path) -> Result<PathBuf, String> {
    let root = project_root(&design.name);
    let _ = fs::remove_dir_all(to);
    copy_tree(&demos.join(root), &to.join(root)).map_err(|e| e.to_string())?;
    Ok(to.join(&design.name))
}

pub fn prepare(filter: Option<&str>) -> ExitCode {
    let version = crate::kicad_cli::command().arg("version").output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned()).unwrap_or_default();
    if !version.starts_with("11.") {
        eprintln!("KICAD_CLI is {version:?}, this command needs KiCad 11");
        return ExitCode::FAILURE;
    }
    println!("KiCad {version}");
    let demos = work().join("demos");
    if !demos.is_dir() {
        let staging = work().join(format!("upgrade-{}", std::process::id()));
        if staging.exists() || copy_tree(&ref_dir().join("kicad11/demos"), &staging).is_err() {
            eprintln!("Could not make a fresh copy of the demos at {}", staging.display());
            return ExitCode::FAILURE;
        }
        let faults = upgrade(&staging);
        if !faults.is_empty() || designs(&staging).is_empty() {
            eprintln!("Failed to upgrade the demos in {}\n{}", staging.display(), faults.join("\n"));
            return ExitCode::FAILURE;
        }
        if let Err(error) = fs::rename(&staging, &demos) {
            eprintln!("{}: {error}", demos.display());
            return ExitCode::FAILURE;
        }
    }
    let selected: Vec<_> = designs(&demos).into_iter().filter(|design| filter.is_none_or(|f| design.name.contains(f))).collect();
    if selected.is_empty() {
        eprintln!("No matching demo projects in {}", demos.display());
        return ExitCode::FAILURE;
    }
    let mut faults = Vec::new();
    for design in &selected {
        for run in 0..RUNS {
            let report = work().join(format!("{}/{}/run{run}.json", design.check.folder(), design.name));
            if report.is_file() && read_report(&report, design, true).is_ok() {
                continue;
            }
            fs::create_dir_all(report.parent().expect("a report has a folder")).expect("create the report folder");
            let scratch = std::env::temp_dir().join(format!("kicad11-demos-{}", std::process::id()));
            let partial = scratch.join("report.json");
            let outcome = private_copy(&demos, design, &scratch)
                .and_then(|copy| kicad(design.check.arguments(), &[&partial, &copy]))
                .and_then(|()| read_report(&partial, design, true))
                .and_then(|_| fs::copy(&partial, &report).map_err(|e| e.to_string()));
            let _ = fs::remove_dir_all(&scratch);
            if let Err(error) = outcome {
                faults.push(format!("{} {} run {run}: {error}", design.check.folder(), design.name));
                break;
            }
        }
    }
    for fault in &faults {
        println!("FAIL {fault}");
    }
    println!("{} failures", faults.len());
    if faults.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

fn read_report(path: &Path, design: &Design, oracle: bool) -> Result<Value, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let report: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let valid = match design.check {
        Check::Drc => ["violations", "unconnected_items", "schematic_parity"].iter().all(|key| report[*key].is_array()),
        Check::Erc => report["sheets"].as_array().is_some_and(|sheets| !sheets.is_empty() && sheets.iter().all(|sheet| sheet["violations"].is_array())),
    };
    if !valid || report["source"].as_str() != design.name.rsplit('/').next() || (oracle && !report["kicad_version"].as_str().is_some_and(|v| v.starts_with("11."))) {
        return Err(format!("{}: expected a complete {} report for {}", path.display(), design.check.folder(), design.name));
    }
    Ok(report)
}

fn normalize_work_directory(report: &mut Value, scratch: &Path) {
    let Some(root) = scratch.parent() else { return };
    let prefix = root.join("kicad11-demos-").to_string_lossy().into_owned();
    let Some(sheets) = report["sheets"].as_array_mut() else { return };
    for sheet in sheets {
        let Some(violations) = sheet["violations"].as_array_mut() else { continue };
        for violation in violations {
            let Value::String(description) = &mut violation["description"] else { continue };
            let Some((_, tail)) = description.split_once(&prefix) else { continue };
            let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
            if digits > 0 && tail[digits..].starts_with(['/', '\\']) {
                let start = description.len() - tail.len();
                description.replace_range(start..start + digits, "<pid>");
            }
        }
    }
}

fn differences(demos: &Path, design: &Design, reports: &Path, scratch: &Path) -> Result<Vec<String>, String> {
    let mut theirs: Vec<Value> = (0..RUNS).map(|run| read_report(&reports.join(format!("run{run}.json")), design, true)).collect::<Result<_, _>>()?;
    let copy = private_copy(demos, design, scratch)?;
    let out = scratch.join("report.json");
    let argv: Vec<String> = std::iter::once("kicad-cli")
        .chain(design.check.arguments().iter().copied())
        .map(str::to_owned)
        .chain([out.to_string_lossy().into_owned(), copy.to_string_lossy().into_owned()])
        .collect();
    let outcome = std::panic::catch_unwind(|| kelvin_ax::cli::execute(&argv)).map_err(|_| "Kelvin panicked".to_owned())?;
    kelvin_engine::cache::finish_writes();
    if outcome.code != 0 {
        return Err(format!("Kelvin exited with {}: {}", outcome.code, outcome.stderr.trim_end()));
    }
    let mut ours = read_report(&out, design, false)?;
    fs::copy(&out, reports.join("kelvin.json")).map_err(|e| e.to_string())?;
    if design.check == Check::Erc {
        for report in theirs.iter_mut().chain([&mut ours]) {
            normalize_work_directory(report, scratch);
        }
    }
    let all = theirs.iter().map(|theirs| match design.check {
        Check::Drc => crate::drc::report_differences(&ours, theirs, &copy),
        Check::Erc => crate::erc::report_differences(theirs, &ours, copy.parent().expect("a design has a folder")),
    });
    Ok(all.min_by_key(Vec::len).expect("KiCad ran"))
}

fn kind(line: &str) -> String {
    let Some((_, detail)) = line.split_once('[') else { return line.to_owned() };
    detail.trim_start_matches('"').split(['"', ']']).next().unwrap_or(line).to_owned()
}

pub fn compare(filter: Option<&str>) -> ExitCode {
    let demos = work().join("demos");
    let scratch = std::env::temp_dir().join(format!("kicad11-demos-{}", std::process::id()));
    let listing = work().join("differences");
    fs::create_dir_all(&listing).expect("create the listing folder");
    let mut tally: BTreeMap<&str, [usize; 2]> = BTreeMap::new();
    let mut kinds: BTreeMap<(&str, String), usize> = BTreeMap::new();
    for design in designs(&demos).iter().filter(|design| filter.is_none_or(|f| design.name.contains(f))) {
        let check = design.check.folder();
        let reports = work().join(check).join(&design.name);
        let lines = differences(&demos, design, &reports, &scratch).unwrap_or_else(|error| vec![format!("error: {error}")]);
        let _ = fs::remove_dir_all(&scratch);
        fs::write(listing.join(format!("{check}-{}.txt", design.name.replace('/', "__"))), lines.join("\n")).expect("write the listing");
        tally.entry(check).or_default()[usize::from(!lines.is_empty())] += 1;
        println!("{check} {}: {}", design.name, if lines.is_empty() { "equal".to_owned() } else { format!("{} differences", lines.len()) });
        for line in &lines {
            *kinds.entry((check, kind(line))).or_default() += 1;
        }
    }
    for ((check, kind), count) in &kinds {
        println!("  {check} {kind}: {count}");
    }
    for (check, [equal, different]) in &tally {
        println!("{check}: {equal} equal, {different} different");
    }
    println!("listings: {}", listing.display());
    if tally.values().all(|[_, different]| *different == 0) && !tally.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
