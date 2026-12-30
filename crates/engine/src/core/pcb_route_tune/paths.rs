use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::connectivity::from_to_cache::FtPath;
use crate::pcb::drc::engine::DrcEngine;
use crate::pcb::track::BoardTrack;
use crate::router::pns_kicad_iface::BoardChange;

use super::super::pcb_route_auto::PAD_ERROR;
use super::{Job, Sheet, Window, applied, too_long, too_short};

const COMBINATIONS: usize = 512;
const SEARCH_STEPS: usize = 100_000;
const BRANCHES: usize = 8_000;

pub(super) fn separate_at_pads(board: &Board, changes: &mut [BoardChange], net: i32) -> bool {
    let mut ends = BTreeMap::new();
    for (index, change) in changes.iter().enumerate() {
        let BoardChange::Add { item: BoardTrack::Track(track), .. } = change else { continue };
        if track.net != net || track.mid.is_some() || track.locked {
            continue;
        }
        for (tip, far) in [(track.start, track.end), (track.end, track.start)] {
            ends.entry((tip.x, tip.y, track.layer)).or_insert_with(Vec::new).push((index, far - tip, track.width));
        }
    }
    let mut changed = false;
    for ((x, y, layer), leads) in ends {
        let [a, b] = leads.as_slice() else { continue };
        if a.1.dot(b.1) >= 0 || a.1.cross(b.1) != 0 || leads.iter().any(|(_, direction, width)| direction.euclidean_norm() <= *width + 2 * PAD_ERROR) {
            continue;
        }
        let at = V2::new(x, y);
        let inset = |&(_, direction, width): &(usize, V2, i32)| at + direction.resize(width / 2 + PAD_ERROR);
        let tips = [inset(a), inset(b)];
        let pads = board.footprints.iter().flat_map(|part| &part.pads);
        if !pads.filter(|pad| pad.net == net && pad.pos == at).any(|pad| tips.iter().all(|&tip| pad.hit_test_on_layer(tip, 0, layer, PAD_ERROR))) {
            continue;
        }
        for (&(index, ..), tip) in leads.iter().zip(tips) {
            let BoardChange::Add { item: BoardTrack::Track(track), .. } = &mut changes[index] else { unreachable!() };
            if track.start == at {
                track.start = tip;
            } else {
                track.end = tip;
            }
            changed = true;
        }
    }
    changed
}

fn orders(items: &mut [usize], at: usize, visit: &mut impl FnMut(&[usize])) {
    if at == items.len() {
        visit(items);
        return;
    }
    for next in at..items.len() {
        items.swap(at, next);
        orders(items, at + 1, visit);
        items.swap(at, next);
    }
}

fn alternatives(data: &ConnectivityData, path: &FtPath, job: &Job) -> Option<Vec<BTreeSet<ItemRef>>> {
    let graph = &data.algo;
    let items = &graph.list.items;
    let source = *graph.item_entry(path.from).first()?;
    let target = *graph.item_entry(path.to?).first()?;
    let mut pending = vec![(VecDeque::from([vec![source]]), None::<BTreeSet<ItemRef>>)];
    let mut seen = BTreeSet::new();
    let mut answers = BTreeSet::new();
    let mut steps = 0;
    while let Some((mut queue, mut first)) = pending.pop() {
        if job.cancelled() || pending.len() > BRANCHES || seen.len() > BRANCHES || answers.len() > COMBINATIONS {
            return None;
        }
        while let Some(route) = queue.pop_front() {
            steps += 1;
            if steps > SEARCH_STEPS || steps % 256 == 0 && job.cancelled() {
                return None;
            }
            let last = *route.last()?;
            if last == target {
                let found = route.iter().map(|&index| items[index].parent).collect();
                if first.replace(found).is_some() {
                    break;
                }
            }
            let visited = |next: &usize| route.contains(next) || queue.iter().any(|other| other.contains(next));
            let mut fresh: Vec<_> = items[last].connected_items().iter().copied().filter(|next| !visited(next)).collect();
            match fresh.as_slice() {
                [] => {}
                &[next] => {
                    let mut longer = route;
                    longer.push(next);
                    queue.push_back(longer);
                }
                _ if fresh.len() > 5 => return None,
                _ => {
                    if seen.insert((route.clone(), queue.clone(), first.clone())) {
                        orders(&mut fresh, 0, &mut |branch| {
                            let mut fork = queue.clone();
                            for &next in branch {
                                let mut longer = route.clone();
                                longer.push(next);
                                fork.push_back(longer);
                            }
                            pending.push((fork, first.clone()));
                        });
                    }
                    first = None;
                    break;
                }
            }
        }
        if let Some(found) = first {
            answers.insert(found);
        }
    }
    (!answers.is_empty()).then(|| answers.into_iter().collect())
}

pub(super) fn within_limits(sheet: &Sheet<'_>, board: &Board, changes: &[BoardChange], net: i32, windows: &[Window], job: &Job) -> bool {
    if !sheet.rules.text.is_some_and(|rules| rules.to_ascii_lowercase().contains("fromto")) {
        return true;
    }
    let drc = sheet.routed_net(&applied(board, changes), net);
    let mut expr = drc.expr_board();
    let engine = DrcEngine::with_rules_text(&expr, sheet.rules.text, &sheet.rules.name).0;
    expr.rebuild_from_to_cache();
    let fits = |expr: &super::ExprBoard| Sheet::measure(&drc, expr, &engine, net, windows)
        .is_ok_and(|found| too_long(windows, &found).is_none() && too_short(windows, &found).is_none());
    if !fits(&expr) {
        return false;
    }
    let data = expr.connectivity;
    let Some(choices) = expr.cached_paths(net).map(|path| alternatives(data, path, job)).collect::<Option<Vec<_>>>() else {
        return false;
    };
    let count = choices.iter().fold(1usize, |count, options| count.saturating_mul(options.len()));
    if count > COMBINATIONS {
        return false;
    }
    for mut pick in 0..count {
        let mut changed = false;
        for (path, options) in expr.cached_paths(net).zip(&choices) {
            let selected = &options[pick % options.len()];
            pick /= options.len();
            if path.path_items != *selected {
                path.path_items.clone_from(selected);
                changed = true;
            }
        }
        if job.cancelled() || changed && (!fits(&expr) || expr.cached_paths(net).count() != choices.len()) {
            return false;
        }
    }
    true
}
