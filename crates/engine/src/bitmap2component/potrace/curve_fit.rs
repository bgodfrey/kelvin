// Port of KiCad 10.0.8 thirdparty/potrace/src/trace.cpp (stages 4 and 5: smoothing, corner analysis and curve optimization).

use super::trace::{ddenom, dpara, interval, sign_f};
use super::{DPoint, Segment};

const COS179: f64 = -0.999847695156;

fn cprod(p0: DPoint, p1: DPoint, p2: DPoint, p3: DPoint) -> f64 {
    let (x1, y1, x2, y2) = (p1.x - p0.x, p1.y - p0.y, p3.x - p2.x, p3.y - p2.y);
    x1 * y2 - x2 * y1
}

fn iprod(p0: DPoint, p1: DPoint, p2: DPoint) -> f64 {
    let (x1, y1, x2, y2) = (p1.x - p0.x, p1.y - p0.y, p2.x - p0.x, p2.y - p0.y);
    x1 * x2 + y1 * y2
}

fn iprod1(p0: DPoint, p1: DPoint, p2: DPoint, p3: DPoint) -> f64 {
    let (x1, y1, x2, y2) = (p1.x - p0.x, p1.y - p0.y, p3.x - p2.x, p3.y - p2.y);
    x1 * x2 + y1 * y2
}

fn ddist(p: DPoint, q: DPoint) -> f64 {
    ((p.x - q.x) * (p.x - q.x) + (p.y - q.y) * (p.y - q.y)).sqrt()
}

fn bezier(t: f64, p0: DPoint, p1: DPoint, p2: DPoint, p3: DPoint) -> DPoint {
    let s = 1.0 - t;
    DPoint {
        x: s * s * s * p0.x + 3.0 * (s * s * t) * p1.x + 3.0 * (t * t * s) * p2.x + t * t * t * p3.x,
        y: s * s * s * p0.y + 3.0 * (s * s * t) * p1.y + 3.0 * (t * t * s) * p2.y + t * t * t * p3.y,
    }
}

fn tangent(p0: DPoint, p1: DPoint, p2: DPoint, p3: DPoint, q0: DPoint, q1: DPoint) -> f64 {
    let a_ = cprod(p0, p1, q0, q1);
    let b_ = cprod(p1, p2, q0, q1);
    let c_ = cprod(p2, p3, q0, q1);
    let a = a_ - 2.0 * b_ + c_;
    let b = -2.0 * a_ + 2.0 * b_;
    let c = a_;
    let d = b * b - 4.0 * a * c;
    if a == 0.0 || d < 0.0 {
        return -1.0;
    }
    let s = d.sqrt();
    let r1 = (-b + s) / (2.0 * a);
    let r2 = (-b - s) / (2.0 * a);
    if (0.0..=1.0).contains(&r1) {
        r1
    } else if (0.0..=1.0).contains(&r2) {
        r2
    } else {
        -1.0
    }
}

#[derive(Clone, Copy)]
pub(super) struct Node {
    vertex: DPoint,
    alpha: f64,
    pub(super) segment: Segment,
}

pub(super) fn smooth(vertex: &[DPoint], alphamax: f64) -> Vec<Node> {
    let around = vertex.iter().skip(vertex.len() - 1).chain(vertex);
    let after = vertex.iter().cycle().skip(1);
    around
        .zip(vertex)
        .zip(after)
        .map(|((&before, &vertex), &next)| {
            let end = interval(0.5, next, vertex);
            let denom = ddenom(before, next);
            let alpha = if denom != 0.0 {
                let dd = (dpara(before, vertex, next) / denom).abs();
                (if dd > 1.0 { 1.0 - 1.0 / dd } else { 0.0 }) / 0.75
            } else {
                4.0 / 3.0
            };
            if alpha >= alphamax {
                return Node { vertex, alpha, segment: Segment::Corner { vertex, end } };
            }
            let alpha = alpha.clamp(0.55, 1.0);
            let control1 = interval(0.5 + 0.5 * alpha, before, vertex);
            let control2 = interval(0.5 + 0.5 * alpha, next, vertex);
            Node { vertex, alpha, segment: Segment::Curveto { control1, control2, end } }
        })
        .collect()
}

struct Opti {
    pen: f64,
    c: (DPoint, DPoint),
}

struct Fit<'a> {
    curve: &'a [Node],
    convc: Vec<i32>,
    areac: Vec<f64>,
    opttolerance: f64,
}

impl Fit<'_> {
    fn new(curve: &[Node], opttolerance: f64) -> Fit<'_> {
        let before = curve.iter().skip(curve.len() - 1).chain(curve);
        let after = curve.iter().cycle().skip(1);
        let convc = before
            .zip(curve)
            .zip(after)
            .map(|((before, node), after)| if matches!(node.segment, Segment::Curveto { .. }) { sign_f(dpara(before.vertex, node.vertex, after.vertex)) } else { 0 })
            .collect();
        let p0 = curve[0].vertex;
        let mut area = 0.0;
        let mut areac = vec![area];
        areac.extend(curve.iter().zip(curve.iter().cycle().skip(1)).map(|(node, next)| {
            if let Segment::Curveto { end, .. } = next.segment {
                let start = node.segment.end();
                area += 0.3 * next.alpha * (4.0 - next.alpha) * dpara(start, next.vertex, end) / 2.0;
                area += dpara(p0, start, end) / 2.0;
            }
            area
        }));
        Fit { curve, convc, areac, opttolerance }
    }

    fn next(&self, k: usize) -> usize {
        (k + 1) % self.curve.len()
    }

    fn opti_penalty(&self, i: usize, j: usize) -> Option<Opti> {
        if i == j {
            return None;
        }
        let i1 = self.next(i);
        let conv = self.convc[i1];
        if conv == 0 {
            return None;
        }
        let vertex = |k: usize| self.curve[k].vertex;
        let end = |k: usize| self.curve[k].segment.end();
        let (from, from1) = (vertex(i), vertex(i1));
        let d = ddist(from, from1);
        let mut k = i1;
        while k != j {
            let k1 = self.next(k);
            let (v1, v2) = (vertex(k1), vertex(self.next(k1)));
            if self.convc[k1] != conv || sign_f(cprod(from, from1, v1, v2)) != conv || iprod1(from, from1, v1, v2) < d * ddist(v1, v2) * COS179 {
                return None;
            }
            k = k1;
        }
        let (p0, p1, p2, p3) = (end(i), from1, vertex(j), end(j));
        let mut area = self.areac[j] - self.areac[i];
        area -= dpara(vertex(0), p0, p3) / 2.0;
        if i >= j {
            area += self.areac[self.curve.len()];
        }
        let a1 = dpara(p0, p1, p2);
        let a2 = dpara(p0, p1, p3);
        let a3 = dpara(p0, p2, p3);
        let a4 = a1 + a3 - a2;
        if a2 == a1 {
            return None;
        }
        let t = a3 / (a3 - a4);
        let s = a2 / (a2 - a1);
        let a = a2 * t / 2.0;
        if a == 0.0 {
            return None;
        }
        let r = area / a;
        let alpha = 2.0 - (4.0 - r / 0.3).sqrt();
        let (p1, p2) = (interval(t * alpha, p0, p1), interval(s * alpha, p3, p2));
        let nearest = |q0: DPoint, q1: DPoint| {
            let t = tangent(p0, p1, p2, p3, q0, q1);
            if t < -0.5 {
                return None;
            }
            let d = ddist(q0, q1);
            (d != 0.0).then(|| (bezier(t, p0, p1, p2, p3), d))
        };
        let mut pen = 0.0;
        let mut k = i1;
        while k != j {
            let k1 = self.next(k);
            let (v, v1) = (vertex(k), vertex(k1));
            let (pt, d) = nearest(v, v1)?;
            let d1 = dpara(v, v1, pt) / d;
            if d1.abs() > self.opttolerance || iprod(v, v1, pt) < 0.0 || iprod(v1, v, pt) < 0.0 {
                return None;
            }
            pen += d1 * d1;
            k = k1;
        }
        let mut k = i;
        while k != j {
            let k1 = self.next(k);
            let (e, e1) = (end(k), end(k1));
            let (pt, d) = nearest(e, e1)?;
            let mut d1 = dpara(e, e1, pt) / d;
            let mut d2 = dpara(e, e1, vertex(k1)) / d;
            d2 *= 0.75 * self.curve[k1].alpha;
            if d2 < 0.0 {
                d1 = -d1;
                d2 = -d2;
            }
            if d1 < d2 - self.opttolerance {
                return None;
            }
            if d1 < d2 {
                pen += (d1 - d2) * (d1 - d2);
            }
            k = k1;
        }
        Some(Opti { pen, c: (p1, p2) })
    }
}

struct Best {
    prev: usize,
    pen: f64,
    len: usize,
    opt: Option<Opti>,
}

pub(super) fn opticurve(curve: &[Node], opttolerance: f64) -> Vec<Segment> {
    let m = curve.len();
    let fit = Fit::new(curve, opttolerance);
    let mut best = vec![Best { prev: 0, pen: 0.0, len: 0, opt: None }];
    for j in 1..=m {
        let last = &best[j - 1];
        let mut here = Best { prev: j - 1, pen: last.pen, len: last.len + 1, opt: None };
        for (i, from) in best.iter().enumerate().rev().skip(1) {
            let Some(o) = fit.opti_penalty(i, j % m) else { break };
            if here.len > from.len + 1 || (here.len == from.len + 1 && here.pen > from.pen + o.pen) {
                here = Best { prev: i, pen: from.pen + o.pen, len: from.len + 1, opt: Some(o) };
            }
        }
        best.push(here);
    }
    let mut ocurve = Vec::with_capacity(best[m].len);
    let mut j = m;
    while j > 0 {
        let segment = curve[j % m].segment;
        let node = &best[j];
        ocurve.push(match node.opt {
            Some(Opti { c: (control1, control2), .. }) => Segment::Curveto { control1, control2, end: segment.end() },
            None => segment,
        });
        j = node.prev;
    }
    ocurve.reverse();
    ocurve
}
