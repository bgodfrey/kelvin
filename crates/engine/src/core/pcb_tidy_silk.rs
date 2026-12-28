use std::collections::HashSet;
use std::sync::Arc;

use serde_json::{Value, json};

use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::{V2, box2::Box2I};
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_outline::board_polygon_outlines;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::item_bbox::{drawing_bbox, footprint_bbox_with_pads, pad_bbox, text_bbox};
use crate::pcb::layer::{B_CU, B_FAB, B_MASK, B_SILKS, EDGE_CUTS, F_CU, F_FAB, F_MASK, F_SILKS, PcbLayerId};
use crate::pcb::pad::PadAttrib;
use crate::pcb::text::FieldId;
use crate::pcb::text_vars::field_shown_text;
use crate::pcb::track::BoardTrack;
use crate::pcb::trigo::ANGLE_90;
use crate::pcb::units::mm_to_iu;
use crate::sch::lib_symbol::str_num_cmp_ignore_case;

use super::CommandError;
use super::args::{ArgDef, ArgKind, Args};
use super::checks::{DrcInput, Examining, Narrowing, ScopedDrc};
use super::commands::{CommandDef, set_item_property};
use super::commit::Commit;

pub(super) const TIDY: CommandDef = CommandDef {
    name: "board.tidy_silkscreen",
    effects: &[],
    title: "Tidy silkscreen",
    description: "Moves the reference labels that sit on pads, on other labels, past the board edge or in a silk DRC violation to the nearest free place beside their part that adds no DRC violation. Labels that do not collide, locked labels and hidden labels are never moved.",
    args: &[
        ArgDef::new("refs", ArgKind::Texts, "Only consider these references. Omit to check all parts."),
        ArgDef::new("rotate", ArgKind::Bool, "Try a 90 degree turn only if there is no safe position at the current angle. Omit to preserve angles.").default("false"),
        ArgDef::new("clear_of_parts", ArgKind::Bool, "Also move the labels that lie under another part or stand nearer to another part than to their own, and use only places free of both.").default("false"),
        ArgDef::new("hide_crowded", ArgKind::Bool, "Hide the labels that have no free place, so that they do not take the place of others.").default("false"),
        ArgDef::new("apply", ArgKind::Bool, "Move the labels in one undo step. Leave off to preview the positions in nanometres.").default("false"),
    ],
    kicad_actions: &[],
    run: tidy,
};

const SILK_CODES: [DrcCode; 3] = [DrcCode::SilkClearance, DrcCode::SilkMaskClearance, DrcCode::SilkEdgeClearance];
const RULE_CODES: [DrcCode; 3] = [DrcCode::AllowedItems, DrcCode::TextOnEdgecuts, DrcCode::AssertionFailure];
const PHYSICAL_CODES: [DrcCode; 2] = [DrcCode::Clearance, DrcCode::HoleClearance];

#[derive(Clone, Copy)]
struct Label<'a> {
    side: PcbLayerId,
    bounds: Box2I,
    reference: &'a str,
    owner: Kiid,
}

struct Movable {
    index: usize,
    id: Kiid,
    from: V2,
    body: Option<Box2I>,
    turned: Option<Box2I>,
    kept: Option<&'static str>,
}

struct Obstacles<'a> {
    gap: i32,
    hides: bool,
    outline: Option<ShapePolySet>,
    pads: Vec<(PcbLayerId, Box2I, &'a str, &'a str)>,
    vias: Vec<(PcbLayerId, Box2I)>,
    labels: Vec<Label<'a>>,
    bodies: Vec<(PcbLayerId, Box2I, &'a str, Kiid)>,
}

struct Move<'a> {
    reference: &'a str,
    id: Kiid,
    from: V2,
    to: V2,
    turned: bool,
    why: String,
}

#[derive(Default)]
struct Plan<'a> {
    moves: Vec<Move<'a>>,
    stays: Vec<Value>,
    crowded: HashSet<Kiid>,
}

impl<'a> Obstacles<'a> {
    fn collision(&self, labels: &[Label<'a>], lifted: &HashSet<usize>, index: usize, bounds: Box2I) -> Option<String> {
        let Label { side, owner, .. } = labels[index];
        let area = bounds.inflated_by(self.gap);
        for &(layer, pad, reference, number) in &self.pads {
            if layer == side && area.intersects(&pad) {
                return Some(format!("over pad {number} of {reference}"));
            }
        }
        for label in labels.iter().enumerate().filter(|(at, _)| !lifted.contains(at)).map(|(_, label)| label) {
            if label.owner != owner && label.side == side && area.intersects(&label.bounds) {
                return Some(format!("over the label of {}", label.reference));
            }
        }
        let own = self.bodies.iter().find(|body| body.3 == owner).map(|body| between(bounds, body.1));
        for &(layer, body, reference, part) in &self.bodies {
            if layer == side && part != owner && own.is_some_and(|own| between(bounds, body) < own.max(1)) {
                return Some(format!("beside or under {reference}"));
            }
        }
        self.outline.as_ref().filter(|outline| !inside(outline, area)).map(|_| "past the board edge".to_owned())
    }

    fn plan(&self, movable: &[Movable], rejected: &HashSet<(Kiid, V2, bool)>, flagged: &HashSet<Kiid>) -> Plan<'a> {
        let mut labels = self.labels.clone();
        let mut plan = Plan::default();
        let why_of = |labels: &[Label<'a>], lifted: &HashSet<usize>, label: &Movable| {
            self.collision(labels, lifted, label.index, labels[label.index].bounds).or_else(|| flagged.contains(&label.id).then(|| "silkscreen clearance violation".to_owned()))
        };
        let mut lifted: HashSet<usize> = HashSet::new();
        if self.hides {
            lifted = movable.iter().filter(|label| label.kept.is_none() && why_of(&labels, &lifted, label).is_some()).map(|label| label.index).collect();
        }
        let place = |labels: &[Label<'a>], lifted: &HashSet<usize>, label: &Movable| {
            let side = labels[label.index].side;
            let position = |bounds: Box2I, turned| {
                candidates(label.body?, bounds, self.gap).find_map(|delta| {
                    let to = V2::new(label.from.x.checked_add(delta.x)?, label.from.y.checked_add(delta.y)?);
                    let shifted = bounds.with_offset(delta);
                    let area = shifted.inflated_by(self.gap);
                    let free = !rejected.contains(&(label.id, to, turned))
                        && self.collision(labels, lifted, label.index, shifted).is_none()
                        && !self.vias.iter().any(|&(layer, via)| layer == side && area.intersects(&via));
                    free.then_some((to, shifted, turned))
                })
            };
            position(self.labels[label.index].bounds, false).or_else(|| position(label.turned?, true))
        };
        let mut moved: Vec<&Movable> = Vec::new();
        for label in movable {
            let reference = labels[label.index].reference;
            let Some(why) = why_of(&labels, &lifted, label) else {
                lifted.remove(&label.index);
                continue;
            };
            if let Some(kept) = label.kept {
                plan.stays.push(json!({ "reference": reference, "why": kept }));
                continue;
            }
            let Some((to, shifted, turned)) = place(&labels, &lifted, label) else {
                plan.crowded.insert(label.id);
                plan.stays.push(json!({ "reference": reference, "why": "no free place" }));
                continue;
            };
            labels[label.index].bounds = shifted;
            lifted.remove(&label.index);
            plan.moves.push(Move { reference, id: label.id, from: label.from, to, turned, why });
            moved.push(label);
        }
        for _ in 0..2 {
            for (label, planned) in moved.iter().zip(&mut plan.moves) {
                if let Some((to, shifted, turned)) = place(&labels, &lifted, label) {
                    labels[label.index].bounds = shifted;
                    (planned.to, planned.turned) = (to, turned);
                }
            }
        }
        plan
    }
}

fn between(a: Box2I, b: Box2I) -> i64 {
    let across = i64::from(a.left().max(b.left())) - i64::from(a.right().min(b.right()));
    let along = i64::from(a.top().max(b.top())) - i64::from(a.bottom().min(b.bottom()));
    across.max(0) + along.max(0)
}

fn inside(outline: &ShapePolySet, area: Box2I) -> bool {
    if !outline.contains(area.origin(), -1, 0, false) {
        return false;
    }
    let mut segments = outline.citerate_segments_with_holes();
    while segments.valid() {
        let segment = segments.get(outline);
        if area.intersects_segment(segment.a, segment.b) {
            return false;
        }
        segments.advance(outline);
    }
    true
}

fn solid(board: &Board, footprint: &Footprint, pads: &[Box2I]) -> Option<Box2I> {
    let drawn = footprint.drawings.iter().filter(|drawing| !matches!(drawing, Drawing::Text(_)) && [F_SILKS, B_SILKS, F_FAB, B_FAB].contains(&drawing.layer())).filter_map(|drawing| drawing_bbox(board, Some(footprint), drawing));
    pads.iter().copied().chain(drawn).reduce(|mut held, next| {
        held.merge(&next);
        held
    })
}

struct Finding {
    code: DrcCode,
    items: Vec<Kiid>,
    excluded: bool,
}

impl Finding {
    fn adds_to(&self, id: Kiid, before: &[Finding]) -> bool {
        self.items.contains(&id) && (SILK_CODES.contains(&self.code) || !before.iter().any(|old| old.code == self.code && old.items == self.items))
    }
}

struct Judge {
    drc: ScopedDrc,
    board: Board,
    ignored: Vec<DrcCode>,
}

impl Judge {
    fn new(commit: &Commit, board: Arc<Board>) -> Result<Judge, CommandError> {
        let mut input = DrcInput::of(commit.design(), commit.project(), board)?;
        input.never_ignore(&SILK_CODES);
        let physical = input.rules_text().is_some_and(|rules| rules.contains("physical_"));
        let ignored = DrcCode::all().iter().copied().filter(|code| !(SILK_CODES.contains(code) || RULE_CODES.contains(code) || physical && PHYSICAL_CODES.contains(code))).collect();
        let (drc, board) = input.scoped();
        Ok(Judge { drc, board, ignored })
    }

    fn findings(&self, moves: &[Move], hidden: &HashSet<Kiid>) -> Option<Vec<Finding>> {
        let mut board = self.board.clone();
        for footprint in &mut board.footprints {
            for field in footprint.fields.iter_mut().filter(|field| hidden.contains(&field.text.uuid)) {
                field.text.base.visible = false;
            }
            for moved in moves {
                if !footprint.fields.iter().any(|field| field.text.uuid == moved.id) {
                    continue;
                }
                for field in footprint.fields.iter_mut().filter(|field| field.text.uuid == moved.id) {
                    if moved.turned {
                        super::pcb_transform::rotate_text(&mut field.text, moved.from, ANGLE_90);
                    }
                    field.text.base.pos = moved.to;
                    field.text.base.render_cache = None;
                }
            }
        }
        let ran = self.drc.run(board, true, &self.ignored, None, None, None, |_, _| Narrowing::default(), |_, _| Examining::default(), |_, _, violations| {
            violations.iter().map(|violation| Finding { code: violation.code, items: violation.items.clone(), excluded: violation.excluded }).collect::<Vec<_>>()
        });
        ran.refused.is_none().then_some(ran.result)
    }
}

fn candidates(body: Box2I, label: Box2I, gap: i32) -> impl Iterator<Item = V2> {
    let clearance = i64::from(gap) + i64::from(mm_to_iu(0.1));
    let x = i64::from(body.center().x) - i64::from(label.center().x);
    let y = i64::from(body.center().y) - i64::from(label.center().y);
    let left = i64::from(body.left()) - clearance - i64::from(label.right());
    let right = i64::from(body.right()) + clearance - i64::from(label.left());
    let above = i64::from(body.top()) - clearance - i64::from(label.bottom());
    let below = i64::from(body.bottom()) + clearance - i64::from(label.top());
    let reserve = i64::from(mm_to_iu(0.5));
    let mut shifts = [
        (x, above), (x, below), (left, y), (right, y), (left, above), (right, above), (left, below), (right, below),
        (x, above - reserve), (x, below + reserve), (left - reserve, y), (right + reserve, y),
    ];
    shifts.sort_by_key(|&(dx, dy)| i128::from(dx).pow(2) + i128::from(dy).pow(2));
    let apart = [2, 3, 4].into_iter().flat_map(move |row| {
        let extra = reserve * row;
        [(x, above - extra), (x, below + extra), (left - extra, y), (right + extra, y)]
    });
    let mut along = Vec::new();
    for step in [1, -1, 2, -2, 3, -3, 4, -4] {
        let offset = step * reserve;
        along.extend([(x + offset, above), (x + offset, below), (left, y + offset), (right, y + offset)]);
    }
    along.sort_by_key(|&(dx, dy)| i128::from(dx).pow(2) + i128::from(dy).pow(2));
    let outer = [1, 2, 3].into_iter().flat_map(move |row| {
        let extra = reserve * row;
        [0, 1, -1, 2, -2, 3, -3, 4, -4].into_iter().flat_map(move |step| {
            let offset = step * reserve;
            [(x + offset, above - extra), (x + offset, below + extra), (left - extra, y + offset), (right + extra, y + offset)]
        })
    });
    shifts.into_iter().chain(apart).chain(along).chain(outer).filter_map(move |(dx, dy)| {
        for (edge, delta) in [(label.left(), dx), (label.right(), dx), (label.top(), dy), (label.bottom(), dy)] {
            i32::try_from(i64::from(edge) + delta).ok()?;
        }
        Some(V2::new(i32::try_from(dx).ok()?, i32::try_from(dy).ok()?))
    })
}

fn tidy(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let (_, shared) = commit.design().board.as_ref().ok_or_else(|| CommandError::Refused("No board is open.".into()))?;
    let shared = shared.clone();
    let board = &*shared;
    let refs = args.opt_texts("refs");
    let settings = BoardDesignSettings::load(commit.project().map(|project| &project.file), board);
    let (closed, outline) = board_polygon_outlines(board, false);
    let edged = board.drawings.iter().chain(board.footprints.iter().flat_map(|fp| &fp.drawings)).any(|drawing| drawing.layer() == EDGE_CUTS);
    let outline = (closed && outline.outline_count() > 0).then_some(outline);
    let open_edge = edged && outline.is_none();
    let mut obstacles = Obstacles {
        hides: args.bool("hide_crowded"),
        gap: settings.silk_clearance.max(mm_to_iu(0.15)),
        outline,
        pads: Vec::new(),
        vias: Vec::new(),
        labels: Vec::new(),
        bodies: Vec::new(),
    };
    for track in board.tracks.iter() {
        let BoardTrack::Via(via) = track else { continue };
        for (side, copper) in [(F_SILKS, F_CU), (B_SILKS, B_CU)] {
            if via.is_on_layer(copper, board) {
                obstacles.vias.push((side, via.bounding_box()));
            }
        }
    }
    let mut parts: Vec<_> = board.footprints.iter().collect();
    parts.sort_by(|a, b| str_num_cmp_ignore_case(a.reference(), b.reference()));
    let mut movable = Vec::new();
    for fp in parts {
        let reference = fp.reference();
        let mut pads = Vec::with_capacity(fp.pads.len());
        for pad in &fp.pads {
            let bounds = pad_bbox(pad, settings.max_error);
            pads.push(bounds);
            let layers = pad.padstack.layer_set;
            for (side, copper, mask) in [(F_SILKS, F_CU, F_MASK), (B_SILKS, B_CU, B_MASK)] {
                if matches!(pad.attribute, PadAttrib::Pth | PadAttrib::Npth) || layers.contains(copper) || layers.contains(mask) {
                    obstacles.pads.push((side, bounds, reference, &pad.number));
                }
            }
        }
        let whole = footprint_bbox_with_pads(board, fp, false, &pads);
        let body = if args.bool("clear_of_parts") { solid(board, fp, &pads).or(whole) } else { whole };
        if args.bool("clear_of_parts") && let Some(body) = body {
            obstacles.bodies.push((if fp.layer == B_CU { B_SILKS } else { F_SILKS }, body, reference, fp.uuid));
        }
        for field in &fp.fields {
            let text = &field.text;
            if !text.base.visible || !matches!(text.layer, F_SILKS | B_SILKS) || field_shown_text(board, fp, field, 0).is_empty() {
                continue;
            }
            let index = obstacles.labels.len();
            obstacles.labels.push(Label { side: text.layer, bounds: text_bbox(board, Some(fp), text), reference, owner: fp.uuid });
            if field.id == FieldId::Reference && refs.is_none_or(|list| list.iter().any(|r| r == reference)) {
                let kept = if text.locked {
                    Some("locked")
                } else {
                    open_edge.then_some("the board outline is not closed")
                };
                let turned = (args.bool("rotate") && kept.is_none()).then(|| {
                    let mut rotated = text.clone();
                    super::pcb_transform::rotate_text(&mut rotated, text.base.pos, ANGLE_90);
                    text_bbox(board, Some(fp), &rotated)
                });
                movable.push(Movable { index, id: text.uuid, from: text.base.pos, body, turned, kept });
            }
        }
    }
    let mut flagged = HashSet::new();
    let mut plan = Plan::default();
    if !movable.is_empty() {
        let judge = Judge::new(commit, shared.clone())?;
        match judge.findings(&[], &HashSet::new()) {
            None => {
                for label in &mut movable {
                    label.kept = label.kept.or(Some("the custom design rules do not compile"));
                }
                plan = obstacles.plan(&movable, &HashSet::new(), &flagged);
            }
            Some(before) => {
                flagged.extend(before.iter().filter(|finding| SILK_CODES.contains(&finding.code)).flat_map(|finding| finding.items.iter().copied()));
                for label in &mut movable {
                    if before.iter().any(|finding| finding.excluded && finding.items.contains(&label.id)) {
                        label.kept = label.kept.or(Some("its DRC violation is excluded"));
                    }
                }
                let none = HashSet::new();
                let checked = |order: &[Movable]| -> Result<_, CommandError> {
                    let mut rejected = HashSet::new();
                    loop {
                        let candidate = obstacles.plan(order, &rejected, &flagged);
                        if candidate.moves.is_empty() {
                            return Ok(candidate);
                        }
                        let after = judge.findings(&candidate.moves, if obstacles.hides { &candidate.crowded } else { &none }).ok_or_else(|| CommandError::Refused("The design rules stopped compiling during the check.".into()))?;
                        let prior = rejected.len();
                        for moved in &candidate.moves {
                            if after.iter().any(|finding| finding.adds_to(moved.id, &before)) {
                                rejected.insert((moved.id, moved.to, moved.turned));
                            }
                        }
                        if rejected.len() == prior {
                            return Ok(candidate);
                        }
                    }
                };
                plan = checked(&movable)?;
                if !plan.crowded.is_empty() && !plan.moves.is_empty() {
                    let tight: Vec<_> = movable.iter().filter(|label| plan.crowded.contains(&label.id)).filter_map(|label| label.body).collect();
                    movable.sort_by_key(|label| {
                        let initial = obstacles.labels[label.index].bounds.inflated_by(obstacles.gap);
                        !plan.crowded.contains(&label.id) && !tight.iter().any(|body| body.intersects(&initial))
                    });
                    let other = checked(&movable)?;
                    if other.crowded.len() < plan.crowded.len() && other.crowded.is_subset(&plan.crowded) {
                        plan = other;
                    }
                }
            }
        }
    }
    if args.bool("apply") {
        for moved in &plan.moves {
            if moved.turned {
                let (_, children) = super::pcb_footprint_children::split(commit, &[moved.id], false)?;
                let [field] = children.as_slice() else { return Err(CommandError::Refused(format!("{} has no reference field to turn.", moved.reference))) };
                super::pcb_footprint_children::rotate(commit, *field, moved.from, ANGLE_90)?;
            }
            set_item_property(commit, moved.id, None, "Position X", &json!(moved.to.x))?;
            set_item_property(commit, moved.id, None, "Position Y", &json!(moved.to.y))?;
        }
    }
    if args.bool("apply") && obstacles.hides {
        for id in &plan.crowded {
            set_item_property(commit, *id, None, "Visible", &json!(false))?;
        }
    }
    let moves: Vec<Value> = plan.moves.iter().map(|moved| {
        let mut row = json!({ "reference": moved.reference, "from": [moved.from.x, moved.from.y], "to": [moved.to.x, moved.to.y], "why": moved.why });
        if moved.turned {
            row["turn_degrees"] = json!(90);
        }
        row
    }).collect();
    commit.output(json!({ "moves": moves, "stays": plan.stays }));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Engine;
    use crate::core::pcb_tests::{board, board_with_project, call};
    use crate::pcb::{write_board, write_footprint};
    use serde_json::Value;

    fn part(n: u32, x: i32, y: &str, flags: &str) -> String {
        format!(r#"(footprint "Resistor" (layer "F.Cu") (uuid "bbbbbbbb-0000-4000-8000-{n:011}0") (at {x} 10)
            (property "Reference" "R{n}" (at -1 {y} 0) (layer "F.SilkS") {flags}
                (uuid "bbbbbbbb-0000-4000-8000-{n:011}1") (effects (font (size 1 1) (thickness 0.15))))
            (pad "1" smd rect (at -1 0) (size 1.8 1) (layers "F.Cu" "F.Mask") (uuid "bbbbbbbb-0000-4000-8000-{n:011}2"))
            (pad "2" smd rect (at 1 0) (size 1.8 1) (layers "F.Cu" "F.Mask") (uuid "bbbbbbbb-0000-4000-8000-{n:011}3")))"#)
    }

    fn run(engine: &mut Engine, args: Value) -> Value {
        engine.apply_batch(&[call("board.tidy_silkscreen", args)]).unwrap().output.remove(0)
    }

    #[test]
    fn a_label_that_does_not_collide_never_moves() {
        let mut engine = board("silk-clean", &[
            part(1, 10, "0", ""),
            part(2, 20, "-4", ""),
            part(3, 30, "0", "").replace("F.Cu", "B.Cu").replace("F.Mask", "B.Mask"),
        ].join("\n"));
        let unchanged = |engine: &Engine| engine.design().pcb().footprints.iter().filter(|fp| fp.reference() != "R1")
            .map(|fp| write_footprint(fp)).collect::<Vec<_>>();
        let before = unchanged(&engine);
        assert_eq!(before.len(), 2);
        let result = run(&mut engine, json!({"apply": true}));
        assert_eq!(result["moves"].as_array().unwrap().len(), 1);
        assert_eq!(result["moves"][0]["reference"], "R1");
        assert_eq!(unchanged(&engine), before);
    }

    #[test]
    fn a_locked_label_stays() {
        let mut engine = board("silk-locked", &[part(1, 10, "0", "(locked yes)"), part(2, 20, "0", "(hide yes)")].join("\n"));
        let before = write_board(engine.design().pcb());
        assert_eq!(run(&mut engine, json!({"apply": true})), json!({"moves": [], "stays": [{"reference": "R1", "why": "locked"}]}));
        assert_eq!(write_board(engine.design().pcb()), before);
    }

    const LINE: &str = r#"(gr_line (start 8 8.7) (end 12 8.7) (stroke (width 0.15) (type default)) (layer "F.SilkS") (uuid "dddddddd-0000-4000-8000-000000000091"))"#;
    const VIA: &str = r#"(via (at 10 8.7) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (uuid "dddddddd-0000-4000-8000-000000000092"))"#;
    const OPENING: &str = r#"(gr_rect (start 9 8.2) (end 11 9.2) (stroke (width 0) (type default)) (fill yes) (layer "F.Mask") (uuid "dddddddd-0000-4000-8000-000000000093"))"#;

    fn first_place(name: &str, text: &str) -> Value {
        run(&mut board(name, text), json!({}))["moves"][0]["to"].clone()
    }

    fn label_box(engine: &Engine) -> Box2I {
        let board = engine.design().pcb();
        let fp = board.footprints.iter().find(|fp| fp.reference() == "R1").unwrap();
        text_bbox(board, Some(fp), &fp.field(FieldId::Reference).text)
    }

    fn area(left: i32, top: i32, right: i32, bottom: i32) -> Box2I {
        Box2I::by_corners(V2::new(left, top), V2::new(right, bottom))
    }

    #[test]
    fn a_label_never_lands_on_a_via_a_silk_line_or_a_mask_opening() {
        let open = first_place("silk-open", &part(1, 10, "-0.25", ""));
        for (name, obstacle, covered) in [
            ("silk-via", VIA, area(9_700_000, 8_400_000, 10_300_000, 9_000_000)),
            ("silk-line", LINE, area(8_000_000, 8_625_000, 12_000_000, 8_775_000)),
            ("silk-mask", OPENING, area(9_000_000, 8_200_000, 11_000_000, 9_200_000)),
        ] {
            let mut engine = board(name, &[part(1, 10, "-0.25", ""), obstacle.into()].join("\n"));
            let preview = run(&mut engine, json!({}));
            assert_eq!(preview["moves"].as_array().unwrap().len(), 1, "{name}: {preview}");
            assert_ne!(preview["moves"][0]["to"], open, "{name}");
            assert_eq!(run(&mut engine, json!({"apply": true})), preview, "{name}");
            assert!(!label_box(&engine).intersects(&covered), "{name}");
        }
    }

    #[test]
    fn a_label_stays_inside_a_notch_and_clear_of_a_cutout() {
        let notched = r#"(gr_poly (pts (xy 0 0) (xy 8.5 0) (xy 8.5 9.4) (xy 11.5 9.4) (xy 11.5 0) (xy 30 0) (xy 30 20) (xy 0 20)) (stroke (width 0.1) (type default)) (fill no) (layer "Edge.Cuts") (uuid "dddddddd-0000-4000-8000-000000000094"))"#;
        let outer = r#"(gr_rect (start 0 0) (end 30 20) (stroke (width 0.1) (type default)) (fill no) (layer "Edge.Cuts") (uuid "dddddddd-0000-4000-8000-000000000095"))"#;
        let cutout = r#"(gr_rect (start 8.5 7) (end 11.5 9.4) (stroke (width 0.1) (type default)) (fill no) (layer "Edge.Cuts") (uuid "dddddddd-0000-4000-8000-000000000096"))"#;
        for (name, edges, void) in [
            ("silk-notch", notched.to_string(), area(8_500_000, 0, 11_500_000, 9_400_000)),
            ("silk-cutout", [outer, cutout].join("\n"), area(8_500_000, 7_000_000, 11_500_000, 9_400_000)),
        ] {
            let mut engine = board(name, &[part(1, 10, "-0.25", ""), edges].join("\n"));
            let result = run(&mut engine, json!({"apply": true}));
            assert_eq!(result["moves"].as_array().unwrap().len(), 1, "{name}: {result}");
            assert!(!label_box(&engine).intersects(&void), "{name}: {result}");
        }
    }

    #[test]
    fn a_mirrored_back_label_avoids_only_back_side_silk() {
        let back = part(1, 10, "-0.25", "")
            .replace("F.Cu", "B.Cu")
            .replace("F.Mask", "B.Mask")
            .replace("F.SilkS", "B.SilkS")
            .replace("(thickness 0.15)))", "(thickness 0.15)) (justify mirror))");
        let open = first_place("silk-back", &back);
        assert!(open.is_array());
        assert_eq!(first_place("silk-back-front-line", &[back.clone(), LINE.into()].join("\n")), open);
        let behind = LINE.replace("F.SilkS", "B.SilkS");
        assert_ne!(first_place("silk-back-line", &[back, behind].join("\n")), open);
    }

    #[test]
    fn an_excluded_silk_violation_keeps_its_label() {
        let mut engine = board_with_project("silk-excluded", &part(1, 10, "-0.25", ""));
        let label = engine.design().pcb().footprints[0].field(FieldId::Reference).text.uuid.to_string();
        let markers = engine.query("drc.markers", &json!({})).unwrap();
        let key = markers["pages"].as_array().unwrap().iter().flat_map(|page| page["markers"].as_array().unwrap())
            .filter_map(|marker| marker["key"].as_str())
            .find(|key| key.starts_with("silk_") && key.contains(&label))
            .unwrap_or_else(|| panic!("no silk marker on the label: {markers}"))
            .to_string();
        engine.apply_batch(&[call("drc.exclude", json!({ "marker": key }))]).unwrap();
        let before = write_board(engine.design().pcb());
        assert_eq!(run(&mut engine, json!({"apply": true})), json!({"moves": [], "stays": [{"reference": "R1", "why": "its DRC violation is excluded"}]}));
        assert_eq!(write_board(engine.design().pcb()), before);
    }

    fn ruled(name: &str, rules: &str) -> Engine {
        let dir = crate::test_ref::scratch(&format!("pcb-{name}"));
        let file = dir.join("b.kicad_pcb");
        std::fs::write(&file, write_board(&crate::pcb::board::Board::default())).unwrap();
        std::fs::write(dir.join("b.kicad_dru"), rules).unwrap();
        let mut engine = Engine::open(&file).unwrap();
        engine.apply_batch(&[call("item.add", json!({ "document": "b.kicad_pcb", "text": part(1, 10, "-0.25", "") }))]).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        engine
    }

    #[test]
    fn a_place_that_breaks_a_custom_rule_or_cannot_be_checked_is_not_taken() {
        let open = run(&mut ruled("silk-no-rule", "(version 1)\n"), json!({}))["moves"][0]["to"].clone();
        let wide = run(&mut ruled("silk-wide-rule", "(version 1)\n(rule wide (constraint silk_clearance (min 0.7mm)))\n"), json!({"apply": true}));
        assert_eq!(wide["moves"].as_array().unwrap().len(), 1, "{wide}");
        assert_ne!(wide["moves"][0]["to"], open, "{wide}");
        let mut engine = ruled("silk-broken-rule", "(version 1)\n(rule broken (constraint silk_clearance (min");
        let before = write_board(engine.design().pcb());
        assert_eq!(run(&mut engine, json!({"apply": true})), json!({"moves": [], "stays": [{"reference": "R1", "why": "the custom design rules do not compile"}]}));
        assert_eq!(write_board(engine.design().pcb()), before);
    }

    #[test]
    fn the_nearest_free_place_is_taken() {
        let mut engine = board_with_project("silk-nearest", &part(1, 10, "-0.25", ""));
        engine.apply_batch(&[call("constraints.set", json!({"min_silk_clearance": 300_000}))]).unwrap();
        let board = engine.design().pcb();
        let fp = &board.footprints[0];
        let text = &fp.field(FieldId::Reference).text;
        let bounds = text_bbox(board, Some(fp), text);
        let clearance = 300_000 + 100_000;
        let x = 9_000_000 + (10_000_000 - bounds.center().x);
        let y = 9_750_000 + (9_500_000 - clearance - bounds.bottom());
        let result = run(&mut engine, json!({"apply": true}));
        assert_eq!(result["moves"], json!([{"reference":"R1", "from":[9_000_000,9_750_000], "to":[x,y], "why":"over pad 1 of R1"}]));
        assert_eq!(engine.design().pcb().footprints[0].field(FieldId::Reference).text.base.pos, V2::new(x, y));
    }

    #[test]
    fn a_second_label_does_not_land_on_the_first() {
        let mut engine = board("silk-order", &[part(10, 10, "-0.25", ""), part(2, 10, "-0.25", "")].join("\n"));
        let before = write_board(engine.design().pcb());
        let result = run(&mut engine, json!({"apply": true}));
        assert_eq!(result["moves"][0]["reference"], "R2");
        assert_eq!(result["moves"][1]["reference"], "R10");
        let board = engine.design().pcb();
        let label = |i: usize| {
            let fp = &board.footprints[i];
            text_bbox(board, Some(fp), &fp.field(FieldId::Reference).text)
        };
        assert!(!label(0).inflated_by(150_000).intersects(&label(1)));
        engine.undo().unwrap();
        assert_eq!(write_board(engine.design().pcb()), before);
    }

    #[test]
    fn no_free_place_leaves_the_label() {
        let wall = part(2, 10, "-15", "").replace("(size 1.8 1)", "(size 20 20)");
        let mut engine = board("silk-boxed", &[part(1, 10, "0", ""), wall].join("\n"));
        let before = write_board(engine.design().pcb());
        let result = run(&mut engine, json!({"refs": ["R1"], "apply": true}));
        assert_eq!(result, json!({"moves": [], "stays": [{"reference": "R1", "why": "no free place"}]}));
        assert_eq!(write_board(engine.design().pcb()), before);
    }

    #[test]
    fn the_only_slot_between_two_parts_goes_to_the_one_without_an_alternative() {
        let first = part(1, 9, "0", "").replace("(at -1 0 0)", "(at 1 0 0)");
        let edge = r#"(gr_rect (start 4 8.5) (end 18.25 11.5) (stroke (width 0.1) (type default)) (fill no) (layer "Edge.Cuts") (uuid "dddddddd-0000-4000-8000-000000000089"))"#;
        let mut engine = board("silk-contested", &[first, part(2, 16, "0", ""), edge.into()].join("\n"));
        let before = write_board(engine.design().pcb());
        let preview = run(&mut engine, json!({}));
        assert_eq!(preview["stays"], json!([]), "{preview}");
        assert_eq!(preview, run(&mut engine, json!({"apply":true})));
        let board = engine.design().pcb();
        for part in board.footprints.iter() {
            let label = text_bbox(board, Some(part), &part.field(FieldId::Reference).text);
            let (left, right) = if part.reference() == "R1" { (4_000_000, 7_100_000) } else { (10_900_000, 14_100_000) };
            assert!(label.left() > left && label.right() < right, "{preview}");
        }
        assert_eq!(run(&mut engine, json!({})), json!({"moves":[],"stays":[]}));
        engine.undo().unwrap();
        assert_eq!(before, write_board(engine.design().pcb()));
    }

}
