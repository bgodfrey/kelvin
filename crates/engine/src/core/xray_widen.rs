use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde_json::json;

use crate::kiid::Kiid;
use crate::libeval::units::EdaUnits;
use crate::pcb::board::Board;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::drc::provider::RunOptions;
use crate::pcb::track::BoardTrack;
use crate::progress_reporter::ProgressReporter;
use crate::xray::{Path, Piece, PieceKind, Power, Schematic, Stop, Xray, XrayError, guess_setup_with};

use super::args::{ArgDef, ArgKind, Args};
use super::checks::DrcInput;
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_item::BoardItem;
use super::zone_merge::fill_zones;
use super::CommandError;

const FACTORS: [f64; 3] = [2.0, 1.5, 1.25];
const WORTH_SHARE: f64 = 0.05;
const WORTH_GAIN: f64 = 0.05;
const TRIES: usize = 3;

pub(super) const WIDEN_FOR_VOLTAGE_DROP: CommandDef = CommandDef {
    name: "board.xray_widen",
    effects: &[],
    title: "Widen tracks that lose voltage",
    description: "Widens the tracks that lose the most voltage on the way to one chip. The change is kept only when \
                  design checks report nothing new and a new solve shows at least 5 % less loss; zones are refilled.",
    args: &[
        ArgDef::new("part", ArgKind::Text, "The chip to help, such as U3; without it, the one the copper limits most."),
        ArgDef::new("power", ArgKind::Texts, "Where power comes in: PART, PART.PAD or PART=VOLTS."),
    ],
    kicad_actions: &[],
    run: widen,
};

type Findings = BTreeMap<(DrcCode, Vec<Kiid>), usize>;

fn refused(text: impl Into<String>) -> CommandError {
    CommandError::Refused(text.into())
}

fn item_ids(board: &Board) -> BTreeSet<Kiid> {
    let footprints = board.footprints.iter().flat_map(|footprint| footprint.pads.iter().map(|pad| pad.uuid).chain([footprint.uuid]));
    board.tracks.iter().map(BoardTrack::uuid).chain(board.zones.iter().map(|zone| zone.uuid)).chain(footprints).collect()
}

fn findings(commit: &Commit, board: &Board) -> Result<Findings, CommandError> {
    let known = item_ids(board);
    let input = DrcInput::of(commit.design(), commit.project(), Arc::new(board.clone()))?;
    let options = RunOptions { units: EdaUnits::Mm, report_all_track_errors: true, test_footprints: false };
    input
        .run(options, Some(&until_stopped(commit)), move |_, _, violations, _| {
            let mut found = Findings::new();
            for violation in violations {
                let mut items: Vec<Kiid> = violation.items.iter().copied().filter(|id| known.contains(id)).collect();
                items.sort_unstable();
                *found.entry((violation.code, items)).or_default() += 1;
            }
            found
        })
        .map_err(|error| refused(error.to_string()))
}

fn until_stopped(commit: &Commit) -> ProgressReporter {
    let job = commit.run_job_arc();
    ProgressReporter::watching(move || job.cancelled())
}

fn go_on(commit: &Commit) -> Result<(), CommandError> {
    if commit.run_job().cancelled() { Err(refused("Stopped. The board was not changed.")) } else { Ok(()) }
}

fn stopped_or(commit: &Commit, error: XrayError) -> CommandError {
    go_on(commit).err().unwrap_or_else(|| refused(error.to_string()))
}

fn filled(commit: &Commit, mut board: Board) -> Board {
    let Some((path, _)) = &commit.design().board else { return board };
    if board.zones.iter().any(|zone| !zone.is_rule_area) {
        let rules = commit.design().rules_source();
        crate::pcb::zone_fill::fill_board_zones_with_progress(&mut board, path, commit.project_file().ok(), &until_stopped(commit), rules.text, &rules.name);
    }
    board
}

fn widened(board: &Board, ids: &BTreeSet<Kiid>, factor: f64) -> Board {
    let mut board = board.clone();
    for item in &mut board.tracks {
        if let BoardTrack::Track(track) = item
            && ids.contains(&track.uuid)
        {
            track.width = (f64::from(track.width) * factor).round() as i32;
        }
    }
    board
}

fn tracks_that_lose(board: &Board, path: &Path) -> BTreeSet<Kiid> {
    let unlocked = |id: &Kiid| board.tracks.iter().any(|item| matches!(item, BoardTrack::Track(track) if track.uuid == *id && !track.locked));
    path.pieces.iter().filter(|piece| piece.kind == PieceKind::Track && piece.share >= WORTH_SHARE).flat_map(|piece: &Piece| piece.tracks.iter().copied()).filter(unlocked).collect()
}

fn widen(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let Some((file, board)) = &commit.design().board else {
        return Err(refused("the project has no board"));
    };
    let board = (**board).clone();
    let (schematic, _) = Schematic::beside(file);
    let powers = args.texts("power").iter().map(|text| text.parse::<Power>()).collect::<Result<Vec<_>, _>>().map_err(|error| CommandError::argument("power", error))?;
    let setup = guess_setup_with(&board, &schematic, &powers).map_err(|error| CommandError::argument("power", error))?;
    let board = filled(commit, board);
    let stop = Stop::watching(until_stopped(commit));
    let xray = Xray::build(&board, &setup, &stop).map_err(|error| stopped_or(commit, error))?;
    let paths = xray.paths();
    let part = args.opt_text("part");
    let chosen = paths
        .iter()
        .find(|path| part.map_or(path.supply_volts.is_some(), |part| path.part.eq_ignore_ascii_case(part)))
        .ok_or_else(|| refused(part.map_or_else(|| "no chip has a supply with a known voltage; say where power comes in with power".to_string(), |part| format!("{part} draws from no supply that could be solved"))))?;
    let candidates = tracks_that_lose(&board, chosen);
    if candidates.is_empty() {
        return Err(refused(format!("{} loses little in tracks that can be widened: widening would not help", chosen.part)));
    }
    go_on(commit)?;
    let before = findings(commit, &board)?;
    for factor in FACTORS {
        let mut ids = candidates.clone();
        for _ in 0..TRIES {
            if ids.is_empty() {
                break;
            }
            go_on(commit)?;
            let candidate = filled(commit, widened(&board, &ids, factor));
            go_on(commit)?;
            let after = findings(commit, &candidate)?;
            go_on(commit)?;
            let new: BTreeSet<Kiid> = after.iter().filter(|(key, count)| **count > before.get(*key).copied().unwrap_or(0)).flat_map(|((_, items), _)| items.iter().copied()).collect();
            if after.iter().any(|(key, count)| *count > before.get(key).copied().unwrap_or(0)) {
                let kept: BTreeSet<Kiid> = ids.difference(&new).copied().collect();
                if kept.len() == ids.len() {
                    break;
                }
                ids = kept;
                continue;
            }
            let rebuilt = xray.rebuild(&candidate, &setup, &stop).map_err(|error| stopped_or(commit, error))?;
            let now = rebuilt.paths().iter().find(|path| path.part == chosen.part && path.net == chosen.net).map(|path| path.ohms);
            let Some(now) = now.filter(|&now| now <= chosen.ohms * (1.0 - WORTH_GAIN)) else { break };
            for &id in &ids {
                commit.modify(DocId::Board, id, |item| {
                    if let Item::Board(BoardItem::Track(BoardTrack::Track(track))) = item {
                        track.width = (f64::from(track.width) * factor).round() as i32;
                    }
                })?;
            }
            if board.zones.iter().any(|zone| !zone.is_rule_area) {
                fill_zones(commit, until_stopped(commit))?;
            }
            go_on(commit)?;
            commit.output(json!({
                "part": chosen.part,
                "net": chosen.net,
                "tracks_widened": ids.len(),
                "times_wider": factor,
                "milliohms_before": chosen.ohms * 1e3,
                "milliohms_after": now * 1e3,
            }));
            return Ok(());
        }
    }
    Err(refused(format!("no wider track for {} passes the design checks and lowers its loss by {:.0} %", chosen.part, WORTH_GAIN * 100.0)))
}
