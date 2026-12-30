use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use crate::geom::box2::Box2I;
use crate::pcb::board::Board;

use super::super::pcb_route_close::close_lengths;
use super::super::pcb_route_guard::Guard;
use super::super::pcb_route_limits::written;
use super::{CommandError, Entry, FIRST_PRESSURE, Job, Plan, RECIPES, Recipe, RouterInputs, Spec, board_with, lay, retie, setup};

const MARGIN: i32 = 4_000_000;
const FINE: i32 = 50_000;

pub(super) fn route(plan: &Plan, base: &Board, inputs: &RouterInputs, spec: &RefCell<Spec>, job: &Job, guard: &Guard) -> Result<Vec<Entry>, CommandError> {
    let mut starts = BTreeMap::new();
    for connection in &plan.connections {
        let net = connection.net;
        if plan.windows.contains_key(&net) && spec.borrow().net(net).is_some_and(|rule| rule.partner.is_none() && !rule.counted) {
            starts.entry(net).or_insert(connection.from);
        }
    }
    let mut fixed = Vec::new();
    for recipe in [RECIPES[0], RECIPES[2]] {
        if starts.is_empty() || job.cancelled() {
            break;
        }
        let stage = (!fixed.is_empty()).then(|| board_with(base, &fixed));
        let board = stage.as_ref().unwrap_or(base);
        let recipe = Recipe { first_via_length: recipe.via_length, ..recipe };
        let survey = setup::Survey { plan, base: board, inputs, starts: &starts, trapped: &BTreeSet::new(), recipe, coupled: 0, job };
        let mut log = links(&survey, spec, stage.is_some())?;
        let mut closed = BTreeSet::new();
        let mut failed = BTreeMap::new();
        close_lengths(plan, board, inputs, &mut log, &mut failed, &mut closed, job);
        log.retain(|entry| entry.of.iter().all(|&index| closed.contains(&plan.connections[index].net)));
        super::super::pcb_route_check::settle(plan, board, inputs, &mut log, &mut failed, job);
        for index in failed.keys() {
            closed.remove(&plan.connections[*index].net);
        }
        log.retain(|entry| entry.of.iter().all(|&index| closed.contains(&plan.connections[index].net)));
        let copper = |entry: &Entry| entry.changes.iter().filter_map(written).cloned().collect();
        let Some(kept) = guard.keep(log, |log| board_with(board, log), copper, job) else { break };
        for entry in &kept {
            for &index in &entry.of {
                starts.remove(&plan.connections[index].net);
            }
        }
        fixed.extend(kept);
    }
    Ok(fixed)
}

pub(super) fn links(survey: &setup::Survey<'_>, spec: &RefCell<Spec>, local: bool) -> Result<Vec<Entry>, CommandError> {
    let setup::Survey { plan, base, starts, job, .. } = *survey;
    let (mut crew, styles) = survey.prepare(&mut spec.borrow_mut())?;
    let window = local && !base.tracks.iter().any(|item| starts.contains_key(&item.net()))
        && !base.zones.iter().any(|zone| starts.contains_key(&zone.net));
    let lattice = if window {
        let mut area = Box2I::default();
        for pad in base.footprints.iter().flat_map(|part| &part.pads).filter(|pad| starts.contains_key(&pad.net)) {
            area.merge_point(pad.pos);
        }
        survey.lattice_in(&styles, area.inflated_by(MARGIN), FINE)
    } else {
        survey.lattice(&styles)
    };
    let Some(lattice) = lattice else { return Ok(Vec::new()) };
    let mut mesh = survey.mesh(&lattice, styles, &mut crew, spec, &BTreeSet::new());
    drop(crew);
    if job.cancelled() {
        return Ok(Vec::new());
    }
    retie(&mut mesh, base, base.tracks.len());
    let mut order: Vec<usize> = (0..mesh.nets.len()).collect();
    order.sort_by_key(|&index| (mesh.nets[index].bounds(&lattice).map_or(0, |bounds| bounds.span()), index));
    mesh.negotiate(&order, true, FIRST_PRESSURE, &mut |_, _| {});
    mesh.prune();
    let mut by_net = BTreeMap::new();
    for laid in lay::lay(&mesh, base) {
        let net = mesh.nets[laid.net].code;
        by_net.entry(net).or_insert_with(Vec::new).extend(laid.changes);
    }
    drop(mesh);
    Ok(by_net.into_iter().map(|(net, changes)| {
        let of = (0..plan.connections.len()).filter(|&index| plan.connections[index].net == net).collect();
        Entry { of, changes, narrowed: None }
    }).collect())
}
