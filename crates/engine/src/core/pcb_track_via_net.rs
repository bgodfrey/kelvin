// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_track_via_properties.cpp (TransferDataFromWindow: the connected tracks, the shorting nets, confirmShortingNets, confirmPadChange and the net change).

use crate::pcb::board::indices;
use std::collections::BTreeSet;

use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::expr::item::ItemId;
use crate::pcb::expr::ExprBoard;
use crate::pcb::net_settings::NetSettings;

use super::args::Args;
use super::commit::Commit;
use super::pcb_delete::modify_footprint;
use super::pcb_edit::set_track_net;
use super::CommandError;

type PadAt = (usize, usize);

pub(super) fn connected_tracks(commit: &Commit, selection: &[Kiid]) -> Vec<Kiid> {
    let board = commit.design().pcb();
    let live = commit.design().connectivity();
    let rebuilt = live.filter(|data| data.algo.list.is_dirty()).map(|_| ConnectivityData::build_keeping_nets(&mut board.clone()));
    let data = rebuilt.as_ref().or(live);
    let mut found: Vec<Kiid> = Vec::new();
    for id in selection {
        let Some(index) = board.tracks.iter().position(|track| track.uuid() == *id) else { continue };
        if !found.contains(id) {
            found.push(*id);
        }
        let connected = data.map(|data| data.connected_items_clean(board, ItemRef::Track(index as u32), false, true)).unwrap_or_default();
        for item in connected {
            if let ItemRef::Track(other) = item {
                let other = board.track(other).uuid();
                if !found.contains(&other) {
                    found.push(other);
                }
            }
        }
    }
    found
}

fn net_name(board: &Board, code: i32) -> &str {
    usize::try_from(code).ok().and_then(|at| board.nets.get(at)).map_or("", String::as_str)
}

fn collide(expr: &ExprBoard, board: &Board, a: ItemId, b: ItemId) -> bool {
    a.layer_set(board).and(b.layer_set(board)).seq().any(|layer| {
        let (shape_a, shape_b) = (expr.effective_shape(a, layer), expr.effective_shape(b, layer));
        shape_a.as_ref().collide(&shape_b.as_ref(), 0, None, None)
    })
}

fn pad_names(board: &Board, pads: &BTreeSet<PadAt>) -> String {
    let name = |&(footprint, pad): &PadAt| format!("{} pad {}", board.footprints[footprint].reference(), board.footprints[footprint].pads[pad].number);
    pads.iter().map(name).collect::<Vec<_>>().join(" and ")
}

pub(super) fn apply(commit: &mut Commit, args: &Args, connected: &[Kiid], name: &str) -> Result<(), CommandError> {
    let board = commit.design().pcb();
    let new_net = board
        .nets
        .iter()
        .position(|net| net == name)
        .map(|at| at as i32)
        .ok_or_else(|| CommandError::argument("net", format!("{name} is not a net of the board")))?;
    let differs = |id: &Kiid| board.tracks.iter().position(|track| track.uuid() == *id).is_some_and(|at| board.item_net(ItemRef::Track(at as u32)) != new_net);
    let connected: Vec<Kiid> = connected.iter().copied().filter(differs).collect();
    let connected = connected.as_slice();
    let mut shorting: BTreeSet<i32> = BTreeSet::new();
    let mut changing: BTreeSet<PadAt> = BTreeSet::new();
    {
        let mut scratch = board.clone();
        let file = commit.project().map(|project| &project.file);
        let design = BoardDesignSettings::load(file, &scratch);
        let net_settings = NetSettings::load(file, &scratch.legacy);
        let data = ConnectivityData::build(&mut scratch);
        let expr = ExprBoard::new(&scratch, &design, &net_settings, &data);
        for id in connected {
            let Some(index) = scratch.tracks.iter().position(|track| track.uuid() == *id) else { continue };
            let track_net = board.item_net(ItemRef::Track(index as u32));
            let track = ItemId::Track(index as u32);
            for other in indices(&scratch.tracks) {
                let other_net = board.item_net(ItemRef::Track(other));
                if other_net != track_net && other_net != new_net && collide(&expr, &scratch, track, ItemId::Track(other)) {
                    shorting.insert(other_net);
                }
            }
            for (footprint, fp) in board.footprints.iter().enumerate() {
                for (pad_index, pad) in fp.pads.iter().enumerate() {
                    if pad.net == new_net || !collide(&expr, &scratch, track, ItemId::Pad { footprint: footprint as u32, pad: pad_index as u32 }) {
                        continue;
                    }
                    if pad.net == track_net {
                        changing.insert((footprint, pad_index));
                    } else {
                        shorting.insert(pad.net);
                    }
                }
            }
        }
    }
    if !shorting.is_empty() && args.opt_text("shorting_nets") != Some("apply") {
        let others = match shorting.iter().next() {
            Some(&only) if shorting.len() == 1 => net_name(board, only).to_owned(),
            _ => "other nets".to_owned(),
        };
        return Err(CommandError::Refused(format!(
            "Applying these changes will short net {name} with {others}. Pass shorting_nets apply to apply anyway."
        )));
    }
    if !changing.is_empty() {
        match args.opt_text("connected_pads").unwrap_or("ask") {
            "leave" => return Ok(()),
            "change" => {}
            _ => {
                let what = match changing.len() {
                    1 | 2 => pad_names(board, &changing),
                    count => format!("{count} connected pads"),
                };
                return Err(CommandError::Refused(format!(
                    "Changing the net will also update {what} to {name}. Pass connected_pads change to change the nets or leave to leave them unchanged."
                )));
            }
        }
    }
    let footprints: Vec<(Kiid, Vec<usize>)> = {
        let mut by_footprint: Vec<(usize, Vec<usize>)> = Vec::new();
        for &(footprint, pad) in &changing {
            match by_footprint.iter_mut().find(|(index, _)| *index == footprint) {
                Some((_, pads)) => pads.push(pad),
                None => by_footprint.push((footprint, vec![pad])),
            }
        }
        by_footprint.into_iter().map(|(footprint, pads)| (board.footprints[footprint].uuid, pads)).collect()
    };
    for id in connected {
        set_track_net(commit, *id, new_net)?;
    }
    for (id, pads) in footprints {
        modify_footprint(commit, id, |footprint| {
            for pad in pads {
                footprint.pads[pad].net = new_net;
            }
        })?;
    }
    Ok(())
}
