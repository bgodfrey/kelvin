mod direct;
mod place;
mod reach;
mod verify;
#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::BTreeSet;
use std::sync::Arc;

use serde_json::{Value, json};

use crate::pcb::board::Board;
use crate::pcb::board_connected_item::{Item, ItemRef};
use crate::pcb::pad::PadAttrib;
use crate::pcb::zone::IslandRemovalMode;
use crate::pcb::zone_fill::{FillReport, fill_board_zones_subset_with_progress, fill_board_zones_with_progress, fill_board_zones_without_teardrops_with_progress};
use crate::progress_reporter::ProgressReporter;

use super::CommandError;
use super::args::{ArgDef, ArgKind, Args};
use super::commands::{CommandDef, merge_filled};
use super::commit::Commit;
use super::design::{DocId, Item as DesignItem};
use super::job::{Job, Stop};
use super::pcb_item::BoardItem;
use super::pcb_route::RouterInputs;
use super::pcb_route_mesh::blind::Blind;
use direct::Kinds;
use place::{Addition, Placer};
use reach::Reach;

const LISTED: usize = 40;
const FARTHEST_MM: f64 = 100.0;

pub(super) const FANOUT: CommandDef = CommandDef {
    name: "board.fanout",
    effects: &[],
    title: "Fan out power pads",
    description: "Gives each pad of the listed nets a short local path to a filled zone of its net on another copper layer. \
                  A pad is covered, and left as it is, when it is a through-hole pad that such a zone reaches, or when copper \
                  on its own layer joins it to a via or through-hole pad that the zone reaches and whose centre is within \
                  max_distance_mm of the pad's copper; a pour on the pad's own layer is not a plane. For an open pad it first \
                  adds a stub to a nearby via or through-hole pad that already reaches the plane, else a stub and a through via \
                  outside the pad. Nothing on the board is moved, changed or removed. The result is refilled and checked with \
                  the full DRC and connectivity: an addition that causes a violation is dropped, and nothing is added when a \
                  covered pad or a connection would be lost. preview is true when not given and writes nothing. To apply, run \
                  again with preview false: the additions and the refilled zones are one undo step. The output lists the \
                  covered, added and unresolved pads with the reason for each unresolved one. Example: {\"nets\":[\"GND\"]} to preview, then {\"nets\":[\"GND\"],\"preview\":false}.",
    args: &[
        ArgDef::new("nets", ArgKind::Texts, "The power and ground net names whose pads need a path to a plane, such as [\"GND\",\"+3V3\"].").required(),
        ArgDef::new("max_distance_mm", ArgKind::Number, "How far from the pad's copper the centre of its via may lie, in millimetres, above 0 and at most 100.").default("2"),
        ArgDef::new("via_kinds", ArgKind::Json, "Blind, buried and micro vias that may be used besides through vias, as board.autoroute takes them, such as [{\"layers\":[\"F.Cu\",\"In1.Cu\"],\"diameter_mm\":0.25,\"drill_mm\":0.1}]. They are stacked where the plane lies deeper than one of them reaches; the stack that takes up the fewest layers is used. Omit for through vias only."),
        ArgDef::new("in_pad", ArgKind::Bool, "Put the via into the pad itself where it fits and nothing blocks it, and beside the pad otherwise. The fab must fill and cap such vias.").default("false"),
        ArgDef::new("preview", ArgKind::Bool, "Report what would be added and write nothing.").default("true"),
        ArgDef::new("pads", ArgKind::Texts, "Only these pads of the listed nets, as REF.NUMBER such as \"U1.3\" or REF:PIN such as \"U1:3\", or as pad ids; a name that is no copper pad of those nets, or that two footprints answer to, is refused. Omit, or give an empty list, for every copper pad of the nets."),
    ],
    kicad_actions: &[],
    run: fanout,
};

struct Context {
    inputs: RouterInputs,
    teardrops: bool,
    reach: i32,
    unrouted: Cell<bool>,
    job: Arc<Job>,
}

impl Context {
    fn progress(&self) -> ProgressReporter {
        let job = self.job.clone();
        ProgressReporter::watching(move || job.stop() != Stop::Run)
    }

    fn rules(&self) -> (Option<&str>, &str) {
        self.inputs.rules().map_or((None, ""), |rules| (rules.text.as_deref(), rules.name.as_str()))
    }

    fn refill(&self, board: &mut Board) -> Result<FillReport, CommandError> {
        let progress = self.progress();
        let (text, name) = self.rules();
        let report = if self.teardrops {
            fill_board_zones_with_progress(board, self.inputs.board_file(), self.inputs.project_file(), &progress, text, name)
        } else {
            fill_board_zones_without_teardrops_with_progress(board, self.inputs.board_file(), self.inputs.project_file(), &progress, text, name)
        };
        self.running()?;
        if let Some(message) = report.rules_refusal("the zones were not refilled") {
            return Err(CommandError::Refused(message));
        }
        Ok(report)
    }

    fn running(&self) -> Result<(), CommandError> {
        if self.job.stop() == Stop::Run { Ok(()) } else { Err(CommandError::Refused("the fanout was stopped: nothing changed".to_string())) }
    }
}

struct Outcome {
    pads: usize,
    covered: Vec<String>,
    added: Vec<Value>,
    unresolved: Vec<Value>,
    units: Vec<Addition>,
    board: Board,
    checked: Option<verify::Counted>,
    warnings: Vec<String>,
}

fn fanout(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let millimetres = args.number("max_distance_mm");
    if !(millimetres > 0.0 && millimetres <= FARTHEST_MM) {
        return Err(CommandError::argument("max_distance_mm", format!("give a distance above 0 and at most {FARTHEST_MM} mm")));
    }
    let preview = args.bool("preview");
    let outcome = plan(commit, args, (millimetres * 1e6).round() as i32)?;
    let applied = !preview && !outcome.units.is_empty();
    if applied {
        merge_filled(commit, &outcome.board)?;
        for item in outcome.units.iter().flat_map(Addition::items) {
            commit.add(DocId::Board, DesignItem::Board(BoardItem::Track(item)))?;
        }
    }
    let mut report = json!({
        "preview": preview,
        "applied": applied,
        "max_distance_mm": millimetres,
        "pads": outcome.pads,
        "covered_count": outcome.covered.len(),
        "added_count": outcome.added.len(),
        "unresolved_count": outcome.unresolved.len(),
    });
    report["covered"] = json!(outcome.covered.iter().take(LISTED).collect::<Vec<_>>());
    report["added"] = json!(outcome.added.iter().take(LISTED).collect::<Vec<_>>());
    report["unresolved"] = json!(outcome.unresolved.iter().take(LISTED).collect::<Vec<_>>());
    if let Some(checked) = outcome.checked {
        report["violations_before"] = json!(checked.violations.0);
        report["violations_after"] = json!(checked.violations.1);
        report["unconnected_before"] = json!(checked.unconnected.0);
        report["unconnected_after"] = json!(checked.unconnected.1);
    }
    if !outcome.warnings.is_empty() {
        report["warnings"] = json!(outcome.warnings);
    }
    commit.output(report);
    Ok(())
}

fn nets_of(board: &Board, names: &[String]) -> Result<BTreeSet<i32>, CommandError> {
    if names.is_empty() {
        return Err(CommandError::bad_argument("nets", "name at least one net"));
    }
    names
        .iter()
        .map(|name| {
            super::pcb_net_query::named_net(board, name).filter(|&code| code > 0).ok_or_else(|| super::pcb_net_query::missing_net(board, "nets", name))
        })
        .collect()
}

fn label(board: &Board, pad: ItemRef) -> String {
    let ItemRef::Pad { footprint, pad } = pad else { unreachable!("only pads are fanned out") };
    let footprint = board.footprint(footprint);
    format!("{}.{}", footprint.reference(), footprint.pads[pad as usize].number)
}

fn pads_of(board: &Board, nets: &BTreeSet<i32>, wanted: &[String]) -> Result<Vec<ItemRef>, CommandError> {
    let mut found = Vec::new();
    let mut matched = vec![BTreeSet::new(); wanted.len()];
    let mut named = vec![BTreeSet::new(); wanted.len()];
    for (footprint, owner) in board.footprints.iter().enumerate() {
        for (index, pad) in (0..).zip(owner.pads.iter()) {
            if !nets.contains(&pad.net) || pad.attribute == PadAttrib::Npth || !reach::copper(board, pad).any() {
                continue;
            }
            let item = ItemRef::Pad { footprint: footprint as u32, pad: index };
            let (name, id) = (label(board, item), pad.uuid.to_string());
            let alias = format!("{}:{}", owner.reference(), pad.number);
            let mut asked = false;
            for (at, wanted) in wanted.iter().enumerate() {
                if *wanted == name || *wanted == alias {
                    named[at].insert(footprint);
                } else if *wanted != id {
                    continue;
                }
                matched[at].insert(footprint);
                asked = true;
            }
            if !wanted.is_empty() && !asked {
                continue;
            }
            found.push((name, item));
        }
    }
    for ((wanted, matched), named) in wanted.iter().zip(&matched).zip(&named) {
        if matched.is_empty() {
            return Err(CommandError::argument("pads", format!("{wanted:?} is not a copper pad of the listed nets")));
        }
        if named.len() > 1 {
            return Err(CommandError::argument("pads", format!("{wanted:?} names pads of {} footprints: give pad ids", named.len())));
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(found.into_iter().map(|(_, item)| item).collect())
}

fn row(board: &Board, pad: ItemRef, rest: Value) -> Value {
    let mut row = rest;
    row["pad"] = json!(label(board, pad));
    row["net"] = json!(board.net_name(board.item_net(pad)));
    row
}

fn plan(commit: &Commit, args: &Args, reach: i32) -> Result<Outcome, CommandError> {
    let design = commit.design();
    let board = design.loaded_board()?;
    let nets = nets_of(board, args.texts("nets"))?;
    let pads = pads_of(board, &nets, args.texts("pads"))?;
    let project = commit.staged_project();
    let context = Context {
        inputs: RouterInputs::of(design, project.as_deref(), None, None),
        teardrops: !design.keep_nets_on_commit,
        reach,
        unrouted: Cell::new(false),
        job: commit.run_job_arc(),
    };
    crate::pcb::zone_fill::set_fill_memo_enabled(true);
    let mut base = board.clone();
    let filled = context.refill(&mut base)?;
    if !filled.refill_converged {
        return Err(CommandError::Refused("the zone refill did not finish, so the planes are unknown: nothing changed".to_string()));
    }
    let warnings = filled.refused.iter().map(|&zone| crate::pcb::zone_fill::refused_zone_warning(zone)).collect();

    let (covered, open): (Vec<ItemRef>, Vec<ItemRef>) = {
        let existing = Reach::new(&base, reach);
        pads.iter().copied().partition(|&pad| existing.covered(pad))
    };
    let mut units = Vec::new();
    let mut unresolved: Vec<(ItemRef, Cow<'static, str>)> = Vec::new();
    let mut shared = Vec::new();
    if !open.is_empty() {
        let mut placer = Placer::new(&context, probe(&context, &base, &nets)?, &nets);
        let kinds = Kinds { blinds: Blind::read(board, args)?, in_pad: args.bool("in_pad") };
        if kinds.any() {
            context.unrouted.set(true);
            (units, unresolved) = direct::place(&mut placer, &open, &kinds)?;
        }
        for &pad in open.iter().filter(|_| !kinds.any()) {
            context.running()?;
            match placer.place(pad)? {
                Ok(Some(unit)) => units.push(unit),
                Ok(None) => shared.push(pad),
                Err(why) => unresolved.push((pad, why)),
            }
        }
    }
    let verdict = verify::settle(&context, base, &filled.refused, &covered, units)?;
    unresolved.extend(verdict.rejected);
    let mut covered = covered;
    {
        let after = Reach::new(&verdict.board, reach);
        for pad in shared {
            if after.covered(pad) {
                covered.push(pad);
            } else {
                unresolved.push((pad, "the addition that would have covered it was dropped".into()));
            }
        }
    }
    let base_names = |pad: &ItemRef| label(board, *pad);
    Ok(Outcome {
        pads: pads.len(),
        covered: covered.iter().map(base_names).collect(),
        added: verdict.units.iter().map(|unit| row(board, unit.pad, unit.described())).collect(),
        unresolved: unresolved.into_iter().map(|(pad, why)| row(board, pad, json!({ "why": why }))).collect(),
        units: verdict.units,
        board: verdict.board,
        checked: verdict.counted,
        warnings,
    })
}

fn probe(context: &Context, base: &Board, nets: &BTreeSet<i32>) -> Result<Board, CommandError> {
    let mut probe = base.clone();
    let zones: Vec<u32> = base
        .zones
        .iter()
        .enumerate()
        .filter(|(_, zone)| !zone.is_rule_area && !zone.is_teardrop_area() && nets.contains(&zone.net))
        .map(|(index, _)| index as u32)
        .collect();
    if zones.is_empty() {
        return Ok(probe);
    }
    for &zone in &zones {
        probe.zones[zone as usize].island_removal_mode = IslandRemovalMode::Never;
    }
    let (text, name) = context.rules();
    let report = fill_board_zones_subset_with_progress(&mut probe, context.inputs.board_file(), context.inputs.project_file(), &zones, &context.progress(), text, name);
    context.running()?;
    if let Some(message) = report.rules_refusal("the zones were not refilled") {
        return Err(CommandError::Refused(message));
    }
    Ok(probe)
}

fn is_pad(board: &Board, item: ItemRef) -> Option<&crate::pcb::pad::Pad> {
    match board.item(item) {
        Item::Pad(pad) => Some(pad),
        _ => None,
    }
}
