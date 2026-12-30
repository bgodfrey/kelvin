use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use crate::fab::stitch::{self, Setting};
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::drc::report::Violation;

use super::super::CommandError;
use super::super::pcb_route_mesh::blind::stands_on;
use super::Context;
use super::place::Addition;
use super::reach::Reach;

const ROUNDS: usize = 8;
const BLAME_REACH: f64 = 1_500_000.0;

#[derive(Clone, Copy)]
pub(super) struct Counted {
    pub violations: (usize, usize),
    pub unconnected: (usize, usize),
}

pub(super) struct Verdict {
    pub units: Vec<Addition>,
    pub board: Board,
    pub rejected: Vec<(ItemRef, Cow<'static, str>)>,
    pub counted: Option<Counted>,
}

struct Connections {
    open: BTreeMap<i32, usize>,
    pads: BTreeMap<(u32, u32), usize>,
}

fn connections(board: &Board) -> Connections {
    let mut board = board.clone();
    let mut data = ConnectivityData::build_keeping_nets(&mut board);
    data.rebuild_ratsnest(&mut board);
    let mut open = BTreeMap::new();
    for edge in data.unconnected_edges() {
        *open.entry(edge.net).or_default() += 1;
    }
    Connections { open, pads: data.pad_clusters(&mut board) }
}

fn split(before: &Connections, after: &Connections) -> bool {
    let mut mapped = BTreeMap::new();
    before.pads.iter().any(|(pad, &cluster)| {
        let Some(&new) = after.pads.get(pad) else { return true };
        *mapped.entry(cluster).or_insert(new) != new
    })
}

fn total(open: &BTreeMap<i32, usize>) -> usize {
    open.values().sum()
}

fn broken(board: &Board, setting: &Setting) -> Vec<Violation> {
    stitch::violations(board, setting).into_iter().filter(|violation| violation.code != DrcCode::UnconnectedItems).collect()
}

fn new_findings<'a>(before: &[Violation], after: &'a [Violation]) -> Vec<&'a Violation> {
    let key = |v: &Violation| {
        let mut items = v.items.clone();
        items.sort_unstable();
        (v.code, v.position.x, v.position.y, items)
    };
    let mut known = BTreeMap::new();
    for v in before {
        known.entry(key(v)).or_insert_with(Vec::new).push(v);
    }
    after.iter().filter(|v| {
        let Some(group) = known.get_mut(&key(v)) else { return true };
        let Some(at) = group.iter().position(|old| old.layer == v.layer && old.rule == v.rule && old.message == v.message) else { return true };
        group.swap_remove(at);
        false
    }).collect()
}

#[test]
fn a_new_clearance_issue_cannot_replace_a_resolved_one_at_the_same_count() {
    use crate::pcb::drc::report::MarkerLayer;
    use crate::pcb::layer::F_CU;

    let issue = |x| Violation::new(DrcCode::Clearance, vec![], V2::new(x, 0), MarkerLayer::Board(F_CU));
    let after = [issue(1), issue(2), issue(1)];
    assert_eq!(new_findings(&[issue(1), issue(3), issue(4)], &after), [&after[1], &after[2]]);
}

fn blamed(units: &[Addition], caused: &[&Violation]) -> BTreeMap<usize, Cow<'static, str>> {
    let mut blamed = BTreeMap::new();
    for violation in caused {
        let why = || Cow::Owned(format!("DRC refuses the addition: {}", violation.code.title()));
        let named: Vec<usize> = units.iter().enumerate().filter(|(_, unit)| unit.items().any(|item| violation.items.contains(&item.uuid()))).map(|(at, _)| at).collect();
        if !named.is_empty() {
            for at in named {
                blamed.entry(at).or_insert_with(why);
            }
            continue;
        }
        let apart = |at: V2| (f64::from(at.x) - f64::from(violation.position.x)).hypot(f64::from(at.y) - f64::from(violation.position.y));
        let nearest = (0..units.len()).min_by(|&a, &b| apart(units[a].end()).total_cmp(&apart(units[b].end())));
        if let Some(at) = nearest.filter(|&at| apart(units[at].end()) <= BLAME_REACH) {
            blamed.entry(at).or_insert_with(why);
        }
    }
    blamed
}

pub(super) fn settle(context: &Context, base: Board, refused_before: &[Kiid], covered: &[ItemRef], mut units: Vec<Addition>) -> Result<Verdict, CommandError> {
    let mut rejected = Vec::new();
    if units.is_empty() {
        return Ok(Verdict { units, board: base, rejected, counted: None });
    }
    let (text, name) = context.rules();
    let setting = Setting { path: context.inputs.board_file(), project: context.inputs.project_file(), rules: text, rules_file: name, teardrops: context.teardrops };
    let before = broken(&base, &setting);
    let open_before = connections(&base);
    let unchanged = Counted { violations: (before.len(), before.len()), unconnected: (total(&open_before.open), total(&open_before.open)) };
    let mut rounds = 0;
    let gave_up: Cow<'static, str> = loop {
        if units.is_empty() {
            return Ok(Verdict { units, board: base, rejected, counted: Some(unchanged) });
        }
        if rounds == ROUNDS {
            break "each check found a new problem".into();
        }
        rounds += 1;
        context.running()?;
        let mut candidate = base.clone();
        candidate.tracks.extend(units.iter().flat_map(Addition::items));
        let filled = context.refill(&mut candidate)?;
        if !filled.refill_converged || filled.refused.iter().any(|zone| !refused_before.contains(zone)) {
            break "a zone could not be refilled around the additions".into();
        }
        let after = broken(&candidate, &setting);
        let mut caused = new_findings(&before, &after);
        caused.retain(|violation| !stands_on(&candidate, violation));
        if context.unrouted.get() && caused.iter().any(|violation| violation.code == DrcCode::IsolatedCopper) {
            let open = connections(&candidate).open;
            let waits = |violation: &Violation| candidate.zones.iter().any(|zone| violation.items.contains(&zone.uuid) && open.contains_key(&zone.net));
            caused.retain(|violation| violation.code != DrcCode::IsolatedCopper || !waits(violation));
        }
        let mut refused = blamed(&units, &caused);
        if refused.is_empty() {
            if let Some(violation) = caused.first() {
                break format!("a new violation away from the additions: {}", violation.code.title()).into();
            }
            let reach = Reach::new(&candidate, context.reach);
            if covered.iter().any(|&pad| !reach.covered(pad)) {
                break "a pad that reaches its plane now would lose it".into();
            }
            let missed: BTreeSet<usize> = (0..units.len()).filter(|&at| !reach.covered(units[at].pad)).collect();
            refused = missed.into_iter().map(|at| (at, "the addition does not reach the filled plane".into())).collect();
        }
        if refused.is_empty() {
            let open_after = connections(&candidate);
            if split(&open_before, &open_after) {
                break "the refill would separate previously connected pads".into();
            }
            if open_after.open.iter().any(|(net, &open)| open > open_before.open.get(net).copied().unwrap_or(0)) {
                break "the refill would leave more connections open".into();
            }
            let counted = Counted { violations: (before.len(), after.len()), unconnected: (total(&open_before.open), total(&open_after.open)) };
            return Ok(Verdict { units, board: candidate, rejected, counted: Some(counted) });
        }
        while let Some((at, why)) = refused.pop_last() {
            rejected.push((units.remove(at).pad, why));
        }
    };
    rejected.extend(units.drain(..).map(|unit| (unit.pad, format!("nothing was added: {gave_up}").into())));
    Ok(Verdict { units, board: base, rejected, counted: Some(unchanged) })
}
