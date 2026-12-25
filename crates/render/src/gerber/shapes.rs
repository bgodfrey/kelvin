// Port of KiCad 10.0.8 gerbview/gerbview_painter.cpp (drawFlashedShape, drawPolygon, drawApertureMacro, the GBR_ARC and GBR_SEGMENT cases) and common/gal/opengl/opengl_gal.cpp (the stroked DrawSegment, DrawArcSegment and DrawCircle) onto Kelvin scene shapes.

use kelvin_engine::geom::V2;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::gerber::Geo;

use crate::scene::Shape;

const ARC_ERROR: f64 = 500.0;

fn point([px, py]: [f64; 2]) -> V2 {
    V2::new(px.round() as i32, py.round() as i32)
}

fn on_circle(c: [f64; 2], r: f64, degrees: f64) -> [f64; 2] {
    let radians = degrees.to_radians();
    [c[0] + r * radians.cos(), c[1] + r * radians.sin()]
}

fn width(half: f64) -> i32 {
    (2.0 * half).round() as i32
}

pub fn of(geo: &Geo, out: &mut Vec<Shape>) {
    match geo {
        Geo::Disc { c, r } => out.push(Shape::Circle { center: point(*c), radius: r.round() as i32 }),
        Geo::Capsule { a, b, r } => out.push(Shape::Segment { a: point(*a), b: point(*b), width: width(*r) }),
        Geo::Polygon(points) => out.push(Shape::Polygon { outline: points.iter().map(|p| point(*p)).collect(), holes: Vec::new() }),
        Geo::Annulus { c, inner, outer } => out.push(Shape::Ring { center: point(*c), radius: ((inner + outer) / 2.0).round() as i32, width: (outer - inner).round() as i32 }),
        Geo::Arc { c, r, half_width, start, sweep } => {
            let (a, b) = (point(on_circle(*c, *r, *start)), point(on_circle(*c, *r, start + sweep)));
            out.push(if *sweep >= 360.0 {
                Shape::Ring { center: point(*c), radius: r.round() as i32, width: width(*half_width) }
            } else if a == b {
                Shape::Segment { a, b, width: width(*half_width) }
            } else {
                Shape::Arc { center: point(*c), radius: r.round() as i32, start: a, end: b, width: width(*half_width) }
            });
        }
        Geo::Compound(parts) if parts.iter().all(|(exposure, _)| *exposure) => {
            for (_, part) in parts {
                of(part, out);
            }
        }
        Geo::Compound(_) | Geo::Holed(..) => {
            let set = poly_set(geo);
            for polygon in set.cpolygons() {
                let mut contours = polygon.iter().map(|chain| chain.cpoints().to_vec());
                let Some(outline) = contours.next() else { continue };
                out.push(Shape::Polygon { outline, holes: contours.collect() });
            }
        }
    }
}

pub fn outline(geo: &Geo, polygon_aperture: bool, out: &mut Vec<Shape>) {
    match geo {
        Geo::Disc { c, r } => circle(*c, *r, out),
        Geo::Capsule { a, b, r } => stroked_segment(*a, *b, *r, out),
        Geo::Polygon(points) => closed(points.iter().map(|p| point(*p)).collect(), out),
        Geo::Arc { c, r, half_width, start, sweep } => stroked_arc(*c, *r, *half_width, *start, *sweep, out),
        Geo::Holed(shape, _) if !polygon_aperture => outline(shape, false, out),
        Geo::Holed(..) | Geo::Compound(_) | Geo::Annulus { .. } => {
            let mut set = poly_set(geo);
            set.fracture(true);
            for index in 0..set.outline_count() {
                closed(set.coutline(index).cpoints().to_vec(), out);
            }
        }
    }
}

fn closed(points: Vec<V2>, out: &mut Vec<Shape>) {
    let Some(&last) = points.last() else { return };
    let mut from = last;
    for &to in &points {
        out.push(Shape::Hairline { a: from, b: to });
        from = to;
    }
}

fn hairline_arc(c: [f64; 2], r: f64, start: f64, sweep: f64, out: &mut Vec<Shape>) {
    let pieces = (sweep / 120.0).ceil().max(1.0);
    let step = sweep / pieces;
    for k in 0..pieces as usize {
        let from = start + step * k as f64;
        out.push(Shape::HairlineArc { center: point(c), radius: r.abs().round() as i32, start: point(on_circle(c, r, from)), end: point(on_circle(c, r, from + step)) });
    }
}

fn circle(c: [f64; 2], r: f64, out: &mut Vec<Shape>) {
    hairline_arc(c, r, 0.0, 360.0, out);
}

fn stroked_segment(a: [f64; 2], b: [f64; 2], r: f64, out: &mut Vec<Shape>) {
    if point(a) == point(b) {
        circle(a, r, out);
        return;
    }
    let heading = (b[1] - a[1]).atan2(b[0] - a[0]).to_degrees();
    for side in [90.0, -90.0] {
        out.push(Shape::Hairline { a: point(on_circle(a, r, heading + side)), b: point(on_circle(b, r, heading + side)) });
    }
    hairline_arc(a, r, heading + 90.0, 180.0, out);
    hairline_arc(b, r, heading - 90.0, 180.0, out);
}

fn stroked_arc(c: [f64; 2], r: f64, half_width: f64, start: f64, sweep: f64, out: &mut Vec<Shape>) {
    if r <= 0.0 {
        circle(c, half_width, out);
        return;
    }
    let end = start + sweep;
    hairline_arc(on_circle(c, r, start), half_width, start - 180.0, 180.0, out);
    hairline_arc(on_circle(c, r, end), half_width, end, 180.0, out);
    hairline_arc(c, r + half_width, start, sweep, out);
    hairline_arc(c, r - half_width, start, sweep, out);
}

fn ring(c: [f64; 2], r: f64) -> Vec<V2> {
    let count = if r > ARC_ERROR { (std::f64::consts::PI / (1.0 - ARC_ERROR / r).acos()).ceil().clamp(8.0, 360.0) } else { 8.0 };
    (0..count as usize).map(|k| point(on_circle(c, r, 360.0 * k as f64 / count))).collect()
}

fn capsule(a: [f64; 2], b: [f64; 2], r: f64) -> Vec<V2> {
    let heading = (b[1] - a[1]).atan2(b[0] - a[0]).to_degrees();
    let half = ring([0.0, 0.0], r).len() / 2;
    let step = 180.0 / half as f64;
    let mut points: Vec<V2> = (0..=half).map(|k| point(on_circle(b, r, heading - 90.0 + step * k as f64))).collect();
    points.extend((0..=half).map(|k| point(on_circle(a, r, heading + 90.0 + step * k as f64))));
    points
}

fn contours(geo: &Geo) -> Vec<Vec<V2>> {
    match geo {
        Geo::Disc { c, r } => vec![ring(*c, *r)],
        Geo::Capsule { a, b, r } => vec![capsule(*a, *b, *r)],
        Geo::Polygon(points) => vec![points.iter().map(|p| point(*p)).collect()],
        _ => Vec::new(),
    }
}

fn simple(rings: Vec<Vec<V2>>) -> ShapePolySet {
    let mut set = ShapePolySet::default();
    for ring in rings {
        let outline = set.new_outline();
        for p in ring {
            set.append(p, outline, -1);
        }
    }
    set
}

fn poly_set(geo: &Geo) -> ShapePolySet {
    match geo {
        Geo::Annulus { c, inner, outer } => {
            let mut set = simple(vec![ring(*c, *outer)]);
            set.boolean_subtract(&simple(vec![ring(*c, *inner)]));
            set
        }
        Geo::Holed(shape, hole) => {
            let mut set = poly_set(shape);
            set.boolean_subtract(&poly_set(hole));
            set
        }
        Geo::Compound(parts) => {
            let mut set = ShapePolySet::default();
            for (exposure, part) in parts {
                let part = poly_set(part);
                if *exposure { set.boolean_add(&part) } else { set.boolean_subtract(&part) }
            }
            set
        }
        _ => simple(contours(geo)),
    }
}
