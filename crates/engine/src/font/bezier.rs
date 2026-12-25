// Port of KiCad 10.0.8 libs/kimath/src/bezier_curves.cpp (BEZIER_POLY::GetPoly for double points).
use crate::geom::{V2, V2D};

fn sub(a: V2D, b: V2D) -> V2D {
    V2D::new(a.x - b.x, a.y - b.y)
}

fn add_scaled(a: V2D, t: f64, delta: V2D) -> V2D {
    V2D::new(a.x + t * delta.x, a.y + t * delta.y)
}

fn cross(a: V2D, b: V2D) -> f64 {
    a.x * b.y - a.y * b.x
}

fn dot(a: V2D, b: V2D) -> f64 {
    a.x * b.x + a.y * b.y
}

fn squared_norm(a: V2D) -> f64 {
    a.x * a.x + a.y * a.y
}

fn approx_int(x: f64) -> f64 {
    let d = 0.6744897501960817_f64;
    let d4 = d * d * d * d;
    x / (1.0 - d + (d4 + x * x * 0.25).powf(0.25))
}

fn approx_inv_int(x: f64) -> f64 {
    let p = 0.39538816_f64;
    x * (1.0 - p + (p * p + 0.25 * x * x).sqrt())
}

fn in_range(t: f64) -> bool {
    t > 0.0 && t < 1.0
}

enum Inflections {
    None,
    One(f64),
    Two(f64),
}

#[derive(Clone, Copy)]
struct Cubic([V2D; 4]);

impl Cubic {
    fn is_nan(&self) -> bool {
        self.0.iter().any(|p| p.x.is_nan() || p.y.is_nan())
    }

    fn end(&self) -> V2D {
        let [.., end] = self.0;
        end
    }

    fn is_flat(&self, max_error: f64) -> bool {
        let [p0, p1, p2, p3] = self.0;
        let delta = sub(p3, p0);
        let cross1 = cross(delta, sub(p1, p0));
        let cross2 = cross(delta, sub(p2, p0));
        let inv_delta_sq = 1.0 / squared_norm(delta);
        let d1 = cross1 * cross1 * inv_delta_sq;
        let d2 = cross2 * cross2 * inv_delta_sq;
        let factor = if cross1 * cross2 > 0.0 { 3.0 / 4.0 } else { 4.0 / 9.0 };
        let f2 = factor * factor;
        let tol = max_error * max_error;
        d1 * f2 <= tol && d2 * f2 <= tol
    }

    fn number_of_inflection_points(&self) -> i32 {
        let [p0, p1, p2, p3] = self.0;
        let d21 = sub(p1, p0);
        let d32 = sub(p2, p1);
        let d43 = sub(p3, p2);
        let cross1 = cross(d21, d32) * cross(d32, d43);
        let cross2 = cross(d21, d32) * cross(d21, d43);
        if cross1 < 0.0 {
            return 1;
        } else if cross2 > 0.0 {
            return 0;
        }
        let b1 = dot(d21, d32) > 0.0;
        let b2 = dot(d32, d43) > 0.0;
        if b1 ^ b2 { 0 } else { -1 }
    }

    fn third_control_point_deviation(&self) -> f64 {
        let [p0, p1, p2, _] = self.0;
        let len_sq = squared_norm(sub(p1, p0));
        if len_sq < 1e-6 {
            return 0.0;
        }
        let len = len_sq.sqrt();
        let r = (p1.y - p0.y) / len;
        let s = (p0.x - p1.x) / len;
        let u = (p1.x * p0.y - p0.x * p1.y) / len;
        (r * p2.x + s * p2.y + u).abs()
    }

    fn subdivide(&self, t: f64) -> (Cubic, Cubic) {
        let [p0, p1, p2, p3] = self.0;
        let left_ctrl1 = add_scaled(p0, t, sub(p1, p0));
        let tmp = add_scaled(p1, t, sub(p2, p1));
        let left_ctrl2 = add_scaled(left_ctrl1, t, sub(tmp, left_ctrl1));
        let right_ctrl2 = add_scaled(p2, t, sub(p3, p2));
        let right_ctrl1 = add_scaled(tmp, t, sub(right_ctrl2, tmp));
        let shared = add_scaled(left_ctrl2, t, sub(right_ctrl1, left_ctrl2));
        (Cubic([p0, left_ctrl1, left_ctrl2, shared]), Cubic([shared, right_ctrl1, right_ctrl2, p3]))
    }

    fn recursive_segmentation(self, output: &mut Vec<V2D>, threshold: f64) {
        let mut stack = vec![self];
        while let Some(bezier) = stack.pop() {
            let [start, .., end] = bezier.0;
            if end == start {
                continue;
            }
            if bezier.is_flat(threshold) {
                output.push(end);
            } else {
                let (left, right) = bezier.subdivide(0.5);
                stack.extend([right, left]);
            }
        }
    }

    fn find_inflection_points(&self) -> Inflections {
        let [p0, p1, p2, p3] = self.0;
        let a = V2D::new(-p0.x + 3.0 * p1.x - 3.0 * p2.x + p3.x, -p0.y + 3.0 * p1.y - 3.0 * p2.y + p3.y);
        let b = V2D::new(3.0 * p0.x - 6.0 * p1.x + 3.0 * p2.x, 3.0 * p0.y - 6.0 * p1.y + 3.0 * p2.y);
        let c = V2D::new(-3.0 * p0.x + 3.0 * p1.x, -3.0 * p0.y + 3.0 * p1.y);
        let qa = 3.0 * cross(a, b);
        let qb = 3.0 * cross(a, c);
        let qc = cross(b, c);
        let r2 = qb * qb - 4.0 * qa * qc;
        if r2 < 0.0 || r2.is_nan() || qa == 0.0 {
            return Inflections::None;
        }
        let r = r2.sqrt();
        let t1 = (-qb + r) / (2.0 * qa);
        let t2 = (-qb - r) / (2.0 * qa);
        match (in_range(t1), in_range(t2)) {
            (true, true) if (t2 - t1).abs() > 0.00001 => Inflections::Two(t1.min(t2)),
            (true, true) => Inflections::One(t1.min(t2)),
            (true, false) => Inflections::One(t1),
            (false, true) => Inflections::One(t2),
            (false, false) => Inflections::None,
        }
    }

    fn cubic_parabolic_approx(self, output: &mut Vec<V2D>, max_error: f64) {
        let mut current = self;
        while !current.is_nan() {
            if current.is_flat(max_error) {
                output.push(current.end());
                break;
            }
            let d = current.third_control_point_deviation();
            let t = 2.0 * (max_error / (3.0 * d)).sqrt();
            if t > 1.0 {
                current.recursive_segmentation(output, max_error);
                break;
            }
            let (first, rest) = current.subdivide(t);
            if first.is_flat(max_error) {
                output.push(first.end());
            } else {
                first.recursive_segmentation(output, max_error);
            }
            current = rest;
        }
    }
}

fn positive_error(max_error: f64) -> f64 {
    if max_error <= 0.0 { 10.0 } else { max_error }
}

pub fn quad_poly([p0, p1, p2]: [V2D; 3], max_error: f64) -> Vec<V2D> {
    let ddx = 2.0 * p1.x - p0.x - p2.x;
    let ddy = 2.0 * p1.y - p0.y - p2.y;
    let u0 = (p1.x - p0.x) * ddx + (p1.y - p0.y) * ddy;
    let u2 = (p2.x - p1.x) * ddx + (p2.y - p1.y) * ddy;
    let cross = (p2.x - p0.x) * ddy - (p2.y - p0.y) * ddx;
    let x0 = u0 / cross;
    let x2 = u2 / cross;
    let scale = cross.abs() / (ddx.hypot(ddy) * (x2 - x0).abs());
    let a0 = approx_int(x0);
    let a2 = approx_int(x2);
    let count = (0.5 * (a2 - a0).abs() * (scale / positive_error(max_error)).sqrt()).ceil();
    let n = if count.is_finite() && count < f64::from(i32::MAX) { count as i32 } else { 0 };
    let v0 = approx_inv_int(a0);
    let v2 = approx_inv_int(a2);
    let mut output = vec![p0];
    output.extend((0..n).map(|ii| {
        let u = approx_inv_int(a0 + (a2 - a0) * f64::from(ii) / f64::from(n));
        let t = (u - v0) / (v2 - v0);
        let omt = 1.0 - t;
        let omt2 = omt * omt;
        V2D::new(omt2 * p0.x + 2.0 * omt * t * p1.x + t * t * p2.x, omt2 * p0.y + 2.0 * omt * t * p1.y + t * t * p2.y)
    }));
    output.push(p2);
    output
}

pub fn cubic_points(points: [V2; 4], max_error: i32) -> Vec<V2> {
    cubic_poly(points.map(V2D::from), f64::from(max_error)).into_iter().map(V2D::round).collect()
}

pub fn cubic_poly(points: [V2D; 4], max_error: f64) -> Vec<V2D> {
    let max_error = positive_error(max_error);
    let [start, ..] = points;
    let bezier = Cubic(points);
    let mut output = vec![start];
    if bezier.number_of_inflection_points() == 0 {
        bezier.cubic_parabolic_approx(&mut output, max_error);
        return output;
    }
    match bezier.find_inflection_points() {
        Inflections::Two(t1) => {
            let (sub1, tmp1) = bezier.subdivide(t1);
            sub1.cubic_parabolic_approx(&mut output, max_error);
            match tmp1.find_inflection_points() {
                Inflections::None => output.push(tmp1.end()),
                Inflections::One(t1) | Inflections::Two(t1) => {
                    let (sub2, sub3) = tmp1.subdivide(t1);
                    sub2.recursive_segmentation(&mut output, max_error);
                    sub3.cubic_parabolic_approx(&mut output, max_error);
                }
            }
        }
        Inflections::One(t1) => {
            let (sub1, sub2) = bezier.subdivide(t1);
            sub1.cubic_parabolic_approx(&mut output, max_error);
            sub2.cubic_parabolic_approx(&mut output, max_error);
        }
        Inflections::None => bezier.cubic_parabolic_approx(&mut output, max_error),
    }
    output
}
