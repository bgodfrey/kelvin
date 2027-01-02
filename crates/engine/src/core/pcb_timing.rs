use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::core::ReadScope;
use crate::pcb::board::Board;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::timing::{Arrival, Compare, Group, Judged, PER_PS, Report, Through, Timing, read_groups, write_groups};
use crate::project::project_file::ProjectFile;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::pcb_net_query::{missing_net, named_net};
use super::queries::QueryDef;
use super::{CommandError, Engine};

const DRIVERS: ArgDef = ArgDef::new("drivers", ArgKind::Texts, "The driver pads, such as [\"U1.5\",\"U1.6\"]. Give these, or part and nets.");
const PART: ArgDef = ArgDef::new("part", ArgKind::Text, "The part that drives, such as U1. With nets, its pads on those nets are the drivers. Omit when you give drivers.");
const NETS: ArgDef = ArgDef::new("nets", ArgKind::Texts, "The nets that part drives, such as [\"/DQ0\",\"/DQ1\"]. Omit when you give drivers.");
const RECEIVERS: ArgDef = ArgDef::new("receivers", ArgKind::Texts, "Only these receiver pads, such as [\"U2.3\"]. Omit for every pad of a chip or connector that the drivers reach.");
const THROUGH: ArgDef = ArgDef::new(
    "through",
    ArgKind::Json,
    "The series parts the signal goes on through: [{part:\"C5\"}], with delay_ps when its own delay is known and pads:[\"1\",\"8\"] for one element of an array. Omit when there is none. The reply lists under confirm the parts that could carry the signal on.",
);
const REFERENCE: ArgDef = ArgDef::new("reference", ArgKind::Text, "The driver pad whose signal the others are compared with, such as the clock. Omit to compare with the latest signal.");
const COMPARE: ArgDef = ArgDef::new("compare", ArgKind::Text, "part compares the signals that arrive at the same part. all compares every receiver, as for a clock tree.").values(&["part", "all"]).default("\"part\"");
const MAX_SKEW: ArgDef = ArgDef::new("max_skew_ps", ArgKind::Number, "The most a signal may arrive before or after the one it is compared with, in picoseconds. Omit for no limit.");
const MIN: ArgDef = ArgDef::new("min_ps", ArgKind::Number, "The earliest arrival in picoseconds. Omit for no limit.");
const MAX: ArgDef = ArgDef::new("max_ps", ArgKind::Number, "The latest arrival in picoseconds. Omit for no limit.");

pub(super) const TIMING: QueryDef = QueryDef {
    name: "board.timing",
    effects: &[],
    scope: ReadScope::Board,
    title: "Driver to receiver timing",
    description: "Gives the arrival time at each receiver in picoseconds: the package delay of every pad on the way, the tracks of \
                  each layer, the vias between the layers the signal uses and the series parts you confirm with through. Skew is the \
                  arrival minus the one it is compared with. A receiver with missing inputs, an unfinished track, two ways through the \
                  copper or a way through a filled area has no arrival_ps, and missing says what to fix. assumed lists the inputs that \
                  Kelvin filled in. Without drivers, part or name it gives every saved group. Example: \
                  {\"part\":\"U1\",\"nets\":[\"/DQ0\",\"/DQ1\"],\"through\":[{\"part\":\"R5\"}],\"max_skew_ps\":10}.",
    args: &[
        ArgDef::new("name", ArgKind::Text, "A saved group. Omit for every saved group, or give drivers, or part and nets."),
        DRIVERS,
        PART,
        NETS,
        RECEIVERS,
        THROUGH,
        REFERENCE,
        COMPARE,
        MAX_SKEW,
        MIN,
        MAX,
    ],
    run: timing,
};

pub(super) const SAVE: CommandDef = CommandDef {
    name: "board.save_timing_group",
    effects: &[],
    title: "Save a timing group",
    description: "Keeps the drivers, receivers, confirmed series parts and limits of a timing group in the project file under \
                  kelvin.timing, in place of the group with the same name. The reply is that of board.timing.",
    args: &[ArgDef::new("name", ArgKind::Text, "The name of the group, such as DQ byte 0.").required(), DRIVERS, PART, NETS, RECEIVERS, THROUGH, REFERENCE, COMPARE, MAX_SKEW, MIN, MAX],
    kicad_actions: &[],
    run: save,
};

pub(super) const REMOVE: CommandDef = CommandDef {
    name: "board.remove_timing_group",
    effects: &[],
    title: "Remove a timing group",
    description: "Removes a saved timing group from the project file. The board does not change.",
    args: &[ArgDef::new("name", ArgKind::Text, "The name of the group.").required()],
    kicad_actions: &[],
    run: remove,
};

pub(super) fn refused(why: String) -> CommandError {
    CommandError::Refused(why)
}

pub(super) fn ps(ticks: i64) -> f64 {
    (ticks as f64 * 1000.0 / PER_PS as f64).round() / 1000.0
}

fn drivers(board: &Board, args: &Args) -> Result<Vec<String>, CommandError> {
    let given = args.opt_texts("drivers").unwrap_or_default();
    let (part, nets) = (args.opt_text("part"), args.opt_texts("nets"));
    match (given.is_empty(), part, nets) {
        (false, None, None) => Ok(given.to_vec()),
        (true, Some(part), Some(nets)) if !nets.is_empty() => {
            let footprint = board.footprints.iter().find(|footprint| footprint.reference() == part).ok_or_else(|| CommandError::argument("part", format!("the board has no part {part}")))?;
            let mut found = Vec::new();
            for name in nets {
                let net = named_net(board, name).ok_or_else(|| missing_net(board, "nets", name))?;
                let numbers: BTreeSet<&str> = footprint.pads.iter().filter(|pad| pad.net == net).map(|pad| pad.number.as_str()).collect();
                let mut numbers = numbers.into_iter();
                match (numbers.next(), numbers.next()) {
                    (Some(number), None) => found.push(format!("{part}.{number}")),
                    (None, _) => return Err(CommandError::argument("nets", format!("{part} has no pad on {name}"))),
                    (Some(_), Some(_)) => return Err(CommandError::argument("nets", format!("{part} has more than one pad on {name}. Name the driver pad with drivers"))),
                }
            }
            Ok(found)
        }
        _ => Err(CommandError::bad_argument("drivers", "Give the driver pads, or the part that drives and its nets.")),
    }
}

fn group_of(board: &Board, name: &str, args: &Args) -> Result<Group, CommandError> {
    let through: Vec<Through> = match args.opt_json("through") {
        Some(given) => serde_json::from_value(given.clone()).map_err(|error| CommandError::argument("through", format!("give a list such as [{{\"part\":\"C5\"}}]: {error}")))?,
        None => Vec::new(),
    };
    Ok(Group {
        name: name.to_owned(),
        drivers: drivers(board, args)?,
        receivers: args.opt_texts("receivers").unwrap_or_default().to_vec(),
        through,
        reference: args.opt_text("reference").map(str::to_owned),
        compare: if args.text("compare") == "all" { Compare::All } else { Compare::Part },
        max_skew_ps: args.opt_number("max_skew_ps"),
        min_ps: args.opt_number("min_ps"),
        max_ps: args.opt_number("max_ps"),
    })
}

pub(super) fn saved(project: Option<&ProjectFile>, name: &str) -> Result<Group, CommandError> {
    let groups = read_groups(project).map_err(refused)?;
    let names: Vec<&str> = groups.iter().map(|group| group.name.as_str()).collect();
    let why = if names.is_empty() { "the project has no timing group yet".to_owned() } else { format!("the project has the timing groups {}", names.join(", ")) };
    groups.iter().find(|group| group.name == name).cloned().ok_or_else(|| CommandError::argument("name", why))
}

fn receiver(arrival: &Arrival, judged: &Judged) -> Value {
    let legs: Vec<Value> = arrival.legs.iter().map(|leg| json!({ "kind": leg.kind, "name": leg.name, "length_mm": leg.length as f64 / 1e6, "delay_ps": ps(leg.delay) })).collect();
    json!({
        "driver": arrival.driver,
        "receiver": arrival.receiver,
        "nets": arrival.nets,
        "state": judged.verdict,
        "arrival_ps": arrival.delay().map(ps),
        "counted_ps": ps(arrival.counted()),
        "compared_with": judged.reference,
        "skew_ps": judged.skew.map(ps),
        "earliest_ps": judged.least.map(ps),
        "latest_ps": judged.most.map(ps),
        "margin_ps": judged.margin.map(ps),
        "why": judged.why,
        "missing": arrival.missing,
        "assumed": arrival.assumed,
        "legs": legs,
    })
}

pub(super) fn reply(group: &Group, report: &Report) -> Value {
    let receivers: Vec<Value> = report.arrivals.iter().zip(&report.judged).map(|(arrival, judged)| receiver(arrival, judged)).collect();
    let confirm: Vec<Value> = report.candidates.iter().map(|part| json!({ "part": part.part, "value": part.value, "pads": part.pads, "nets": part.nets })).collect();
    json!({ "group": group, "receivers": receivers, "confirm": confirm, "notes": report.notes })
}

pub(super) fn report_on(board: &Board, connectivity: &ConnectivityData, project: Option<&ProjectFile>, group: &Group) -> Result<Report, CommandError> {
    Timing::new(board, connectivity, project).report(group).map_err(refused)
}

fn timing(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    let connectivity = design.open_connectivity()?;
    let board = design.pcb();
    let project = engine.project.as_ref().map(|project| &project.file);
    let given = args.opt_texts("drivers").is_some() || args.opt_text("part").is_some() || args.opt_texts("nets").is_some();
    let groups = match args.opt_text("name") {
        Some(_) if given => return Err(CommandError::bad_argument("name", "Give a saved group, or the drivers of a new one, not both.")),
        Some(name) => vec![saved(project, name)?],
        None if given => vec![group_of(board, "", args)?],
        None => read_groups(project).map_err(refused)?,
    };
    let timing = Timing::new(board, connectivity, project);
    let replies = groups.iter().map(|group| Ok(reply(group, &timing.report(group).map_err(refused)?))).collect::<Result<Vec<_>, CommandError>>()?;
    Ok(json!({ "groups": replies }))
}

fn save(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let name = args.text("name").trim();
    if name.is_empty() {
        return Err(CommandError::bad_argument("name", "Give the group a name."));
    }
    let design = commit.design();
    let connectivity = design.open_connectivity()?;
    let board = design.pcb();
    let group = group_of(board, name, args)?;
    let project = commit.staged_project();
    let file = project.as_deref().map(|project| &project.file);
    let mut groups = read_groups(file).map_err(refused)?;
    let said = reply(&group, &report_on(board, connectivity, file, &group)?);
    drop(project);
    match groups.iter_mut().find(|held| held.name == name) {
        Some(held) => *held = group,
        None => groups.push(group),
    }
    commit.edit_project(|file| {
        write_groups(file, &groups);
        Ok(())
    })?;
    commit.output(said);
    Ok(())
}

fn remove(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let name = args.text("name");
    let project = commit.staged_project();
    let file = project.as_deref().map(|project| &project.file);
    saved(file, name)?;
    let mut groups = read_groups(file).map_err(refused)?;
    drop(project);
    groups.retain(|group| group.name != name);
    commit.edit_project(|file| {
        write_groups(file, &groups);
        Ok(())
    })?;
    commit.output(json!({ "removed": name }));
    Ok(())
}
