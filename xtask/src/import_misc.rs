use std::path::{Path, PathBuf};
use std::process::{ExitCode, Stdio};
use std::time::Duration;
use std::fs;

use kelvin_engine::jobs::{RPT_SEVERITY_ERROR, RPT_SEVERITY_EXCLUSION, RPT_SEVERITY_WARNING};
use kelvin_engine::sch::erc::describe::Units;

use crate::fs_util::{copy_folder_files, has_extension, kicad_ref, oracle_root};
use crate::corpus;
use crate::oracle_run::{child_process_line, json_output, run_child};

pub fn compare(args: &[&str]) -> ExitCode {
    if args.first() != Some(&LEGACY_SCHEMATIC) {
        eprintln!("usage: cargo xtask import-misc {LEGACY_SCHEMATIC} [filter]");
        return ExitCode::FAILURE;
    }
    compare_legacy_schematics(args.get(1).copied())
}

const LEGACY_SCHEMATIC: &str = "kicad_legacy_sch";

const UNREAD_EXTENSIONS: [&str; 12] = ["brd", "kicad_pcb", "step", "wrl", "gbr", "drl", "png", "pdf", "svg", "zip", "ps", "dxf"];

fn legacy_schematic_roots() -> Vec<PathBuf> {
    let files: Vec<(PathBuf, Vec<u8>)> = corpus(&["sch"])
        .into_iter()
        .filter_map(|path| fs::read(&path).ok().map(|bytes| (path, bytes)))
        .filter(|(_, bytes)| bytes.starts_with(b"EESchema Schematic File"))
        .collect();
    let named_as_sheet = |path: &Path| {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        files.iter().any(|(other, bytes)| {
            other.parent() == path.parent()
                && other != path
                && String::from_utf8_lossy(bytes).lines().any(|line| line.starts_with("F1 ") && line.contains(&format!("\"{name}\"")))
        })
    };
    files.iter().map(|(path, _)| path.clone()).filter(|path| !named_as_sheet(path)).collect()
}

fn copy_project(root: &Path, work: &Path) -> PathBuf {
    copy_folder_files(root, work, |path| !has_extension(path, &UNREAD_EXTENSIONS))
}

const ORACLE_LIMIT: Duration = Duration::from_secs(600);
const STOPPED: &str = "stopped";
const CRASHED: i32 = -1_073_741_819;

const KICAD_REJECTS: [(&str, &str, &str); 1] = [("qa/data/eeschema/io/geda/legacy_kicad.sch", "3", "3")];

fn kicad_cli(args: &[&str], out: &Path, file: &Path) -> String {
    let mut command = crate::kicad_cli::command();
    command.args(args).arg(out).arg(file).current_dir(file.parent().expect("a file has a directory"));
    command.stdout(Stdio::null()).stderr(Stdio::null());
    end_text(run_child(&mut command, ORACLE_LIMIT))
}

fn end_text(ended: Result<i32, String>) -> String {
    ended.map_or_else(|_| STOPPED.to_string(), |code| code.to_string())
}

fn oracle_codes(done: &str) -> Option<(String, String)> {
    let mut words = done.split_whitespace();
    let svg = words.next().filter(|w| *w == "svg").and(words.next())?;
    let erc = words.next().filter(|w| *w == "erc").and(words.next())?;
    let valid = |code: &str| code == STOPPED || code.parse::<i32>().is_ok();
    (valid(svg) && valid(erc)).then(|| (svg.to_string(), erc.to_string()))
}

fn oracle_problem(oracle: &Path, svg: &str, erc: &str) -> Option<String> {
    for (what, code) in [("svg export", svg), ("erc", erc)] {
        if code == STOPPED {
            return Some(format!("the {what} stopped at the time limit of {} s", ORACLE_LIMIT.as_secs()));
        }
        if code.parse::<i32>().is_ok_and(|code| code == CRASHED) {
            return Some(format!("the {what} crashed (exit code {code})"));
        }
    }
    let svgs = fs::read_dir(oracle.join("svg")).map_or(0, |entries| entries.flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".svg")).count());
    if svg == "0" && svgs == 0 {
        return Some("the svg export ended with exit code 0 and wrote no svg file".to_string());
    }
    if erc == "0" {
        return json_output(&oracle.join("erc.json")).err().map(|e| format!("the erc ended with exit code 0: {e}"));
    }
    None
}

type Violation = (String, String, String, String, Vec<(String, String, String)>);

const LOWEST_UUID_TYPES: [&str; 1] = ["same_local_global_label"];

fn violations(report: &str) -> Vec<Violation> {
    let report: serde_json::Value = serde_json::from_str(report).unwrap_or_default();
    let text = |value: &serde_json::Value| value.as_str().unwrap_or_default().to_string();
    let mut out: Vec<Violation> = report["sheets"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|sheet| {
            sheet["violations"].as_array().into_iter().flatten().map(move |v| {
                let items = v["items"].as_array().into_iter().flatten();
                let kind = v["type"].as_str().unwrap_or_default();
                let items = if crate::erc::POINTER_ORDER_TYPES.contains(&kind) {
                    vec![(format!("{} items", items.count()), String::new(), String::new())]
                } else if LOWEST_UUID_TYPES.contains(&kind) {
                    items.map(|item| (text(&item["description"]), String::new(), String::new())).collect()
                } else {
                    items.map(|item| (text(&item["description"]), item["pos"]["x"].to_string(), item["pos"]["y"].to_string())).collect()
                };
                let path = if LOWEST_UUID_TYPES.contains(&kind) { String::new() } else { text(&sheet["path"]) };
                (path, text(&v["type"]), text(&v["severity"]), text(&v["description"]), items)
            })
        })
        .collect();
    out.sort();
    out
}

fn compare_legacy_schematics(filter: Option<&str>) -> ExitCode {
    let oracle_root = oracle_root().join("import-misc").join(LEGACY_SCHEMATIC);
    let ref_root = kicad_ref();
    let work = oracle_root.join(format!("work-{}", std::process::id()));
    let mut tally: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    let (mut reports, mut roots) = (Vec::new(), 0);
    for root in legacy_schematic_roots() {
        let name = root.strip_prefix(&ref_root).expect("corpus files are under the reference root").to_string_lossy().replace('\\', "/");
        if filter.is_some_and(|f| !name.contains(f)) {
            continue;
        }
        roots += 1;
        let oracle = oracle_root.join(&name);
        let file = copy_project(&root, &work);
        let recorded = fs::read_to_string(oracle.join(".done")).ok().and_then(|done| oracle_codes(&done));
        let (svg_code, erc_code) = match recorded {
            Some(codes) => codes,
            None => {
                let _ = fs::remove_dir_all(&oracle);
                fs::create_dir_all(oracle.join("svg")).expect("create the oracle directory");
                let svg = kicad_cli(&["sch", "export", "svg", "--output"], &oracle.join("svg"), &file);
                let erc = kicad_cli(&["sch", "erc", "--format", "json", "--severity-all", "--output"], &oracle.join("erc.json"), &file);
                fs::write(oracle.join(".done"), format!("svg {svg} erc {erc}")).expect("mark the oracle done");
                (svg, erc)
            }
        };
        if let Some(problem) = oracle_problem(&oracle, &svg_code, &erc_code) {
            *tally.entry("oracle failed".into()).or_default() += 1;
            reports.push(format!("ORACLE FAILED {name}: {problem}"));
            continue;
        }
        let out = work.join("kelvin-svg");
        let argv: Vec<String> = ["kelvin", "sch", "export", "svg", "-o"].iter().map(std::string::ToString::to_string).chain([out.display().to_string(), file.display().to_string()]).collect();
        let outcome = kelvin_ax::cli::execute(&argv);
        let svgs = |dir: &Path| -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(dir)
                .map(|entries| entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".svg")).collect())
                .unwrap_or_default();
            names.sort();
            names
        };
        let theirs = svgs(&oracle.join("svg"));
        if outcome.code != 0 {
            if theirs.is_empty() && !oracle.join("erc.json").exists() {
                let known = KICAD_REJECTS.contains(&(name.as_str(), svg_code.as_str(), erc_code.as_str()));
                *tally.entry(if known { "both reject" } else { "new both reject" }.into()).or_default() += 1;
                reports.push(format!("BOTH REJECT {name}: kicad exit code {svg_code} (svg export) and {erc_code} (erc), kelvin exit code {}", outcome.code));
            } else {
                *tally.entry("kelvin failed".into()).or_default() += 1;
                reports.push(format!("KELVIN FAILED {name}: {}", outcome.stderr.trim()));
            }
            continue;
        }
        let ours = svgs(&out);
        for svg in &theirs {
            let (class, detail) =
                if ours.contains(svg) { crate::plot::compare_file(&out.join(svg), &oracle.join("svg").join(svg), "svg") } else { (crate::plot::Class::Missing, String::new()) };
            *tally.entry(format!("svg {class:?}")).or_default() += 1;
            if class != crate::plot::Class::Equal {
                let kept = oracle.join(format!("{svg}.ours"));
                let _ = fs::copy(out.join(svg), &kept);
                reports.push(format!("SVG {class:?} {name} {svg}: {detail}"));
            }
        }
        for svg in ours.iter().filter(|svg| !theirs.contains(svg)) {
            *tally.entry("svg Extra".into()).or_default() += 1;
            reports.push(format!("SVG Extra {name} {svg}"));
        }
        let severities = RPT_SEVERITY_ERROR | RPT_SEVERITY_WARNING | RPT_SEVERITY_EXCLUSION;
        let expected = fs::read_to_string(oracle.join("erc.json")).map(|text| violations(&text));
        let report = kelvin_engine::sch::erc::json_report_file(&file, severities, Units::Mm);
        let written = report.as_ref().map(|text| violations(text));
        match (expected, written) {
            (Ok(expected), Ok(written)) if expected == written => *tally.entry("erc equal".into()).or_default() += 1,
            (Ok(expected), Ok(written)) => {
                *tally.entry("erc different".into()).or_default() += 1;
                fs::write(oracle.join("erc.json.ours"), report.as_deref().unwrap_or_default()).expect("write Kelvin's ERC report");
                let only = |a: &[Violation], b: &[Violation]| a.iter().filter(|v| !b.contains(v)).count();
                let first = expected.iter().find(|v| !written.contains(v)).or(written.iter().find(|v| !expected.contains(v)));
                reports.push(format!(
                    "ERC {name}: {} only in kicad, {} only in kelvin; e.g. {first:?}",
                    only(&expected, &written),
                    only(&written, &expected)
                ));
            }
            (Err(_), _) => *tally.entry("erc no oracle".into()).or_default() += 1,
            (_, Err(error)) => {
                *tally.entry("erc kelvin failed".into()).or_default() += 1;
                reports.push(format!("ERC KELVIN FAILED {name}: {error}"));
            }
        }
    }
    let _ = fs::remove_dir_all(&work);
    for report in &reports {
        println!("{report}");
    }
    println!("import-misc {LEGACY_SCHEMATIC}: {roots} roots");
    println!("{}", child_process_line());
    for (class, count) in &tally {
        println!("  {class}: {count}");
    }
    let clean = tally.keys().all(|class| matches!(class.as_str(), "svg Equal" | "erc equal" | "both reject"));
    if clean { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::oracle_run::dying::{exits_with, hangs};

    #[test]
    fn an_oracle_run_that_ends_early_is_named_and_the_recorded_codes_round_trip() {
        let folder = crate::oracle_run::fakes::scratch("import-misc");
        fs::create_dir_all(folder.join("svg")).unwrap();
        let stopped = end_text(run_child(&mut hangs(), Duration::from_millis(600)));
        let refused = end_text(run_child(&mut exits_with(3), Duration::from_secs(20)));
        let zero = end_text(run_child(&mut exits_with(0), Duration::from_secs(20)));
        assert_eq!((stopped.as_str(), refused.as_str(), zero.as_str()), (STOPPED, "3", "0"));
        assert_eq!(oracle_codes(&format!("svg {refused} erc {zero}")), Some(("3".to_string(), "0".to_string())));
        assert_eq!(oracle_codes("svg true erc false"), None);
        assert!(oracle_problem(&folder, &stopped, &zero).unwrap().contains("time limit"));
        assert!(oracle_problem(&folder, "0", &CRASHED.to_string()).unwrap().contains("crashed"));
        assert!(oracle_problem(&folder, "0", "3").unwrap().contains("wrote no svg"));
        fs::write(folder.join("svg").join("a.svg"), "<svg/>").unwrap();
        assert!(oracle_problem(&folder, "0", "0").unwrap().contains("erc.json"));
        fs::write(folder.join("erc.json"), "{\"sheets\": [").unwrap();
        assert!(oracle_problem(&folder, "0", "0").unwrap().contains("cut"));
        fs::write(folder.join("erc.json"), "{\"sheets\": []}").unwrap();
        assert_eq!(oracle_problem(&folder, "0", "0"), None);
        assert_eq!(oracle_problem(&folder, "1", "3"), None);
        let _ = fs::remove_dir_all(&folder);
    }
}
