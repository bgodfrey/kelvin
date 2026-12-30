use std::io::IsTerminal;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use kelvin_engine::core::job::Job;
use kelvin_engine::core::{Call, autoroute_digest};
use serde_json::{Map, Value, json};

use crate::board_command::{self, nanometres, save};
use crate::cli::{Outcome, gate};

const AFTER_ROUTE_OPENS: u32 = 20;

const USAGE: &str = "usage: kelvin pcb autoroute BOARD [--net NAME]... [--layers F.Cu,B.Cu] [--pairs] [--shove]\n\
                                              [--confirm-hv NET]... [--not-hv NET]...\n\
                                              [--no-vias] [--via-cost MM] [--via-kind LAYER,LAYER,DIAMETER,DRILL]...\n\
                                              [--max-seconds N] [--retry] [--check fast|full] [--explain]\n\
                                              [-o FILE.kicad_pcb] [--dry-run] [--json] [--require-complete] [--force]\n\
\n\
Routes the open connections of a board (of the given nets with --net, repeated) with the board router,\n\
then saves the board in place (or to -o). --layers puts new tracks on those copper layers only; vias\n\
still reach filled zones on the others. --via-kind F.Cu,In1.Cu,0.25,0.1 also allows that blind, buried or\n\
micro via; repeat it for more. --dry-run routes but writes nothing. With --json the full\n\
result is printed as JSON and nothing else; its written list names the files that were saved.\n\
A net whose name sounds like high voltage stops the run until you decide: --confirm-hv NET keeps the wider\n\
spacing, --not-hv NET routes it by the project's own rules. Repeat them for more nets.\n\
--max-seconds limits the whole command: opening, search, checks, zone refill and save. When the time runs\n\
out, the routes that passed the checks are kept and saved, the rest is listed as not routed, and the\n\
exit code is 2. --retry tries checked alternatives within the time limit. Lengths are in millimetres.\n\
--via-cost replaces the project's own via cost, or the usual one: 30 mm, or 10 mm with track directions.\n\
Ctrl-C ends the run at once; the board file is written only at the end, so it stays untouched.\n\
Exit code 2 with --require-complete when a connection stays open, is skipped, or was not tried, or when\n\
time ran out. Nothing is written then, nor when the checks that do {save: true} runs hold the change (new DRC or ERC\n\
errors, changed rules, pads off their nets; exit code 1). --force writes anyway.";

#[derive(Debug, PartialEq)]
struct Options {
    board: PathBuf,
    output: Option<PathBuf>,
    args: Map<String, Value>,
    dry_run: bool,
    json: bool,
    require_complete: bool,
    force: bool,
}

fn via_kind(text: &str) -> Result<Value, String> {
    let wrong = || format!("--via-kind takes two layers, a diameter and a drill, such as F.Cu,In1.Cu,0.25,0.1, not {text:?}");
    let parts: Vec<&str> = text.split(',').map(str::trim).collect();
    let &[from, to, diameter, drill] = parts.as_slice() else { return Err(wrong()) };
    let size = |text: &str| text.parse::<f64>().map_err(|_| wrong());
    Ok(json!({ "layers": [from, to], "diameter_mm": size(diameter)?, "drill_mm": size(drill)? }))
}

fn options(args: &[String]) -> Result<Options, String> {
    let (mut board, mut output, mut dry_run, mut json, mut require_complete, mut force) = (None, None, false, false, false, false);
    let mut call = Map::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--net" | "--confirm-hv" => {
                let net = value()?;
                let key = if arg == "--net" { "nets" } else { "confirm_hv" };
                match call.get_mut(key) {
                    Some(Value::Array(nets)) => nets.push(json!(net)),
                    _ => drop(call.insert(key.to_owned(), json!([net]))),
                }
            }
            "--not-hv" => {
                let entry = json!({ "net": value()?, "soft": true });
                match call.get_mut("intent_overrides") {
                    Some(Value::Array(entries)) => entries.push(entry),
                    _ => drop(call.insert("intent_overrides".to_owned(), json!([entry]))),
                }
            }
            "--layers" => drop(call.insert("layers".to_owned(), json!(value()?.split(',').map(str::trim).collect::<Vec<_>>()))),
            "--pairs" => drop(call.insert("pairs".to_owned(), json!(true))),
            "--retry" => drop(call.insert("retry".to_owned(), json!(true))),
            "--shove" => drop(call.insert("shove".to_owned(), json!(true))),
            "--explain" => drop(call.insert("explain".to_owned(), json!(true))),
            "--no-vias" => drop(call.insert("vias".to_owned(), json!(false))),
            "--via-cost" => drop(call.insert("via_cost".to_owned(), json!(nanometres(arg, value()?)?))),
            "--via-kind" => {
                let entry = via_kind(value()?)?;
                match call.get_mut("via_kinds") {
                    Some(Value::Array(entries)) => entries.push(entry),
                    _ => drop(call.insert("via_kinds".to_owned(), json!([entry]))),
                }
            }
            "--max-seconds" => {
                let text = value()?;
                let seconds: i64 = text.parse().map_err(|_| format!("--max-seconds takes whole seconds, not {text:?}"))?;
                if seconds < 0 {
                    return Err(format!("--max-seconds {text} is out of range"));
                }
                drop(call.insert("max_seconds".to_owned(), json!(seconds)));
            }
            "--check" => {
                let text = value()?;
                if !matches!(text.as_str(), "fast" | "full") {
                    return Err(format!("--check takes fast or full, not {text:?}"));
                }
                drop(call.insert("check".to_owned(), json!(text)));
            }
            "-o" | "--output" => output = Some(PathBuf::from(value()?)),
            "--dry-run" => dry_run = true,
            "--json" => json = true,
            "--require-complete" => require_complete = true,
            "--force" => force = true,
            other if other.starts_with('-') || board.is_some() => return Err(format!("unknown argument {other}")),
            other => board = Some(PathBuf::from(other)),
        }
    }
    let board: PathBuf = board.ok_or("no board given")?;
    Ok(Options { board, output, args: call, dry_run, json, require_complete, force })
}

fn unfinished(stopped: Option<&str>, require_complete: bool, open: bool) -> Option<String> {
    match stopped {
        Some("time_limit") if !require_complete => None,
        Some(stopped) => Some(format!("the run stopped early ({stopped})")),
        None => (require_complete && open).then(|| "--require-complete and connections stay open".to_owned()),
    }
}

fn summary(digest: &Value) -> String {
    let mut out = format!("routed {} of {}\n", digest["routed"], digest["of"]);
    if let Some(board) = digest["board_opens"].as_u64() {
        if let Some(nets) = digest["net_opens"].as_u64() {
            out.push_str(&format!("open connections on requested nets {nets}, whole board {board}\n"));
        } else {
            out.push_str(&format!("open connections on board {board}\n"));
        }
    }
    let rows = |list: &Value| {
        list.as_array()
            .into_iter()
            .flatten()
            .map(|row| {
                let text = |key: &str| row[key].as_str().unwrap_or_default();
                let mut line = format!("  {}  {} to {}: {}", text("net"), text("from"), text("to"), text("why"));
                for key in ["kind", "blocker", "fix"] {
                    if let Some(value) = row[key].as_str() {
                        line.push_str(&format!("  {key}={value}"));
                    }
                }
                line.push('\n');
                line
            })
            .collect::<String>()
    };
    out.push_str(&rows(&digest["open"]));
    out.push_str(&rows(&digest["skipped"]));
    if let Some(next) = digest["open_by"]["next"].as_str() {
        out.push_str(next);
        out.push('\n');
    }
    out.push_str(&format!("vias {}, length {} mm, {} s\n", digest["vias"], digest["length_mm"], digest["seconds"]));
    if let Some(stopped) = digest["stopped"].as_str() {
        out.push_str(&format!("stopped: {stopped}\n"));
        if stopped == "time_limit" {
            out.push_str(&format!("Time ran out before the run was done: {} connections are not routed. Run it again to route more.\n", digest["open_count"]));
        }
    }
    let warnings: Vec<String> = digest["warnings"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| format!("{} ×{}", row["code"].as_str().unwrap_or_default(), row["count"]))
        .collect();
    if !warnings.is_empty() {
        out.push_str(&format!("warnings: {}\n", warnings.join(", ")));
    }
    if let Some(not_applied) = digest["not_applied"].as_array() {
        out.push_str(&format!("not applied: {} items changed on the board while routing\n", not_applied.len()));
    }
    out
}

fn progress(job: Arc<Job>, done: Arc<AtomicBool>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut shown: Option<(String, usize, usize)> = None;
        let mut last = Instant::now();
        while !done.load(Ordering::Relaxed) {
            let (finished, total) = job.progress();
            let now = (job.label().to_owned(), finished, total);
            if shown.as_ref() != Some(&now) && last.elapsed() >= Duration::from_millis(250) {
                eprintln!("{}", if total > 0 { format!("{} {finished} of {total}", now.0) } else { now.0.clone() });
                shown = Some(now);
                last = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    })
}

pub fn run(args: &[String]) -> Outcome {
    board_command::with_options(args, USAGE, options, route)
}

fn route(options: Options) -> Outcome {
    let job = Arc::new(Job::default());
    if let Some(seconds) = options.args.get("max_seconds").and_then(Value::as_u64).filter(|&seconds| seconds > 0) {
        job.bound(Duration::from_secs(seconds));
    }
    let opening = Instant::now();
    let (_claim, mut engine) = match board_command::open(&options.board, !options.dry_run) {
        Ok(opened) => opened,
        Err(outcome) => return outcome,
    };
    job.keep_after_route(opening.elapsed() * AFTER_ROUTE_OPENS);
    let input = match engine.autoroute_input(&Value::Object(options.args)) {
        Ok(input) => input,
        Err(error) => return Outcome::failed(1, error),
    };
    let done = Arc::new(AtomicBool::new(false));
    let watcher = std::io::stderr().is_terminal().then(|| progress(job.clone(), done.clone()));
    let routed = input.run(&job);
    done.store(true, Ordering::Relaxed);
    if let Some(watcher) = watcher {
        let _ = watcher.join();
    }
    let routed = match routed {
        Ok(routed) => routed,
        Err(error) => return Outcome::failed(1, error),
    };
    if !engine.hand_over_autorouted(routed) {
        return Outcome::failed(1, "the board changed while it routed, so the routes were not kept");
    }
    let applied = match engine.apply_batch(&[Call { command: "board.merge_autorouted".to_owned(), args: json!({}) }]) {
        Ok(applied) => applied,
        Err(error) => return Outcome::failed(1, error.error.to_string()),
    };
    let mut output = applied.output.into_iter().next().unwrap_or(Value::Null);
    let digest = autoroute_digest(&output, 100_000);
    let remaining = digest["net_opens"].as_u64().or_else(|| digest["board_opens"].as_u64());
    let open = remaining != Some(0) || digest["open_count"].as_u64().unwrap_or(0) > 0 || digest["skipped"].as_array().is_some_and(|skipped| !skipped.is_empty());
    let unfinished = unfinished(digest["stopped"].as_str(), options.require_complete, open);
    let mut code = if unfinished.is_some() || digest["stopped"] == "time_limit" { 2 } else { 0 };
    let (mut written, mut said, mut stderr) = (Vec::new(), String::new(), String::new());
    if !options.dry_run {
        let held = match unfinished {
            Some(why) => Some(why),
            None => gate::holds(&mut engine).err(),
        };
        if let Some(why) = held.as_ref().filter(|_| !options.force) {
            code = code.max(1);
            stderr = format!("nothing was written: {why}\n--force writes it anyway\n");
        } else {
            if let Some(why) = &held {
                said = format!("Saving because of --force, although {why}\n");
            }
            match save(&mut engine, options.output.as_deref()) {
                Ok(paths) => written = paths.iter().map(|path| path.display().to_string()).collect(),
                Err(message) => {
                    code = 1;
                    stderr = format!("{message}\n");
                }
            }
        }
    }
    let stdout = if options.json {
        if let Some(fields) = output.as_object_mut() {
            fields.insert("written".to_owned(), json!(written));
        }
        stderr.insert_str(0, &said);
        format!("{}\n", serde_json::to_string(&output).unwrap_or_default())
    } else {
        written.iter().fold(summary(&digest) + &said, |out, path| out + &format!("Saved {path}\n"))
    };
    Outcome { code, stdout, stderr, ..Outcome::default() }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use super::*;

    #[test]
    fn a_run_that_timed_out_is_saved_unless_completeness_was_required() {
        assert_eq!(unfinished(Some("time_limit"), false, true), None);
        assert!(unfinished(Some("time_limit"), true, true).is_some());
        assert!(unfinished(Some("discarded"), false, false).is_some());
    }

    const BOARD: &str = r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(generator_version "10.0")
	(general (thickness 1.6))
	(paper "A4")
	(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
	(net 1 "GND")
	(net 2 "A")
	(net 3 "B")
	(gr_rect (start 100 96) (end 140 130) (stroke (width 0.05) (type default)) (fill no) (layer "Edge.Cuts") (uuid "11111111-1111-1111-1111-111111111401"))
	(zone (net "GND") (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111402") (hatch edge 0.5) (connect_pads yes (clearance 0.2)) (min_thickness 0.2) (filled_areas_thickness no) (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts (xy 100 100) (xy 120 100) (xy 120 110) (xy 100 110))))
	(zone (net "") (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111403") (hatch edge 0.5)
        (keepout (tracks not_allowed) (vias not_allowed) (pads allowed) (copperpour allowed) (footprints allowed))
        (polygon (pts (xy 108 111) (xy 112 111) (xy 112 113) (xy 108 113))))
	(footprint "P" (layer "F.Cu") (uuid "22222222-0000-4000-8000-000000000001") (at 103 105)
		(property "Reference" "U1" (at 0 0 0) (layer "F.SilkS") (uuid "33333333-0000-4000-8000-000000000001"))
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "GND") (uuid "22222222-0000-4000-8000-000000000002")))
	(footprint "P" (layer "F.Cu") (uuid "22222222-0000-4000-8000-000000000003") (at 117 105)
		(property "Reference" "U2" (at 0 0 0) (layer "F.SilkS") (uuid "33333333-0000-4000-8000-000000000002"))
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "GND") (uuid "22222222-0000-4000-8000-000000000004")))
	(footprint "P" (layer "F.Cu") (uuid "22222222-0000-4000-8000-000000000005") (at 110 98)
		(property "Reference" "U3" (at 0 0 0) (layer "F.SilkS") (uuid "33333333-0000-4000-8000-000000000003"))
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 2 "A") (uuid "22222222-0000-4000-8000-000000000006")))
	(footprint "P" (layer "F.Cu") (uuid "22222222-0000-4000-8000-000000000007") (at 110 112)
		(property "Reference" "U4" (at 0 0 0) (layer "F.SilkS") (uuid "33333333-0000-4000-8000-000000000004"))
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 2 "A") (uuid "22222222-0000-4000-8000-000000000008")))
	(footprint "P" (layer "F.Cu") (uuid "22222222-0000-4000-8000-000000000009") (at 125 98)
		(property "Reference" "U5" (at 0 0 0) (layer "F.SilkS") (uuid "33333333-0000-4000-8000-000000000005"))
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 3 "B") (uuid "22222222-0000-4000-8000-00000000000a")))
	(footprint "P" (layer "F.Cu") (uuid "22222222-0000-4000-8000-00000000000b") (at 125 112)
		(property "Reference" "U6" (at 0 0 0) (layer "F.SilkS") (uuid "33333333-0000-4000-8000-000000000006"))
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 3 "B") (uuid "22222222-0000-4000-8000-00000000000c")))
)
"#;

    fn board(name: &str) -> PathBuf {
        let directory = crate::ax::tests::scratch(name);
        let file = directory.join("b.kicad_pcb");
        std::fs::write(&file, BOARD).unwrap();
        file
    }

    fn words(file: &Path, extra: &[&str]) -> Vec<String> {
        std::iter::once(file.to_str().unwrap().to_string()).chain(extra.iter().map(|word| word.to_string())).collect()
    }

    #[test]
    fn an_autorouted_board_is_saved_with_a_backup() {
        let file = board("autoroute-cli-save");
        std::fs::write(file.with_extension("kicad_pro"), "{}").unwrap();
        let outcome = run(&words(&file, &["--net", "B", "--no-vias", "--max-seconds", "30"]));
        assert_eq!(outcome.code, 0, "{}{}", outcome.stdout, outcome.stderr);
        let saved = std::fs::read_to_string(&file).unwrap();
        let dir = file.parent().unwrap();
        let backups = dir.join("b-backups");
        let original = if backups.is_dir() {
            let archive = std::fs::read_dir(backups).unwrap().map(|e| e.unwrap().path())
                .find(|p| p.extension().is_some_and(|ext| ext == "zip")).unwrap();
            kelvin_engine::gerber::zip_entries(&std::fs::read(archive).unwrap()).unwrap().into_iter()
                .find(|entry| entry.name == "b.kicad_pcb").unwrap().data
        } else {
            let show = std::process::Command::new("git").arg("-C").arg(dir.join(".history"))
                .args(["show", "Save_before-kelvin_1:b.kicad_pcb"]).output().unwrap();
            assert!(show.status.success(), "{}", String::from_utf8_lossy(&show.stderr));
            show.stdout
        };
        assert_eq!(original, BOARD.as_bytes());
        assert_ne!(saved, BOARD, "the routed track was saved");
        assert!(saved.contains("(segment"), "{saved}");
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn an_open_on_the_board_cannot_pass_require_complete_because_the_planner_filled_its_copy() {
        let file = board("autoroute-cli-unfilled");
        let result = run(&words(&file, &["--net", "GND", "--require-complete", "--json"]));
        assert_eq!(result.code, 2, "{}{}", result.stdout, result.stderr);
        let report: Value = serde_json::from_str(&result.stdout).unwrap();
        assert_eq!(report["connections"], 0, "{report}");
        assert_eq!(report["net_opens"], 1, "{report}");
        assert_eq!(report["open_by"]["remaining"], 1, "{report}");
        assert_eq!(report["written"], json!([]));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), BOARD);
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    const BLOCKED: &str = r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(generator_version "10.0")
	(general (thickness 1.6))
	(paper "A4")
	(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
	(net 1 "A")
	(net 2 "B")
	(gr_rect (start 100 96) (end 112 104) (stroke (width 0.05) (type default)) (fill no) (layer "Edge.Cuts") (uuid "11111111-1111-1111-1111-111111111401"))
	(zone (net "") (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111403") (hatch edge 0.5)
		(keepout (tracks not_allowed) (vias not_allowed) (pads allowed) (copperpour allowed) (footprints allowed))
		(polygon (pts (xy 101 101) (xy 103 101) (xy 103 103) (xy 101 103))))
	(footprint "P" (layer "F.Cu") (uuid "22222222-0000-4000-8000-000000000001") (at 102 98)
		(property "Reference" "U1" (at 0 0 0) (layer "F.SilkS") (uuid "33333333-0000-4000-8000-000000000001"))
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "A") (uuid "22222222-0000-4000-8000-000000000002")))
	(footprint "P" (layer "F.Cu") (uuid "22222222-0000-4000-8000-000000000003") (at 102 102)
		(property "Reference" "U2" (at 0 0 0) (layer "F.SilkS") (uuid "33333333-0000-4000-8000-000000000002"))
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "A") (uuid "22222222-0000-4000-8000-000000000004")))
	(footprint "P" (layer "F.Cu") (uuid "22222222-0000-4000-8000-000000000005") (at 109 98)
		(property "Reference" "U3" (at 0 0 0) (layer "F.SilkS") (uuid "33333333-0000-4000-8000-000000000003"))
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 2 "B") (uuid "22222222-0000-4000-8000-000000000006")))
	(footprint "P" (layer "F.Cu") (uuid "22222222-0000-4000-8000-000000000007") (at 109 102)
		(property "Reference" "U4" (at 0 0 0) (layer "F.SilkS") (uuid "33333333-0000-4000-8000-000000000004"))
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 2 "B") (uuid "22222222-0000-4000-8000-000000000008")))
)
"#;

    #[test]
    fn contract_an_unfinished_run_writes_the_board_only_when_forced_and_json_names_the_files() {
        let file = board("autoroute-cli-held");
        std::fs::write(&file, BLOCKED).unwrap();
        let args = ["--net", "A", "--net", "B", "--no-vias", "--require-complete", "--json"];
        let held = run(&words(&file, &args));
        assert_eq!(held.code, 2, "{}{}", held.stdout, held.stderr);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), BLOCKED, "a failed run left the board byte-identical");
        assert!(held.stderr.contains("nothing was written"), "{}", held.stderr);
        assert_eq!(serde_json::from_str::<Value>(&held.stdout).unwrap()["written"], json!([]));
        let forced = run(&words(&file, &[&args[..], &["--force"]].concat()));
        assert_eq!(forced.code, 2, "{}{}", forced.stdout, forced.stderr);
        assert_ne!(std::fs::read_to_string(&file).unwrap(), BLOCKED);
        let written = serde_json::from_str::<Value>(&forced.stdout).unwrap()["written"].clone();
        assert!(written.as_array().unwrap().iter().any(|path| path.as_str().unwrap().ends_with("b.kicad_pcb")), "{written}");
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_dry_run_writes_nothing_and_json_prints_only_the_result() {
        let file = board("autoroute-cli-dry");
        let outcome = run(&words(&file, &["--net", "B", "--no-vias", "--dry-run", "--json"]));
        assert_eq!(outcome.code, 0, "{}{}", outcome.stdout, outcome.stderr);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), BOARD, "the dry run left the board byte-identical");
        let parsed: Value = serde_json::from_str(&outcome.stdout).expect("stdout is one JSON value");
        assert_eq!(parsed["routed"], json!(1), "{parsed}");
        assert_eq!(parsed["connections"], json!(1), "{parsed}");
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

}
