// Port of KiCad 10.0.8 the HitTest methods for a point, a box and a polygon of common/eda_shape.cpp (hitTest),
// common/eda_text.cpp (TextHitTest), pcbnew/pcb_text.cpp, pcbnew/pcb_textbox.cpp, pcbnew/pcb_table.cpp,
// pcbnew/pcb_target.cpp, pcbnew/pcb_point.cpp, pcbnew/pcb_track.cpp, pcbnew/pad.cpp, pcbnew/zone.cpp and
// pcbnew/footprint.cpp. A hatched fill hits on its outline only: the hatching lines are not ported.

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::geometry_utils::{box_hit_test_poly, box_hit_test_poly_rotated, shape_hit_test};
use crate::geom::roundrect::RoundRect;
use crate::geom::seg::Seg;
use crate::geom::shape::{ErrorLoc, Shape as GeomShape, ShapeRef};
use crate::geom::shape_circle::ShapeCircle;
use crate::geom::shape_compound::ShapeCompound;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::shape_segment::ShapeSegment;
use crate::geom::shape_rect::ShapeRect;
use crate::geom::trigo::{get_rotated_around, test_segment_hit};
use crate::geom::vector2d::V2D;

use super::board::Board;
use super::dimension::Dimension;
use super::dimension_geom::{DimShape, dimension_shapes};
use super::footprint::Footprint;
use super::item::Drawing;
use super::item_bbox::{drawing_bbox, footprint_bbox, pad_bbox, point_bbox, text_bbox, text_box};
use super::item_polygons::{geom_angle, pad_effective_polygon};
use super::layer::{PcbLayerId, UNDEFINED_LAYER};
use super::pad::{Pad, PadAttrib};
use super::pad_geom::PadEffectiveShape;
use super::point::Point;
use super::polyline::LineChain;
use super::shape::{EdaShape, ShapeType};
use super::shape_geom::geom_chain;
use super::text::Text;
use super::text_polygons::{draw_rotation, knockout_text_margin};
use super::track::BoardTrack;
use super::units::mm_to_iu;
use super::zone::Zone;

#[derive(Debug, Clone, Copy)]
pub struct Area {
    pub rect: Box2I,
    pub contained: bool,
}

fn poly_set(polygons: &[Vec<LineChain>]) -> ShapePolySet {
    let mut set = ShapePolySet::new();
    for polygon in polygons {
        let Some((outline, holes)) = polygon.split_first() else { continue };
        let index = set.add_outline(&geom_chain(outline));
        for hole in holes {
            set.add_hole(&geom_chain(hole), index);
        }
    }
    set
}

fn round_rect_polygon(shape: &EdaShape, max_error: i32) -> ShapePolySet {
    let rect = ShapeRect::new(shape.start.x, shape.start.y, shape.end.x - shape.start.x, shape.end.y - shape.start.y);
    let mut poly = ShapePolySet::new();
    RoundRect::new(rect, shape.corner_radius, false).transform_to_polygon(&mut poly, max_error);
    poly
}

pub fn shape_hit_point(shape: &EdaShape, position: V2, accuracy: i32, max_error: i32) -> bool {
    if shape.has_line_endings() {
        let compound = ShapeCompound::from_shapes(shape.make_effective_shapes(false, false, max_error));
        return ShapeRef::Compound(&compound).collide_point(position, accuracy.max(0), None, None);
    }
    let mut max_dist = f64::from(accuracy);
    if shape.width() > 0 {
        max_dist += f64::from(shape.width()) / 2.0;
    }
    let max_int = max_dist as i32;
    let filled = shape.is_solid_fill();
    match shape.shape {
        ShapeType::Circle => {
            let radius = f64::from(shape.radius());
            let dist = shape.start.distance(position);
            if filled { dist <= radius + max_dist } else { (radius - dist).abs() <= max_dist }
        }
        ShapeType::Arc => {
            if shape.start.distance(position) <= max_dist || shape.end.distance(position) <= max_dist {
                return true;
            }
            let radius = f64::from(shape.radius());
            let rel = V2D::from(position) - V2D::from(shape.arc_center);
            let dist = rel.euclidean_norm();
            if filled && dist > radius + max_dist || !filled && (radius - dist).abs() > max_dist {
                return false;
            }
            let (start, end) = shape.calc_arc_angles();
            let (start, end) = (start.normalized(), end.normalized());
            let at = crate::pcb::trigo::EdaAngle::from_vector(rel.x, rel.y).normalized();
            if end > start { at >= start && at <= end } else { at >= start || at <= end }
        }
        ShapeType::Bezier => {
            let points = shape.bezier_points(max_error);
            points.windows(2).any(|pair| test_segment_hit(position, pair[0], pair[1], max_int))
        }
        ShapeType::Segment => test_segment_hit(position, shape.start, shape.end, max_int),
        ShapeType::Ellipse | ShapeType::EllipseArc => {
            let arc = shape.shape == ShapeType::EllipseArc;
            let near = max_dist * max_dist;
            if !arc && filled && shape.ellipse.squared_distance(false, position, false) <= near {
                return true;
            }
            shape.ellipse.squared_distance(arc, position, true) <= near
        }
        ShapeType::Rectangle => {
            if filled {
                let mut poly = ShapePolySet::new();
                poly.add_outline(&ShapeLineChain::from_points(&shape.rect_corners(), true));
                poly.collide_point(position, max_int, None, None)
            } else if shape.corner_radius > 0 {
                round_rect_polygon(shape, max_error).collide_edge(position, None, max_int)
            } else {
                let c = shape.rect_corners();
                (0..4).any(|i| test_segment_hit(position, c[i], c[(i + 1) % 4], max_int))
            }
        }
        ShapeType::Poly => {
            let Some(first) = shape.poly.first().and_then(|polygon| polygon.first()) else { return false };
            if !filled {
                return poly_set(&shape.poly).collide_edge(position, None, max_int);
            }
            if first.closed {
                poly_set(&shape.poly).collide_point(position, max_int, None, None)
            } else {
                let mut copy = geom_chain(first);
                copy.set_closed(true);
                copy.collide_point(position, max_int, None, None)
            }
        }
    }
}

fn outline_hits(rect: &Box2I, points: &[V2], closed: bool) -> bool {
    let count = points.len();
    (0..count).any(|ii| {
        rect.contains(points[ii])
            || (ii + 1 < count && rect.intersects_segment(points[ii], points[ii + 1]))
            || (ii + 1 == count && closed && rect.intersects_segment(points[ii], points[0]))
    })
}

pub fn shape_hit_area(shape: &EdaShape, area: Area, accuracy: i32, max_error: i32) -> bool {
    let mut arect = area.rect;
    arect.normalize();
    arect.inflate_by(accuracy);
    let bbox = shape.bounding_box(max_error);
    let half_width = shape.width() / 2;
    if area.contained && shape.shape != ShapeType::Segment {
        return arect.contains_box(&bbox);
    }
    match shape.shape {
        ShapeType::Circle => arect.intersects(&bbox) && arect.intersects_circle_edge(shape.start, shape.radius(), shape.width()),
        ShapeType::Arc => {
            if !arect.intersects(&bbox) {
                return false;
            }
            let centre = shape.arc_center;
            let edge = arect.intersects_circle_edge(centre, shape.radius(), shape.width());
            if shape.is_any_fill() {
                arect.intersects_segment(centre, shape.start) || arect.intersects_segment(centre, shape.end) || edge
            } else {
                edge
            }
        }
        ShapeType::Rectangle => {
            arect.inflate_by(half_width);
            if shape.corner_radius > 0 {
                let poly = round_rect_polygon(shape, max_error);
                let outline = poly.coutline(0);
                outline_hits(&arect, outline.cpoints(), outline.is_closed())
            } else {
                let c = shape.rect_corners();
                (0..4).any(|i| arect.intersects_segment(c[i], c[(i + 1) % 4]))
            }
        }
        ShapeType::Segment if area.contained => arect.contains(shape.start) && area.rect.contains(shape.end),
        ShapeType::Segment => {
            arect.inflate_by(half_width);
            arect.intersects_segment(shape.start, shape.end)
        }
        ShapeType::Poly => {
            if !arect.intersects(&bbox) {
                return false;
            }
            arect.inflate_by(half_width);
            shape.poly.iter().filter_map(|polygon| polygon.first()).any(|outline| outline_hits(&arect, &outline.points, outline.closed))
        }
        ShapeType::Ellipse | ShapeType::EllipseArc => {
            if !arect.intersects(&bbox) {
                return false;
            }
            arect.inflate_by(half_width);
            outline_hits(&arect, &shape.ellipse.polyline(shape.shape == ShapeType::EllipseArc, (accuracy / 2).max(1)), shape.shape == ShapeType::Ellipse)
        }
        ShapeType::Bezier => {
            if !arect.intersects(&bbox) {
                return false;
            }
            arect.inflate_by(half_width);
            let points = shape.bezier_points(max_error);
            points.windows(2).any(|pair| arect.contains(pair[0]) || arect.intersects_segment(pair[0], pair[1]))
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextHitBox {
    rect: Box2I,
    margin: i32,
    pos: V2,
    rotation: crate::geom::eda_angle::EdaAngle,
}

impl TextHitBox {
    pub fn of(board: &Board, footprint: Option<&Footprint>, text: &Text) -> TextHitBox {
        let base = &text.base;
        let margin = if text.knockout { knockout_text_margin(base.size, base.effective_pen_width()) } else { 0 };
        let angle = draw_rotation(base, footprint.is_some());
        TextHitBox { rect: text_box(board, footprint, text), margin, pos: base.pos, rotation: geom_angle(-angle) }
    }

    pub fn hit(&self, position: V2, accuracy: i32) -> bool {
        self.rect.inflated_by(accuracy + self.margin).contains(get_rotated_around(position, self.pos, self.rotation))
    }
}

pub fn text_hit_point(board: &Board, footprint: Option<&Footprint>, text: &Text, position: V2, accuracy: i32) -> bool {
    TextHitBox::of(board, footprint, text).hit(position, accuracy)
}

fn box_hit(rect: &Box2I, bbox: &Box2I, area: Area, accuracy: i32) -> bool {
    let rect = rect.inflated_by(accuracy);
    if area.contained { rect.contains_box(bbox) } else { rect.intersects(bbox) }
}

pub fn text_hit_area(board: &Board, footprint: Option<&Footprint>, text: &Text, area: Area, accuracy: i32) -> bool {
    box_hit(&area.rect, &text_bbox(board, footprint, text), area, accuracy)
}

fn dimension_hit_point(board: &Board, footprint: Option<&Footprint>, dimension: &Dimension, position: V2, accuracy: i32) -> bool {
    if text_hit_point(board, footprint, &dimension.text, position, 0) {
        return true;
    }
    let dist_max = accuracy + dimension.line_thickness / 2;
    dimension_shapes(board, footprint, dimension).into_iter().any(|shape| match shape {
        DimShape::Segment(seg) => ShapeSegment::new(seg.a, seg.b, 0).collide_point(position, dist_max, None, None),
        DimShape::Circle(center, radius) => ShapeCircle::new(center, radius).collide_point(position, dist_max, None, None),
    })
}

pub fn drawing_hit_point(board: &Board, footprint: Option<&Footprint>, drawing: &Drawing, position: V2, accuracy: i32) -> Option<bool> {
    let max_error = board.design.max_error;
    Some(match drawing {
        Drawing::Shape(shape) => shape_hit_point(&shape.base, position, accuracy, max_error),
        Drawing::Text(text) => text_hit_point(board, footprint, text, position, accuracy),
        Drawing::TextBox(_) | Drawing::Table(_) => drawing_bbox(board, footprint, drawing)?.inflated_by(accuracy).contains(position),
        Drawing::Target(target) => {
            let radius = accuracy + target.size / 2;
            (position.x - target.pos.x).abs() <= radius && (position.y - target.pos.y).abs() <= radius
        }
        Drawing::Barcode(barcode) => barcode.hit_test_point(board, footprint, position, accuracy),
        Drawing::Dimension(dimension) => dimension_hit_point(board, footprint, dimension, position, accuracy),
        Drawing::ReferenceImage(image) => super::footprint_bbox::reference_image_bbox(image).inflated_by(accuracy).contains(position),
    })
}

pub fn drawing_hit_area(board: &Board, footprint: Option<&Footprint>, drawing: &Drawing, area: Area, accuracy: i32) -> Option<bool> {
    let max_error = board.design.max_error;
    Some(match drawing {
        Drawing::Shape(shape) => shape_hit_area(&shape.base, area, accuracy, max_error),
        Drawing::Text(text) => text_hit_area(board, footprint, text, area, accuracy),
        Drawing::TextBox(_) | Drawing::Table(_) | Drawing::Target(_) => box_hit(&area.rect, &drawing_bbox(board, footprint, drawing)?, area, accuracy),
        Drawing::Barcode(barcode) => barcode.hit_test_rect(board, footprint, &area.rect, area.contained, accuracy),
        Drawing::Dimension(_) | Drawing::ReferenceImage(_) => return None,
    })
}

pub fn pad_hit_point(pad: &Pad, position: V2, accuracy: i32, max_error: i32) -> bool {
    let radius = i64::from(pad.bounding_radius(max_error) + accuracy);
    let delta = position - pad.pos;
    if i64::from(delta.x).pow(2) + i64::from(delta.y).pow(2) > radius * radius {
        return false;
    }
    pad.padstack
        .unique_layers()
        .into_iter()
        .any(|layer| pad_effective_polygon(pad, layer, max_error, ErrorLoc::Inside).contains(position, -1, accuracy, false))
}

pub fn pad_hit_area(pad: &Pad, area: Area, accuracy: i32, max_error: i32) -> bool {
    let mut arect = area.rect;
    arect.normalize();
    arect.inflate_by(accuracy);
    let bbox = pad_bbox(pad, max_error);
    if area.contained {
        return arect.contains_box(&bbox);
    }
    if !arect.intersects(&bbox) {
        return false;
    }
    let hit = pad.padstack.unique_layers().into_iter().any(|layer| {
        let poly = pad_effective_polygon(pad, layer, max_error, ErrorLoc::Inside);
        let vertices: Vec<V2> = (0..poly.total_vertices()).map(|i| poly.cvertex_global(i).expect("a vertex below the count")).collect();
        let count = vertices.len();
        (0..count).any(|ii| arect.contains(vertices[ii]) || arect.intersects_segment(vertices[ii], vertices[(ii + 1) % count]))
    });
    hit || {
        let hole = pad.effective_hole_shape();
        let rect = ShapeRect::from_box(&arect);
        ShapeRef::Segment(&hole).collide(&ShapeRef::Rect(&rect), 0, None, None)
    }
}

pub fn track_hit_point(track: &BoardTrack, position: V2, accuracy: i32) -> bool {
    match track {
        BoardTrack::Track(track) => track.hit_test(position, accuracy),
        BoardTrack::Via(via) => via.hit_test(position, accuracy),
    }
}

pub fn track_hit_area(track: &BoardTrack, area: Area, accuracy: i32) -> bool {
    let arect = area.rect.inflated_by(accuracy);
    match track {
        BoardTrack::Track(track) => match track.mid {
            None if area.contained => arect.contains(track.start) && arect.contains(track.end),
            None => arect.intersects_segment(track.start, track.end),
            Some(mid) => {
                let mut bbox = Box2I::by_center(track.start, crate::geom::vector2d::V2L::new(0, 0));
                bbox.merge_point(mid);
                bbox.merge_point(track.end);
                bbox.inflate_by(track.width / 2);
                if area.contained { arect.contains_box(&bbox) } else { arect.intersects(&bbox) }
            }
        },
        BoardTrack::Via(via) => via.padstack.unique_layers().into_iter().any(|layer| {
            let radius = via.width(layer) / 2;
            if area.contained {
                arect.contains_box(&Box2I::by_center(via.pos, crate::geom::vector2d::V2L::new(0, 0)).inflated_by(radius))
            } else {
                arect.intersects_circle(via.pos, radius)
            }
        }),
    }
}

pub fn zone_hit_for_corner(zone: &Zone, position: V2, accuracy: i32) -> bool {
    let corner = Seg::square(accuracy);
    zone.outline.iter().flat_map(|chain| &chain.points).any(|&point| {
        let delta = V2D::from(point - position);
        delta.squared_euclidean_norm() as i64 <= corner
    })
}

pub fn zone_hit_for_edge(zone: &Zone, position: V2, accuracy: i32) -> bool {
    let edge = Seg::square(accuracy);
    zone.outline.iter().any(|chain| {
        let count = chain.points.len();
        (0..count).any(|i| Seg::new(chain.points[i], chain.points[(i + 1) % count]).squared_distance(position) <= edge)
    })
}

pub fn zone_hit_point(zone: &Zone, position: V2, accuracy: i32) -> bool {
    let accuracy = accuracy.max(mm_to_iu(0.1));
    zone_hit_for_corner(zone, position, accuracy * 2) || zone_hit_for_edge(zone, position, accuracy)
}

pub fn zone_hit_area(zone: &Zone, area: Area, accuracy: i32) -> bool {
    let mut bbox = super::connectivity::items::zone_bbox(zone);
    bbox.normalize();
    let mut arect = area.rect;
    arect.normalize();
    arect.inflate_by(accuracy);
    if area.contained {
        return arect.contains_box(&bbox);
    }
    if !arect.intersects(&bbox) {
        return false;
    }
    let vertices: Vec<V2> = zone.outline.iter().flat_map(|chain| chain.points.iter().copied()).collect();
    let count = vertices.len();
    (0..count).any(|ii| arect.contains(vertices[ii]) || arect.intersects_segment(vertices[ii], vertices[(ii + 1) % count]))
}

pub fn point_hit_point(point: &Point, position: V2, accuracy: i32) -> bool {
    let size = point.size / 2;
    let at = Seg::new(position, position);
    let bar1 = Seg::new(point.pos - V2::new(size, size), point.pos + V2::new(size, size));
    let bar2 = Seg::new(point.pos - V2::new(size, -size), point.pos + V2::new(size, -size));
    bar1.collide(&at, accuracy, None) || bar2.collide(&at, accuracy, None) || ShapeCircle::new(point.pos, size / 2).collide_seg(&at, accuracy, None, None)
}

pub fn point_hit_area(point: &Point, area: Area, accuracy: i32) -> bool {
    box_hit(&area.rect, &point_bbox(point), area, accuracy)
}

pub fn footprint_hit_point(board: &Board, footprint: &Footprint, position: V2, accuracy: i32) -> Option<bool> {
    Some(footprint_bbox(board, footprint, false)?.inflated_by(accuracy).contains(position))
}

pub fn footprint_hit_area(board: &Board, footprint: &Footprint, area: Area, accuracy: i32) -> Option<bool> {
    let arect = area.rect.inflated_by(accuracy);
    let bbox = footprint_bbox(board, footprint, false)?;
    if area.contained {
        return Some(arect.contains_box(&bbox));
    }
    if !area.rect.intersects(&bbox) {
        return Some(false);
    }
    if footprint.pads.is_empty() && footprint.zones.is_empty() && footprint.drawings.is_empty() {
        return Some(footprint_bbox(board, footprint, true)?.intersects(&arect));
    }
    let touching = Area { rect: arect, contained: false };
    let max_error = board.design.max_error;
    if footprint.pads.iter().any(|pad| pad_hit_area(pad, touching, 0, max_error))
        || footprint.zones.iter().any(|zone| zone_hit_area(zone, touching, 0))
        || footprint.points.iter().any(|point| point_hit_area(point, touching, 0))
    {
        return Some(true);
    }
    for drawing in footprint.drawings.iter().filter(|drawing| !matches!(drawing, Drawing::Text(_))) {
        if drawing_hit_area(board, Some(footprint), drawing, touching, 0)? {
            return Some(true);
        }
    }
    Some(false)
}

pub fn shape_hit_poly(shape: &EdaShape, poly: &ShapeLineChain, contained: bool, max_error: i32) -> bool {
    let compound = ShapeCompound::from_shapes(shape.make_effective_shapes(false, false, max_error));
    shape_hit_test(poly, ShapeRef::Compound(&compound), contained)
}

pub fn text_hit_poly(board: &Board, footprint: Option<&Footprint>, text: &Text, poly: &ShapeLineChain, contained: bool) -> bool {
    let base = &text.base;
    let mut rect = text_box(board, footprint, text);
    if text.knockout {
        rect.inflate_by(knockout_text_margin(base.size, base.effective_pen_width()));
    }
    box_hit_test_poly_rotated(poly, &rect, geom_angle(draw_rotation(base, footprint.is_some())), base.pos, contained)
}

pub fn drawing_hit_poly(board: &Board, footprint: Option<&Footprint>, drawing: &Drawing, poly: &ShapeLineChain, contained: bool) -> Option<bool> {
    let max_error = board.design.max_error;
    Some(match drawing {
        Drawing::Shape(shape) => shape_hit_poly(&shape.base, poly, contained, max_error),
        Drawing::Text(text) => text_hit_poly(board, footprint, text, poly, contained),
        Drawing::TextBox(text_box) => shape_hit_poly(&text_box.shape, poly, contained, max_error),
        Drawing::Target(_) | Drawing::Barcode(_) => false,
        Drawing::Table(_) | Drawing::Dimension(_) | Drawing::ReferenceImage(_) => return None,
    })
}

pub fn pad_hit_poly(board: &Board, pad: &Pad, poly: &ShapeLineChain, contained: bool, flash: &dyn Fn(PcbLayerId) -> bool) -> bool {
    let shapes = pad.build_effective_shapes(board.design.max_error);
    let mut compound = ShapeCompound::new();
    for layer in pad.padstack.unique_layers() {
        let flashed = pad.attribute != PadAttrib::Pth || flash(layer);
        compound.add_shape(match pad.effective_shape(&shapes, layer, flashed, board) {
            PadEffectiveShape::Null => GeomShape::Null,
            PadEffectiveShape::Hole(hole) => GeomShape::Segment(hole),
            PadEffectiveShape::Circle(circle) => GeomShape::Circle(circle),
            PadEffectiveShape::Layer(layer) => GeomShape::Compound(shapes.layers[&layer].clone()),
        });
    }
    compound.add_shape(GeomShape::Segment(shapes.hole.clone()));
    shape_hit_test(poly, ShapeRef::Compound(&compound), contained)
}

pub fn track_hit_poly(board: &Board, track: &BoardTrack, poly: &ShapeLineChain, contained: bool) -> bool {
    match track {
        BoardTrack::Track(track) => shape_hit_test(poly, track.effective_shape(UNDEFINED_LAYER, board).as_ref(), contained),
        BoardTrack::Via(via) => shape_hit_test(poly, ShapeRef::Circle(&via.effective_shape(UNDEFINED_LAYER, true, board)), contained),
    }
}

fn closed_segments(chains: &[LineChain]) -> impl Iterator<Item = Seg> + '_ {
    chains.iter().flat_map(|chain| {
        let count = chain.points.len();
        (0..count).map(move |i| Seg::new(chain.points[i], chain.points[(i + 1) % count]))
    })
}

pub fn zone_hit_poly(zone: &Zone, poly: &ShapeLineChain, contained: bool) -> bool {
    if contained {
        let Some(&first) = zone.outline.first().and_then(|chain| chain.points.first()) else { return false };
        return poly.point_inside(first, 0, false) && !closed_segments(&zone.outline[..1]).any(|seg| poly.intersects_seg(&seg));
    }
    closed_segments(&zone.outline).any(|seg| poly.point_inside(seg.a, 0, false) || poly.intersects_seg(&seg))
}

pub fn footprint_hit_poly(
    board: &Board,
    footprint: &Footprint,
    poly: &ShapeLineChain,
    contained: bool,
    pad_hit: &dyn Fn(&Pad) -> bool,
) -> Option<bool> {
    if footprint.pads.is_empty() && footprint.zones.is_empty() && footprint.drawings.is_empty() {
        return Some(box_hit_test_poly(poly, &footprint_bbox(board, footprint, true)?, contained));
    }
    for drawing in footprint.drawings.iter().filter(|drawing| !matches!(drawing, Drawing::Text(_))) {
        if drawing_hit_poly(board, Some(footprint), drawing, poly, contained)? != contained {
            return Some(!contained);
        }
    }
    let others = footprint.pads.iter().map(pad_hit).chain(footprint.zones.iter().map(|zone| zone_hit_poly(zone, poly, contained)));
    for hit in others {
        if hit != contained {
            return Some(!contained);
        }
    }
    Some(contained)
}
