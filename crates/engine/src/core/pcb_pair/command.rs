use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::pcb::board::Board;
use crate::pcb::track::BoardTrack;

use super::super::CommandError;
use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::design::{DocId, Item};
use super::super::pcb_item::BoardItem;
use super::super::pcb_escape::chip::signal_stack;
use super::super::pcb_escape::whole::Whole;
use super::super::pcb_route::RouterInputs;
use super::plan::{Joined, plan};
use super::returns::returns;

const SHARE: u32 = 2;

pub(in crate::core) const ROUTE_PAIRS: CommandDef = CommandDef {
    name: "board.route_pairs",
    effects: &[],
    title: "Route differential pairs",
    description: "Routes differential pairs with both tracks as one object: side by side with the gap of the rules, turning \
                  together, changing layer with two vias at the same place, and gathered evenly at each pad. The pairs are found \
                  by their names as KiCad does. All pairs are planned together and give way to each other. Tracks of one pair that \
                  already join its pads stay. Without nets, every pair of the board is routed. preview is true when not given and \
                  writes nothing; preview false adds the copper as one undo step. The output gives for each connection its lengths, \
                  the share that runs side by side, the skew and the vias, or that no way was found. Beside the vias of a pair, vias join the \
                  ground planes, and ground_vias counts them. Where two pads cannot be reached \
                  as a pair, the pair stops short of them and left_for_single_tracks_at_mm names them: join them with single tracks. \
                  Example: {\"nets\":[\"/USB_D+\"]}, then {\"nets\":[\"/USB_D+\"],\"preview\":false}.",
    args: &[
        ArgDef::new("nets", ArgKind::Texts, "One net of each pair to route, such as [\"/USB_D+\"]. Omit for every pair."),
        ArgDef::new("preview", ArgKind::Bool, "Report the plan and write nothing.").default("true"),
    ],
    kicad_actions: &[],
    run: route_pairs,
};

fn wanted(board: &Board, names: &[String]) -> Result<Option<BTreeSet<i32>>, CommandError> {
    let code = |name: &String| {
        let found = board.nets.iter().position(|net| net == name).map(|code| code as i32);
        found.ok_or_else(|| CommandError::argument("nets", format!("{name:?} is not a net of this board")))
    };
    if names.is_empty() { Ok(None) } else { names.iter().map(code).collect::<Result<_, _>>().map(Some) }
}

fn route_pairs(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let preview = args.bool("preview");
    let design = commit.design();
    let board = design.loaded_board()?;
    let nets = wanted(board, args.texts("nets"))?;
    let project = commit.staged_project();
    let inputs = RouterInputs::of(design, project.as_deref(), None, None);
    let job = commit.run_job_arc();
    let layers = signal_stack(board);
    if layers.is_empty() {
        return Err(CommandError::Refused("Every copper layer of the board is a power or plane layer, so a pair has no layer to run on. Set the type of a layer to signal.".to_string()));
    }
    let mut joined = plan(board, &inputs, nets.as_ref(), &layers, false, (&job, SHARE))?;
    for link in joined.iter_mut().filter(|link| link.laid.as_ref().is_ok_and(|laid| laid.loose.len() == 2)) {
        link.laid = Err("both ends need single tracks, so it would join nothing");
    }
    let planned: Vec<(usize, &BoardTrack)> = joined.iter().enumerate().flat_map(|(pair, joined)| joined.laid.iter().flat_map(move |laid| laid.copper.iter().map(move |item| (pair, item)))).collect();
    let whole = Whole::of(board, &inputs, &job)?;
    for pair in whole.harmful(&planned)? {
        joined[pair].laid = Err("it would cut a pad off its zone or break a rule of the board");
    }
    let rows: Vec<Value> = joined.iter().map(|joined| row(board, joined)).collect();
    let mut copper: Vec<BoardTrack> = joined.into_iter().filter_map(|joined| joined.laid.ok()).flat_map(|laid| laid.copper).collect();
    let mut routed = board.clone();
    routed.tracks.extend(copper.iter().cloned());
    let mut grounds = returns(&routed, &inputs, nets.as_ref(), &job)?;
    let bad = whole.breaking(&routed, &grounds.iter().enumerate().collect::<Vec<_>>())?;
    grounds = grounds.into_iter().enumerate().filter(|(index, _)| !bad.contains(index)).map(|(_, via)| via).collect();
    commit.output(json!({ "preview": preview, "pairs": rows, "ground_vias": grounds.len() }));
    copper.extend(grounds);
    if !preview {
        for item in copper {
            commit.add(DocId::Board, Item::Board(BoardItem::Track(item)))?;
        }
    }
    Ok(())
}

fn row(board: &Board, joined: &Joined) -> Value {
    let millimetres = |length: f64| (length / 1e3).round() / 1e3;
    let mut row = json!({
        "pair": joined.nets.map(|net| board.net_name(net)),
        "from_mm": [millimetres(joined.between[0].x.into()), millimetres(joined.between[0].y.into())],
        "to_mm": [millimetres(joined.between[1].x.into()), millimetres(joined.between[1].y.into())],
        "routed": joined.laid.is_ok(),
    });
    match &joined.laid {
        Err(why) => row["why"] = json!(why),
        Ok(laid) => {
            let [p, n] = laid.lengths;
            row["length_mm"] = json!([millimetres(p), millimetres(n)]);
            row["skew_mm"] = json!(millimetres((p - n).abs()));
            row["side_by_side"] = json!((laid.coupled / p.max(n) * 100.0).round() / 100.0);
            if !laid.loose.is_empty() {
                row["left_for_single_tracks_at_mm"] = json!(laid.loose.iter().map(|pads| pads.map(|at| [millimetres(at.x.into()), millimetres(at.y.into())])).collect::<Vec<_>>());
            }
            row["vias_each"] = json!(laid.vias);
        }
    }
    row
}
