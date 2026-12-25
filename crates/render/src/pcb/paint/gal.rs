// Port of the part of KiCad 10.0.8 common/gal/opengl/opengl_gal.cpp that PCB_PAINTER uses: fill and stroke state, and the draw calls.

use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::geom::V2;

use crate::pcb::color::Paint;
use crate::scene::Shape;

pub const OUTLINE_WIDTH: f64 = 1.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Prim {
    pub layer: i32,
    pub paint: Paint,
    pub lod: f64,
    pub fade: f64,
    pub shape: Shape,
}

pub struct Gal {
    pub out: Vec<Prim>,
    pub layer: i32,
    pub paint: Paint,
    pub lod: f64,
    pub fade: f64,
    pub fill: bool,
    pub stroke: bool,
    pub line_width: f64,
}

pub fn v(x: f64, y: f64) -> V2 {
    V2::new(x.round() as i32, y.round() as i32)
}

impl Gal {
    pub fn new() -> Gal {
        Gal {
            out: Vec::new(),
            layer: 0,
            paint: Paint { layer: 0, class: crate::pcb::color::ItemClass::Other, inactive: false, opaque: false, net_color: 0, transparency: 0, tint: 0 },
            lod: 0.0,
            fade: 0.0,
            fill: true,
            stroke: false,
            line_width: OUTLINE_WIDTH,
        }
    }

    pub fn emit(&mut self, shape: Shape) {
        self.out.push(Prim { layer: self.layer, paint: self.paint, lod: self.lod, fade: self.fade, shape });
    }

    fn stroke_line(&mut self, a: V2, b: V2, width: f64) {
        if width <= OUTLINE_WIDTH {
            self.emit(Shape::Hairline { a, b });
        } else {
            self.emit(Shape::Segment { a, b, width: width.round() as i32 });
        }
    }

    fn stroke_arc(&mut self, center: V2, radius: f64, start: f64, sweep: f64, width: f64) {
        if radius <= 0.0 {
            return;
        }
        let (start, sweep) = if sweep < 0.0 { (start + sweep, -sweep) } else { (start, sweep) };
        let c = (f64::from(center.x), f64::from(center.y));
        let at = |a: f64| v(c.0 + radius * a.cos(), c.1 + radius * a.sin());
        let (p0, p1) = if sweep >= std::f64::consts::TAU - 1e-9 { (at(start), at(start)) } else { (at(start), at(start + sweep)) };
        let r = radius.round() as i32;
        if width <= OUTLINE_WIDTH {
            self.emit(Shape::HairlineArc { center, radius: r, start: p0, end: p1 });
        } else {
            self.emit(Shape::Arc { center, radius: r, start: p0, end: p1, width: width.round() as i32 });
        }
    }

    pub fn draw_bitmap(&mut self, min: V2, max: V2, image: std::sync::Arc<crate::scene::Image>) {
        self.emit(Shape::Image { min, max, image });
    }

    pub fn draw_line(&mut self, a: V2, b: V2) {
        let w = self.line_width;
        self.stroke_line(a, b, w);
    }

    pub fn draw_segment(&mut self, a: V2, b: V2, width: f64) {
        if self.fill {
            self.emit(Shape::Segment { a, b, width: width.round() as i32 });
        } else if self.stroke {
            let d = (f64::from(b.x - a.x), f64::from(b.y - a.y));
            let len = d.0.hypot(d.1);
            let r = width / 2.0;
            let angle = if len > 0.0 { d.1.atan2(d.0) } else { 0.0 };
            let n = (-angle.sin() * r, angle.cos() * r);
            let lw = self.line_width;
            let (af, bf) = ((f64::from(a.x), f64::from(a.y)), (f64::from(b.x), f64::from(b.y)));
            self.stroke_line(v(af.0 + n.0, af.1 + n.1), v(bf.0 + n.0, bf.1 + n.1), lw);
            self.stroke_line(v(af.0 - n.0, af.1 - n.1), v(bf.0 - n.0, bf.1 - n.1), lw);
            let half = std::f64::consts::FRAC_PI_2;
            self.stroke_arc(b, r, angle - half, std::f64::consts::PI, lw);
            self.stroke_arc(a, r, angle + half, std::f64::consts::PI, lw);
        }
    }

    pub fn draw_circle(&mut self, center: V2, radius: f64) {
        if self.fill && radius > 0.0 {
            self.emit(Shape::Circle { center, radius: radius.round() as i32 });
        }
        if self.stroke {
            let lw = self.line_width;
            if lw <= OUTLINE_WIDTH {
                self.stroke_arc(center, radius, 0.0, std::f64::consts::TAU, lw);
            } else {
                self.emit(Shape::Ring { center, radius: radius.round() as i32, width: lw.round() as i32 });
            }
        }
    }

    pub fn draw_arc(&mut self, center: V2, radius: f64, start: f64, sweep: f64) {
        if self.fill {
            let n = ((sweep.abs() / std::f64::consts::TAU) * 64.0).ceil().max(4.0) as usize;
            let c = (f64::from(center.x), f64::from(center.y));
            let mut outline = vec![center];
            for i in 0..=n {
                let a = start + sweep * i as f64 / n as f64;
                outline.push(v(c.0 + radius * a.cos(), c.1 + radius * a.sin()));
            }
            self.emit(Shape::Polygon { outline, holes: Vec::new() });
        }
        if self.stroke {
            let lw = self.line_width;
            self.stroke_arc(center, radius, start, sweep, lw);
        }
    }

    pub fn draw_arc_segment(&mut self, center: V2, radius: f64, start: f64, sweep: f64, width: f64) {
        if self.fill {
            self.stroke_arc(center, radius, start, sweep, width.max(OUTLINE_WIDTH + 1.0));
        } else if self.stroke {
            let lw = self.line_width;
            let r = width / 2.0;
            self.stroke_arc(center, radius + r, start, sweep, lw);
            if radius - r > 0.0 {
                self.stroke_arc(center, radius - r, start, sweep, lw);
            }
            let c = (f64::from(center.x), f64::from(center.y));
            for (a, dir) in [(start, -1.0), (start + sweep, 1.0)] {
                let end = v(c.0 + radius * a.cos(), c.1 + radius * a.sin());
                let base = a + if sweep >= 0.0 { 0.0 } else { std::f64::consts::PI };
                let cap = if dir > 0.0 { base } else { base + std::f64::consts::PI };
                self.stroke_arc(end, r, cap - std::f64::consts::FRAC_PI_2, std::f64::consts::PI, lw);
            }
        }
    }

    pub fn draw_rectangle(&mut self, a: V2, b: V2) {
        let corners = [a, V2::new(b.x, a.y), b, V2::new(a.x, b.y)];
        if self.fill {
            let center = V2::new(((i64::from(a.x) + i64::from(b.x)) / 2) as i32, ((i64::from(a.y) + i64::from(b.y)) / 2) as i32);
            let size = V2::new((b.x - a.x).abs(), (b.y - a.y).abs());
            self.emit(Shape::Rect { center, size, rotation: 0.0 });
        }
        if self.stroke {
            let lw = self.line_width;
            for i in 0..4 {
                self.stroke_line(corners[i], corners[(i + 1) % 4], lw);
            }
        }
    }

    pub fn draw_polygon_points(&mut self, points: &[V2]) {
        if points.len() < 2 {
            return;
        }
        if self.fill && points.len() > 2 {
            self.emit(Shape::Polygon { outline: points.to_vec(), holes: Vec::new() });
        }
        if self.stroke {
            let lw = self.line_width;
            for i in 0..points.len() {
                self.stroke_line(points[i], points[(i + 1) % points.len()], lw);
            }
        }
    }

    pub fn draw_poly_set(&mut self, set: &ShapePolySet) {
        for i in 0..set.outline_count() {
            let outline: Vec<V2> = set.coutline(i).cpoints().to_vec();
            if self.fill && outline.len() > 2 {
                let holes = (0..set.hole_count(i)).map(|h| set.chole(i, h).cpoints().to_vec()).collect();
                self.emit(Shape::Polygon { outline: outline.clone(), holes });
            }
            if self.stroke {
                self.draw_polyline(&outline, true);
                for h in 0..set.hole_count(i) {
                    let hole = set.chole(i, h).cpoints().to_vec();
                    self.draw_polyline(&hole, true);
                }
            }
        }
    }

    pub fn draw_polyline(&mut self, points: &[V2], closed: bool) {
        let lw = self.line_width;
        for &[a, b] in points.array_windows() {
            self.stroke_line(a, b, lw);
        }
        if closed && points.len() > 2 {
            self.stroke_line(points[points.len() - 1], points[0], lw);
        }
    }

    pub fn draw_segment_chain(&mut self, points: &[V2], closed: bool, width: f64) {
        for &[a, b] in points.array_windows() {
            self.draw_segment(a, b, width);
        }
        if closed && points.len() > 2 {
            self.draw_segment(points[points.len() - 1], points[0], width);
        }
    }
}
