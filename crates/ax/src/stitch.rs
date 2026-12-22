use std::path::{Path, PathBuf};

use kelvin_engine::core::{Call, DocId, Engine};
use serde_json::{json, Map, Value};

use crate::cli::{Outcome, gate};
use crate::fab::failure;

const USAGE: &str = "usage: kelvin pcb stitch BOARD --net NAME [--along edge|zone|area] [--zone UUID] [--spacing MM]\n\
                                              [--offset MM] [--via DIAMETER/DRILL] [--keep-away NET=MM]\n\
                                              [-o FILE.kicad_pcb] [--dry-run] [--force]\n\
\n\
Places stitching vias for a net along the board edge, along a zone outline or in a grid over the filled\n\
copper of a zone (--along area), 2 mm apart by default, with the via size of the net's class. A place\n\
that would break a design rule is skipped: the full DRC runs with refilled zones, and no new violation\n\
stays. --keep-away (repeatable) keeps the edge of every via at least MM from the copper of a net on every\n\
layer. Lengths are in millimetres. The board is saved in place unless -o names another file; --dry-run\n\
only reports.\n\
Nothing is written when the checks that do {save: true} runs hold the change (new DRC or ERC errors,\n\
changed rules, pads off their nets; exit code 1); --force writes anyway. A run that gives up places no\n\
via, writes nothing and exits 1.";

#[derive(Debug, PartialEq)]
struct Options {
    board: PathBuf,
    output: Option<PathBuf>,
    args: Map<String, Value>,
    dry_run: bool,
    force: bool,
}

pub(crate) fn nanometres(flag: &str, text: &str) -> Result<i64, String> {
    let value: f64 = text.parse().map_err(|_| format!("{flag} takes a length in millimetres, not {text:?}"))?;
    if !(0.0..=1000.0).contains(&value) {
        return Err(format!("{flag} {text} is out of range"));
    }
    Ok((value * 1e6).round() as i64)
}

fn options(args: &[String]) -> Result<Options, String> {
    let (mut board, mut output, mut dry_run, mut force) = (None, None, false, false);
    let mut call = Map::new();
    let mut keep_away = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--net" => drop(call.insert("net".to_string(), json!(value()?))),
            "--along" => drop(call.insert("along".to_string(), json!(value()?))),
            "--zone" => drop(call.insert("zone".to_string(), json!(value()?))),
            "--spacing" => drop(call.insert("spacing".to_string(), json!(nanometres(arg, value()?)?))),
            "--offset" => drop(call.insert("offset".to_string(), json!(nanometres(arg, value()?)?))),
            "--via" => {
                let text = value()?;
                let (diameter, drill) = text.split_once('/').ok_or_else(|| format!("--via takes DIAMETER/DRILL, not {text:?}"))?;
                call.insert("diameter".to_string(), json!(nanometres(arg, diameter)?));
                call.insert("drill".to_string(), json!(nanometres(arg, drill)?));
            }
            "--keep-away" => {
                let text = value()?;
                let (net, distance) = text.rsplit_once('=').ok_or_else(|| format!("--keep-away takes NET=MM, not {text:?}"))?;
                keep_away.push(json!({ "net": net, "distance": nanometres(arg, distance)? }));
            }
            "-o" | "--output" => output = Some(PathBuf::from(value()?)),
            "--dry-run" => dry_run = true,
            "--force" => force = true,
            other if other.starts_with('-') || board.is_some() => return Err(format!("unknown argument {other}")),
            other => board = Some(PathBuf::from(other)),
        }
    }
    let board: PathBuf = board.ok_or("no board given")?;
    if !keep_away.is_empty() {
        call.insert("keep_away".to_string(), json!(keep_away));
    }
    Ok(Options { board, output, args: call, dry_run, force })
}

fn millimetres(value: &Value) -> f64 {
    value.as_f64().unwrap_or_default() / 1e6
}

fn summary(report: &Value) -> String {
    format!(
        "net {}: {} vias of {}/{} mm placed, {} mm apart, {} mm inside the outline\n\
         {} places tried, {} without room, {} taken out by DRC ({} rounds)\n\
         DRC violations: {} before, {} after\n",
        report["net"].as_str().unwrap_or_default(),
        report["placed"],
        millimetres(&report["diameter"]),
        millimetres(&report["drill"]),
        millimetres(&report["spacing"]),
        millimetres(&report["offset"]),
        report["places_tried"],
        report["skipped_without_room"],
        report["removed_by_drc"],
        report["drc_rounds"],
        report["violations_before"],
        report["violations_after"],
    )
}

pub(crate) fn save(engine: &mut Engine, output: Option<&Path>) -> Result<Vec<PathBuf>, String> {
    let Some(path) = output else { return engine.save().map_err(|error| error.to_string()) };
    if path.extension().is_none_or(|extension| extension != "kicad_pcb") {
        return Err(format!("{}: -o writes a board, so it needs the extension .kicad_pcb", path.display()));
    }
    engine.backup_before_first_save().map_err(|failed| failed.to_string())?;
    kelvin_engine::atomic_file::write_text(path, &engine.design().render(DocId::Board)).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(vec![path.to_path_buf()])
}

pub fn run(args: &[String]) -> Outcome {
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        return Outcome { stdout: format!("{USAGE}\n"), ..Outcome::default() };
    }
    let options = match options(args) {
        Ok(options) => options,
        Err(message) => return failure(1, format!("{message}\n{USAGE}")),
    };
    let _claim = match (!options.dry_run).then(|| crate::claim::take(&options.board)).transpose() {
        Ok(claim) => claim,
        Err(message) => return failure(1, message),
    };
    let mut engine = match Engine::open(&options.board) {
        Ok(engine) => engine,
        Err(error) => return failure(3, format!("{}: {error}", options.board.display())),
    };
    let call = Call { command: "board.stitch_vias".to_string(), args: Value::Object(options.args) };
    let report = match gate::board_edit(&mut engine, call) {
        Ok(report) => report,
        Err(error) => return failure(1, error),
    };
    let mut stdout = summary(&report);
    for warning in report["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        stdout.push_str(&format!("{warning}\n"));
    }
    let gave_up = report["gave_up"] == true;
    if gave_up {
        stdout.push_str("The DRC still found a new violation after the last round: every via was taken out again\n");
    }
    if report["placed"] == 0 {
        stdout.push_str("Nothing placed: the board is unchanged\n");
    } else if !options.dry_run {
        if let Err(why) = gate::holds(&mut engine) {
            if !options.force {
                return Outcome { code: 1, stdout, stderr: format!("nothing was written: {why}\n--force writes it anyway\n"), ..Outcome::default() };
            }
            stdout.push_str(&format!("Saving because of --force, although {why}\n"));
        }
        match save(&mut engine, options.output.as_deref()) {
            Ok(written) => written.iter().for_each(|path| stdout.push_str(&format!("Saved {}\n", path.display()))),
            Err(message) => return Outcome { code: 1, stdout, stderr: format!("{message}\n"), ..Outcome::default() },
        }
    }
    Outcome { code: i32::from(gave_up), stdout, ..Outcome::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stitched_board_is_saved_as_a_save_is_with_a_backup_of_the_project_and_without_truncating_it() {
        let directory = crate::ax::tests::scratch("stitch-save");
        let (board, other) = (directory.join("b.kicad_pcb"), directory.join("other-name"));
        let before = "(kicad_pcb (version 20241229) (generator \"pcbnew\"))";
        std::fs::write(directory.join("b.kicad_pro"), "{}").unwrap();
        std::fs::write(&board, before).unwrap();
        std::fs::hard_link(&board, &other).unwrap();
        let mut engine = Engine::open(&board).unwrap();
        save(&mut engine, Some(&board)).unwrap();
        assert_ne!(std::fs::read_to_string(&board).unwrap(), before);
        assert_eq!(std::fs::read_to_string(&other).unwrap(), before, "the old bytes were never written over");
        let history = std::process::Command::new("git").arg("-C").arg(directory.join(".history")).args(["show", "Save_before-kelvin_1:b.kicad_pcb"]).output().unwrap();
        let zipped = directory.join("b-backups").is_dir();
        assert!(zipped || String::from_utf8_lossy(&history.stdout) == before, "the board as it was is kept");
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn stitch_given_a_project_file_writes_the_board_and_leaves_the_project_file() {
        let zone = "(zone (net \"GND\") (layers \"F.Cu\" \"B.Cu\") (uuid \"dddddddd-0000-4000-8000-000000000001\") (hatch edge 0.5) (connect_pads (clearance 0.2)) (min_thickness 0.2) (filled_areas_thickness no) (fill (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts (xy 0 0) (xy 20 0) (xy 20 10) (xy 0 10))))";
        let edge = "(gr_rect (start 0 0) (end 20 10) (stroke (width 0.1) (type default)) (fill no) (layer \"Edge.Cuts\") (uuid \"dddddddd-0000-4000-8000-000000000002\"))";
        let text = format!("(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) {edge} {zone})");
        let directory = crate::ax::tests::scratch("stitch-project");
        let (project, board) = (directory.join("b.kicad_pro"), directory.join("b.kicad_pcb"));
        std::fs::write(&project, "{}").unwrap();
        std::fs::write(&board, &text).unwrap();
        let args = |extra: &[&str]| [&[project.to_str().unwrap(), "--net", "GND"][..], extra].concat().iter().map(|word| word.to_string()).collect::<Vec<_>>();
        let refused = run(&args(&["-o", project.to_str().unwrap()]));
        assert!(refused.code != 0 && refused.stderr.contains(".kicad_pcb"), "{}{}", refused.stdout, refused.stderr);
        let outcome = run(&args(&[]));
        assert_eq!(outcome.code, 0, "{}{}", outcome.stdout, outcome.stderr);
        assert!(std::fs::read_to_string(&board).unwrap().contains("(via"), "{}", outcome.stdout);
        assert_eq!(std::fs::read_to_string(&project).unwrap(), "{}");
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn lengths_are_read_in_millimetres() {
        let words: Vec<String> = ["a.kicad_pcb", "--net", "GND", "--spacing", "1.5", "--via", "0.45/0.2", "--keep-away", "/RF/ANT=0.56", "--keep-away", "V=5=1"].iter().map(|word| word.to_string()).collect();
        let options = options(&words).expect("options");
        assert_eq!(Value::Object(options.args), json!({"net": "GND", "spacing": 1_500_000, "diameter": 450_000, "drill": 200_000, "keep_away": [{"net": "/RF/ANT", "distance": 560_000}, {"net": "V=5", "distance": 1_000_000}]}));
        assert_eq!(options.output, None);
    }
}
