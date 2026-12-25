// Port of KiCad 10.0.8 thirdparty/nanosvg/nanosvg.cpp (nsvg__xform*, nsvg__evalBezier, nsvg__curveBounds).

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub fn new(x: f32, y: f32) -> Point {
        Point { x, y }
    }
}

pub type Curve = [Point; 4];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bounds {
    pub min: Point,
    pub max: Point,
}

impl Bounds {
    pub(super) fn union(self, other: Bounds) -> Bounds {
        let (min, max) = (self.min, self.max);
        Bounds { min: Point::new(min.x.min(other.min.x), min.y.min(other.min.y)), max: Point::new(max.x.max(other.max.x), max.y.max(other.max.y)) }
    }

    fn contains(&self, pt: Point) -> bool {
        pt.x >= self.min.x && pt.x <= self.max.x && pt.y >= self.min.y && pt.y <= self.max.y
    }
}

#[derive(Clone, Copy)]
pub(super) struct Xform {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub e: f32,
    pub f: f32,
}

impl Xform {
    pub const IDENTITY: Xform = Xform::linear(1.0, 0.0, 0.0, 1.0);

    const fn linear(a: f32, b: f32, c: f32, d: f32) -> Xform {
        Xform { a, b, c, d, e: 0.0, f: 0.0 }
    }

    pub fn translation(tx: f32, ty: f32) -> Xform {
        Xform { e: tx, f: ty, ..Xform::IDENTITY }
    }

    pub fn scale(sx: f32, sy: f32) -> Xform {
        Xform::linear(sx, 0.0, 0.0, sy)
    }

    pub fn skew_x(a: f32) -> Xform {
        Xform::linear(1.0, 0.0, a.tan(), 1.0)
    }

    pub fn skew_y(a: f32) -> Xform {
        Xform::linear(1.0, a.tan(), 0.0, 1.0)
    }

    pub fn rotation(a: f32) -> Xform {
        let (cs, sn) = (a.cos(), a.sin());
        Xform::linear(cs, sn, -sn, cs)
    }

    pub fn then(&self, s: &Xform) -> Xform {
        Xform {
            a: self.a * s.a + self.b * s.c,
            b: self.a * s.b + self.b * s.d,
            c: self.c * s.a + self.d * s.c,
            d: self.c * s.b + self.d * s.d,
            e: self.e * s.a + self.f * s.c + s.e,
            f: self.e * s.b + self.f * s.d + s.f,
        }
    }

    pub fn point(&self, x: f32, y: f32) -> Point {
        Point::new(x * self.a + y * self.c + self.e, x * self.b + y * self.d + self.f)
    }

    pub fn vec(&self, x: f32, y: f32) -> Point {
        Point::new(x * self.a + y * self.c, x * self.b + y * self.d)
    }
}

const EPSILON: f64 = 1e-12;

fn eval_bezier(t: f64, p0: f64, p1: f64, p2: f64, p3: f64) -> f64 {
    let it = 1.0 - t;
    it * it * it * p0 + 3.0 * it * it * t * p1 + 3.0 * it * t * t * p2 + t * t * t * p3
}

fn extend_axis(curve: [f32; 4], low: &mut f32, high: &mut f32) {
    let [p0, p1, p2, p3] = curve.map(f64::from);
    let a = -3.0 * p0 + 9.0 * p1 - 9.0 * p2 + 3.0 * p3;
    let b = 6.0 * p0 - 12.0 * p1 + 6.0 * p2;
    let c = 3.0 * p1 - 3.0 * p0;
    let mut merge = |t: f64| {
        if t > EPSILON && t < 1.0 - EPSILON {
            let v = eval_bezier(t, p0, p1, p2, p3) as f32;
            *low = low.min(v);
            *high = high.max(v);
        }
    };
    if a.abs() < EPSILON {
        if b.abs() > EPSILON {
            merge(-c / b);
        }
        return;
    }
    let b2ac = b * b - 4.0 * c * a;
    if b2ac > EPSILON {
        for sign in [1.0, -1.0] {
            merge((-b + sign * b2ac.sqrt()) / (2.0 * a));
        }
    }
}

pub(super) fn curve_bounds(curve: &Curve) -> Bounds {
    let [p0, p1, p2, p3] = *curve;
    let mut bounds = Bounds { min: Point::new(p0.x.min(p3.x), p0.y.min(p3.y)), max: Point::new(p0.x.max(p3.x), p0.y.max(p3.y)) };
    if !(bounds.contains(p1) && bounds.contains(p2)) {
        extend_axis(curve.map(|p| p.x), &mut bounds.min.x, &mut bounds.max.x);
        extend_axis(curve.map(|p| p.y), &mut bounds.min.y, &mut bounds.max.y);
    }
    bounds
}
