// Port of Backplane_KiCad pcbnew/api/api_pcb_optimize_tracks.cpp (handleOptimizeTracks, PR 50) as a kelvin command.

use std::path::PathBuf;

use kelvin_engine::core::{Call, Engine};
use serde_json::{json, Map, Value};

use crate::cli::{Outcome, gate};
use crate::fab::failure;
use crate::stitch::save;

pub(crate) const USAGE: &str = "usage: kelvin pcb optimize-tracks BOARD [--net NAME]... [--track UUID]... [--effort low|medium|full] [--remove-loops]\n\
                                                              [-o FILE.kicad_pcb] [--dry-run] [--force]\n\
\n\
Shortens and straightens routed copper with the router's optimizer: segments are merged, obtuse and colinear\n\
corners joined, and pad entries and fanouts cleaned up, where the result is shorter or has fewer corners and\n\
collides with nothing. With neither --net nor --track every track of the board is a target; give one of them,\n\
not both. Lines of differential pairs and with arcs stay as they are, and so does a locked track (a line is cut\n\
at each one). --remove-loops also removes other lines between the same two joints. The board is saved in place unless -o names another file;\n\
--dry-run only reports. Nothing is written when the checks that do {save: true} runs hold the change (new DRC\n\
or ERC errors, changed rules, pads off their nets; exit code 1); --force writes anyway.";

#[derive(Debug, PartialEq)]
struct Options {
    board: PathBuf,
    output: Option<PathBuf>,
    args: Map<String, Value>,
    dry_run: bool,
    force: bool,
}

fn options(args: &[String]) -> Result<Options, String> {
    let (mut board, mut output, mut dry_run, mut force) = (None, None, false, false);
    let (mut nets, mut tracks) = (Vec::new(), Vec::new());
    let mut call = Map::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--net" => nets.push(value()?.clone()),
            "--track" => tracks.push(value()?.clone()),
            "--effort" => drop(call.insert("effort".to_string(), json!(value()?))),
            "--remove-loops" => drop(call.insert("remove_loops".to_string(), json!(true))),
            "-o" | "--output" => output = Some(PathBuf::from(value()?)),
            "--dry-run" => dry_run = true,
            "--force" => force = true,
            other if other.starts_with('-') || board.is_some() => return Err(format!("unknown argument {other}")),
            other => board = Some(PathBuf::from(other)),
        }
    }
    if !nets.is_empty() {
        call.insert("nets".to_string(), json!(nets));
    }
    if !tracks.is_empty() {
        call.insert("items".to_string(), json!(tracks));
    }
    Ok(Options { board: board.ok_or("no board given")?, output, args: call, dry_run, force })
}

fn summary(report: &Value) -> String {
    format!(
        "{} of {} lines optimized: {} tracks became {}, {} mm shorter\n\
         left as they are: {} on differential pairs, {} with arcs, {} locked\n",
        report["optimized"],
        report["considered"],
        report["tracks_before"],
        report["tracks_after"],
        report["length_saved"].as_f64().unwrap_or_default() / 1e6,
        report["skipped"]["diff_pair"],
        report["skipped"]["arcs"],
        report["skipped"]["locked"],
    )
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
    let call = Call { command: "board.optimize_tracks".to_string(), args: Value::Object(options.args) };
    let report = match gate::board_edit(&mut engine, call) {
        Ok(report) => report,
        Err(error) => return failure(1, error),
    };
    let mut stdout = summary(&report);
    if report["optimized"] == 0 && report["loops_removed"] == 0 {
        stdout.push_str("Nothing optimized: the board is unchanged\n");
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
    Outcome { stdout, ..Outcome::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|word| word.to_string()).collect()
    }

    fn staircase_board() -> String {
        let steps: Vec<String> = (0..4)
            .flat_map(|step| {
                let (x, y) = (10.0 + 2.0 * step as f64, 10.0 + 2.0 * step as f64);
                [(x, y, x + 2.0, y), (x + 2.0, y, x + 2.0, y + 2.0)]
            })
            .enumerate()
            .map(|(index, (x1, y1, x2, y2))| {
                format!("(segment (start {x1} {y1}) (end {x2} {y2}) (width 0.25) (layer \"F.Cu\") (net \"N1\") (uuid \"dddddddd-0000-4000-8000-{:012}\"))", index + 1)
            })
            .collect();
        format!(
            "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) {})",
            steps.join(" ")
        )
    }

    fn segments(file: &std::path::Path) -> usize {
        std::fs::read_to_string(file).unwrap().matches("(segment").count()
    }

    #[test]
    fn a_zigzag_board_is_saved_with_fewer_segments_and_a_dry_run_leaves_the_file_as_it_was() {
        let directory = crate::ax::tests::scratch("optimize-save");
        let (project, board) = (directory.join("b.kicad_pro"), directory.join("b.kicad_pcb"));
        std::fs::write(&project, "{}").unwrap();
        std::fs::write(&board, staircase_board()).unwrap();
        let before = std::fs::read_to_string(&board).unwrap();
        let path = board.to_str().unwrap();

        let dry = run(&words(&[path, "--dry-run"]));
        assert_eq!(dry.code, 0, "{}{}", dry.stdout, dry.stderr);
        assert!(dry.stdout.contains("1 of 1 lines optimized"), "{}", dry.stdout);
        assert_eq!(std::fs::read_to_string(&board).unwrap(), before, "a dry run writes nothing");

        let saved = run(&words(&[path]));
        assert_eq!(saved.code, 0, "{}{}", saved.stdout, saved.stderr);
        assert!(segments(&board) < 8, "{} segments are left", segments(&board));
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
