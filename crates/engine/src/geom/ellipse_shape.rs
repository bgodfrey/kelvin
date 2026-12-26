// Port of KiCad 11.0.0-rc1 libs/kimath/src/geometry/shape_ellipse.cpp and libs/kimath/src/geometry/ellipse.cpp.

use std::f64::consts::{PI, TAU};

use super::box2::Box2I;
use super::util::ki_round;
use super::V2;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct EllipseShape {
    pub center: V2,
    pub major: i32,
    pub minor: i32,
    pub rotation: f64,
    pub start: f64,
    pub end: f64,
}

struct Curve {
    center: V2,
    a: f64,
    b: f64,
    sin: f64,
    cos: f64,
    sweep: Option<(f64, f64)>,
}

fn sweep_range(start: f64, end: f64) -> (f64, f64) {
    let sweep = end - start;
    if !(-TAU..TAU).contains(&sweep) || sweep == -TAU {
        (start, start + TAU)
    } else if end < start {
        (start, end + TAU)
    } else {
        (start, end)
    }
}

fn add(a: V2, x: f64, y: f64) -> V2 {
    V2::new(a.x.wrapping_add(ki_round(x)), a.y.wrapping_add(ki_round(y)))
}

impl EllipseShape {
    pub fn normalized(&self, arc: bool) -> EllipseShape {
        let mut shape = EllipseShape { major: self.major.max(1), minor: self.minor.max(1), ..*self };
        if shape.major < shape.minor {
            std::mem::swap(&mut shape.major, &mut shape.minor);
            shape.rotation += 90.0;
            if arc {
                shape.start -= 90.0;
                shape.end -= 90.0;
            }
        }
        shape
    }

    fn curve(&self, arc: bool) -> Curve {
        let shape = self.normalized(arc);
        let rad = shape.rotation.to_radians();
        Curve {
            center: shape.center,
            a: f64::from(shape.major),
            b: f64::from(shape.minor),
            sin: rad.sin(),
            cos: rad.cos(),
            sweep: arc.then(|| sweep_range(shape.start.to_radians(), shape.end.to_radians())),
        }
    }

    pub fn point_at(&self, degrees: f64) -> V2 {
        let (t, r) = (degrees.to_radians(), self.rotation.to_radians());
        let (x, y) = (f64::from(self.major) * t.cos(), f64::from(self.minor) * t.sin());
        add(self.center, x * r.cos() - y * r.sin(), x * r.sin() + y * r.cos())
    }

    pub fn major_end(&self) -> V2 {
        let r = self.rotation.to_radians();
        add(self.center, f64::from(self.major) * r.cos(), f64::from(self.major) * r.sin())
    }

    pub fn mirror(&mut self, centre: V2, left_right: bool) {
        if left_right {
            self.center.x = 2i32.wrapping_mul(centre.x).wrapping_sub(self.center.x);
        } else {
            self.center.y = 2i32.wrapping_mul(centre.y).wrapping_sub(self.center.y);
        }
        self.rotation = -self.rotation;
        let (start, end) = (self.start, self.end);
        if left_right {
            (self.start, self.end) = (180.0 - end, 180.0 - start);
        } else {
            (self.start, self.end) = (-end, -start);
        }
    }

    pub fn polyline(&self, arc: bool, max_error: i32) -> Vec<V2> {
        let curve = self.curve(arc);
        let max_error = f64::from(max_error.max(1));
        let (t0, t1) = curve.sweep.unwrap_or((0.0, TAU));
        let (first, last) = (curve.eval(t0), curve.eval(t1));
        let mut out = vec![first];
        curve.subdivide((t0, first), (t1, last), max_error * max_error, 20, &mut out);
        if !arc && out.len() > 1 && out.first() == out.last() {
            out.pop();
        }
        out
    }

    pub fn bounding_box(&self, arc: bool) -> Box2I {
        let curve = self.curve(arc);
        let Curve { a, b, sin, cos, .. } = curve;
        let c = curve.center;
        if !arc {
            let dx = (a * a * cos * cos + b * b * sin * sin).sqrt().ceil() as i32;
            let dy = (a * a * sin * sin + b * b * cos * cos).sqrt().ceil() as i32;
            return Box2I::by_corners(V2::new(c.x.wrapping_sub(dx), c.y.wrapping_sub(dy)), V2::new(c.x.wrapping_add(dx), c.y.wrapping_add(dy)));
        }
        let eval = |theta: f64| {
            let (st, ct) = theta.sin_cos();
            (a * ct * cos - b * st * sin, a * ct * sin + b * st * cos)
        };
        let (t0, t1) = curve.sweep.unwrap_or((0.0, TAU));
        let (p0, p1) = (eval(t0), eval(t1));
        let (mut min_x, mut max_x, mut min_y, mut max_y) = (p0.0.min(p1.0), p0.0.max(p1.0), p0.1.min(p1.1), p0.1.max(p1.1));
        let theta_x = (-b * sin).atan2(a * cos);
        let theta_y = (b * cos).atan2(a * sin);
        for t in [theta_x, theta_x + PI, theta_y, theta_y + PI] {
            if curve.in_sweep(t) {
                let p = eval(t);
                (min_x, max_x, min_y, max_y) = (min_x.min(p.0), max_x.max(p.0), min_y.min(p.1), max_y.max(p.1));
            }
        }
        Box2I::by_corners(
            V2::new(c.x.wrapping_add(min_x.floor() as i32), c.y.wrapping_add(min_y.floor() as i32)),
            V2::new(c.x.wrapping_add(max_x.ceil() as i32), c.y.wrapping_add(max_y.ceil() as i32)),
        )
    }

    pub fn length(&self, arc: bool) -> f64 {
        let curve = self.curve(arc);
        let (a, b) = (curve.a, curve.b);
        let Some((t0, t1)) = curve.sweep else {
            let h = (a - b) / (a + b);
            let h2 = h * h;
            return PI * (a + b) * (1.0 + 3.0 * h2 / (10.0 + (4.0 - 3.0 * h2).sqrt()));
        };
        let f = |theta: f64| {
            let (s, c) = theta.sin_cos();
            (a * a * s * s + b * b * c * c).sqrt()
        };
        let (fa, fb, fm) = (f(t0), f(t1), f(0.5 * (t0 + t1)));
        let whole = (t1 - t0) * (fa + 4.0 * fm + fb) / 6.0;
        simpson(&f, t0, t1, 1e-9, whole, (fa, fb, fm), 20)
    }

    pub fn squared_distance(&self, arc: bool, p: V2, outline_only: bool) -> f64 {
        let curve = self.curve(arc);
        let local = curve.to_local(p);
        if !arc && !outline_only && local.0 * local.0 / (curve.a * curve.a) + local.1 * local.1 / (curve.b * curve.b) <= 1.0 {
            return 0.0;
        }
        let closest = curve.closest_local(local);
        let (dx, dy) = (closest.0 - local.0, closest.1 - local.1);
        dx * dx + dy * dy
    }
}

fn simpson(f: &impl Fn(f64) -> f64, a: f64, b: f64, tol: f64, whole: f64, (fa, fb, fm): (f64, f64, f64), depth: u32) -> f64 {
    let m = 0.5 * (a + b);
    let (flm, frm) = (f(0.5 * (a + m)), f(0.5 * (m + b)));
    let left = (m - a) * (fa + 4.0 * flm + fm) / 6.0;
    let right = (b - m) * (fm + 4.0 * frm + fb) / 6.0;
    let diff = left + right - whole;
    if depth == 0 || diff.abs() < 15.0 * tol {
        return left + right + diff / 15.0;
    }
    simpson(f, a, m, 0.5 * tol, left, (fa, fm, flm), depth - 1) + simpson(f, m, b, 0.5 * tol, right, (fm, fb, frm), depth - 1)
}

impl Curve {
    fn eval(&self, theta: f64) -> V2 {
        let (st, ct) = theta.sin_cos();
        let (x, y) = (self.a * ct, self.b * st);
        V2::new(
            ki_round(f64::from(self.center.x) + (x * self.cos - y * self.sin)),
            ki_round(f64::from(self.center.y) + (x * self.sin + y * self.cos)),
        )
    }

    fn subdivide(&self, (t0, p0): (f64, V2), (t1, p1): (f64, V2), max_error_sq: f64, depth: u32, out: &mut Vec<V2>) {
        if depth == 0 {
            out.push(p1);
            return;
        }
        let tm = 0.5 * (t0 + t1);
        let pm = self.eval(tm);
        let ex = f64::from(pm.x) - 0.5 * (f64::from(p0.x) + f64::from(p1.x));
        let ey = f64::from(pm.y) - 0.5 * (f64::from(p0.y) + f64::from(p1.y));
        if ex * ex + ey * ey <= max_error_sq {
            out.push(p1);
            return;
        }
        self.subdivide((t0, p0), (tm, pm), max_error_sq, depth - 1, out);
        self.subdivide((tm, pm), (t1, p1), max_error_sq, depth - 1, out);
    }

    fn in_sweep(&self, angle: f64) -> bool {
        let (start, end) = self.sweep.unwrap_or((0.0, TAU));
        let mut t = angle;
        while t < start {
            t += TAU;
        }
        while t >= start + TAU {
            t -= TAU;
        }
        t <= end
    }

    fn to_local(&self, p: V2) -> (f64, f64) {
        let dx = f64::from(p.x) - f64::from(self.center.x);
        let dy = f64::from(p.y) - f64::from(self.center.y);
        (dx * self.cos + dy * self.sin, -dx * self.sin + dy * self.cos)
    }

    fn closest_local(&self, (lx, ly): (f64, f64)) -> (f64, f64) {
        let (a, b) = (self.a, self.b);
        let (y0, y1) = (lx.abs(), ly.abs());
        let (x0, x1) = if y1 > 0.0 {
            if y0 > 0.0 {
                let (z0, z1) = (y0 / a, y1 / b);
                let g = z0 * z0 + z1 * z1 - 1.0;
                if g != 0.0 {
                    let r0 = (a / b) * (a / b);
                    let n0 = r0 * z0;
                    let mut s0 = z1 - 1.0;
                    let mut s1 = if g < 0.0 { 0.0 } else { (n0 * n0 + z1 * z1).sqrt() - 1.0 };
                    let mut s = 0.0;
                    for _ in 0..64 {
                        s = 0.5 * (s0 + s1);
                        if s == s0 || s == s1 {
                            break;
                        }
                        let (ratio0, ratio1) = (n0 / (s + r0), z1 / (s + 1.0));
                        let gs = ratio0 * ratio0 + ratio1 * ratio1 - 1.0;
                        if gs > 0.0 {
                            s0 = s;
                        } else if gs < 0.0 {
                            s1 = s;
                        } else {
                            break;
                        }
                    }
                    (r0 * y0 / (s + r0), y1 / (s + 1.0))
                } else {
                    (y0, y1)
                }
            } else {
                (0.0, b)
            }
        } else {
            let (numer, denom) = (a * y0, a * a - b * b);
            if numer < denom {
                let xde = numer / denom;
                (a * xde, b * (1.0 - xde * xde).max(0.0).sqrt())
            } else {
                (a, 0.0)
            }
        };
        let closest = (if lx < 0.0 { -x0 } else { x0 }, if ly < 0.0 { -x1 } else { x1 });
        let Some((start, end)) = self.sweep else { return closest };
        if self.in_sweep((closest.1 / b).atan2(closest.0 / a)) {
            return closest;
        }
        let at = |theta: f64| (a * theta.cos(), b * theta.sin());
        let (from, to) = (at(start), at(end));
        let squared = |p: (f64, f64)| (lx - p.0).powi(2) + (ly - p.1).powi(2);
        if squared(from) <= squared(to) { from } else { to }
    }
}
