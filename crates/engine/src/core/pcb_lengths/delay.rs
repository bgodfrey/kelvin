use crate::pcb::board::Board;
use crate::pcb::board_stackup::{board_stackup, layer_distance};
use crate::pcb::drc::describe::track_length;
use crate::pcb::layer::{B_CU, F_CU, Lset, PcbLayerId};
use crate::pcb::track::{BoardTrack, Via};

use super::super::pcb_escape::problem::apart;

pub(super) fn scale(outer: Option<f64>, layer: PcbLayerId) -> f64 {
    outer.filter(|_| layer.is_external_copper()).unwrap_or(1.0)
}

fn used(board: &Board, vias: &[&Via]) -> Lset {
    let near = |via: &Via, layer: PcbLayerId, at| apart(via.pos, at) <= f64::from(via.width(layer) / 2);
    let mut used = Lset::EMPTY;
    for &via in vias {
        for layer in via.layer_set(board.copper_layer_count, false, false).cu_stack() {
            let ends = board.tracks.iter().any(|item| matches!(item, BoardTrack::Track(track) if track.net == via.net && track.layer == layer && (near(via, layer, track.start) || near(via, layer, track.end))));
            let pads = [F_CU, B_CU].contains(&layer) && board.footprints.iter().flat_map(|footprint| &footprint.pads).any(|pad| {
                let size = pad.padstack.copper_layer(layer).shape.size;
                let reach = f64::from((via.width(layer) / 2).max(size.x.min(size.y) / 2));
                pad.net == via.net && pad.is_on_layer(F_CU) != pad.is_on_layer(B_CU) && pad.is_on_layer(layer) && apart(via.pos, pad.pos) <= reach
            });
            if ends || pads {
                used.set(layer);
            }
        }
    }
    used
}

fn height(board: &Board, vias: &[&Via]) -> i64 {
    let layers = used(board, vias).cu_stack();
    layers.first().zip(layers.last()).map_or(0, |(&top, &bottom)| layer_distance(&board_stackup(board), top, bottom).into())
}

pub(super) fn as_inner_track(board: &Board, nets: &[i32], outer: f64, by_height: bool) -> i64 {
    let mut stacks: Vec<Vec<&Via>> = Vec::new();
    let mut tracks = 0.0;
    for item in board.tracks.iter() {
        match item {
            BoardTrack::Track(track) => tracks += track_length(track) * scale(Some(outer), track.layer),
            BoardTrack::Via(via) => {
                let within = f64::from(via.padstack.drill.size.x / 2);
                match stacks.iter_mut().find(|stack| stack[0].net == via.net && apart(stack[0].pos, via.pos) < within) {
                    Some(stack) => stack.push(via),
                    None => stacks.push(vec![via]),
                }
            }
        }
    }
    let vias: i64 = stacks.iter().filter(|_| by_height).map(|vias| height(board, vias)).sum();
    let pads = board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| nets.contains(&pad.net));
    tracks.round() as i64 + vias + pads.map(|pad| i64::from(pad.pad_to_die_length)).sum::<i64>()
}
