use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use crate::core::CommandError;
use crate::core::job::Job;
use crate::core::pcb_escape::whole::Whole;
use crate::core::pcb_pair;
use crate::core::pcb_route::RouterInputs;
use crate::core::pcb_route_auto::Plan;
use crate::core::pcb_route_limits::CopperIds;
use crate::core::pcb_route_spec::Spec;
use crate::core::pcb_route_verify::{MEASURED, PAIRED, PLACEMENT, SIZES, violations};
use crate::pcb::board::Board;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::track::BoardTrack;

use super::{Couple, owners, with_couples};

pub(super) fn allowed(plan: &Plan, board: &Board, spec: &mut Spec, t: &BoardTrack) -> bool {
    if plan.protect.kept(board, t) {
        return false;
    }
    match t {
        BoardTrack::Track(t) => {
            plan.allows(t.net, t.layer)
                && plan.net_intent(t.net).and_then(|i| i.min_width_nm).is_none_or(|min| t.width >= min)
                && [t.start, t.end].into_iter().all(|at| spec.permits_track(t.net, t.layer, at, t.width))
        }
        BoardTrack::Via(v) => spec.permits_via(v.net, v.pos, v.width(crate::pcb::layer::F_CU), v.padstack.drill.size.x),
    }
}

fn rejected(
    board: &Board,
    inputs: &RouterInputs,
    kept: &[&Couple],
    changes: &BTreeMap<[i32; 2], Couple>,
    whole: &Whole<'_>,
    job: &Job,
) -> Result<BTreeSet<[i32; 2]>, CommandError> {
    let changed: Vec<_> = changes.values().collect();
    let pairs: Vec<_> = kept.iter().copied().chain(changed.iter().copied()).collect();
    let mut trial = with_couples(board, &pairs);
    let missed: BTreeSet<_> = ConnectivityData::build(&mut trial).unconnected_edges().iter().map(|edge| edge.net).collect();
    let mut bad: BTreeSet<_> = pairs.iter().filter(|pair| pair.nets.iter().any(|n| missed.contains(n))).map(|pair| pair.nets).collect();
    let owner = owners(&changed);
    let codes: Vec<_> = PLACEMENT.iter().chain(&PAIRED).chain(&SIZES).chain(&MEASURED).chain(&[DrcCode::DanglingTrack, DrcCode::DanglingVia]).copied().collect();
    for report in violations(inputs.board_file(), inputs.project_file(), inputs.rules(), trial, Some(&codes), &[], job) {
        for i in report.items.iter().filter_map(|id| owner.get(id)) {
            bad.insert(changed[*i].nets);
        }
    }
    if bad.is_empty() {
        let planned: Vec<_> = pairs.iter().enumerate().flat_map(|(i, p)| p.copper.iter().map(move |track| (i, track))).collect();
        for i in whole.harmful(&planned)? {
            bad.insert(pairs[i].nets);
        }
    }
    Ok(bad)
}

pub(in crate::core::pcb_route_mesh) fn close_ends(
    plan: &Plan,
    board: &Board,
    inputs: &RouterInputs,
    spec: &RefCell<Spec>,
    whole: &Whole<'_>,
    pairs: &mut Vec<Couple>,
    job: &Job,
) -> Result<(), CommandError> {
    let mut edits = BTreeMap::new();
    let mut ids = CopperIds::new(&with_couples(board, &pairs.iter().collect::<Vec<_>>()), []);
    for nets in pairs.iter().map(|p| p.nets).collect::<BTreeSet<_>>() {
        if job.cancelled() || nets.iter().any(|net| plan.windows.contains_key(net)) {
            continue;
        }
        let mut copper: Vec<_> = pairs.iter().filter(|p| p.nets == nets).flat_map(|p| p.copper.iter().cloned()).collect();
        let spec = &mut *spec.borrow_mut();
        if copper.iter().any(|t| plan.protect.kept(board, t))
            || !pcb_pair::gather(board, spec, nets, &mut copper)
            || !copper.iter().all(|t| allowed(plan, board, spec, t))
        {
            continue;
        }
        for item in &mut copper {
            ids.assign(item);
        }
        edits.insert(nets, Couple { nets, copper });
    }
    while !edits.is_empty() && !job.cancelled() {
        let kept: Vec<_> = pairs.iter().filter(|p| !edits.contains_key(&p.nets)).collect();
        let bad = rejected(board, inputs, &kept, &edits, whole, job)?;
        if bad.is_empty() && !job.cancelled() {
            pairs.retain(|p| !edits.contains_key(&p.nets));
            pairs.extend(edits.into_values());
            break;
        }
        let count = edits.len();
        edits.retain(|nets, _| !bad.contains(nets));
        if edits.len() == count {
            break;
        }
    }
    Ok(())
}
