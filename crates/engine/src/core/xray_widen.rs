use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::json;

use crate::kiid::Kiid;
use crate::libeval::units::EdaUnits;
use crate::pcb::board::Board;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::drc::provider::RunOptions;
use crate::pcb::track::BoardTrack;
use crate::progress_reporter::ProgressReporter;
use crate::project::Project;
use crate::project::project_file::ProjectFile;
use crate::xray::{Path, Piece, PieceKind, Power, Schematic, Stop, Xray, XrayError, guess_setup_with};

use super::args::{ArgDef, ArgKind, Args};
use super::checks::DrcInput;
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::job::Job;
use super::pcb_item::BoardItem;
use super::zone_merge::fill_zones;
use super::{CommandError, Engine, Stamp};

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

pub struct XrayWidenInput {
    check: DrcInput,
    file: PathBuf,
    board: Arc<Board>,
    project: Option<ProjectFile>,
    rules: Option<String>,
    rules_name: String,
    part: Option<String>,
    powers: Vec<Power>,
}

pub struct Widened {
    pub part: String,
    pub net: String,
    pub tracks: Vec<(Kiid, i32)>,
    pub factor: f64,
    pub ohms_before: f64,
    pub ohms_after: f64,
    pub refill: bool,
}

impl Engine {
    pub fn xray_widen_input(&self, part: &str, powers: &[String]) -> Result<(XrayWidenInput, Stamp), CommandError> {
        let powers = parsed(powers)?;
        Ok((XrayWidenInput::of(self.design(), self.project.as_ref(), Some(part), powers)?, self.stamp()))
    }
}

fn parsed(powers: &[String]) -> Result<Vec<Power>, CommandError> {
    powers.iter().map(|text| text.parse::<Power>()).collect::<Result<_, _>>().map_err(|error| CommandError::argument("power", error))
}

fn until_stopped(job: &Arc<Job>) -> ProgressReporter {
    let job = job.clone();
    ProgressReporter::watching(move || job.cancelled())
}

fn go_on(job: &Job) -> Result<(), CommandError> {
    if job.cancelled() { Err(refused("Stopped. The board was not changed.")) } else { Ok(()) }
}

fn stopped_or(job: &Job, error: XrayError) -> CommandError {
    go_on(job).err().unwrap_or_else(|| refused(error.to_string()))
}

impl XrayWidenInput {
    fn of(design: &Design, project: Option<&Project>, part: Option<&str>, powers: Vec<Power>) -> Result<XrayWidenInput, CommandError> {
        let Some((file, board)) = &design.board else {
            return Err(refused("the project has no board"));
        };
        let rules = design.rules_source();
        Ok(XrayWidenInput {
            check: DrcInput::of(design, project, board.clone())?,
            file: file.clone(),
            board: board.clone(),
            project: project.map(|project| project.file.clone()),
            rules: rules.text.map(str::to_string),
            rules_name: rules.name,
            part: part.map(str::to_string),
            powers,
        })
    }

    fn filled(&self, mut board: Board, job: &Arc<Job>) -> Board {
        if board.zones.iter().any(|zone| !zone.is_rule_area) {
            crate::pcb::zone_fill::fill_board_zones_with_progress(&mut board, &self.file, self.project.as_ref(), &until_stopped(job), self.rules.as_deref(), &self.rules_name);
        }
        board
    }

    fn findings(&self, board: &Board, job: &Arc<Job>) -> Result<Findings, CommandError> {
        let known = item_ids(board);
        let options = RunOptions { units: EdaUnits::Mm, report_all_track_errors: true, test_footprints: false };
        self.check
            .on(Arc::new(board.clone()))
            .run(options, Some(&until_stopped(job)), move |_, _, violations, _| {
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

    pub fn search(&self, job: &Arc<Job>) -> Result<Widened, CommandError> {
        let (schematic, _) = Schematic::beside(&self.file);
        let setup = guess_setup_with(&self.board, &schematic, &self.powers).map_err(|error| CommandError::argument("power", error))?;
        let board = self.filled((*self.board).clone(), job);
        let stop = Stop::watching(until_stopped(job));
        let xray = Xray::build(&board, &setup, &stop).map_err(|error| stopped_or(job, error))?;
        let paths = xray.paths();
        let part = self.part.as_deref();
        let wanted = |path: &&Path| part.map_or(path.supply_volts.is_some(), |part| path.part.eq_ignore_ascii_case(part));
        let mut with_tracks = paths.iter().filter(wanted).map(|path| (path, tracks_that_lose(&board, path)));
        let first = paths.iter().find(wanted).ok_or_else(|| {
            refused(part.map_or_else(|| "no chip has a supply with a known voltage; say where power comes in with power".to_string(), |part| format!("{part} draws from no supply that could be solved")))
        })?;
        let (chosen, candidates) = match part {
            Some(_) => with_tracks.next(),
            None => with_tracks.find(|(_, tracks)| !tracks.is_empty()),
        }
        .filter(|(_, tracks)| !tracks.is_empty())
        .ok_or_else(|| refused(format!("{} loses little in tracks that can be widened: widening would not help", first.part)))?;
        go_on(job)?;
        let before = self.findings(&board, job)?;
        for factor in FACTORS {
            let mut ids = candidates.clone();
            for _ in 0..TRIES {
                if ids.is_empty() {
                    break;
                }
                go_on(job)?;
                let candidate = self.filled(widened(&board, &ids, factor), job);
                go_on(job)?;
                let after = self.findings(&candidate, job)?;
                go_on(job)?;
                let new: BTreeSet<Kiid> = after.iter().filter(|(key, count)| **count > before.get(*key).copied().unwrap_or(0)).flat_map(|((_, items), _)| items.iter().copied()).collect();
                if after.iter().any(|(key, count)| *count > before.get(key).copied().unwrap_or(0)) {
                    let kept: BTreeSet<Kiid> = ids.difference(&new).copied().collect();
                    if kept.len() == ids.len() {
                        break;
                    }
                    ids = kept;
                    continue;
                }
                let rebuilt = xray.rebuild(&candidate, &setup, &stop).map_err(|error| stopped_or(job, error))?;
                let now = rebuilt.paths().iter().find(|path| path.part == chosen.part && path.net == chosen.net).map(|path| path.ohms);
                let Some(now) = now.filter(|&now| now <= chosen.ohms * (1.0 - WORTH_GAIN)) else { break };
                let tracks = candidate.tracks.iter().filter_map(|item| match item {
                    BoardTrack::Track(track) if ids.contains(&track.uuid) => Some((track.uuid, track.width)),
                    _ => None,
                });
                return Ok(Widened { part: chosen.part.clone(), net: chosen.net.clone(), tracks: tracks.collect(), factor, ohms_before: chosen.ohms, ohms_after: now, refill: board.zones.iter().any(|zone| !zone.is_rule_area) });
            }
        }
        Err(refused(format!("no wider track for {} passes the design checks and lowers its loss by {:.0} %", chosen.part, WORTH_GAIN * 100.0)))
    }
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
    let powers = parsed(&args.texts("power").iter().map(|text| text.to_string()).collect::<Vec<_>>())?;
    let input = XrayWidenInput::of(commit.design(), commit.project(), args.opt_text("part"), powers)?;
    let job = commit.run_job_arc();
    let found = input.search(&job)?;
    for &(id, width) in &found.tracks {
        commit.modify(DocId::Board, id, |item| {
            if let Item::Board(BoardItem::Track(BoardTrack::Track(track))) = item {
                track.width = width;
            }
        })?;
    }
    if found.refill {
        fill_zones(commit, until_stopped(&job))?;
    }
    go_on(&job)?;
    commit.output(json!({
        "part": found.part,
        "net": found.net,
        "tracks_widened": found.tracks.len(),
        "times_wider": found.factor,
        "milliohms_before": found.ohms_before * 1e3,
        "milliohms_after": found.ohms_after * 1e3,
    }));
    Ok(())
}
