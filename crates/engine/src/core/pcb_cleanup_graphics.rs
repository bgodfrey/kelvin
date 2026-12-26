// Port of KiCad 10.0.8 pcbnew/graphics_cleaner.cpp (CleanupBoard without the pad merge of the footprint editor) and pcbnew/cleanup_item.cpp (the texts) with the options of pcbnew/dialogs/dialog_cleanup_graphics.cpp.

use std::collections::{HashMap, HashSet};

use serde_json::json;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::fix_board_shape::connect_board_shapes;
use crate::pcb::item::Drawing;
use crate::pcb::layer::EDGE_CUTS;
use crate::pcb::shape::{EdaShape, FillType, Shape, ShapeType, poly_set_total_vertices};
use crate::pcb::units::mm_to_iu;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_item::BoardItem;
use super::CommandError;

const DRC_EPSILON: i32 = 500;

pub(super) const CLEANUP_GRAPHICS: CommandDef = CommandDef {
    name: "board.cleanup_graphics",
    effects: &[],
    title: "Cleanup graphics",
    description: "Cleans up the graphic shapes of the board as KiCad's Cleanup Graphics dialog does. delete_redundant removes shapes \
                  of no size and the second of two shapes that are the same; merge_rects turns four lines that form a rectangle \
                  into one rectangle; fix_board_outlines joins the end points of the shapes of the board outline that lie within \
                  the tolerance. With dry_run nothing changes and the output lists what the cleanup would do (fixing the outline \
                  is not part of a dry run, as in KiCad). The output holds the report: a row for each change with its message \
                  and the uuids of its items. Merging overlapping shapes into pads belongs to the footprint editor and is not ported.",
    args: &[
        ArgDef::new("merge_rects", ArgKind::Bool, "Merge lines into rectangles.").default("false"),
        ArgDef::new("delete_redundant", ArgKind::Bool, "Delete shapes of no size and duplicated shapes.").default("false"),
        ArgDef::new("fix_board_outlines", ArgKind::Bool, "Fix discontinuities in the board outline.").default("false"),
        ArgDef::new("tolerance", ArgKind::Integer, "The distance in nanometres within which outline end points are joined. Without it 2 mm."),
        ArgDef::new("dry_run", ArgKind::Bool, "Report the changes and make none.").default("false"),
    ],
    kicad_actions: &["pcbnew.GlobalEdit.cleanupGraphics"],
    run: cleanup_graphics,
};

struct Cleaner {
    shapes: Vec<Shape>,
    deleted: HashSet<Kiid>,
    removed: Vec<Kiid>,
    rows: Vec<serde_json::Value>,
    dry_run: bool,
}

fn equivalent(a: V2, b: V2) -> bool {
    (a.x - b.x).abs() < DRC_EPSILON && (a.y - b.y).abs() < DRC_EPSILON
}

fn is_null_shape(shape: &EdaShape, max_error: i32) -> bool {
    match shape.shape {
        ShapeType::Segment | ShapeType::Rectangle | ShapeType::Arc => equivalent(shape.start, shape.end),
        ShapeType::Circle => shape.radius() == 0,
        ShapeType::Poly => poly_set_total_vertices(&shape.poly) == 0,
        ShapeType::Bezier => match shape.bezier_points(max_error).len() {
            2 => equivalent(shape.start, shape.end),
            count => count < 2,
        },
        ShapeType::Ellipse | ShapeType::EllipseArc => shape.ellipse.major == 0 || shape.ellipse.minor == 0,
    }
}

fn are_equivalent(a: &Shape, b: &Shape) -> bool {
    let (x, y) = (&a.base, &b.base);
    if x.shape != y.shape || a.layer != b.layer || x.stroke.width != y.stroke.width {
        return false;
    }
    match x.shape {
        ShapeType::Segment | ShapeType::Rectangle | ShapeType::Circle => equivalent(x.start, y.start) && equivalent(x.end, y.end),
        ShapeType::Arc => equivalent(x.arc_center, y.arc_center) && equivalent(x.start, y.start) && equivalent(x.end, y.end),
        ShapeType::Poly => false,
        ShapeType::Bezier => equivalent(x.start, y.start) && equivalent(x.end, y.end) && equivalent(x.bezier_c1, y.bezier_c1) && equivalent(x.bezier_c2, y.bezier_c2),
        ShapeType::Ellipse | ShapeType::EllipseArc => {
            let (a, b) = (x.ellipse, y.ellipse);
            equivalent(a.center, b.center) && equivalent(x.start, y.start) && equivalent(x.end, y.end) && a.major == b.major && a.minor == b.minor && a.rotation == b.rotation
        }
    }
}

impl Cleaner {
    fn report(&mut self, message: &str, items: &[Kiid]) {
        self.rows.push(json!({ "severity": "action", "message": message, "items": items }));
    }

    fn cleanup_shapes(&mut self, max_error: i32) {
        for first in 0..self.shapes.len() {
            let id = self.shapes[first].uuid;
            if self.deleted.contains(&id) {
                continue;
            }
            if is_null_shape(&self.shapes[first].base, max_error) {
                self.report("Remove zero-size graphic", &[id]);
                self.removed.push(id);
                continue;
            }
            for second in first + 1..self.shapes.len() {
                let other = self.shapes[second].uuid;
                if self.deleted.contains(&other) || !are_equivalent(&self.shapes[first], &self.shapes[second]) {
                    continue;
                }
                self.report("Remove duplicated graphic", &[other]);
                self.deleted.insert(other);
                self.removed.push(other);
            }
        }
    }

    fn merge_rects(&mut self, max_error: i32, added: &mut Vec<Shape>) {
        struct Side {
            start: V2,
            end: V2,
            shape: usize,
        }
        let mut sides: Vec<Side> = Vec::new();
        let mut by_start: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        for (at, shape) in self.shapes.iter().enumerate() {
            let base = &shape.base;
            if is_null_shape(base, max_error) || base.shape != ShapeType::Segment || (base.start.x != base.end.x && base.start.y != base.end.y) {
                continue;
            }
            let (mut start, mut end) = (base.start, base.end);
            if start.x > end.x || start.y > end.y {
                std::mem::swap(&mut start, &mut end);
            }
            by_start.entry((start.x, start.y)).or_default().push(sides.len());
            sides.push(Side { start, end, shape: at });
        }
        for side in 0..sides.len() {
            if self.deleted.contains(&self.shapes[sides[side].shape].uuid) {
                continue;
            }
            let viable = |candidate: usize, cleaner: &Cleaner| {
                let (a, b) = (&cleaner.shapes[sides[candidate].shape], &cleaner.shapes[sides[side].shape]);
                a.layer == b.layer && a.base.stroke.width == b.base.stroke.width && !cleaner.deleted.contains(&a.uuid)
            };
            let first_viable = |at: V2, skip: &[usize], cleaner: &Cleaner| {
                by_start.get(&(at.x, at.y)).and_then(|list| list.iter().copied().find(|&candidate| !skip.contains(&candidate) && viable(candidate, cleaner)))
            };
            let (mut left, mut top) = (None, None);
            if sides[side].start.x == sides[side].end.x {
                left = Some(side);
                top = first_viable(sides[side].start, &[side], self);
            } else if sides[side].start.y == sides[side].end.y {
                top = Some(side);
                left = first_viable(sides[side].start, &[side], self);
            }
            let (Some(left), Some(top)) = (left, top) else { continue };
            let right = first_viable(sides[top].end, &[top, left], self);
            let bottom = first_viable(sides[left].end, &[top, left], self);
            let (Some(right), Some(bottom)) = (right, bottom) else { continue };
            if sides[right].end != sides[bottom].end {
                continue;
            }
            let ids: Vec<Kiid> = [left, top, right, bottom].iter().map(|&at| self.shapes[sides[at].shape].uuid).collect();
            self.deleted.extend(ids.iter().copied());
            self.report("Convert lines to rectangle", &ids);
            if !self.dry_run {
                let top_shape = &self.shapes[sides[top].shape];
                let mut rect = Shape::new(ShapeType::Rectangle);
                rect.base.fill = FillType::NoFill;
                rect.base.start = sides[top].start;
                rect.base.end = sides[bottom].end;
                rect.layer = top_shape.layer;
                rect.base.stroke = top_shape.base.stroke.clone();
                added.push(rect);
                self.removed.extend(ids);
            }
        }
    }
}

pub(super) fn tolerance_of(args: &Args) -> Result<i32, CommandError> {
    match args.opt_int("tolerance") {
        None => Ok(mm_to_iu(2.0)),
        Some(value) => i32::try_from(value).ok().filter(|value| *value >= 0).ok_or_else(|| CommandError::bad_argument("tolerance", "The tolerance is a length that is not negative.")),
    }
}

pub(super) struct Cleaned {
    pub shapes: Vec<Shape>,
    pub originals: Vec<Shape>,
    pub removed: Vec<Kiid>,
    pub added: Vec<Shape>,
    pub rows: Vec<serde_json::Value>,
}

pub(super) struct Options {
    pub merge_rects: bool,
    pub delete_redundant: bool,
    pub fix_board_outlines: bool,
    pub dry_run: bool,
}

pub(super) fn clean_shapes(shapes: Vec<Shape>, options: &Options, max_error: i32, tolerance: i32) -> Cleaned {
    let dry_run = options.dry_run;
    let originals = shapes.clone();
    let mut cleaner = Cleaner { shapes, deleted: HashSet::new(), removed: Vec::new(), rows: Vec::new(), dry_run };
    let mut added = Vec::new();
    if options.delete_redundant {
        cleaner.cleanup_shapes(max_error);
    }
    if options.fix_board_outlines && !dry_run {
        let on_outline: Vec<usize> = (0..cleaner.shapes.len()).filter(|&at| cleaner.shapes[at].layer == EDGE_CUTS).collect();
        let mut joined: Vec<EdaShape> = on_outline.iter().map(|&at| cleaner.shapes[at].base.clone()).collect();
        connect_board_shapes(&mut joined, tolerance);
        for (at, base) in on_outline.into_iter().zip(joined) {
            cleaner.shapes[at].base = base;
        }
    }
    if options.merge_rects {
        cleaner.merge_rects(max_error, &mut added);
    }
    Cleaned { shapes: cleaner.shapes, originals, removed: cleaner.removed, added, rows: cleaner.rows }
}

fn cleanup_graphics(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().loaded_board()?;
    let max_error = board.design.max_error;
    let tolerance = tolerance_of(args)?;
    let dry_run = args.bool("dry_run");
    let shapes: Vec<Shape> = board.drawings.iter().filter_map(|drawing| if let Drawing::Shape(shape) = drawing { Some(shape.clone()) } else { None }).collect();
    let options = Options { merge_rects: args.bool("merge_rects"), delete_redundant: args.bool("delete_redundant"), fix_board_outlines: args.bool("fix_board_outlines"), dry_run };
    let cleaned = clean_shapes(shapes, &options, max_error, tolerance);
    if !dry_run {
        for (shape, original) in cleaned.shapes.iter().zip(&cleaned.originals) {
            if shape.base == original.base || cleaned.removed.contains(&shape.uuid) {
                continue;
            }
            let base = shape.base.clone();
            commit.modify_changed(DocId::Board, shape.uuid, |slot| {
                if let Item::Board(BoardItem::Drawing(Drawing::Shape(target))) = slot {
                    target.base = base;
                }
            })?;
        }
        commit.remove_many(DocId::Board, &cleaned.removed)?;
        for shape in cleaned.added {
            commit.add(DocId::Board, Item::Board(BoardItem::Drawing(Drawing::Shape(shape))))?;
        }
    }
    commit.output(json!({ "report": cleaned.rows }));
    Ok(())
}
