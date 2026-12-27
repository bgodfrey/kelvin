use std::collections::HashSet;

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::pcb::board::Board;
use crate::pcb::dimension_geom::dimension_to_polygon;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::item_bbox::{drawing_bbox, text_bbox};
use crate::pcb::layer::{B_CU, B_MASK, F_CU, F_MASK, PcbLayerId};

use super::model::{Block, Edge, Rect};
use super::mm;

const ROW: i32 = 500_000;
const ROOM: i32 = 200_000;

fn sides_of(on: impl Fn(PcbLayerId) -> bool) -> [bool; 2] {
    [on(F_CU) || on(F_MASK), on(B_CU) || on(B_MASK)]
}

fn boxed(bbox: Box2I) -> Rect {
    Rect { x1: mm(bbox.left()), y1: mm(bbox.top()), x2: mm(bbox.right()), y2: mm(bbox.bottom()) }
}

fn cover(set: &ShapePolySet) -> Vec<Rect> {
    let rings: Vec<&[V2]> = set.cpolygons().iter().flatten().map(|chain| chain.cpoints()).collect();
    let edges = || rings.iter().flat_map(|ring| ring.iter().zip(ring.iter().cycle().skip(1)));
    let (top, bottom) = edges().fold((i32::MAX, i32::MIN), |(top, bottom), (a, _)| (top.min(a.y), bottom.max(a.y)));
    let mut rects = Vec::new();
    let mut low = top;
    while low < bottom {
        let high = low.saturating_add(ROW).min(bottom);
        let middle = f64::from(low) / 2.0 + f64::from(high) / 2.0;
        let mut spans: Vec<(f64, f64)> = Vec::new();
        let mut through: Vec<f64> = Vec::new();
        for (a, b) in edges() {
            let ((ax, ay), (bx, by)) = ((f64::from(a.x), f64::from(a.y)), (f64::from(b.x), f64::from(b.y)));
            if ay.max(by) < f64::from(low) || ay.min(by) > f64::from(high) {
                continue;
            }
            let at = |y: f64| if ay == by { ax } else { ax + (bx - ax) * ((y - ay) / (by - ay)).clamp(0.0, 1.0) };
            let (one, two) = if ay == by { (ax, bx) } else { (at(f64::from(low)), at(f64::from(high))) };
            spans.push((one.min(two), one.max(two)));
            if (ay > middle) != (by > middle) {
                through.push(at(middle));
            }
        }
        through.sort_by(f64::total_cmp);
        spans.extend(through.chunks_exact(2).map(|pair| (pair[0], pair[1])));
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut merged: Vec<(f64, f64)> = Vec::new();
        for (from, to) in spans {
            match merged.last_mut() {
                Some(last) if from <= last.1 => last.1 = last.1.max(to),
                _ => merged.push((from, to)),
            }
        }
        rects.extend(merged.into_iter().map(|(from, to)| Rect { x1: from / 1e6, y1: mm(low), x2: to / 1e6, y2: mm(high) }));
        low = high;
    }
    rects
}

fn rects_of(board: &Board, footprint: Option<&Footprint>, drawing: &Drawing) -> Vec<Rect> {
    let error = board.design.max_error;
    let mut set = ShapePolySet::default();
    match drawing {
        Drawing::Shape(shape) => shape.base.transform_shape_to_polygon(&mut set, ROOM, error, ErrorLoc::Outside, false),
        Drawing::Dimension(dimension) => dimension_to_polygon(board, footprint, dimension, &mut set, ROOM, error, ErrorLoc::Outside),
        Drawing::ReferenceImage(_) => return Vec::new(),
        _ => return drawing_bbox(board, footprint, drawing).map(|bbox| boxed(bbox.inflated_by(ROOM))).into_iter().collect(),
    }
    cover(&set)
}

fn obstacle(rects: Vec<Rect>, sides: [bool; 2]) -> Option<Block> {
    let body = *rects.first()?;
    Some(Block { rects, body, copper: Vec::new(), printed: true, sides, edge: Edge::None, pads: Vec::new(), busy: false, movable: false, area: None, at: [0.0; 2] })
}

pub(super) fn drawn(board: &Board, chosen: &[bool], held: &[Block]) -> Vec<Block> {
    let wired: HashSet<i32> = board.footprints.iter().zip(chosen).filter(|(_, moves)| **moves).flat_map(|(footprint, _)| footprint.pads.iter().map(|pad| pad.net)).collect();
    let item = |footprint: Option<&Footprint>, drawing: &Drawing| {
        let layers = drawing.layer_set();
        let sides = sides_of(|layer| layers.contains(layer));
        let own_net = matches!(drawing, Drawing::Shape(shape) if shape.net > 0 && wired.contains(&shape.net));
        (sides != [false; 2] && !own_net).then(|| obstacle(rects_of(board, footprint, drawing), sides)).flatten()
    };
    let mut found: Vec<Block> = board.drawings.iter().filter_map(|drawing| item(None, drawing)).collect();
    for ((footprint, moves), block) in board.footprints.iter().zip(chosen).zip(held) {
        if *moves {
            continue;
        }
        let outside = |one: &Block| !one.rects.iter().all(|rect| block.rects.iter().any(|own| {
            let own = own.at(block.at);
            rect.x1 >= own.x1 && rect.y1 >= own.y1 && rect.x2 <= own.x2 && rect.y2 <= own.y2
        }));
        found.extend(footprint.drawings.iter().filter_map(|drawing| item(Some(footprint), drawing)).filter(outside));
        found.extend(footprint.fields.iter().filter(|field| field.text.base.visible).filter_map(|field| {
            let sides = sides_of(|layer| field.text.layer == layer);
            (sides != [false; 2]).then(|| obstacle(vec![boxed(text_bbox(board, Some(footprint), &field.text).inflated_by(ROOM))], sides)).flatten()
        }).filter(outside));
    }
    found
}
