// Port of KiCad 10.0.8 pcbnew/tools/edit_tool_move_fct.cpp (SwapPadNets, SwapGateNets, PromptConnectedPadDecision).

use std::collections::{BTreeMap, HashSet, VecDeque};

use serde_json::json;

use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::footprint::Footprint;

use super::CommandError;
use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::pcb_delete::modify_footprint;
use super::pcb_edit::set_track_net;

const CONNECTED_PADS_DOC: &str = "What to do with the pads outside the list that connect to a swapped pad on its old \
     net, as KiCad asks: ignore leaves their nets, swap gives them the new net. ask refuses and names them when \
     there are any.";

pub(super) const RENETS_CONNECTED: [&str; 2] = [SWAP_PAD_NETS.name, SWAP_GATE_NETS.name];

pub(super) const SWAP_PAD_NETS: CommandDef = CommandDef {
    name: "board.swap_pad_nets",
    effects: &[],
    title: "Swap pad nets",
    description: "Swaps the nets of two or more pads in a cycle, as KiCad's Swap Pad Nets does: each pad takes the net \
                  of the next pad in the list, and the last pad the net of the first. The tracks, arcs, vias and pads \
                  that connect to a pad on its old net take its new net; zones and graphic shapes keep theirs. \
                  Nothing changes when all the pads have one net. The output says whether a net changed.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The pads, in the order of the cycle (KiCad's selection order).").required(),
        ArgDef::new("connected_pads", ArgKind::Text, CONNECTED_PADS_DOC).values(&["ask", "ignore", "swap"]).default("\"ask\""),
    ],
    kicad_actions: &["pcbnew.InteractiveEdit.swapPadNets"],
    run: swap_pad_nets,
};

pub(super) const SWAP_GATE_NETS: CommandDef = CommandDef {
    name: "board.swap_gate_nets",
    effects: &[],
    title: "Swap gate nets",
    description: "Swaps the nets of the gates (units) of one footprint, as KiCad's Swap Gate Nets does. The pads name \
                  the gates, in the order of the cycle: each pin of a gate takes the net of the same pin of the next \
                  gate. With pads of one gate only, unit names the gate to swap with. The gates must have equal pin \
                  counts. The tracks, arcs, vias and pads that connect to a pad on its old net take its new net, as \
                  in board.swap_pad_nets.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "Pads of one footprint, in the order of the gates' cycle.").required(),
        ArgDef::new("unit", ArgKind::Text, "The name of the gate (unit) to swap with, such as \"B\"; needed when all the pads are of one gate, ignored when they span two or more. Omit in that case."),
        ArgDef::new("connected_pads", ArgKind::Text, CONNECTED_PADS_DOC).values(&["ask", "ignore", "swap"]).default("\"ask\""),
    ],
    kicad_actions: &["pcbnew.InteractiveEdit.swapGateNets"],
    run: swap_gate_nets,
};

type PadAt = (usize, usize);

fn find_pad(board: &Board, id: Kiid) -> Result<PadAt, CommandError> {
    board
        .footprints
        .iter()
        .enumerate()
        .find_map(|(index, footprint)| footprint.pads.iter().position(|pad| pad.uuid == id).map(|pad| (index, pad)))
        .ok_or_else(|| CommandError::argument("ids", format!("{id} is not a pad of the board")))
}

fn pad_ref((footprint, pad): PadAt) -> ItemRef {
    ItemRef::Pad { footprint: footprint as u32, pad: pad as u32 }
}

fn connected_items(data: &ConnectivityData, board: &Board, item: ItemRef) -> Result<Vec<ItemRef>, CommandError> {
    let list = &data.algo.list;
    if list.is_dirty() {
        return Err(CommandError::Refused("the board connectivity is not up to date".to_string()));
    }
    let net = board.item_net(item);
    if net <= 0 {
        return Ok(Vec::new());
    }
    let items = &list.items;
    let mut visited = HashSet::new();
    let mut queue: VecDeque<usize> = VecDeque::new();
    for &start in data.algo.item_entry(item) {
        if items[start].valid() && items[start].net() == net && visited.insert(start) {
            queue.push_back(start);
        }
    }
    let mut found = Vec::new();
    while let Some(current) = queue.pop_front() {
        if !found.contains(&items[current].parent) {
            found.push(items[current].parent);
        }
        for &next in items[current].connected_items() {
            if items[next].valid() && items[next].net() == net && visited.insert(next) {
                queue.push_back(next);
            }
        }
    }
    Ok(found)
}

fn include_connected_pads(args: &Args, board: &Board, pads: &[PadAt], title: &str) -> Result<bool, CommandError> {
    if pads.is_empty() {
        return Ok(true);
    }
    match args.text("connected_pads") {
        "swap" => Ok(true),
        "ignore" => Ok(false),
        _ => {
            let mut unique: Vec<PadAt> = Vec::new();
            for &pad in pads {
                if !unique.contains(&pad) {
                    unique.push(pad);
                }
            }
            let names: Vec<String> = unique
                .iter()
                .map(|&(footprint, pad)| format!("{}:{}", board.footprints[footprint].reference(), board.footprints[footprint].pads[pad].number))
                .collect();
            Err(CommandError::Refused(format!(
                "{title}: {} unselected pad(s) are connected to these nets ({}). Pass connected_pads ignore to keep their \
                 nets or swap to swap them; connected tracks, vias and other non-zone copper items swap nets either way.",
                unique.len(),
                names.join(", ")
            )))
        }
    }
}

fn swap_nets(commit: &mut Commit, args: &Args, title: &str, moves: &[(PadAt, i32, i32)]) -> Result<(), CommandError> {
    let board = commit.design().loaded_board()?;
    let data = commit.design().open_connectivity()?;
    let swapped: HashSet<PadAt> = moves.iter().map(|&(pad, _, _)| pad).collect();
    let mut item_new_nets: BTreeMap<ItemRef, i32> = BTreeMap::new();
    let mut unselected: Vec<PadAt> = Vec::new();
    for &(pad, from, to) in moves {
        for item in connected_items(data, board, pad_ref(pad))? {
            if !matches!(item, ItemRef::Track(_) | ItemRef::Pad { .. }) || board.item_net(item) != from {
                continue;
            }
            item_new_nets.insert(item, to);
            if let ItemRef::Pad { footprint, pad } = item
                && !swapped.contains(&(footprint as usize, pad as usize))
            {
                unselected.push((footprint as usize, pad as usize));
            }
        }
    }
    let include = include_connected_pads(args, board, &unselected, title)?;
    let mut pad_nets: BTreeMap<usize, Vec<(usize, i32)>> = BTreeMap::new();
    for &((footprint, pad), _, to) in moves {
        pad_nets.entry(footprint).or_default().push((pad, to));
    }
    let mut track_nets: Vec<(Kiid, i32)> = Vec::new();
    for (item, net) in item_new_nets {
        match item {
            ItemRef::Pad { footprint, pad } if include && !swapped.contains(&(footprint as usize, pad as usize)) => {
                pad_nets.entry(footprint as usize).or_default().push((pad as usize, net));
            }
            ItemRef::Track(index) => track_nets.push((board.tracks[index as usize].uuid(), net)),
            _ => {}
        }
    }
    let footprints: Vec<(Kiid, Vec<(usize, i32)>)> =
        pad_nets.into_iter().map(|(footprint, nets)| (board.footprints[footprint].uuid, nets)).collect();
    for (id, nets) in footprints {
        modify_footprint(commit, id, |footprint| {
            for (pad, net) in nets {
                footprint.pads[pad].net = net;
            }
        })?;
    }
    for (id, net) in track_nets {
        set_track_net(commit, id, net)?;
    }
    commit.output(json!({ "changed": true }));
    Ok(())
}

fn swap_pad_nets(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().loaded_board()?;
    let pads = args.ids("ids").iter().map(|&id| find_pad(board, id)).collect::<Result<Vec<PadAt>, _>>()?;
    if pads.len() < 2 {
        return Err(CommandError::argument("ids", "Swap Pad Nets needs two or more pads".to_string()));
    }
    let original: Vec<i32> = pads.iter().map(|&(footprint, pad)| board.footprints[footprint].pads[pad].net).collect();
    if original.iter().all(|&net| net == original[0]) {
        commit.output(json!({ "changed": false }));
        return Ok(());
    }
    let moves: Vec<(PadAt, i32, i32)> = (0..pads.len()).map(|i| (pads[i], original[i], original[(i + 1) % pads.len()])).collect();
    swap_nets(commit, args, "Swap Pad Nets", &moves)
}

fn gate_error(message: &str) -> CommandError {
    CommandError::Refused(message.to_string())
}

fn find_pad_by_number(footprint: &Footprint, number: &str) -> Option<usize> {
    footprint.pads.iter().position(|pad| pad.number == number)
}

fn swap_gate_nets(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().loaded_board()?;
    let one_footprint = "Gate swapping must be performed on pads within one multi-gate footprint.";
    let pads = args.ids("ids").iter().map(|&id| find_pad(board, id)).collect::<Result<Vec<PadAt>, _>>()?;
    let Some(&(index, _)) = pads.first() else { return Err(gate_error(one_footprint)) };
    let footprint = &board.footprints[index];
    if pads.iter().any(|&(other, _)| other != index) || footprint.units.len() < 2 {
        return Err(gate_error(one_footprint));
    }
    let units = &footprint.units;
    let mut unit_order: Vec<usize> = Vec::new();
    for &(_, pad) in &pads {
        let number = &footprint.pads[pad].number;
        if let Some(unit) = units.iter().position(|unit| unit.pins.iter().any(|pin| pin == number))
            && !unit_order.contains(&unit)
        {
            unit_order.push(unit);
        }
    }
    let active: Vec<usize> = match (unit_order.as_slice(), args.opt_text("unit")) {
        (order, _) if order.len() >= 2 => order.to_vec(),
        (&[source], Some(name)) => {
            let target = (0..units.len()).filter(|&i| i != source && units[i].pins.len() == units[source].pins.len() && units[i].name == name).last();
            match target {
                Some(target) => vec![source, target],
                None => return Err(gate_error(one_footprint)),
            }
        }
        _ => return Err(gate_error(one_footprint)),
    };
    let pin_count = units[active[0]].pins.len();
    if active.iter().any(|&unit| units[unit].pins.len() != pin_count) {
        return Err(gate_error("Gate swapping must be performed on gates with equal pin counts."));
    }
    let mut unit_pads: Vec<Vec<usize>> = Vec::new();
    for &unit in &active {
        let found: Option<Vec<usize>> = units[unit].pins.iter().map(|pin| find_pad_by_number(footprint, pin)).collect();
        unit_pads.push(found.ok_or_else(|| gate_error("Gate swapping failed: pad in unit missing from footprint."))?);
    }
    let unit_nets: Vec<Vec<i32>> = unit_pads.iter().map(|pads| pads.iter().map(|&pad| footprint.pads[pad].net).collect()).collect();
    if (0..pin_count).all(|pin| unit_nets.iter().all(|nets| nets[pin] == unit_nets[0][pin])) {
        return Err(gate_error("Gate swapping has no effect: all selected gates have identical nets."));
    }
    let count = active.len();
    let mut moves = Vec::new();
    for pin in 0..pin_count {
        for unit in 0..count {
            moves.push(((index, unit_pads[unit][pin]), unit_nets[unit][pin], unit_nets[(unit + 1) % count][pin]));
        }
    }
    swap_nets(commit, args, "Swap Gate Nets", &moves)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::pcb::track::BoardTrack;

    use super::super::Engine;
    use super::super::pcb_tests::{board, call};

    const FOOTPRINT: &str = "ffffffff-0000-4000-8000-000000000001";

    fn pad_id(number: u32) -> String {
        format!("ffffffff-0000-4000-8000-0000000001{number:02}")
    }

    fn pad(number: u32, x: i32, net: &str) -> String {
        format!("(pad \"{number}\" smd rect (at {x} 0) (size 1 1) (layers \"F.Cu\") (net \"{net}\") (uuid \"{}\"))", pad_id(number))
    }

    fn segment(id: u32, x: i32, net: &str) -> String {
        format!(
            "(segment (start {x} 10) (end {x} 20) (width 0.25) (layer \"F.Cu\") (net \"{net}\") (uuid \"ffffffff-0000-4000-8000-0000000002{id:02}\"))"
        )
    }

    fn quad(units: &str) -> Engine {
        let pads = [pad(1, 0, "A"), pad(2, 2, "B"), pad(3, 4, "C"), pad(4, 6, "D")].join(" ");
        let footprint = format!("(footprint \"Q\" (layer \"F.Cu\") (uuid \"{FOOTPRINT}\") (at 0 10) {units} {pads})");
        let tracks = [segment(1, 0, "A"), segment(2, 2, "B")].join("\n");
        board("swap", &format!("{footprint}\n{tracks}"))
    }

    fn nets(engine: &Engine) -> Vec<String> {
        let board = engine.design().pcb();
        let mut list: Vec<String> = board.footprints[0].pads.iter().map(|pad| board.net_name(pad.net).to_string()).collect();
        list.extend(board.tracks.iter().map(|track| match track {
            BoardTrack::Track(track) => board.net_name(track.net).to_string(),
            BoardTrack::Via(via) => board.net_name(via.net).to_string(),
        }));
        list
    }

    fn apply(engine: &mut Engine, command: &str, args: Value) -> Result<Value, String> {
        engine.apply_batch(&[call(command, args)]).map(|applied| applied.output[0].clone()).map_err(|error| error.error.to_string())
    }

    #[test]
    fn pad_nets_rotate_with_their_tracks() {
        let mut engine = quad("");
        let ids = json!([pad_id(1), pad_id(2), pad_id(3)]);
        assert_eq!(apply(&mut engine, "board.swap_pad_nets", json!({ "ids": ids })).unwrap(), json!({ "changed": true }));
        assert_eq!(nets(&engine), ["B", "C", "A", "D", "B", "C"]);
        engine.undo();
        assert_eq!(nets(&engine), ["A", "B", "C", "D", "A", "B"]);
        let same = json!({ "ids": [pad_id(1), pad_id(1)] });
        assert!(apply(&mut engine, "board.swap_pad_nets", json!({ "ids": [pad_id(1)] })).is_err());
        assert_eq!(apply(&mut engine, "board.swap_pad_nets", same).unwrap(), json!({ "changed": false }));
    }

    #[test]
    fn gate_nets_swap_pin_by_pin() {
        let units = "(units (unit (name \"A\") (pins \"1\" \"2\")) (unit (name \"B\") (pins \"3\" \"4\")))";
        let mut engine = quad(units);
        let one_gate = json!({ "ids": [pad_id(1)] });
        assert!(apply(&mut engine, "board.swap_gate_nets", one_gate).is_err());
        apply(&mut engine, "board.swap_gate_nets", json!({ "ids": [pad_id(1)], "unit": "B" })).unwrap();
        assert_eq!(nets(&engine), ["C", "D", "A", "B", "C", "D"]);
        engine.undo();
        apply(&mut engine, "board.swap_gate_nets", json!({ "ids": [pad_id(4), pad_id(2)] })).unwrap();
        assert_eq!(nets(&engine), ["C", "D", "A", "B", "C", "D"]);
        let mut plain = quad("");
        assert!(apply(&mut plain, "board.swap_gate_nets", json!({ "ids": [pad_id(1), pad_id(3)] })).is_err());
    }
}
