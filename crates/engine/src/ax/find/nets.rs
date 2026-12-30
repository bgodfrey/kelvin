use std::collections::HashSet;

use crate::ax::geometry::{TrackReach, point_box_distance};
use crate::ax::names::{natural, shown_net};
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::item_bbox::pad_bbox;
use crate::pcb::layer::F_CU;
use crate::pcb::track::BoardTrack;

use super::track_targets::Targets;
use super::{Candidate, Cell, Filter, Glob, net_matches, text_of};

fn part_nets(board: &Board, glob: &Glob) -> HashSet<i32> {
    board
        .footprints
        .iter()
        .filter(|footprint| glob.matches(footprint.reference()))
        .flat_map(|footprint| footprint.pads.iter().map(|pad| pad.net))
        .filter(|&net| net > 0)
        .collect()
}

pub(super) fn nets(board: &Board, filter: &Filter, targets: Option<&Targets<'_>>) -> Vec<Candidate> {
    let count = board.nets.len();
    let mut on_layer = vec![filter.layer.is_none(); count];
    let mut nearest: Vec<Option<i64>> = vec![None; count];
    let mut placed = vec![filter.near.is_none() && filter.area.is_none(); count];
    let slot = |net: i32| usize::try_from(net).ok().filter(|&code| code < count);
    let reached = filter.reference.as_ref().map(|glob| part_nets(board, glob));
    let own_net = filter.near.as_ref().and_then(|(target, _)| target.own_net);
    let eligible: Vec<bool> = board
        .nets
        .iter()
        .enumerate()
        .map(|(code, name)| {
            code > 0
                && !name.is_empty()
                && own_net != Some(code as i32)
                && filter.net.as_ref().is_none_or(|glob| net_matches(glob, name))
                && reached.as_ref().is_none_or(|reached| reached.contains(&(code as i32)))
        })
        .collect();
    let spatial = filter.area.is_some() || targets.is_some();
    let limit_for = |code: usize, nearest: &[Option<i64>], placed: &[bool]| -> Option<i64> {
        if !spatial {
            return None;
        }
        match targets {
            Some(targets) => match nearest[code] {
                Some(held) if held <= 0 => None,
                Some(held) => Some(held - 1),
                None => Some(targets.radius()),
            },
            None if placed[code] => None,
            None => Some(i64::MAX),
        }
    };
    let record = |code: usize, limit: i64, bounds: &Box2I, extra: i64, distance: &dyn Fn(&Box2I) -> i64, nearest: &mut [Option<i64>], placed: &mut [bool]| {
        if !filter.keeps_area(distance) {
            return;
        }
        match targets {
            Some(targets) => {
                if let Some(gap) = targets.distance_within(bounds, extra, limit, distance) {
                    placed[code] = true;
                    nearest[code] = Some(gap);
                }
            }
            None => placed[code] = true,
        }
    };
    if filter.layer.is_some() || spatial {
        let max_error = board.design.max_error;
        for pad in board.footprints.iter().flat_map(|footprint| &footprint.pads) {
            let Some(code) = slot(pad.net).filter(|&code| eligible[code]) else { continue };
            on_layer[code] |= filter.layer.is_some_and(|layer| pad.is_on_layer(layer));
            if let Some(limit) = limit_for(code, &nearest, &placed) {
                let bbox = pad_bbox(pad, max_error);
                record(code, limit, &bbox, 0, &|target: &Box2I| target.distance_box(&bbox), &mut nearest, &mut placed);
            }
        }
        for track in &board.tracks {
            match track {
                BoardTrack::Track(segment) => {
                    let Some(code) = slot(segment.net).filter(|&code| eligible[code]) else { continue };
                    on_layer[code] |= filter.layer == Some(segment.layer);
                    if let Some(limit) = limit_for(code, &nearest, &placed) {
                        let reach = TrackReach::new(segment);
                        record(code, limit, &reach.bounds(), i64::from(segment.width / 2), &|target: &Box2I| reach.distance(segment.width, target), &mut nearest, &mut placed);
                    }
                }
                BoardTrack::Via(via) => {
                    let Some(code) = slot(via.net).filter(|&code| eligible[code]) else { continue };
                    on_layer[code] |= filter.layer.is_some_and(|layer| via.is_on_layer(layer, board));
                    if let Some(limit) = limit_for(code, &nearest, &placed) {
                        let radius = i64::from(via.width(F_CU) / 2);
                        let point = Box2I::by_corners(via.pos, via.pos);
                        record(code, limit, &point, radius.max(0), &|target: &Box2I| (point_box_distance(via.pos, target) - radius).max(0), &mut nearest, &mut placed);
                    }
                }
            }
        }
        if let Some(layer) = filter.layer {
            for zone in &board.zones {
                if let Some(code) = slot(zone.net).filter(|&code| eligible[code]) {
                    on_layer[code] |= zone.layers.contains(layer);
                }
            }
        }
    }
    let mut found: Vec<Candidate> = board
        .nets
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(code, _)| eligible[*code] && on_layer[*code] && placed[*code])
        .map(|(code, name)| Candidate {
            distance: nearest[code],
            uuid: Kiid::default(),
            part: None,
            net: Some(code as i32),
            row: vec![("net", Cell::Text(shown_net(name).into_owned()))],
        })
        .collect();
    found.sort_by_key(|a| text_of(&a.row, "net").map(natural));
    found
}
