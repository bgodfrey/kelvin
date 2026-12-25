use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::{ExitCode, Stdio};
use std::time::Duration;
use std::fs;

use kelvin_engine::pcb::drc::registry::ported_codes;
use serde_json::Value;

use super::drc::{drop_capped_threaded, markers, one_sided, pair_co_located_ties, stored_uuids, type_of};

use crate::fs_util::{kicad_ref, oracle_root};

const FIXTURES: &str = "xtask/fixtures/drc-rules";

struct Fixture {
    name: String,
    text: String,
    board: PathBuf,
    severities: Vec<(String, String)>,
    path_chosen: Vec<String>,
    rules: String,
}

impl Fixture {
    fn read(path: &Path, ref_root: &Path) -> Fixture {
        let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let (mut board, mut severities, mut path_chosen, mut rules) = (None, Vec::new(), Vec::new(), String::new());
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("# board: ") {
                let rest = rest.trim();
                board = Some(if rest.starts_with(FIXTURES) { PathBuf::from(rest) } else { ref_root.join(rest) });
            } else if let Some(rest) = line.strip_prefix("# severity: ") {
                let (key, value) = rest.trim().split_once(' ').expect("a severity line names a type and a severity");
                severities.push((key.to_string(), value.to_string()));
            } else if let Some(rest) = line.strip_prefix("# path-chosen: ") {
                path_chosen.push(rest.trim().to_string());
            } else {
                rules.push_str(line);
                rules.push('\n');
            }
        }
        let name = path.file_stem().expect("a fixture has a name").to_string_lossy().into_owned();
        let board = board.unwrap_or_else(|| panic!("{name}: no `# board:` line"));
        Fixture { name, text, board, severities, path_chosen, rules }
    }

    fn prepare(&self, work: &Path) -> PathBuf {
        let _ = fs::remove_dir_all(work);
        fs::create_dir_all(work).expect("create the work directory");
        let project_dir = self.board.parent().expect("a file has a parent");
        for entry in fs::read_dir(project_dir).expect("read the project directory").flatten() {
            if entry.path().is_file() && !entry.file_name().to_string_lossy().starts_with('~') {
                fs::copy(entry.path(), work.join(entry.file_name())).expect("copy a project file");
            }
        }
        let board = work.join(self.board.file_name().expect("a board file has a name"));
        fs::write(board.with_extension("kicad_dru"), &self.rules).expect("write the rule file");
        if !self.severities.is_empty() {
            let project = board.with_extension("kicad_pro");
            let mut json: Value =
                fs::read_to_string(&project).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or(Value::Null);
            for (key, value) in &self.severities {
                json["board"]["design_settings"]["rule_severities"][key] = Value::from(value.as_str());
            }
            fs::write(&project, serde_json::to_string_pretty(&json).expect("a JSON value prints")).expect("write the project");
        }
        board
    }
}

fn drc_args(output: &Path, board: &Path) -> Vec<String> {
    ["pcb", "drc", "--format", "json", "--severity-all", "--schematic-parity", "--output"]
        .into_iter()
        .map(str::to_string)
        .chain([output.to_string_lossy().into_owned(), board.to_string_lossy().into_owned()])
        .collect()
}

fn oracle(fixture: &Fixture, oracle_dir: &Path, work: &Path) -> Result<Value, String> {
    let report = oracle_dir.join(format!("{}.json", fixture.name));
    let made_from = oracle_dir.join(format!("{}.fixture", fixture.name));
    let mut hasher = DefaultHasher::new();
    fs::read(&fixture.board).map_err(|e| format!("{}: {e}", fixture.board.display()))?.hash(&mut hasher);
    let inputs = format!("{}# board hash: {:016x}\n", fixture.text, hasher.finish());
    if fs::read_to_string(&made_from).ok() != Some(inputs.clone()) || !report.exists() {
        let board = fixture.prepare(work);
        let produced = work.join("oracle-report.json");
        let mut command = crate::kicad_cli::command();
        command.args(drc_args(&produced, &board)).stdout(Stdio::null()).stderr(Stdio::null());
        if let Err(reason) = crate::oracle_run::run_oracle_json(&mut command, Duration::from_secs(900), &produced) {
            let _ = fs::remove_dir_all(work);
            return Err(format!("kicad-cli: {reason}"));
        }
        super::publish_copy(&produced, &report);
        let _ = fs::remove_dir_all(work);
        let marker = work.with_file_name(format!("{}.fixture", fixture.name));
        fs::write(&marker, &inputs).expect("store the fixture text");
        super::publish_copy(&marker, &made_from);
        let _ = fs::remove_file(&marker);
    }
    serde_json::from_str(&fs::read_to_string(&report).expect("read the stored report")).map_err(|e| e.to_string())
}

fn ours(fixture: &Fixture, work: &Path) -> Result<Value, String> {
    let board = fixture.prepare(work);
    let out = work.join("kelvin-report.json");
    let argv: Vec<String> = std::iter::once("kicad-cli".to_string()).chain(drc_args(&out, &board)).collect();
    let outcome = std::panic::catch_unwind(|| kelvin_ax::cli::execute(&argv)).map_err(|_| "panicked".to_string())?;
    let text = fs::read_to_string(&out).map_err(|_| format!("exit {}: {}", outcome.code, outcome.stderr.trim_end()))?;
    serde_json::from_str(&text).map_err(|e| format!("the report is not JSON: {e}"))
}

fn mask_path_chosen_lengths(report: &mut Value, rules: &[String]) {
    for marker in report["violations"].as_array_mut().into_iter().flatten() {
        let Some(description) = marker["description"].as_str() else { continue };
        let named = rules.iter().any(|rule| description.contains(&format!("(rule '{rule}' ")));
        let Some(start) = description.find("actual ").filter(|_| named) else { continue };
        let Some(end) = description[start..].find(" mm)") else { continue };
        marker["description"] = Value::from(format!("{}actual ?{}", &description[..start], &description[start + end..]));
    }
}

fn counts(set: &BTreeMap<String, usize>) -> BTreeMap<String, usize> {
    let mut by_type = BTreeMap::new();
    for (key, count) in set {
        *by_type.entry(type_of(key)).or_insert(0) += count;
    }
    by_type
}

fn all_types(report: &Value) -> BTreeMap<String, usize> {
    let mut by_type = BTreeMap::new();
    for section in ["violations", "unconnected_items", "schematic_parity"] {
        for marker in report[section].as_array().into_iter().flatten() {
            *by_type.entry(marker["type"].as_str().unwrap_or_default().to_string()).or_insert(0) += 1;
        }
    }
    by_type
}

pub fn compare(args: &[&str]) -> ExitCode {
    let ref_root = kicad_ref();
    let oracle_dir = oracle_root().join("drc-rules");
    let work_root = super::tmp_root().join(super::run_name("drc-rules"));
    fs::create_dir_all(&oracle_dir).expect("create the oracle directory");
    let types: BTreeSet<String> = ported_codes().into_iter().map(|code| code.settings_key().to_string()).collect();
    let mut paths: Vec<PathBuf> = fs::read_dir(FIXTURES)
        .expect("run from the repository root")
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "kicad_dru"))
        .collect();
    paths.sort();
    let (mut equal, mut different, mut errors) = (0, 0, 0);
    for path in paths {
        let fixture = Fixture::read(&path, &ref_root);
        if args.first().is_some_and(|filter| !fixture.name.contains(filter)) {
            continue;
        }
        let reports = oracle(&fixture, &oracle_dir, &work_root.join("kicad")).and_then(|theirs| Ok((ours(&fixture, &work_root.join("kelvin"))?, theirs)));
        let (ours, theirs) = match reports {
            Ok(reports) => reports,
            Err(error) => {
                errors += 1;
                println!("ERROR {}: {error}", fixture.name);
                continue;
            }
        };
        let source = fs::read_to_string(&fixture.board).unwrap_or_default();
        let stored = stored_uuids(&source);
        let (mut ours, mut theirs) = (ours, theirs);
        mask_path_chosen_lengths(&mut ours, &fixture.path_chosen);
        mask_path_chosen_lengths(&mut theirs, &fixture.path_chosen);
        let (ours_set, theirs_set) = (markers(&ours, &types, &stored), markers(&theirs, &types, &stored));
        let (mut extra, mut missing) = one_sided(&ours_set, &theirs_set);
        pair_co_located_ties(&fixture.board, &mut extra, &mut missing);
        drop_capped_threaded(&ours_set, &theirs_set, &mut extra, &mut missing);
        let (ours_counts, theirs_counts) = (counts(&ours_set), counts(&theirs_set));
        let shown: Vec<String> = ours_counts
            .keys()
            .chain(theirs_counts.keys())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(|ty| format!("{ty} {}/{}", ours_counts.get(ty).unwrap_or(&0), theirs_counts.get(ty).unwrap_or(&0)))
            .collect();
        let unported: Vec<String> =
            all_types(&theirs).into_iter().filter(|(ty, _)| !types.contains(ty)).map(|(ty, n)| format!("{ty} {n}")).collect();
        let verdict = if extra.is_empty() && missing.is_empty() { "equal" } else { "different" };
        if verdict == "equal" { equal += 1 } else { different += 1 }
        println!("{verdict} {}: {}", fixture.name, shown.join(", "));
        if !unported.is_empty() {
            println!("    not compared (not ported): {}", unported.join(", "));
        }
        for line in extra.iter().map(|key| format!("extra   {key}")).chain(missing.iter().map(|key| format!("missing {key}"))).take(8) {
            println!("    {line}");
        }
    }
    println!("fixtures: equal {equal}, different {different}, errors {errors}");
    if different == 0 && errors == 0 {
        let _ = fs::remove_dir_all(&work_root);
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

