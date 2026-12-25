// Port of KiCad 10.0.8 libs/kimath/src/geometry/shape_line_chain.cpp, shape_arc.cpp and shape_simple.h: the shape queries that the Python package pcbnew sends as KelvinQuery.

use std::panic::{catch_unwind, AssertUnwindSafe};

use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::geom::eda_angle::EdaAngle;
use kelvin_engine::geom::roundrect::RoundRect;
use kelvin_engine::geom::seg::Seg;
use kelvin_engine::geom::shape::{ErrorLoc, FlipDirection, Shape};
use kelvin_engine::geom::shape_circle::ShapeCircle;
use kelvin_engine::geom::shape_rect::ShapeRect;
use kelvin_engine::geom::shape_segment::ShapeSegment;
use kelvin_engine::geom::shape_arc::ShapeArc;
use kelvin_engine::geom::shape_line_chain::ShapeLineChain;
use kelvin_engine::geom::shape_line_chain_base::LineChainBase;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::geom::shape_simple::ShapeSimple;
use kelvin_engine::geom::{V2, V2L};
use serde_json::{json, Value};

use super::query_shape_poly::{poly_answer, poly_from_value, poly_to_value};
use crate::kiapi::common::ApiResponseStatus;
use crate::server::bad_request;

pub(super) type Failure = ApiResponseStatus;
pub(super) type Outcome = Result<(Option<Value>, Value), Failure>;

pub(super) struct Args<'a>(pub(super) &'a [Value]);

impl Args<'_> {
    pub(super) fn value(&self, index: usize) -> Result<&Value, Failure> {
        self.0.get(index).ok_or_else(|| bad_request(format!("argument {index} is missing")))
    }

    pub(super) fn int(&self, index: usize) -> Result<i32, Failure> {
        self.value(index)?.as_i64().map(|value| value as i32).ok_or_else(|| bad_request(format!("argument {index} is not an integer")))
    }

    pub(super) fn long(&self, index: usize) -> Result<i64, Failure> {
        self.value(index)?.as_i64().ok_or_else(|| bad_request(format!("argument {index} is not an integer")))
    }

    pub(super) fn float(&self, index: usize) -> Result<f64, Failure> {
        self.value(index)?.as_f64().ok_or_else(|| bad_request(format!("argument {index} is not a number")))
    }

    pub(super) fn flag(&self, index: usize) -> Result<bool, Failure> {
        self.value(index)?.as_bool().ok_or_else(|| bad_request(format!("argument {index} is not a boolean")))
    }

    pub(super) fn point(&self, index: usize) -> Result<V2, Failure> {
        point_from_value(self.value(index)?)
    }

    pub(super) fn is_seg(&self, index: usize) -> bool {
        self.0.get(index).and_then(Value::as_array).is_some_and(|parts| parts.len() == 4)
    }

    pub(super) fn seg(&self, index: usize) -> Result<Seg, Failure> {
        seg_from_value(self.value(index)?)
    }

    pub(super) fn angle(&self, index: usize) -> Result<EdaAngle, Failure> {
        Ok(EdaAngle::degrees(self.float(index)?))
    }

    pub(super) fn chain(&self, index: usize) -> Result<ShapeLineChain, Failure> {
        chain_from_value(self.value(index)?)
    }

    pub(super) fn arc(&self, index: usize) -> Result<ShapeArc, Failure> {
        arc_from_value(self.value(index)?)
    }

    pub(super) fn poly(&self, index: usize) -> Result<ShapePolySet, Failure> {
        poly_from_value(self.value(index)?)
    }

    pub(super) fn flip(&self, index: usize) -> Result<FlipDirection, Failure> {
        Ok(if self.int(index)? == 0 { FlipDirection::LeftRight } else { FlipDirection::TopBottom })
    }

    pub(super) fn error_loc(&self, index: usize) -> Result<ErrorLoc, Failure> {
        Ok(if self.int(index)? == 0 { ErrorLoc::Outside } else { ErrorLoc::Inside })
    }

    pub(super) fn wanted(&self, index: usize) -> Result<bool, Failure> {
        if self.present(index) {
            self.flag(index)
        } else {
            Ok(true)
        }
    }

    pub(super) fn present(&self, index: usize) -> bool {
        self.0.get(index).is_some_and(|value| !value.is_null())
    }
}

pub(super) fn point_value(point: V2) -> Value {
    json!([point.x, point.y])
}

pub(super) fn point_from_value(value: &Value) -> Result<V2, Failure> {
    let pair = value.as_array().filter(|pair| pair.len() == 2).ok_or_else(|| bad_request("a point is [x, y]"))?;
    match (pair[0].as_i64(), pair[1].as_i64()) {
        (Some(x), Some(y)) => Ok(V2::new(x as i32, y as i32)),
        _ => Err(bad_request("a point has integer coordinates")),
    }
}

pub(super) fn seg_value(seg: &Seg) -> Value {
    json!([seg.a.x, seg.a.y, seg.b.x, seg.b.y])
}

pub(super) fn seg_from_value(value: &Value) -> Result<Seg, Failure> {
    let parts: Vec<i64> = value.as_array().map(|parts| parts.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
    if parts.len() != 4 {
        return Err(bad_request("a segment is [ax, ay, bx, by]"));
    }
    Ok(Seg::new(V2::new(parts[0] as i32, parts[1] as i32), V2::new(parts[2] as i32, parts[3] as i32)))
}

pub(super) fn box_value(bounds: &Box2I) -> Value {
    json!([bounds.origin().x, bounds.origin().y, bounds.size().x, bounds.size().y, bounds.is_valid()])
}

pub(super) fn arc_value(arc: &ShapeArc) -> Value {
    let (start, mid, end) = (arc.p0(), arc.arc_mid(), arc.p1());
    json!([start.x, start.y, mid.x, mid.y, end.x, end.y, arc.width()])
}

pub(super) fn arc_from_value(value: &Value) -> Result<ShapeArc, Failure> {
    let parts: Vec<i64> = value.as_array().map(|parts| parts.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
    if parts.len() != 7 {
        return Err(bad_request("an arc is [sx, sy, mx, my, ex, ey, width]"));
    }
    Ok(ShapeArc::new(V2::new(parts[0] as i32, parts[1] as i32), V2::new(parts[2] as i32, parts[3] as i32), V2::new(parts[4] as i32, parts[5] as i32), parts[6] as i32))
}

pub(super) fn chain_value(chain: &ShapeLineChain) -> Value {
    json!({
        "p": chain.cpoints().iter().map(|point| point_value(*point)).collect::<Vec<_>>(),
        "s": chain.cshapes().iter().map(|shape| json!([shape.0, shape.1])).collect::<Vec<_>>(),
        "a": chain.carcs().iter().map(arc_value).collect::<Vec<_>>(),
        "c": chain.is_closed(),
        "w": chain.width(),
        "b": box_value(chain.cached_bbox()),
    })
}

pub(super) fn chain_from_value(value: &Value) -> Result<ShapeLineChain, Failure> {
    let field = |name: &str| value.get(name).and_then(Value::as_array).ok_or_else(|| bad_request(format!("a chain has {name}")));
    let optional = |name: &str| value.get(name).and_then(Value::as_array).cloned().unwrap_or_default();
    let points = field("p")?.iter().map(point_from_value).collect::<Result<Vec<_>, _>>()?;
    let shapes = match value.get("s").and_then(Value::as_array) {
        Some(pairs) => pairs
            .iter()
            .map(|pair| {
                let pair = pair.as_array().filter(|pair| pair.len() == 2).ok_or_else(|| bad_request("a shape is [a, b]"))?;
                Ok((pair[0].as_i64().unwrap_or(-1) as isize, pair[1].as_i64().unwrap_or(-1) as isize))
            })
            .collect::<Result<Vec<_>, Failure>>()?,
        None => vec![(-1, -1); points.len()],
    };
    let arcs = optional("a").iter().map(arc_from_value).collect::<Result<Vec<_>, _>>()?;
    let closed = value.get("c").and_then(Value::as_bool).unwrap_or(false);
    let width = value.get("w").and_then(Value::as_i64).unwrap_or(0) as i32;
    let bounds = match value.get("b").and_then(Value::as_array) {
        Some(parts) if parts.len() == 5 && parts[4].as_bool() == Some(true) => {
            let numbers: Vec<i64> = parts.iter().filter_map(Value::as_i64).collect();
            Box2I::new(V2::new(numbers[0] as i32, numbers[1] as i32), V2L::new(numbers[2], numbers[3]))
        }
        _ => Box2I::default(),
    };
    let chain = ShapeLineChain::from_parts(points, shapes, arcs, closed, width, bounds);
    Ok(chain)
}

fn index(args: &Args, position: usize) -> Result<usize, Failure> {
    Ok(args.long(position)? as usize)
}

fn mutated(chain: &ShapeLineChain, result: Value) -> Outcome {
    Ok((Some(chain_value(chain)), result))
}

pub(super) fn plain(result: Value) -> Outcome {
    Ok((None, result))
}

pub(super) fn collision(hit: bool, actual: i32, location: V2) -> Value {
    json!({ "hit": hit, "actual": actual, "location": point_value(location) })
}

fn chain_new(method: &str, args: &Args) -> Outcome {
    let chain = match method {
        "NewFromPoints" => {
            let points = args.0.first().and_then(Value::as_array).ok_or_else(|| bad_request("the points are a list"))?.iter().map(point_from_value).collect::<Result<Vec<_>, _>>()?;
            ShapeLineChain::from_points(&points, args.flag(1)?)
        }
        "NewFromCoords" => {
            let coords: Vec<i32> = args.0.first().and_then(Value::as_array).map(|values| values.iter().filter_map(Value::as_i64).map(|value| value as i32).collect()).unwrap_or_default();
            ShapeLineChain::from_coords(&coords)
        }
        "NewFromArc" => {
            let maximum_error = args.present(2).then(|| args.int(2)).transpose()?;
            ShapeLineChain::from_arc(&args.arc(0)?, args.flag(1)?, maximum_error)
        }
        other => return Err(bad_request(format!("the line chain has no constructor {other}"))),
    };
    mutated(&chain, Value::Null)
}

fn chain_answer(method: &str, state: &Value, args: &Args) -> Outcome {
    if method.starts_with("New") {
        return chain_new(method, args);
    }
    let mut chain = chain_from_value(state)?;
    match method {
        "PointCount" | "GetPointCount" => plain(json!(chain.point_count())),
        "SegmentCount" | "GetSegmentCount" => plain(json!(chain.segment_count())),
        "ShapeCount" => plain(json!(chain.shape_count())),
        "ArcCount" => plain(json!(chain.arc_count())),
        "IsClosed" => plain(json!(chain.is_closed())),
        "Width" => plain(json!(chain.width())),
        "Length" => plain(json!(chain.length())),
        "Area" => plain(json!(chain.area(args.flag(0)?))),
        "BBox" => plain(box_value(&chain.bbox(args.int(0)?))),
        "GetCachedBBox" => plain(box_value(chain.cached_bbox())),
        "GenerateBBoxCache" => {
            chain.generate_bbox_cache();
            mutated(&chain, Value::Null)
        }
        "CLastPoint" => plain(point_value(chain.clast_point())),
        "CPoint" | "GetPoint" => plain(point_value(chain.cpoint(args.int(0)?))),
        "Segment" => plain(seg_value(&chain.segment(args.int(0)?))),
        "CSegment" | "GetSegment" => plain(seg_value(&chain.csegment(args.int(0)?))),
        "NextShape" => plain(json!(chain.next_shape(args.int(0)?))),
        "ArcIndex" => plain(json!(chain.arc_index(index(args, 0)?))),
        "IsArcSegment" => plain(json!(chain.is_arc_segment(index(args, 0)?))),
        "IsArcStart" => plain(json!(chain.is_arc_start(index(args, 0)?))),
        "IsArcEnd" => plain(json!(chain.is_arc_end(index(args, 0)?))),
        "IsPtOnArc" => plain(json!(chain.is_pt_on_arc(index(args, 0)?))),
        "IsSharedPt" => plain(json!(chain.is_shared_pt(index(args, 0)?))),
        "Arc" => plain(arc_value(chain.arc(index(args, 0)?))),
        "Find" => plain(json!(chain.find(args.point(0)?, args.int(1)?))),
        "FindSegment" => plain(json!(chain.find_segment(args.point(0)?, args.int(1)?))),
        "PathLength" => plain(json!(chain.path_length(args.point(0)?, args.int(1)?))),
        "PointAlong" => plain(point_value(chain.point_along(args.int(0)?))),
        "NearestPoint" => plain(point_value(chain.nearest_point(args.point(0)?, args.flag(1)?))),
        "NearestPointSeg" => {
            let mut distance = 0;
            let found = chain.nearest_point_seg(&args.seg(0)?, &mut distance);
            plain(json!({ "point": point_value(found), "distance": distance }))
        }
        "NearestSegment" => plain(json!(chain.nearest_segment(args.point(0)?))),
        "Distance" => plain(json!(chain.distance(args.point(0)?, args.flag(1)?))),
        "SquaredDistance" => plain(json!(chain.squared_distance(args.point(0)?, args.flag(1)?))),
        "PointInside" => plain(json!(chain.point_inside(args.point(0)?, args.int(1)?, args.flag(2)?))),
        "PointOnEdge" => plain(json!(chain.point_on_edge(args.point(0)?, args.int(1)?))),
        "EdgeContainingPoint" => plain(json!(chain.edge_containing_point(args.point(0)?, args.int(1)?))),
        "CheckClearance" => plain(json!(chain.check_clearance(args.point(0)?, args.int(1)?))),
        "CollidePoint" => {
            let (mut actual, mut location) = (0, V2::ZERO);
            let hit = chain.collide_point(args.point(0)?, args.int(1)?, Some(&mut actual), Some(&mut location));
            plain(collision(hit, actual, location))
        }
        "CollideSeg" => {
            let (mut actual, mut location) = (0, V2::ZERO);
            let (want_actual, want_location) = (args.wanted(2)?, args.wanted(3)?);
            let hit = chain.collide_seg(&args.seg(0)?, args.int(1)?, want_actual.then_some(&mut actual), want_location.then_some(&mut location));
            plain(collision(hit, actual, location))
        }
        "IntersectsSeg" => plain(json!(chain.intersects_seg(&args.seg(0)?))),
        "IntersectsChain" => plain(json!(chain.intersects_chain(&args.chain(0)?))),
        "CompareGeometry" => plain(json!(chain.compare_geometry(&args.chain(0)?, args.flag(1)?, args.int(2)?))),
        "Format" => plain(json!(chain.format())),
        "ClosestSegmentsFast" => {
            let found = chain.closest_segments_fast(&args.chain(0)?);
            plain(json!({ "found": found.is_some(), "a": found.map(|pair| point_value(pair.0)), "b": found.map(|pair| point_value(pair.1)) }))
        }
        "Reverse" => plain(chain_value(&chain.reverse())),
        "Slice" => plain(chain_value(&chain.slice(args.int(0)?, args.int(1)?))),
        "SliceWithError" => plain(chain_value(&chain.slice_with_error(args.int(0)?, args.int(1)?, args.int(2)?))),
        "Split" => {
            let result = chain.split_at(args.point(0)?, args.flag(1)?);
            mutated(&chain, json!(result))
        }
        "Split3" => {
            let (pre, mid, post) = chain.split3(args.point(0)?, args.point(1)?);
            plain(json!([chain_value(&pre), chain_value(&mid), chain_value(&post)]))
        }
        "Append" => {
            chain.append(args.point(0)?, args.flag(1)?);
            mutated(&chain, Value::Null)
        }
        "AppendChain" => {
            chain.append_chain(&args.chain(0)?);
            mutated(&chain, Value::Null)
        }
        "AppendArc" => {
            chain.append_arc(&args.arc(0)?);
            mutated(&chain, Value::Null)
        }
        "AppendArcWithError" => {
            chain.append_arc_with_error(&args.arc(0)?, args.int(1)?);
            mutated(&chain, Value::Null)
        }
        "Insert" => {
            chain.insert(index(args, 0)?, args.point(1)?);
            mutated(&chain, Value::Null)
        }
        "InsertArc" => {
            chain.insert_arc(index(args, 0)?, &args.arc(1)?);
            mutated(&chain, Value::Null)
        }
        "InsertArcWithError" => {
            chain.insert_arc_with_error(index(args, 0)?, &args.arc(1)?, args.int(2)?);
            mutated(&chain, Value::Null)
        }
        "Remove" => {
            chain.remove(args.int(0)?, args.int(1)?);
            mutated(&chain, Value::Null)
        }
        "RemoveOne" => {
            chain.remove_one(args.int(0)?);
            mutated(&chain, Value::Null)
        }
        "RemoveShape" => {
            chain.remove_shape(args.int(0)?);
            mutated(&chain, Value::Null)
        }
        "ReplaceWithPoint" => {
            chain.replace_with_point(args.int(0)?, args.int(1)?, args.point(2)?);
            mutated(&chain, Value::Null)
        }
        "Replace" => {
            chain.replace(args.int(0)?, args.int(1)?, &args.chain(2)?);
            mutated(&chain, Value::Null)
        }
        "SetPoint" => {
            chain.set_point(args.int(0)?, args.point(1)?);
            mutated(&chain, Value::Null)
        }
        "SetClosed" => {
            chain.set_closed(args.flag(0)?);
            mutated(&chain, Value::Null)
        }
        "SetWidth" => {
            chain.set_width(args.int(0)?);
            mutated(&chain, Value::Null)
        }
        "Clear" => {
            chain.clear();
            mutated(&chain, Value::Null)
        }
        "ClearArcs" => {
            chain.clear_arcs();
            mutated(&chain, Value::Null)
        }
        "Simplify" => {
            chain.simplify(args.int(0)?);
            mutated(&chain, Value::Null)
        }
        "Simplify2" => {
            chain.simplify2(args.flag(0)?);
            mutated(&chain, Value::Null)
        }
        "RemoveDuplicatePoints" => {
            chain.remove_duplicate_points();
            mutated(&chain, Value::Null)
        }
        "Move" => {
            chain.move_by(args.point(0)?);
            mutated(&chain, Value::Null)
        }
        "Rotate" => {
            chain.rotate(args.angle(0)?, args.point(1)?);
            mutated(&chain, Value::Null)
        }
        "Mirror" => {
            chain.mirror(args.point(0)?, args.flip(1)?);
            mutated(&chain, Value::Null)
        }
        "MirrorSeg" => {
            chain.mirror_seg(&args.seg(0)?);
            mutated(&chain, Value::Null)
        }
        "TransformToPolygon" => {
            let mut buffer = ShapePolySet::new();
            chain.transform_to_polygon(&mut buffer, args.int(0)?, args.error_loc(1)?);
            plain(poly_to_value(&buffer))
        }
        "OffsetLine" => {
            let (mut left, mut right) = (ShapeLineChain::new(), ShapeLineChain::new());
            let strategy = super::query_shape_poly::strategy(args.int(1)?);
            let found = chain.offset_line(args.int(0)?, strategy, args.int(2)?, &mut left, &mut right, args.flag(3)?);
            plain(json!({ "found": found, "left": chain_value(&left), "right": chain_value(&right) }))
        }
        other => Err(bad_request(format!("the line chain has no method {other}"))),
    }
}

fn arc_answer(method: &str, state: &Value, args: &Args) -> Outcome {
    let mut arc = arc_from_value(state)?;
    let changed = |arc: &ShapeArc, result: Value| -> Outcome { Ok((Some(arc_value(arc)), result)) };
    match method {
        "GetP0" => plain(point_value(arc.p0())),
        "GetP1" => plain(point_value(arc.p1())),
        "GetArcMid" => plain(point_value(arc.arc_mid())),
        "GetCenter" => plain(point_value(arc.center())),
        "GetRadius" => plain(json!(arc.radius())),
        "GetWidth" => plain(json!(arc.width())),
        "GetLength" => plain(json!(arc.length())),
        "GetChord" => plain(seg_value(&arc.chord())),
        "GetStartAngle" => plain(json!(arc.start_angle().as_degrees())),
        "GetEndAngle" => plain(json!(arc.end_angle().as_degrees())),
        "GetCentralAngle" => plain(json!(arc.central_angle().as_degrees())),
        "IsCCW" => plain(json!(arc.is_ccw())),
        "IsClockwise" => plain(json!(arc.is_clockwise())),
        "IsEffectiveLine" => plain(json!(arc.is_effective_line())),
        "BBox" => plain(box_value(&arc.bbox(args.int(0)?))),
        "NearestPoint" => plain(point_value(arc.nearest_point(args.point(0)?))),
        "CollidePoint" => {
            let (mut actual, mut location) = (0, V2::ZERO);
            let hit = arc.collide_point(args.point(0)?, args.int(1)?, Some(&mut actual), Some(&mut location));
            plain(collision(hit, actual, location))
        }
        "CollideSeg" => {
            let (mut actual, mut location) = (0, V2::ZERO);
            let hit = arc.collide_seg(&args.seg(0)?, args.int(1)?, Some(&mut actual), Some(&mut location));
            plain(collision(hit, actual, location))
        }
        "IntersectLine" => {
            let mut points = Vec::new();
            let count = arc.intersect_line(&args.seg(0)?, &mut points);
            plain(json!({ "count": count, "points": points.iter().map(|point| point_value(*point)).collect::<Vec<_>>() }))
        }
        "IntersectArc" => {
            let mut points = Vec::new();
            let count = arc.intersect_arc(&args.arc(0)?, &mut points);
            plain(json!({ "count": count, "points": points.iter().map(|point| point_value(*point)).collect::<Vec<_>>() }))
        }
        "ConvertToPolyline" => {
            let mut actual = 0;
            let chain = arc.convert_to_polyline(args.int(0)?, Some(&mut actual));
            plain(json!({ "chain": chain_value(&chain), "actual": actual }))
        }
        "Reverse" => {
            arc.reverse();
            changed(&arc, Value::Null)
        }
        "Reversed" => plain(arc_value(&arc.reversed())),
        "Move" => {
            arc.move_by(args.point(0)?);
            changed(&arc, Value::Null)
        }
        "Rotate" => {
            arc.rotate(args.angle(0)?, args.point(1)?);
            changed(&arc, Value::Null)
        }
        "Mirror" => {
            arc.mirror(args.point(0)?, args.flip(1)?);
            changed(&arc, Value::Null)
        }
        "MirrorSeg" => {
            arc.mirror_seg(&args.seg(0)?);
            changed(&arc, Value::Null)
        }
        "SetWidth" => {
            arc.set_width(args.int(0)?);
            changed(&arc, Value::Null)
        }
        "ConstructFromStartEndAngle" => {
            arc.construct_from_start_end_angle(args.point(0)?, args.point(1)?, args.angle(2)?, args.float(3)?);
            changed(&arc, Value::Null)
        }
        "ConstructFromStartEndCenter" => {
            arc.construct_from_start_end_center(args.point(0)?, args.point(1)?, args.point(2)?, args.flag(3)?, args.float(4)?);
            changed(&arc, Value::Null)
        }
        "TransformToPolygon" => {
            let mut buffer = ShapePolySet::new();
            arc.transform_to_polygon(&mut buffer, args.int(0)?, args.error_loc(1)?);
            plain(poly_to_value(&buffer))
        }
        "AsChain" => {
            let maximum_error = args.present(1).then(|| args.int(1)).transpose()?;
            plain(chain_value(&ShapeLineChain::from_arc(&arc, args.flag(0)?, maximum_error)))
        }
        other => Err(bad_request(format!("the arc has no method {other}"))),
    }
}

fn simple_from_value(value: &Value) -> Result<ShapeSimple, Failure> {
    Ok(ShapeSimple::from_line_chain(&chain_from_value(value)?))
}

fn simple_answer(method: &str, state: &Value, args: &Args) -> Outcome {
    let mut simple = simple_from_value(state)?;
    let changed = |simple: &ShapeSimple, result: Value| -> Outcome { Ok((Some(chain_value(simple.vertices())), result)) };
    match method {
        "PointCount" => plain(json!(simple.point_count())),
        "CPoint" => plain(point_value(simple.cpoint(args.int(0)?))),
        "CDPoint" => {
            let point = simple.cdpoint(args.int(0)?);
            plain(json!([point.x, point.y]))
        }
        "BBox" => plain(box_value(&simple.bbox(args.int(0)?))),
        "Vertices" => plain(chain_value(simple.vertices())),
        "Append" => {
            simple.append(args.point(0)?);
            changed(&simple, Value::Null)
        }
        "Clear" => {
            simple.clear();
            changed(&simple, Value::Null)
        }
        "Rotate" => {
            simple.rotate(args.angle(0)?, args.point(1)?);
            changed(&simple, Value::Null)
        }
        "Move" => {
            simple.move_by(args.point(0)?);
            changed(&simple, Value::Null)
        }
        "GetPoint" => plain(point_value(simple.get_point(args.int(0)?))),
        "GetSegment" | "CSegment" => plain(seg_value(&simple.get_segment(args.int(0)?))),
        "GetPointCount" => plain(json!(simple.get_point_count())),
        "GetSegmentCount" | "SegmentCount" => plain(json!(simple.get_segment_count())),
        "IsClosed" => plain(json!(simple.is_closed_base())),
        "PointInside" => plain(json!(simple.point_inside(args.point(0)?, args.int(1)?, args.flag(2)?))),
        "PointOnEdge" => plain(json!(simple.point_on_edge(args.point(0)?, args.int(1)?))),
        "EdgeContainingPoint" => plain(json!(simple.edge_containing_point(args.point(0)?, args.int(1)?))),
        "SquaredDistance" => plain(json!(simple.squared_distance(args.point(0)?, args.flag(1)?))),
        "CollidePoint" => {
            let (mut actual, mut location) = (0, V2::ZERO);
            let hit = simple.collide_point(args.point(0)?, args.int(1)?, Some(&mut actual), Some(&mut location));
            plain(collision(hit, actual, location))
        }
        "CollideSeg" => {
            let (mut actual, mut location) = (0, V2::ZERO);
            let hit = simple.collide_seg(&args.seg(0)?, args.int(1)?, Some(&mut actual), Some(&mut location));
            plain(collision(hit, actual, location))
        }
        "TransformToPolygon" => {
            let mut buffer = ShapePolySet::new();
            simple.transform_to_polygon(&mut buffer, args.int(0)?, args.error_loc(1)?);
            plain(poly_to_value(&buffer))
        }
        other => Err(bad_request(format!("the simple shape has no method {other}"))),
    }
}

fn shape_from_value(value: &Value) -> Result<Shape, Failure> {
    let kind = value.get("t").and_then(Value::as_str).ok_or_else(|| bad_request("a shape has a type"))?;
    let body = value.get("v").cloned().unwrap_or(Value::Null);
    let numbers: Vec<i64> = body.as_array().map(|parts| parts.iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
    let need = |count: usize| if numbers.len() == count { Ok(()) } else { Err(bad_request(format!("a {kind} shape has {count} numbers"))) };
    Ok(match kind {
        "arc" => Shape::Arc(Box::new(arc_from_value(&body)?)),
        "chain" => Shape::LineChain(Box::new(chain_from_value(&body)?)),
        "simple" => Shape::Simple(Box::new(simple_from_value(&body)?)),
        "poly" => Shape::PolySet(Box::new(poly_from_value(&body)?)),
        "rect" => {
            need(5)?;
            let mut rect = ShapeRect::new(numbers[0] as i32, numbers[1] as i32, numbers[2] as i32, numbers[3] as i32);
            rect.set_radius(numbers[4] as i32);
            Shape::Rect(rect)
        }
        "circle" => {
            need(3)?;
            Shape::Circle(ShapeCircle::new(V2::new(numbers[0] as i32, numbers[1] as i32), numbers[2] as i32))
        }
        "segment" => {
            need(5)?;
            Shape::Segment(ShapeSegment::new(V2::new(numbers[0] as i32, numbers[1] as i32), V2::new(numbers[2] as i32, numbers[3] as i32), numbers[4] as i32))
        }
        other => return Err(bad_request(format!("no shape type {other}"))),
    })
}

fn shape_answer(method: &str, args: &Args) -> Outcome {
    match method {
        "Collide" => {
            let first = shape_from_value(args.value(0)?)?;
            let second = shape_from_value(args.value(1)?)?;
            let (mut actual, mut location) = (0, V2::ZERO);
            let (want_actual, want_location) = (args.wanted(3)?, args.wanted(4)?);
            let hit = first.as_ref().collide(&second.as_ref(), args.int(2)?, want_actual.then_some(&mut actual), want_location.then_some(&mut location));
            plain(collision(hit, actual, location))
        }
        "RoundRectToPolygon" => {
            let rect = ShapeRect::from_pos_size(args.point(0)?, args.int(1)?, args.int(2)?);
            let mut buffer = ShapePolySet::new();
            RoundRect::new(rect, args.int(3)?, false).transform_to_polygon(&mut buffer, args.int(4)?);
            plain(poly_to_value(&buffer))
        }
        "TransformToPolygon" => {
            let shape = shape_from_value(args.value(0)?)?;
            let mut buffer = ShapePolySet::new();
            shape.as_ref().transform_to_polygon(&mut buffer, args.int(1)?, args.error_loc(2)?);
            plain(poly_to_value(&buffer))
        }
        "RectOutline" => match shape_from_value(args.value(0)?)? {
            Shape::Rect(rect) => plain(chain_value(&rect.outline())),
            _ => Err(bad_request("the outline of a rectangle needs a rectangle")),
        },
        "NearestPoints" => {
            let first = shape_from_value(args.value(0)?)?;
            let second = shape_from_value(args.value(1)?)?;
            let (mut near_first, mut near_second) = (V2::ZERO, V2::ZERO);
            let found = first.as_ref().nearest_points(&second.as_ref(), &mut near_first, &mut near_second);
            plain(json!({ "found": found, "a": point_value(near_first), "b": point_value(near_second) }))
        }
        other => Err(bad_request(format!("the shape set has no method {other}"))),
    }
}

pub(super) fn answer(arguments: &Value) -> Result<Value, Failure> {
    let text = |name: &str| arguments.get(name).and_then(Value::as_str).ok_or_else(|| bad_request(format!("{name} is missing")));
    let (class, method) = (text("class")?, text("method")?);
    let state = arguments.get("state").cloned().unwrap_or(Value::Null);
    let list = arguments.get("args").and_then(Value::as_array).cloned().unwrap_or_default();
    let args = Args(&list);
    let outcome = catch_unwind(AssertUnwindSafe(|| match class {
        "chain" => chain_answer(method, &state, &args),
        "arc" => arc_answer(method, &state, &args),
        "simple" => simple_answer(method, &state, &args),
        "poly" => poly_answer(method, &state, &args),
        "shape" => shape_answer(method, &args),
        other => Err(bad_request(format!("no shape class {other}"))),
    }))
    .map_err(|payload| {
        let reason = payload.downcast_ref::<String>().cloned().or_else(|| payload.downcast_ref::<&str>().map(std::string::ToString::to_string)).unwrap_or_default();
        bad_request(format!("the call {class}.{method} failed on the given shape: {reason}"))
    })??;
    Ok(json!({ "state": outcome.0, "result": outcome.1 }))
}
