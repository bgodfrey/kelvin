use std::cell::OnceCell;

use crate::ax::geometry::{arc_points, point_box_distance, points_box, segment_box_distance};
use crate::ax::mm;
use crate::ax::names::drawing_name;
use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::item::Drawing;
use crate::pcb::layer::EDGE_CUTS;
use crate::pcb::shape::{Shape, ShapeType};

use super::track_targets::{self, Targets};
use super::{Candidate, Cell, Filter};

const CHAINING_EPSILON_NM: i64 = 10_000;

pub(super) fn shapes(board: &Board, filter: &Filter, targets: Option<&Targets<'_>>, mut include: impl FnMut() -> bool) -> Vec<Candidate> {
    let max_error = board.design.max_error;
    let outline = OnceCell::new();
    let drawn: Vec<(Option<&str>, &Drawing)> = match &filter.reference {
        Some(glob) => board.footprints.iter().filter(|footprint| glob.matches(footprint.reference())).flat_map(|footprint| footprint.drawings.iter().map(|drawing| (Some(footprint.reference()), drawing))).collect(),
        None => board.drawings.iter().map(|drawing| (None, drawing)).collect(),
    };
    let spatial = filter.area.is_some() || targets.is_some();
    drawn
        .into_iter()
        .filter_map(|(owner, drawing)| {
            let Drawing::Shape(shape) = drawing else { return None };
            if filter.layer.is_some_and(|layer| shape.layer != layer)
                || filter.near.as_ref().is_some_and(|(target, _)| target.owns_item(shape.uuid, None, None))
            {
                return None;
            }
            let (bbox, distance) = if !spatial {
                if !include() {
                    return None;
                }
                (shape.base.bounding_box(max_error), None)
            } else {
                let bbox = shape.base.bounding_box(max_error);
                let base = &shape.base;
                let curve = match base.shape {
                    ShapeType::Arc => Some(arc_points(base.start, base.arc_mid(), base.end)),
                    ShapeType::Bezier => Some(base.bezier_points(max_error)),
                    ShapeType::Ellipse if !base.is_any_fill() => Some(base.ellipse_points(max_error)),
                    ShapeType::EllipseArc => Some(base.ellipse_points(max_error)),
                    _ => None,
                };
                let measure = |target: &Box2I| reach(shape, &bbox, curve.as_deref(), target);
                if !filter.keeps_area(measure) {
                    return None;
                }
                let bounds = curve.as_ref().map_or(bbox, |points| points_box(points));
                let extra = i64::from(base.width().max(0) / 2);
                let distance = track_targets::keep(filter, targets, &bbox, &bounds, extra, measure)?;
                if filter.near.is_none() && !include() {
                    return None;
                }
                (bbox, distance)
            };
            let (points, more) = shape_numbers(shape);
            let ends = path_ends(shape);
            let [from, to] = ends.unwrap_or_else(|| {
                let drawn = bbox.inflated_by(-(shape.base.width() / 2));
                [V2::new(drawn.left(), drawn.top()), V2::new(drawn.right(), drawn.bottom())]
            });
            let loose = if owner.is_none() && shape.layer == EDGE_CUTS {
                let outline = outline.get_or_init(|| Outline::of(board));
                ends.map_or_else(Vec::new, |ends| outline.loose(shape.uuid, ends))
            } else {
                Vec::new()
            };
            let gap = if loose.is_empty() {
                None
            } else {
                let outline = outline.get_or_init(|| Outline::of(board));
                loose.iter().filter_map(|&point| outline.gap(shape.uuid, point)).reduce(f64::min)
            };
            let round = shape.base.shape == ShapeType::Circle;
            let mut row = vec![
                ("ref", owner.map_or(Cell::Empty, |owner| Cell::Text(owner.to_owned()))),
                ("id", Cell::Text(shape.uuid.to_string())),
                ("layer", Cell::Text(shape.layer.standard_name())),
                ("shape", Cell::Text(shape_kind(shape.base.shape).to_owned())),
                ("width", Cell::Number(mm(shape.base.stroke.width.into()))),
                ("x1", Cell::Number(mm(from.x.into()))),
                ("y1", Cell::Number(mm(from.y.into()))),
                ("x2", Cell::Number(mm(to.x.into()))),
                ("y2", Cell::Number(mm(to.y.into()))),
                ("cx", if round { Cell::Number(mm(shape.base.start.x.into())) } else { Cell::Empty }),
                ("cy", if round { Cell::Number(mm(shape.base.start.y.into())) } else { Cell::Empty }),
                ("d", if round { Cell::Number(mm(i64::from(shape.base.radius()) * 2)) } else { Cell::Empty }),
                ("points", Cell::Numbers(points)),
                ("closed", Cell::Flag(shape_closed(shape))),
                ("filled", Cell::Flag(shape.base.is_any_fill())),
                ("locked", Cell::Flag(shape.locked)),
                ("name", Cell::Text(drawing_name(board, drawing))),
                ("ends", ends.map_or(Cell::Empty, |ends| Cell::Numbers(flat(&ends)))),
                ("loose", if loose.is_empty() { Cell::Empty } else { Cell::Numbers(flat(&loose)) }),
                ("gap", gap.map_or(Cell::Empty, |gap| Cell::Number(mm(gap.round() as i64)))),
            ];
            if more > 0 {
                row.push(("points_more", Cell::Count(more)));
            }
            Some(Candidate { distance, uuid: shape.uuid, part: None, net: None, row })
        })
        .collect()
}

fn reach(shape: &Shape, bbox: &Box2I, curve: Option<&[V2]>, target: &Box2I) -> i64 {
    let base = &shape.base;
    let centre = match (curve, base.shape) {
        (Some(points), kind) => trail(points, kind == ShapeType::Ellipse, target),
        (_, ShapeType::Segment) => segment_box_distance(base.start, base.end, target),
        (_, ShapeType::Rectangle) if !base.is_any_fill() => trail(&base.rect_corners(), true, target),
        (_, ShapeType::Poly) if !base.is_any_fill() => base.poly.iter().flatten().map(|chain| trail(&chain.points, chain.closed, target)).min().unwrap_or(i64::MAX),
        (_, ShapeType::Circle) if !base.is_any_fill() => ring(base.start, i64::from(base.radius()), target),
        _ => return target.distance_box(bbox),
    };
    (centre - i64::from(base.width() / 2)).max(0)
}

fn trail(points: &[V2], closed: bool, target: &Box2I) -> i64 {
    match points {
        [] => i64::MAX,
        [one] => point_box_distance(*one, target),
        _ => {
            let closing = closed.then(|| (points[points.len() - 1], points[0]));
            points.array_windows().map(|&[a, b]| (a, b)).chain(closing).map(|(a, b)| segment_box_distance(a, b, target)).min().unwrap_or(i64::MAX)
        }
    }
}

fn ring(centre: V2, radius: i64, target: &Box2I) -> i64 {
    let nearest = point_box_distance(centre, target);
    let corners = [V2::new(target.left(), target.top()), V2::new(target.right(), target.top()), V2::new(target.right(), target.bottom()), V2::new(target.left(), target.bottom())];
    let farthest = corners.iter().map(|&corner| centre.distance(corner).round() as i64).max().unwrap_or(0);
    (nearest - radius).max(radius - farthest).max(0)
}

fn path_ends(shape: &Shape) -> Option<[V2; 2]> {
    let base = &shape.base;
    match base.shape {
        ShapeType::Segment | ShapeType::Arc | ShapeType::Bezier | ShapeType::EllipseArc => Some([base.start, base.end]),
        ShapeType::Poly => base.poly.first().and_then(|chains| chains.first()).filter(|chain| !chain.closed && chain.points.len() > 1).map(|chain| [chain.points[0], chain.points[chain.points.len() - 1]]),
        ShapeType::Rectangle | ShapeType::Circle | ShapeType::Ellipse => None,
    }
}

struct Outline {
    open: Vec<(Kiid, [V2; 2])>,
}

impl Outline {
    fn of(board: &Board) -> Outline {
        let open = board
            .drawings
            .iter()
            .filter_map(|drawing| match drawing {
                Drawing::Shape(shape) if shape.layer == EDGE_CUTS => path_ends(shape).map(|ends| (shape.uuid, ends)),
                _ => None,
            })
            .collect();
        Outline { open }
    }

    fn loose(&self, uuid: Kiid, ends: [V2; 2]) -> Vec<V2> {
        let touching = |which: usize, point: V2| {
            self.open.iter().any(|&(other, others)| others.iter().enumerate().any(|(at, &end)| !(other == uuid && at == which) && (point - end).squared_euclidean_norm() <= CHAINING_EPSILON_NM * CHAINING_EPSILON_NM))
        };
        ends.iter().enumerate().filter(|&(which, &point)| !touching(which, point)).map(|(_, &point)| point).collect()
    }

    fn gap(&self, uuid: Kiid, point: V2) -> Option<f64> {
        self.open.iter().filter(|(other, _)| *other != uuid).flat_map(|(_, ends)| ends.iter()).map(|&end| point.distance(end)).reduce(f64::min)
    }
}

fn shape_kind(shape: ShapeType) -> &'static str {
    match shape {
        ShapeType::Segment => "line",
        ShapeType::Rectangle => "rect",
        ShapeType::Arc => "arc",
        ShapeType::Circle => "circle",
        ShapeType::Poly => "poly",
        ShapeType::Bezier => "bezier",
        ShapeType::Ellipse => "ellipse",
        ShapeType::EllipseArc => "ellipse_arc",
    }
}

fn shape_closed(shape: &Shape) -> bool {
    match shape.base.shape {
        ShapeType::Rectangle | ShapeType::Circle | ShapeType::Ellipse => true,
        ShapeType::Poly => shape.base.poly.first().and_then(|chains| chains.first()).is_some_and(|chain| chain.closed),
        _ => false,
    }
}

fn flat(points: &[V2]) -> Vec<f64> {
    points.iter().flat_map(|point| [mm(point.x.into()), mm(point.y.into())]).collect()
}

fn shape_numbers(shape: &Shape) -> (Vec<f64>, usize) {
    let base = &shape.base;
    let mut all = match base.shape {
        ShapeType::Poly => base.poly.first().and_then(|chains| chains.first()).map_or_else(Vec::new, |chain| flat(&chain.points)),
        ShapeType::Segment | ShapeType::Rectangle | ShapeType::Circle => flat(&[base.start, base.end]),
        ShapeType::Arc => flat(&[base.start, base.arc_mid(), base.end]),
        ShapeType::Bezier => flat(&[base.start, base.bezier_c1, base.bezier_c2, base.end]),
        ShapeType::Ellipse => flat(&[base.ellipse.center, base.end]),
        ShapeType::EllipseArc => flat(&[base.ellipse.center, base.start, base.end]),
    };
    let more = all.len().saturating_sub(200);
    all.truncate(200);
    (all, more)
}

#[cfg(test)]
mod tests {
    

    use super::*;
    
    use crate::ax::nm;
    use crate::pcb::layer::F_SILKS;
    use crate::pcb::shared::Shared;

    fn line(layer: crate::pcb::layer::PcbLayerId, from: [f64; 2], to: [f64; 2], width: f64) -> Drawing {
        let mut shape = Shape::new(ShapeType::Segment);
        shape.layer = layer;
        shape.base.start = V2::new(nm(from[0]), nm(from[1]));
        shape.base.end = V2::new(nm(to[0]), nm(to[1]));
        shape.base.stroke.width = nm(width);
        Drawing::Shape(shape)
    }

    fn board_of(drawings: Vec<Drawing>) -> Board {
        let mut board = Board::default();
        board.drawings = Shared::new(drawings);
        board
    }

    fn bare() -> Filter<'static> {
        Filter { reference: None, value: None, net: None, layer: None, area: None, near: None }
    }

    fn cell<'a>(candidate: &'a Candidate, field: &str) -> &'a Cell {
        &candidate.row.iter().find(|(name, _)| *name == field).expect("field of the row").1
    }

    fn square_with_gap(gap: f64) -> Board {
        board_of(vec![
            line(EDGE_CUTS, [0.0, 0.0], [10.0, 0.0], 0.1),
            line(EDGE_CUTS, [10.0, 0.0], [10.0, 10.0], 0.1),
            line(EDGE_CUTS, [10.0, 10.0], [0.0, 10.0], 0.1),
            line(EDGE_CUTS, [0.0, 10.0], [0.0, gap], 0.1),
        ])
    }

    #[test]
    fn an_open_outline_names_the_two_loose_ends_and_the_gap_between_them() {
        let found = shapes(&square_with_gap(0.05), &bare(), None, || true);
        assert_eq!(found.len(), 4);
        for at in [1, 2] {
            assert_eq!(*cell(&found[at], "loose"), Cell::Empty, "a corner that meets its neighbour is not loose");
            assert_eq!(*cell(&found[at], "gap"), Cell::Empty);
        }
        assert_eq!(*cell(&found[0], "loose"), Cell::Numbers(vec![0.0, 0.0]));
        assert_eq!(*cell(&found[3], "loose"), Cell::Numbers(vec![0.0, 0.05]));
        assert_eq!(*cell(&found[0], "gap"), Cell::Number(0.05));
        assert_eq!(*cell(&found[3], "gap"), Cell::Number(0.05));
        assert_eq!(*cell(&found[0], "ends"), Cell::Numbers(vec![0.0, 0.0, 10.0, 0.0]));
    }

    #[test]
    fn a_gap_within_the_chaining_tolerance_of_kicad_is_closed() {
        let found = shapes(&square_with_gap(0.01), &bare(), None, || true);
        assert!(found.iter().all(|candidate| *cell(candidate, "loose") == Cell::Empty));
    }

    fn by_box(board: &Board, area: [f64; 4]) -> usize {
        let area = Box2I::by_corners(V2::new(nm(area[0]), nm(area[1])), V2::new(nm(area[2]), nm(area[3])));
        shapes(board, &Filter { area: Some(area), ..bare() }, None, || true).len()
    }

    #[test]
    fn a_box_that_meets_only_the_bounding_box_of_a_diagonal_line_keeps_nothing() {
        let board = board_of(vec![line(F_SILKS, [0.0, 0.0], [10.0, 10.0], 0.1)]);
        assert_eq!(by_box(&board, [8.0, 0.0, 10.0, 2.0]), 0);
        assert_eq!(by_box(&board, [8.0, 8.0, 10.0, 10.0]), 1);
        assert_eq!(by_box(&board, [8.0, 7.9, 8.0, 7.9]), 0, "the point lies 0.0707 mm from the axis and the stroke reaches 0.05 mm");
        let wide = board_of(vec![line(F_SILKS, [0.0, 0.0], [10.0, 10.0], 0.2)]);
        assert_eq!(by_box(&wide, [8.0, 7.9, 8.0, 7.9]), 1, "a stroke of 0.2 mm reaches 0.1 mm");
    }

}
