use std::collections::HashSet;
use std::env;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use kelvin_engine::core::{Author, Call, Engine};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_engine::pcb::zone_fill::{fill_board_zones_subset, release_fill_memo, set_fill_memo_enabled};
use kelvin_engine::pcb::write_board;
use kelvin_engine::progress_reporter::ProgressReporter;
use serde_json::{Value, json};

use crate::fs_util::copy_folder_files;
use crate::zones::without_new_uuids;

const USAGE: &str = "usage: cargo xtask refill-diff [FILTER] [--steps N] [--seed N] [--max-mb N]
  Fills each corpus board that has zones, then applies random edits the way an attached agent does (draft, refill of the damaged pours, commit or park and commit): moved parts, tracks and vias, added vias and tracks, deletes, undo and redo.
  A twin of the board, opened at a second path, takes the same steps with its fill memo emptied before each one. After each edit both boards must be equal byte for byte, item for item (new items have random ids, and the file orders items by id). After an undo or a redo the board must equal the board it gives back. Exit code 1 on any difference.
  The count of steps where a pour is apart from a refill of every pour is printed too: KiCad refills only the pours an edit damaged, gives a new teardrop its outline as its fill, and its iterative refill depends on the fills it starts from.";

struct Flags {
    filter: Option<String>,
    steps: usize,
    seed: u64,
    max_bytes: u64,
}

struct Roll(u64);

impl Roll {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mixed = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound.max(1) as u64) as usize
    }

    fn offset(&mut self, reach: i32) -> i32 {
        self.below(2 * reach as usize + 1) as i32 - reach
    }
}

enum Step {
    Edit(String, Vec<Call>),
    Undo,
    Redo,
}

fn flags(rest: &[&str]) -> Result<Flags, String> {
    let mut flags = Flags { filter: None, steps: 8, seed: 1, max_bytes: u64::MAX };
    let mut words = rest.iter();
    while let Some(word) = words.next() {
        let mut number = || words.next().and_then(|value| value.parse::<u64>().ok()).ok_or_else(|| format!("{word} needs a number\n{USAGE}"));
        match *word {
            "--steps" => flags.steps = number()? as usize,
            "--seed" => flags.seed = number()?,
            "--max-mb" => flags.max_bytes = number()?.saturating_mul(1_048_576),
            other if !other.starts_with("--") && flags.filter.is_none() => flags.filter = Some(other.to_string()),
            _ => return Err(USAGE.to_string()),
        }
    }
    Ok(flags)
}

fn call(command: &str, args: Value) -> Call {
    Call { command: command.to_string(), args }
}

fn moved(id: String, roll: &mut Roll) -> Call {
    call("item.move", json!({ "ids": [id], "dx": roll.offset(2_000_000), "dy": roll.offset(2_000_000) }))
}

fn track_end(track: &BoardTrack) -> kelvin_engine::geom::V2 {
    match track {
        BoardTrack::Track(track) => track.end,
        BoardTrack::Via(via) => via.pos,
    }
}

fn pick_step(board: &Board, twin: &Board, roll: &mut Roll, undone: usize) -> Option<Step> {
    let shared: HashSet<Kiid> = twin.tracks.iter().map(BoardTrack::uuid).chain(twin.footprints.iter().map(|footprint| footprint.uuid)).collect();
    let tracks: Vec<&BoardTrack> = board.tracks.iter().filter(|track| shared.contains(&track.uuid())).collect();
    let footprints: Vec<_> = board.footprints.iter().filter(|footprint| shared.contains(&footprint.uuid)).collect();
    match roll.below(9) {
        0 | 1 if !footprints.is_empty() => {
            let footprint = footprints[roll.below(footprints.len())];
            Some(Step::Edit(format!("move part {}", footprint.uuid), vec![moved(footprint.uuid.to_string(), roll)]))
        }
        2 if !tracks.is_empty() => {
            let track = tracks[roll.below(tracks.len())];
            Some(Step::Edit(format!("move track or via {}", track.uuid()), vec![moved(track.uuid().to_string(), roll)]))
        }
        3 if !tracks.is_empty() => {
            let at = track_end(tracks[roll.below(tracks.len())]);
            Some(Step::Edit(format!("add a via at {at:?}"), vec![call("board.add_via", json!({ "at": [at.x, at.y], "allow_drc_violations": true }))]))
        }
        4 if !tracks.is_empty() => {
            let track = tracks[roll.below(tracks.len())];
            let start = track_end(track);
            let end = [start.x + roll.offset(3_000_000), start.y + roll.offset(3_000_000)];
            let layer = track.layer().standard_name();
            Some(Step::Edit(format!("add a track on {layer} from {start:?}"), vec![call("board.add_track", json!({ "layer": layer, "start": [start.x, start.y], "end": end}))]))
        }
        5 if !tracks.is_empty() => {
            let track = tracks[roll.below(tracks.len())];
            Some(Step::Edit(format!("delete track or via {}", track.uuid()), vec![call("item.delete", json!({ "ids": [track.uuid().to_string()] }))]))
        }
        6 if !footprints.is_empty() => {
            let footprint = footprints[roll.below(footprints.len())];
            Some(Step::Edit(format!("delete part {}", footprint.uuid), vec![call("item.delete", json!({ "ids": [footprint.uuid.to_string()] }))]))
        }
        7 => Some(Step::Undo),
        8 if undone > 0 => Some(Step::Redo),
        _ => None,
    }
}

fn agent(engine: &mut Engine, calls: &[Call], parked: bool) -> Result<(), String> {
    let mut draft = engine.begin_draft().map_err(|_| "a draft is open".to_string())?;
    if let Err(error) = engine.extend_draft(&mut draft, calls) {
        engine.abort_draft(draft);
        return Err(format!("{}: {:?}", error.command, error.error));
    }
    if let Err(error) = engine.refill_damaged(&mut draft, &ProgressReporter::new(0)) {
        engine.abort_draft(draft);
        return Err(format!("refill: {:?}", error.error));
    }
    if parked {
        let parked = engine.park_draft(draft);
        engine.commit_parked(parked, "Edit", Author::Agent { name: "refill-diff".to_string() }).map_err(|_| "the parked draft went stale".to_string())?;
    } else {
        engine.commit_draft(draft, "Edit", Author::Agent { name: "refill-diff".to_string() });
    }
    Ok(())
}

fn whole_refill(board: &Board, path: &Path) -> Result<Board, String> {
    let mut filled = board.clone();
    set_fill_memo_enabled(false);
    let pours: Vec<u32> = (0..filled.zones.len() as u32).filter(|&at| !filled.zones[at as usize].is_teardrop_area()).collect();
    let report = fill_board_zones_subset(&mut filled, path, &pours);
    set_fill_memo_enabled(true);
    if let Some(message) = report.rules_refusal("the zones were not refilled") {
        return Err(message);
    }
    let mut merged = board.clone();
    merged.zones = filled.zones;
    merged.tracks = filled.tracks;
    merged.footprints = filled.footprints;
    Ok(merged)
}

fn zones_apart(ours: &Board, other: &Board) -> String {
    let zones: Vec<String> = ours.zones.iter().zip(&other.zones).filter(|(a, b)| a != b).map(|(zone, _)| format!("{} ({})", zone.uuid, ours.net_name(zone.net.max(0)))).collect();
    format!("{} of {} zones differ: {}", zones.len(), ours.zones.len().max(other.zones.len()), zones.join(", "))
}

fn items_of(pre: &str, written: &str) -> Vec<String> {
    let named = without_new_uuids(pre, written);
    let mut items: Vec<String> = Vec::new();
    for line in named.lines() {
        let line = match line.find("\"new-") {
            Some(at) => {
                let end = line[at + 1..].find('"').map_or(line.len(), |length| at + 1 + length);
                format!("{}\"new{}", &line[..at], &line[end..])
            }
            None => line.to_string(),
        };
        match items.last_mut() {
            Some(item) if !(line.starts_with("\t(") || line.starts_with(')')) => {
                item.push('\n');
                item.push_str(&line);
            }
            _ => items.push(line),
        }
    }
    items.sort();
    items
}

fn first_line_apart(ours: &str, other: &str) -> String {
    let at = ours.lines().zip(other.lines()).position(|(a, b)| a != b).unwrap_or_else(|| ours.lines().count().min(other.lines().count()));
    let line = |text: &str| text.lines().nth(at).unwrap_or("<end>").trim().chars().take(120).collect::<String>();
    format!("line {}: `{}` against `{}`", at + 1, line(ours), line(other))
}

fn twin_of(path: &Path) -> Result<PathBuf, String> {
    let folder = path.parent().expect("a board file has a folder").join("twin");
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    for extension in ["kicad_pcb", "kicad_pro", "kicad_dru", "kicad_prl"] {
        let file = path.with_extension(extension);
        if file.is_file() {
            std::fs::copy(&file, folder.join(file.file_name().expect("a file has a name"))).map_err(|e| e.to_string())?;
        }
    }
    Ok(folder.join(path.file_name().expect("a board file has a name")))
}

fn opened_and_filled(path: &Path) -> Result<Engine, String> {
    let mut engine = Engine::open(path).map_err(|error| format!("does not open: {error:?}"))?;
    engine.apply_without_undo(&[call("zone.fill", json!({}))]).map_err(|error| format!("the first fill was refused: {:?}", error.error))?;
    Ok(engine)
}

fn board_seed(name: &str, seed: u64) -> u64 {
    name.bytes().fold(seed.wrapping_mul(0x100_0000_01b3), |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3))
}

#[derive(Default)]
struct Tally {
    steps: usize,
    apart_from_whole: usize,
    mismatches: Vec<String>,
}

fn run_board(source: &Path, shown: &str, flags: &Flags, work: &Path) -> Result<Tally, String> {
    let stem = source.file_stem().map(|stem| stem.to_os_string()).unwrap_or_default();
    let path = copy_folder_files(source, work, |file| file.file_stem() == Some(stem.as_os_str()) && file.extension().is_some_and(|ext| ["kicad_pcb", "kicad_pro", "kicad_dru", "kicad_prl"].iter().any(|wanted| ext == *wanted)));
    let twin_path = twin_of(&path)?;
    let base = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let mut engine = opened_and_filled(&path)?;
    release_fill_memo(&twin_path);
    let mut twin = opened_and_filled(&twin_path)?;
    let mut tally = Tally::default();
    let start = write_board(engine.design().pcb());
    let twin_start = write_board(twin.design().pcb());
    if items_of(&base, &start) != items_of(&base, &twin_start) {
        tally.mismatches.push(format!("{shown}: the first fill differs from a fill with an empty memo, {}, {}", zones_apart(engine.design().pcb(), twin.design().pcb()), first_line_apart(&items_of(&base, &start).join("\n"), &items_of(&base, &twin_start).join("\n"))));
        return Ok(tally);
    }
    let mut roll = Roll(board_seed(shown, flags.seed));
    let (mut history, mut undo_texts, mut redo_texts): (Vec<String>, Vec<String>, Vec<String>) = (Vec::new(), Vec::new(), Vec::new());
    let mut tries = 0;
    while tally.steps < flags.steps && tries < flags.steps * 4 {
        tries += 1;
        let Some(step) = pick_step(engine.design().pcb(), twin.design().pcb(), &mut roll, redo_texts.len()) else { continue };
        let pre = write_board(engine.design().pcb());
        release_fill_memo(&twin_path);
        let problem = match step {
            Step::Edit(label, calls) => {
                let parked = roll.below(2) == 0;
                let ours = agent(&mut engine, &calls, parked);
                let theirs = agent(&mut twin, &calls, parked);
                match (ours, theirs) {
                    (Err(refused), Err(_)) => {
                        history.push(format!("refused: {label}: {refused}"));
                        continue;
                    }
                    (Ok(()), Ok(())) => {
                        history.push(label);
                        undo_texts.push(pre.clone());
                        redo_texts.clear();
                        let ours = items_of(&base, &write_board(engine.design().pcb()));
                        let fresh = items_of(&base, &write_board(twin.design().pcb()));
                        (ours != fresh).then(|| format!("differs from the same edit with an empty fill memo, {}, {}", zones_apart(engine.design().pcb(), twin.design().pcb()), first_line_apart(&ours.join("\n"), &fresh.join("\n"))))
                    }
                    (ours, theirs) => {
                        history.push(label);
                        Some(format!("one board took the edit and the other refused it: {ours:?} against {theirs:?}"))
                    }
                }
            }
            Step::Undo => {
                if undo_texts.is_empty() || engine.undo().is_none() || twin.undo().is_none() {
                    continue;
                }
                history.push("undo".to_string());
                redo_texts.push(pre);
                let expected = undo_texts.pop().expect("an undo has its board");
                (write_board(engine.design().pcb()) != expected).then(|| "the undo does not give back the board before the edit".to_string())
            }
            Step::Redo => {
                if engine.redo().is_none() || twin.redo().is_none() {
                    continue;
                }
                history.push("redo".to_string());
                undo_texts.push(pre);
                let expected = redo_texts.pop().expect("a redo has its board");
                (write_board(engine.design().pcb()) != expected).then(|| "the redo does not give back the edited board".to_string())
            }
        };
        tally.steps += 1;
        if let Some(problem) = problem {
            tally.mismatches.push(format!("{shown}: step {} {problem}\n    steps: {}", tally.steps, history.join("; ")));
            break;
        }
        let whole = whole_refill(engine.design().pcb(), &path)?;
        if write_board(&whole) != write_board(engine.design().pcb()) {
            tally.apart_from_whole += 1;
        }
    }
    Ok(tally)
}

pub fn run(rest: &[&str]) -> ExitCode {
    let flags = match flags(rest) {
        Ok(flags) => flags,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };
    let work = env::temp_dir().join(format!("kelvin-refill-diff-{}", std::process::id()));
    let (mut boards, mut steps, mut apart, mut skipped, mut mismatches) = (0, 0, 0, Vec::new(), Vec::new());
    for (source, shown) in crate::zones::zone_boards(flags.filter.as_deref()) {
        if std::fs::metadata(&source).map_or(0, |meta| meta.len()) > flags.max_bytes {
            continue;
        }
        let started = Instant::now();
        match run_board(&source, &shown, &flags, &work) {
            Ok(tally) => {
                boards += 1;
                steps += tally.steps;
                apart += tally.apart_from_whole;
                println!("{shown}: {} steps, {} differ, {} apart from a whole refill, {:.1} s", tally.steps, tally.mismatches.len(), tally.apart_from_whole, started.elapsed().as_secs_f64());
                for line in &tally.mismatches {
                    println!("  {line}");
                }
                mismatches.extend(tally.mismatches);
            }
            Err(reason) => {
                println!("{shown}: skipped, {reason}");
                skipped.push(shown);
            }
        }
    }
    let _ = std::fs::remove_dir_all(&work);
    println!("refill-diff: {boards} boards, {steps} steps, {} differences, {apart} steps where a pour is apart from a whole refill, {} boards skipped", mismatches.len(), skipped.len());
    if mismatches.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
