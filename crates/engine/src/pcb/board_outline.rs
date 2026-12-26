// Port of KiCad 10.0.8 pcbnew/convert_shape_list_to_polygon.cpp (doConvertOutlineToPolygon,
// BuildBoardPolygonOutlines) and pcbnew/board.cpp (GetBoardPolygonOutlines).

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use crate::geom::eda_angle::ANGLE_360;
use crate::geom::nanoflann::KdTree2;
use crate::geom::roundrect::RoundRect;
use crate::geom::seg::Seg;
use crate::geom::shape::{ErrorLoc, ShapeRef};
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_compound::ShapeCompound;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::shape_rect::ShapeRect;
use crate::geom::vector2d::lexicographical_compare;
use crate::geom::V2;

use super::board::Board;
use super::board_bbox::board_edges_bbox;
use super::footprint::Footprint;
use super::footprint_bbox::{compute_bounding_box, BoardVisibility};
use super::item::Drawing;
use super::layer::EDGE_CUTS;
use super::shape::{EdaShape, ShapeType};
use super::units::mm_to_iu;

const DEFAULT_CHAINING_EPSILON_MM: f64 = 0.01;

fn close_enough(left: V2, right: V2, limit: i32) -> bool {
    (left - right).squared_euclidean_norm() <= i64::from(limit) * i64::from(limit)
}

fn closer_to_first(reference: V2, first: V2, second: V2) -> bool {
    (reference - first).squared_euclidean_norm() < (reference - second).squared_euclidean_norm()
}

fn free_end(first: &EdaShape, second: &EdaShape) -> V2 {
    let gap = |pt: V2| (pt - second.start).squared_euclidean_norm().min((pt - second.end).squared_euclidean_norm());
    if gap(first.start) <= gap(first.end) { first.end } else { first.start }
}

fn longer(a: V2, b: V2) -> bool {
    a.squared_euclidean_norm() > b.squared_euclidean_norm()
}

fn is_copper_outside(footprint: &Footprint, shape: &ShapePolySet, max_error: i32) -> bool {
    for pad in &footprint.pads {
        for layer in pad.padstack.unique_layers() {
            let mut poly = shape.clone_drop_triangulation();
            poly.clear_arcs();
            let mut pad_poly = ShapePolySet::new();
            pad.transform_shape_to_polygon(&mut pad_poly, layer, 0, max_error, ErrorLoc::Inside, max_error);
            poly.boolean_intersection(&pad_poly);
            if poly.outline_count() == 0 {
                return true;
            }
        }
    }
    false
}

fn process_closed_shape(shape: &EdaShape, contour: &mut ShapeLineChain, error_max: i32, max_error: i32) {
    match shape.shape {
        ShapeType::Poly => {
            for outline in shape.poly.iter().filter_map(|polygon| polygon.first()) {
                for &pt in &outline.points {
                    contour.append(pt, false);
                }
            }
            contour.set_closed(true);
        }
        ShapeType::Circle => {
            let center = shape.shape_center(max_error);
            let start = V2::new(center.x + shape.radius(), center.y);
            contour.append_arc_with_error(&ShapeArc::from_center(center, start, ANGLE_360, 0), error_max);
            contour.set_closed(true);
            contour.clear_arcs();
        }
        ShapeType::Rectangle if shape.corner_radius > 0 => {
            let rect = ShapeRect::new(shape.start.x, shape.start.y, shape.end.x - shape.start.x, shape.end.y - shape.start.y);
            let mut poly = ShapePolySet::new();
            RoundRect::new(rect, shape.corner_radius, true).transform_to_polygon(&mut poly, max_error);
            contour.append_chain(poly.coutline(0));
            contour.clear_arcs();
            contour.set_closed(true);
        }
        ShapeType::Rectangle => {
            for pt in shape.rect_corners() {
                contour.append(pt, false);
            }
            contour.set_closed(true);
        }
        ShapeType::Ellipse => {
            for pt in shape.ellipse_points(error_max) {
                contour.append(pt, false);
            }
            contour.set_closed(true);
        }
        _ => {}
    }
}

type Owners = HashMap<(V2, V2), usize>;

fn own_contour(contour: &ShapeLineChain, owner: usize, owners: &mut Owners) {
    for ii in 1..contour.point_count() {
        owners.insert((contour.cpoint(ii - 1), contour.cpoint(ii)), owner);
    }
}

fn process_shape_segment(
    shape: &EdaShape,
    contour: &mut ShapeLineChain,
    prev_pt: &mut V2,
    error_max: i32,
    chaining_epsilon: i32,
    owner: usize,
    owners: &mut Owners,
) {
    match shape.shape {
        ShapeType::Segment => {
            let next = if closer_to_first(*prev_pt, shape.start, shape.end) { shape.end } else { shape.start };
            contour.append(next, false);
            owners.insert((*prev_pt, next), owner);
            *prev_pt = next;
        }
        ShapeType::Arc => {
            let (mut pstart, pmid, mut pend) = (shape.start, shape.arc_mid(), shape.end);
            if !close_enough(*prev_pt, pstart, chaining_epsilon) && !close_enough(*prev_pt, pend, chaining_epsilon) {
                return;
            }
            if closer_to_first(*prev_pt, pend, pstart) {
                std::mem::swap(&mut pstart, &mut pend);
            }
            pstart = *prev_pt;
            let mut arc_chain = ShapeLineChain::new();
            arc_chain.append_arc_with_error(&ShapeArc::new(pstart, pmid, pend, 0), error_max);
            arc_chain.clear_arcs();
            own_contour(&arc_chain, owner, owners);
            contour.append_chain(&arc_chain);
            *prev_pt = pend;
        }
        ShapeType::EllipseArc => {
            let (mut pstart, mut pend) = (shape.start, shape.end);
            if !close_enough(*prev_pt, pstart, chaining_epsilon) && !close_enough(*prev_pt, pend, chaining_epsilon) {
                return;
            }
            let reverse = closer_to_first(*prev_pt, pend, pstart);
            if reverse {
                std::mem::swap(&mut pstart, &mut pend);
            }
            let mut points = shape.ellipse_points(error_max);
            if reverse {
                points.reverse();
            }
            for pt in points {
                if *prev_pt == pt {
                    continue;
                }
                contour.append(pt, false);
                owners.insert((*prev_pt, pt), owner);
                *prev_pt = pt;
            }
            *prev_pt = pend;
        }
        ShapeType::Bezier => {
            let (next, reverse) =
                if closer_to_first(*prev_pt, shape.start, shape.end) { (shape.end, false) } else { (shape.start, true) };
            let mut points = shape.bezier_points(error_max);
            if reverse {
                points.reverse();
            }
            for pt in points {
                if *prev_pt == pt {
                    continue;
                }
                contour.append(pt, false);
                owners.insert((*prev_pt, pt), owner);
                *prev_pt = pt;
            }
            *prev_pt = next;
        }
        _ => {}
    }
}

fn find_neighbours(
    endpoints: &[(V2, usize)],
    shape: usize,
    point: V2,
    chaining_epsilon: i32,
    is_consumed: &dyn Fn(usize) -> bool,
) -> (Option<usize>, Option<usize>) {
    let radius_sq = f64::from(chaining_epsilon) * f64::from(chaining_epsilon);
    let mut matches: Vec<(usize, f64)> = endpoints
        .iter()
        .enumerate()
        .filter_map(|(index, (pt, _))| {
            let (dx, dy) = (f64::from(pt.x) - f64::from(point.x), f64::from(pt.y) - f64::from(point.y));
            let dist = dx * dx + dy * dy;
            (dist < radius_sq).then_some((index, dist))
        })
        .collect();
    matches.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
    let (mut available, mut consumed) = (None, None);
    for (index, _) in matches {
        let candidate = endpoints[index].1;
        if candidate == shape {
            continue;
        }
        let slot = if is_consumed(candidate) { &mut consumed } else { &mut available };
        if slot.is_none() {
            *slot = Some(candidate);
        }
        if available.is_some() && consumed.is_some() {
            break;
        }
    }
    (available, consumed)
}

fn build_contour_hierarchy(contours: &[ShapeLineChain]) -> BTreeMap<usize, Vec<usize>> {
    let mut map = BTreeMap::new();
    for (ii, contour) in contours.iter().enumerate() {
        if contour.point_count() < 1 {
            continue;
        }
        let first = contour.cpoint(0);
        let parents = (0..contours.len()).filter(|&jj| jj != ii && contours[jj].point_inside(first, 0, true)).collect();
        map.insert(ii, parents);
    }
    map
}

fn find_crossing_contours(contours: &[ShapeLineChain]) -> BTreeSet<usize> {
    let mut crossing = BTreeSet::new();
    for ii in 0..contours.len() {
        for jj in ii + 1..contours.len() {
            let mut intersections = Vec::new();
            if contours[ii].intersect_chain(&contours[jj], &mut intersections, true, None) != 0 {
                crossing.insert(ii);
                crossing.insert(jj);
            }
        }
    }
    crossing
}

#[derive(Debug, Clone, PartialEq)]
pub struct OutlineError<S> {
    pub message: String,
    pub a: Option<S>,
    pub b: Option<S>,
    pub point: V2,
}

impl<S> OutlineError<S> {
    pub fn map<T>(self, f: impl Fn(S) -> T) -> OutlineError<T> {
        OutlineError { message: self.message, a: self.a.map(&f), b: self.b.map(&f), point: self.point }
    }
}

pub const SELF_INTERSECTING: &str = "(self-intersecting)";
pub const NOT_A_CLOSED_SHAPE: &str = "(not a closed shape)";
pub const MULTIPLE_OUTLINES: &str = "(multiple board outlines not supported)";

type Handler<'h> = Option<&'h mut dyn FnMut(OutlineError<usize>)>;

fn check_self_intersections(polygons: &ShapePolySet, handler: &mut Handler, owners: &Owners) -> bool {
    let mut segments = Vec::new();
    let mut it = polygons.citerate_segments_with_holes();
    while it.valid() {
        let mut segment = it.get(polygons);
        if lexicographical_compare(segment.a, segment.b) > 0 {
            std::mem::swap(&mut segment.a, &mut segment.b);
        }
        segments.push(segment);
        it.advance(polygons);
    }
    segments.sort_by(|a: &Seg, b: &Seg| {
        let order = if a.a != b.a { lexicographical_compare(a.a, b.a) } else { lexicographical_compare(a.b, b.b) };
        order.cmp(&0)
    });
    let owner = |seg: &Seg| owners.get(&(seg.a, seg.b)).copied();
    let mut self_intersecting = false;
    for i in 0..segments.len() {
        let seg1 = segments[i];
        for seg2 in &segments[i + 1..] {
            if longer(seg2.a, seg1.b) {
                break;
            }
            let point = if (seg1.a == seg2.a && seg1.b == seg2.b) || (seg1.a == seg2.b && seg1.b == seg2.a) {
                Some(seg1.a)
            } else {
                seg1.intersect(seg2, true, false)
            };
            let Some(point) = point else { continue };
            let Some(report) = handler else { return false };
            report(OutlineError { message: SELF_INTERSECTING.to_string(), a: owner(&seg1), b: owner(seg2), point });
            self_intersecting = true;
        }
    }
    !self_intersecting
}

pub fn convert_outline_to_polygon(
    shapes: &[&EdaShape],
    polygons: &mut ShapePolySet,
    error_max: i32,
    max_error: i32,
    chaining_epsilon: i32,
) -> bool {
    convert_outline_reporting(shapes, polygons, error_max, max_error, chaining_epsilon, false, None)
}

fn report_gap(
    shapes: &[&EdaShape],
    endpoints: &[(V2, usize)],
    tree: &KdTree2,
    pt: V2,
    error_max: i32,
    reported: &mut BTreeSet<(usize, usize)>,
    report: &mut dyn FnMut(OutlineError<usize>),
) {
    let nearest = tree.knn_search([f64::from(pt.x), f64::from(pt.y)], 8);
    let Some(&(first, _)) = nearest.first() else { return };
    let shape_a = endpoints[first].1;
    let shape_b = nearest.iter().map(|&(index, _)| endpoints[index].1).find(|&shape| shape != shape_a).unwrap_or(shape_a);
    if !reported.insert((shape_a.min(shape_b), shape_a.max(shape_b))) {
        return;
    }
    let effective_a = ShapeCompound::from_shapes(shapes[shape_a].make_effective_shapes(false, false, error_max));
    let effective_b = ShapeCompound::from_shapes(shapes[shape_b].make_effective_shapes(false, false, error_max));
    let (mut pt_a, mut pt_b) = (V2::ZERO, V2::ZERO);
    let point = if ShapeRef::Compound(&effective_a).nearest_points(&ShapeRef::Compound(&effective_b), &mut pt_a, &mut pt_b) {
        (pt_a + pt_b) / 2.0
    } else {
        pt
    };
    report(OutlineError { message: NOT_A_CLOSED_SHAPE.to_string(), a: Some(shape_a), b: Some(shape_b), point });
}

pub fn convert_outline_reporting(
    shapes: &[&EdaShape],
    polygons: &mut ShapePolySet,
    error_max: i32,
    max_error: i32,
    chaining_epsilon: i32,
    allow_disjoint: bool,
    mut handler: Handler,
) -> bool {
    if shapes.is_empty() {
        return true;
    }
    let endpoints: Vec<(V2, usize)> = shapes.iter().enumerate().flat_map(|(i, s)| [(s.start, i), (s.end, i)]).collect();
    let mut owners = Owners::new();
    let mut reported_gaps = BTreeSet::new();
    let mut tree = None;
    let mut consumed = vec![false; shapes.len()];
    let mut contours: Vec<ShapeLineChain> = Vec::new();
    let mut next_seed = 0;
    loop {
        while next_seed < shapes.len() && consumed[next_seed] {
            next_seed += 1;
        }
        if next_seed >= shapes.len() {
            break;
        }
        let graphic = next_seed;
        consumed[graphic] = true;
        let mut contour = ShapeLineChain::new();
        contour.set_width(shapes[graphic].width());
        if matches!(shapes[graphic].shape, ShapeType::Poly | ShapeType::Circle | ShapeType::Rectangle | ShapeType::Ellipse) {
            process_closed_shape(shapes[graphic], &mut contour, error_max, max_error);
            own_contour(&contour, graphic, &mut owners);
        } else {
            let mut chain = VecDeque::from([graphic]);
            let mut closed = false;
            let (mut front_pt, mut back_pt) = (shapes[graphic].start, shapes[graphic].end);
            for forward in [true, false] {
                if !forward && closed {
                    break;
                }
                let mut curr = if forward { *chain.back().unwrap() } else { *chain.front().unwrap() };
                let mut prev = if forward { back_pt } else { front_pt };
                loop {
                    let snapshot = consumed.clone();
                    let (available, chained) =
                        find_neighbours(&endpoints, curr, prev, chaining_epsilon, &|candidate| snapshot[candidate]);
                    if let Some(next) = available {
                        consumed[next] = true;
                        if forward {
                            chain.push_back(next);
                        } else {
                            chain.push_front(next);
                        }
                        prev = if closer_to_first(prev, shapes[next].start, shapes[next].end) { shapes[next].end } else { shapes[next].start };
                        curr = next;
                        continue;
                    }
                    let chain_pt = if forward { front_pt } else { back_pt };
                    if chain.len() > 1 && close_enough(prev, chain_pt, chaining_epsilon) {
                        closed = true;
                    } else if let (Some(chained), Some(report)) = (chained, handler.as_mut()) {
                        report(OutlineError { message: SELF_INTERSECTING.to_string(), a: Some(curr), b: Some(chained), point: prev });
                    }
                    if forward {
                        back_pt = prev;
                    } else {
                        front_pt = prev;
                    }
                    break;
                }
            }
            let first = chain[0];
            let start_pt = if chain.len() > 1 { free_end(shapes[first], shapes[chain[1]]) } else { shapes[first].start };
            contour.append(start_pt, false);
            let mut prev_pt = start_pt;
            for &shape in &chain {
                process_shape_segment(shapes[shape], &mut contour, &mut prev_pt, error_max, chaining_epsilon, shape, &mut owners);
            }
            if close_enough(contour.cpoint(0), contour.clast_point(), chaining_epsilon) {
                if contour.cpoint(0) != contour.clast_point() && contour.point_count() > 2 {
                    let last = contour.point_count() - 1;
                    let closing_owner = owners.get(&(contour.cpoint(last - 1), contour.cpoint(last))).copied();
                    if contour.is_arc_end(last as usize) {
                        let arc = contour.arc(contour.arc_index(last as usize) as usize).clone();
                        let mut arc_chain = ShapeLineChain::new();
                        arc_chain.append_arc_with_error(&ShapeArc::new(arc.p0(), arc.arc_mid(), contour.cpoint(0), 0), error_max);
                        arc_chain.clear_arcs();
                        if let Some(owner) = closing_owner {
                            own_contour(&arc_chain, owner, &mut owners);
                        }
                        contour.remove_shape(last);
                        contour.append_chain(&arc_chain);
                    } else {
                        let first_pt = contour.cpoint(0);
                        contour.set_point(-1, first_pt);
                        if let Some(owner) = closing_owner {
                            let n = contour.point_count();
                            owners.insert((contour.cpoint(n - 2), contour.clast_point()), owner);
                        }
                    }
                }
                contour.set_closed(true);
            } else if let Some(report) = handler.as_mut() {
                let tree = tree.get_or_insert_with(|| KdTree2::new(endpoints.iter().map(|(pt, _)| [f64::from(pt.x), f64::from(pt.y)]).collect()));
                let (first_pt, last_pt) = (contour.cpoint(0), contour.clast_point());
                report_gap(shapes, &endpoints, tree, first_pt, error_max, &mut reported_gaps, &mut **report);
                report_gap(shapes, &endpoints, tree, last_pt, error_max, &mut reported_gaps, &mut **report);
            }
        }
        contours.push(contour);
    }
    if contours.iter().any(|contour| !contour.is_closed()) {
        return false;
    }
    for contour in &mut contours {
        if !contour.cached_bbox().is_valid() {
            contour.generate_bbox_cache();
        }
    }
    let hierarchy = build_contour_hierarchy(&contours);
    let crossing = find_crossing_contours(&contours);
    let mut contour_to_outline = BTreeMap::new();
    let owner = |seg: Seg| owners.get(&(seg.a, seg.b)).copied();
    for (&index, parents) in &hierarchy {
        if parents.len() % 2 == 0 {
            if !parents.is_empty() && crossing.contains(&index) {
                continue;
            }
            if !allow_disjoint && polygons.outline_count() > 0 {
                if let Some(report) = handler.as_mut() {
                    let (a, b) = (owner(polygons.coutline(0).segment(0)), owner(contours[index].segment(0)));
                    if a.is_some() && b.is_some() {
                        report(OutlineError { message: MULTIPLE_OUTLINES.to_string(), a, b, point: contours[index].cpoint(0) });
                        return false;
                    }
                }
            }
            polygons.add_outline(&contours[index]);
            contour_to_outline.insert(index, polygons.outline_count() - 1);
        }
    }
    if crossing.is_empty() {
        for (&index, parents) in &hierarchy {
            if parents.len() % 2 == 1 {
                for &parent in parents {
                    if hierarchy[&parent].len() == parents.len() - 1 {
                        polygons.add_hole(&contours[index], contour_to_outline[&parent]);
                        break;
                    }
                }
            }
        }
    } else {
        let (mut cutouts, mut islands) = (ShapePolySet::new(), ShapePolySet::new());
        for (&index, parents) in &hierarchy {
            if parents.is_empty() {
                continue;
            }
            if parents.len() % 2 == 1 || crossing.contains(&index) {
                cutouts.add_outline(&contours[index]);
            } else {
                islands.add_outline(&contours[index]);
            }
        }
        if cutouts.outline_count() > 0 {
            cutouts.simplify();
            polygons.boolean_subtract(&cutouts);
        }
        if islands.outline_count() > 0 {
            islands.simplify();
            polygons.boolean_add(&islands);
        }
    }
    check_self_intersections(polygons, &mut handler, &owners)
}

fn edge_shapes(drawings: &[Drawing]) -> Vec<&EdaShape> {
    drawings
        .iter()
        .filter_map(|drawing| match drawing {
            Drawing::Shape(shape) if shape.layer == EDGE_CUTS => Some(&shape.base),
            _ => None,
        })
        .collect()
}

fn inferred_outline(board: &Board) -> ShapePolySet {
    let mut bbox = board_edges_bbox(board);
    if bbox.width() == 0 || bbox.height() == 0 {
        bbox = compute_bounding_box(board, &BoardVisibility::default(), false, true);
    }
    if bbox.width() == 0 || bbox.height() == 0 {
        bbox.inflate_by(mm_to_iu(1.0));
    }
    let mut outline = ShapePolySet::new();
    let index = outline.new_outline();
    let (origin, end) = (bbox.origin(), bbox.end());
    for corner in [origin, V2::new(origin.x, end.y), end, V2::new(end.x, origin.y)] {
        outline.append(corner, index, -1);
    }
    outline
}

pub fn build_board_polygon_outlines(board: &Board, outlines: &mut ShapePolySet, infer_outline_if_necessary: bool) -> bool {
    build_board_outlines_reporting(board, outlines, board.design.max_error, mm_to_iu(DEFAULT_CHAINING_EPSILON_MM), infer_outline_if_necessary, None)
}

pub fn build_board_outlines_reporting<'b>(
    board: &'b Board,
    outlines: &mut ShapePolySet,
    error_max: i32,
    chaining_epsilon: i32,
    infer_outline_if_necessary: bool,
    handler: Option<&mut dyn FnMut(OutlineError<&'b EdaShape>)>,
) -> bool {
    let mut fp_holes = ShapePolySet::new();
    let mut success = false;
    let mut used_by_holes: BTreeSet<*const EdaShape> = BTreeSet::new();
    for footprint in &board.footprints {
        let fp_shapes = edge_shapes(&footprint.drawings);
        if fp_shapes.is_empty() {
            continue;
        }
        let mut fp_outlines = ShapePolySet::new();
        success = convert_outline_to_polygon(&fp_shapes, &mut fp_outlines, error_max, error_max, chaining_epsilon);
        if success && (is_copper_outside(footprint, &fp_outlines, error_max) || fp_outlines.outline_count() > 1) {
            fp_holes.append_set(&fp_outlines);
            used_by_holes.extend(fp_shapes.iter().map(|shape| *shape as *const EdaShape));
        }
    }
    let mut seg_list: Vec<&EdaShape> = Vec::new();
    for footprint in &board.footprints {
        seg_list.extend(edge_shapes(&footprint.drawings).into_iter().filter(|shape| !used_by_holes.contains(&(*shape as *const EdaShape))));
    }
    seg_list.extend(edge_shapes(&board.drawings));
    if !seg_list.is_empty() {
        let list = &seg_list;
        let mut by_index = handler.map(|report| move |error: OutlineError<usize>| report(error.map(|index| list[index])));
        let handler = by_index.as_mut().map(|report| report as &mut dyn FnMut(OutlineError<usize>));
        success = convert_outline_reporting(list, outlines, error_max, error_max, chaining_epsilon, true, handler);
    }
    if (!success || outlines.outline_count() == 0) && infer_outline_if_necessary {
        *outlines = inferred_outline(board);
    }
    fp_holes.simplify();
    outlines.boolean_subtract(&fp_holes);
    success
}

pub fn update_board_outline(board: &Board) -> ShapePolySet {
    let (has_outline, mut outline) = board_polygon_outlines(board, false);
    if has_outline {
        outline.fracture(false);
    }
    outline
}

pub fn board_polygon_outlines(board: &Board, infer_outline_if_necessary: bool) -> (bool, ShapePolySet) {
    let mut outlines = ShapePolySet::new();
    let success = build_board_polygon_outlines(board, &mut outlines, infer_outline_if_necessary);
    outlines.simplify();
    (success, outlines)
}

fn build_chained_closed_contour(
    shapes: &[&EdaShape],
    endpoints: &[(V2, usize)],
    start: usize,
    remaining: &mut BTreeSet<usize>,
    error_max: i32,
    chaining_epsilon: i32,
) -> Option<(usize, ShapeLineChain)> {
    let mut chain = VecDeque::from([start]);
    let mut closed = false;
    let (mut front_pt, mut back_pt) = (shapes[start].start, shapes[start].end);
    let mut visited = BTreeSet::from([start]);
    for forward in [true, false] {
        if !forward && closed {
            break;
        }
        let mut curr = if forward { *chain.back().expect("the chain holds its start") } else { *chain.front().expect("the chain holds its start") };
        let mut prev = if forward { back_pt } else { front_pt };
        loop {
            let (available, _) = find_neighbours(endpoints, curr, prev, chaining_epsilon, &|candidate| {
                !remaining.contains(&candidate) || visited.contains(&candidate)
            });
            if let Some(next) = available {
                visited.insert(next);
                if forward {
                    chain.push_back(next);
                } else {
                    chain.push_front(next);
                }
                prev = if closer_to_first(prev, shapes[next].start, shapes[next].end) { shapes[next].end } else { shapes[next].start };
                curr = next;
                continue;
            }
            let chain_pt = if forward { front_pt } else { back_pt };
            if chain.len() > 1 && close_enough(prev, chain_pt, chaining_epsilon) {
                closed = true;
            }
            if forward {
                back_pt = prev;
            } else {
                front_pt = prev;
            }
            break;
        }
    }
    if !closed {
        return None;
    }
    let first = chain[0];
    let start_pt = if chain.len() > 1 { free_end(shapes[first], shapes[chain[1]]) } else { shapes[first].start };
    let mut contour = ShapeLineChain::new();
    contour.append(start_pt, false);
    let mut prev_pt = start_pt;
    let mut owners = Owners::new();
    for &shape in &chain {
        process_shape_segment(shapes[shape], &mut contour, &mut prev_pt, error_max, chaining_epsilon, shape, &mut owners);
    }
    if contour.point_count() < 3 {
        return None;
    }
    if contour.cpoint(0) != contour.clast_point() {
        let first_pt = contour.cpoint(0);
        contour.set_point(-1, first_pt);
    }
    contour.set_closed(true);
    for shape in &chain {
        remaining.remove(shape);
    }
    Some((first, contour))
}

pub fn test_board_outlines_graphic_items(
    shapes: &[&EdaShape],
    min_dist: i32,
    max_error: i32,
    chaining_epsilon: i32,
    report: &mut dyn FnMut(OutlineError<usize>),
) -> bool {
    let mut success = true;
    let min_dist = min_dist.max(0);
    for (index, shape) in shapes.iter().enumerate() {
        let small = match shape.shape {
            ShapeType::Rectangle => Some(("rectangle has null or very small size", (shape.end - shape.start).euclidean_norm())),
            ShapeType::Circle => Some(("circle has null or very small radius", shape.radius())),
            ShapeType::Segment => Some(("segment has null or very small length", (shape.end - shape.start).euclidean_norm())),
            ShapeType::Arc => {
                let mid = shape.arc_mid();
                Some(("arc has null or very small size", (mid - shape.start).euclidean_norm() + (shape.end - mid).euclidean_norm()))
            }
            ShapeType::Poly | ShapeType::Bezier | ShapeType::Ellipse | ShapeType::EllipseArc => None,
        };
        if let Some((what, dim)) = small.filter(|&(_, dim)| dim <= min_dist) {
            success = false;
            report(OutlineError { message: format!("({what}: {dim} nm)"), a: Some(index), b: None, point: shape.start });
        }
    }
    let mut closed: Vec<(usize, ShapeLineChain)> = Vec::new();
    let mut open = BTreeSet::new();
    for (index, shape) in shapes.iter().enumerate() {
        match shape.shape {
            ShapeType::Poly | ShapeType::Circle | ShapeType::Rectangle | ShapeType::Ellipse => {
                let mut contour = ShapeLineChain::new();
                process_closed_shape(shape, &mut contour, max_error, max_error);
                closed.push((index, contour));
            }
            _ => {
                open.insert(index);
            }
        }
    }
    let endpoints: Vec<(V2, usize)> = open.iter().flat_map(|&i| [(shapes[i].start, i), (shapes[i].end, i)]).collect();
    while let Some(&start) = open.iter().next() {
        match build_chained_closed_contour(shapes, &endpoints, start, &mut open, max_error, chaining_epsilon) {
            Some(contour) => closed.push(contour),
            None => {
                open.remove(&start);
            }
        }
    }
    for ii in 0..closed.len() {
        for jj in ii + 1..closed.len() {
            let mut intersections = Vec::new();
            if closed[ii].1.intersect_chain(&closed[jj].1, &mut intersections, true, None) == 0 {
                continue;
            }
            success = false;
            let (shape_a, shape_b) = (closed[ii].0, closed[jj].0);
            let mut point = intersections[0].p;
            let bbox_a = ShapeCompound::from_shapes(shapes[shape_a].make_effective_shapes(false, false, max_error)).bbox(0);
            let bbox_b = ShapeCompound::from_shapes(shapes[shape_b].make_effective_shapes(false, false, max_error)).bbox(0);
            let overlap = bbox_a.intersect(&bbox_b);
            if overlap.width() > 0 && overlap.height() > 0 {
                point = overlap.center();
            }
            report(OutlineError { message: SELF_INTERSECTING.to_string(), a: Some(shape_a), b: Some(shape_b), point });
        }
    }
    success
}
