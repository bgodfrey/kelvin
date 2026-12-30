use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::pcb::board::Board;

use super::super::CommandError;
use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::design::{DocId, Item};
use super::super::pcb_item::BoardItem;
use super::super::pcb_route::RouterInputs;
use super::plan::{Goal, Signal, State, plan};

pub(in crate::core) const MATCH_LENGTHS: CommandDef = CommandDef {
    name: "board.match_lengths",
    effects: &[],
    title: "Match track lengths",
    description: "Makes the signals of a group equally long, such as the data lines of a memory bus. A signal with a \
                  length rule is brought into the window of the rule, each other one to the length of the longest, with meanders in \
                  the tracks that are there. A length is counted as KiCad's net inspector counts it, with vias and the way inside \
                  the chip, and goes on through series resistors: the nets on both sides of \
                  one are one signal, and the way from pad to pad across it counts. The net chains of a KiCad 11 board are used as they are. The two nets of a differential pair are lengthened together. A signal that is not fully routed is named and left out. preview is true when not given and \
                  writes nothing; preview false changes the tracks as one undo step. The output gives for each signal its nets, its \
                  length before and after, and why it stayed short. Example: {\"nets\":[\"/DQ0\",\"/DQ1\",\"/DQ2\"]}.",
    args: &[
        ArgDef::new("nets", ArgKind::Texts, "The nets of the group, such as [\"/DQ0\",\"/DQ1\"].").required(),
        ArgDef::new("target", ArgKind::Length, "One length for all, whatever the rules say. Omit for the rules and the longest signal."),
        ArgDef::new("within", ArgKind::Length, "How far a signal may stay from the target.").default("100000"),
        ArgDef::new("closest", ArgKind::Bool, "When a signal cannot reach the longest, look for a shorter length that brings all closer together, and shorten the long ones. Not with length rules.").default("false"),
        ArgDef::new("chip", ArgKind::Json, "Length to count for the way inside the chip for each net, in nm, such as {\"/DQ0\":4200000}. The board's own length rules are then left aside."),
        ArgDef::new("outer", ArgKind::Number, "Match delay in place of length: what a track on an outer layer counts against one inside, such as 0.84, as signals run faster there. Every via stack then counts with the height between the copper it joins. The board's own length rules are left aside."),
        ArgDef::new("preview", ArgKind::Bool, "Report the plan and write nothing.").default("true"),
    ],
    kicad_actions: &[],
    run: match_lengths,
};

fn match_lengths(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let preview = args.bool("preview");
    let design = commit.design();
    let board = design.loaded_board()?;
    let code = |name: &String| {
        let found = board.nets.iter().position(|net| net == name).map(|code| code as i32);
        found.ok_or_else(|| CommandError::argument("nets", format!("{name:?} is not a net of this board")))
    };
    let nets: BTreeSet<i32> = args.texts("nets").iter().map(code).collect::<Result<_, _>>()?;
    let chip = args.opt_json("chip").map(|value| value.as_object().ok_or_else(|| CommandError::argument("chip", "a length for each net is needed".to_string()))).transpose()?;
    let chip = chip.into_iter().flatten().map(|(net, length)| {
        let length = length.as_i64().ok_or_else(|| CommandError::argument("chip", format!("{net}: a whole number of nm is needed")))?;
        Ok((code(net)?, length))
    });
    let chip: BTreeMap<i32, i64> = chip.collect::<Result<_, CommandError>>()?;
    let outer = args.opt_number("outer");
    if outer.is_some_and(|outer| !(0.1..=10.0).contains(&outer)) {
        return Err(CommandError::argument("outer", "a share between 0.1 and 10 is needed".to_string()));
    }
    let goal = Goal { target: args.opt_length("target").map(i64::from), within: args.length("within").max(1).into(), closest: args.bool("closest"), chip, outer };
    let project = commit.staged_project();
    let inputs = RouterInputs::of(design, project.as_deref(), None, None);
    let job = commit.run_job_arc();
    let matched = plan(board, &inputs, &nets, &goal, &job)?;
    if job.cancelled() {
        return Err(CommandError::Refused("length matching was stopped: nothing changed".to_string()));
    }
    let rows: Vec<Value> = matched.signals.iter().map(|signal| row(board, signal)).collect();
    let spread = matched.spread();
    if !preview {
        for id in matched.removed {
            commit.remove(DocId::Board, id)?;
        }
        for item in matched.added {
            commit.add(DocId::Board, Item::Board(BoardItem::Track(item)))?;
        }
    }
    commit.output(json!({ "preview": preview, "spread_mm": millimetres(spread), "signals": rows }));
    Ok(())
}

fn millimetres(length: i64) -> f64 {
    (length as f64 / 1e3).round() / 1e3
}

fn row(board: &Board, signal: &Signal) -> Value {
    let mut row = json!({
        "nets": signal.nets.iter().chain(&signal.partners).map(|&net| board.net_name(net)).collect::<Vec<_>>(),
        "before_mm": millimetres(signal.before),
        "after_mm": millimetres(signal.after),
        "target_mm": millimetres(signal.asked),
    });
    if let Some((least, most)) = signal.ends.filter(|_| !signal.partners.is_empty()) {
        row["pair_apart_mm"] = json!(millimetres(most - least));
    }
    if let Some(window) = &signal.window {
        row["rule"] = json!(window.rule);
    }
    let (state, why) = match signal.state {
        State::Matched => ("matched", ""),
        State::Open => ("left_out", "it is not fully routed"),
        State::TooLong => ("too_long", "it is longer than the target"),
        State::Short => ("short", "its straight tracks have no room for more or lie on a power layer, or its own length limit stops it"),
        State::Refused => ("refused", "the changed track would break a rule or a connection of the board"),
    };
    row["state"] = json!(state);
    if !why.is_empty() {
        row["why"] = json!(why);
    }
    row
}
