use std::collections::BTreeMap;
use std::path::Path;

use crate::geom::box2::Box2I;
use crate::libeval::drc_rule::Severity;
use crate::pcb::board::Board;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::drc::report::Violation;
use crate::project::project_file::ProjectFile;

use super::super::checks::{Examined, Rules};
use super::outline::{Prepared, rectangle_set};
use super::{Plan, Problem, Separation, Side, Source, Spec, Weight, millimetres};

const SIZEABLE: f64 = 1e10;

fn fail(text: String) -> Problem {
    Problem { weight: Weight::Fail, text, at: None }
}

fn warn(text: String) -> Problem {
    Problem { weight: Weight::Warn, text, at: None }
}

fn size(plan: &Plan, spec: &Spec, problems: &mut Vec<Problem>) {
    let (width, height) = (plan.panel.width(), plan.panel.height());
    let within = |(w, h): (i32, i32)| (width <= i64::from(w) && height <= i64::from(h)) || (width <= i64::from(h) && height <= i64::from(w));
    let covers = |(w, h): (i32, i32)| (width >= i64::from(w) && height >= i64::from(h)) || (width >= i64::from(h) && height >= i64::from(w));
    let pair = |(w, h): (i32, i32)| format!("{} x {} mm", millimetres(w.into()), millimetres(h.into()));
    let own = format!("{} x {} mm", millimetres(width), millimetres(height));
    if !within(plan.limits.max_board) {
        problems.push(fail(format!("the panel of {own} is larger than {}'s {}", spec.house.name(), pair(plan.limits.max_board))));
    }
    if !covers(plan.limits.min_board) {
        problems.push(fail(format!("the panel of {own} is smaller than {}'s {}", spec.house.name(), pair(plan.limits.min_board))));
    }
}

fn holding(plan: &Plan, problems: &mut Vec<Problem>) {
    let pieces = plan.material.outline_count();
    if pieces > 1 {
        problems.push(fail(format!("the panel falls into {pieces} pieces: add rails or more tabs")));
    }
    for (index, placement) in plan.placements.iter().enumerate() {
        let sides: Vec<Side> = plan.tabs.iter().filter_map(|tab| if tab.board == index { Some(tab.side) } else { (tab.other == Some(index)).then(|| tab.side.opposite()) }).collect();
        let at = Some(placement.bbox.center());
        if sides.len() < 2 {
            let count = if sides.is_empty() { "no tab" } else { "only one tab" };
            problems.push(Problem { weight: Weight::Fail, text: format!("board {} is held by {count}", index + 1), at });
        } else if sides.iter().all(|side| *side == sides[0]) {
            problems.push(Problem { weight: Weight::Warn, text: format!("board {} is held on one side only", index + 1), at });
        }
    }
}

fn overhangs(plan: &Plan, prepared: &[Prepared], problems: &mut Vec<Problem>) {
    for (index, placement) in plan.placements.iter().enumerate() {
        for overhang in &prepared[placement.source].overhangs {
            let shape = placement.turn.poly(&overhang.poly);
            let reach = shape.bbox(0);
            let meets = |rect: &Box2I, other: &crate::geom::shape_poly_set::ShapePolySet| {
                if !reach.intersects(rect) {
                    return false;
                }
                let mut common = shape.clone();
                common.boolean_intersection(other);
                common.area() > SIZEABLE
            };
            let into_board = plan.placements.iter().enumerate().find(|(other, neighbour)| *other != index && meets(&neighbour.bbox, &neighbour.outline));
            let into_rail = plan.frame.iter().any(|rect| meets(rect, &rectangle_set(rect)));
            let into_tab = plan.tabs.iter().any(|tab| meets(&tab.rect, &rectangle_set(&tab.rect)));
            let own = placement.bbox;
            let past = (own.left() - reach.left()).max(own.top() - reach.top()).max(reach.right() - own.right()).max(reach.bottom() - own.bottom());
            let who = format!("{} of board {}", overhang.label, index + 1);
            let past = format!("by {} mm", millimetres(past.into()));
            let at = Some(reach.center());
            if let Some((other, _)) = into_board {
                problems.push(Problem { weight: Weight::Fail, text: format!("{who} overhangs into board {} {past}", other + 1), at });
            } else if into_rail {
                problems.push(Problem { weight: Weight::Fail, text: format!("{who} overhangs into a rail {past}"), at });
            } else if into_tab {
                problems.push(Problem { weight: Weight::Warn, text: format!("{who} overhangs a tab {past}"), at });
            }
        }
    }
}

fn near_scores(plan: &Plan, prepared: &[Prepared], sources: &[Source], problems: &mut Vec<Problem>) {
    let depth = plan.limits.edge.advised;
    let mut seen: BTreeMap<(usize, u32), (usize, Vec<String>)> = BTreeMap::new();
    for placement in &plan.placements {
        let key = (placement.source, placement.turn.quarters);
        if seen.contains_key(&key) {
            continue;
        }
        let bbox = placement.bbox;
        let inner = bbox.inflated_by(-depth);
        let scored = |vertical: bool, at: i32| plan.scores.iter().any(|(from, to)| if vertical { from.x == at && to.x == at } else { from.y == at && to.y == at });
        let strips = [
            (scored(true, bbox.left()), Box2I::by_corners(bbox.origin(), crate::geom::V2::new(inner.left(), bbox.bottom()))),
            (scored(true, bbox.right()), Box2I::by_corners(crate::geom::V2::new(inner.right(), bbox.top()), bbox.end())),
            (scored(false, bbox.top()), Box2I::by_corners(bbox.origin(), crate::geom::V2::new(bbox.right(), inner.top()))),
            (scored(false, bbox.bottom()), Box2I::by_corners(crate::geom::V2::new(bbox.left(), inner.bottom()), bbox.end())),
        ];
        let mut found: Vec<String> = strips.iter().filter(|(cut, _)| *cut).flat_map(|(_, strip)| prepared[placement.source].blocking(placement.turn, strip, true)).map(str::to_string).collect();
        found.sort();
        let count = found.len();
        found.dedup();
        seen.insert(key, (count, found));
    }
    for ((source, _), (count, names)) in seen {
        if count > 0 {
            let listed: Vec<&str> = names.iter().take(3).map(String::as_str).collect();
            let more = if names.len() > 3 { ", ..." } else { "" };
            problems.push(warn(format!("{count} copper items of {} lie within {} mm of a V-score line: {}{more}", sources[source].name, millimetres(depth.into()), listed.join(", "))));
        }
    }
}

pub(super) fn mechanical(plan: &mut Plan, prepared: &[Prepared], sources: &[Source], spec: &Spec) {
    let mut problems = Vec::new();
    size(plan, spec, &mut problems);
    match spec.separation {
        Separation::Tabs => holding(plan, &mut problems),
        Separation::VScore => near_scores(plan, prepared, sources, &mut problems),
    }
    overhangs(plan, prepared, &mut problems);
    plan.problems.extend(problems);
    plan.problems.sort_by_key(|problem| problem.weight != Weight::Fail);
}

pub struct Checked<'a> {
    pub path: &'a Path,
    pub board: &'a Board,
    pub project: Option<&'a ProjectFile>,
    pub rules: Option<&'a str>,
    pub copies: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Added {
    pub title: String,
    pub count: usize,
    pub example: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Compared {
    pub panel: usize,
    pub inherited: usize,
    pub added: Vec<Added>,
    pub lost: Vec<Added>,
}

impl Compared {
    pub fn new_violations(&self) -> usize {
        self.added.iter().map(|added| added.count).sum()
    }

    pub fn lost_violations(&self) -> usize {
        self.lost.iter().map(|lost| lost.count).sum()
    }
}

fn violations(checked: &Checked, excluded: bool) -> Vec<Violation> {
    let mut board = checked.board.clone();
    crate::pcb::text_vars::set_project_from(&mut board, checked.path, checked.project);
    board.synchronize_properties();
    let mut examined = Examined::new(checked.path, board, checked.project.cloned());
    let rules_file = checked.path.with_extension("kicad_dru").display().to_string();
    let found = examined.run(Rules::Text(checked.rules, &rules_file), true);
    found.into_iter().filter(|violation| (excluded || !violation.excluded) && violation.severity(&examined.board.design) != Severity::Ignore).collect()
}

fn difference(code: DrcCode, count: usize, sample: &Violation) -> Added {
    let message = if sample.message.is_empty() { code.title().to_string() } else { sample.message.clone() };
    let example = format!("{message} at {} {} mm", millimetres(sample.position.x.into()), millimetres(sample.position.y.into()));
    Added { title: code.title().to_string(), count, example }
}

pub fn compare_drc(panel: &Checked, sources: &[Checked]) -> Compared {
    let mut expected: BTreeMap<DrcCode, (usize, Violation)> = BTreeMap::new();
    for source in sources {
        for violation in violations(source, true) {
            expected.entry(violation.code).or_insert_with(|| (0, violation.clone())).0 += source.copies as usize;
        }
    }
    let found = violations(panel, false);
    let mut counted: BTreeMap<DrcCode, Vec<&Violation>> = BTreeMap::new();
    for violation in &found {
        counted.entry(violation.code).or_default().push(violation);
    }
    let mut compared = Compared { panel: found.len(), ..Compared::default() };
    for (&code, list) in &counted {
        let known = expected.get(&code).map_or(0, |(count, _)| *count);
        compared.inherited += list.len().min(known);
        if list.len() > known {
            compared.added.push(difference(code, list.len() - known, list[list.len() - 1]));
        }
    }
    for (code, (known, sample)) in expected {
        let kept = counted.get(&code).map_or(0, Vec::len);
        if known > kept {
            compared.lost.push(difference(code, known - kept, &sample));
        }
    }
    compared
}
