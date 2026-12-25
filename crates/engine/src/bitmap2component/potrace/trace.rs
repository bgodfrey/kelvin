// Port of KiCad 10.0.8 thirdparty/potrace/src/trace.cpp (stages 1 to 3: straight subpaths, optimal polygon, vertex adjustment) and include/auxiliary.h.

use std::ops::{Add, Mul, Sub};

use super::{DPoint, Params, PrivPath, Segment, Sign, curve_fit};

const INFTY: i64 = 10_000_000;

pub(super) fn sign_f(x: f64) -> i32 {
    if x > 0.0 {
        1
    } else if x < 0.0 {
        -1
    } else {
        0
    }
}

pub(super) fn interval(lambda: f64, a: DPoint, b: DPoint) -> DPoint {
    DPoint { x: a.x + lambda * (b.x - a.x), y: a.y + lambda * (b.y - a.y) }
}

pub(super) fn dpara(p0: DPoint, p1: DPoint, p2: DPoint) -> f64 {
    let (x1, y1, x2, y2) = (p1.x - p0.x, p1.y - p0.y, p2.x - p0.x, p2.y - p0.y);
    x1 * y2 - x2 * y1
}

pub(super) fn ddenom(p0: DPoint, p2: DPoint) -> f64 {
    let ry = f64::from(sign_f(p2.x - p0.x));
    let rx = -f64::from(sign_f(p2.y - p0.y));
    ry * (p2.x - p0.x) - rx * (p2.y - p0.y)
}

fn cyclic(a: usize, b: usize, c: usize) -> bool {
    if a <= c { a <= b && b < c } else { a <= b || b < c }
}

#[derive(Clone, Copy, Default)]
struct Sums {
    x: f64,
    y: f64,
    x2: f64,
    xy: f64,
    y2: f64,
}

impl Add for Sums {
    type Output = Sums;

    fn add(self, o: Sums) -> Sums {
        Sums { x: self.x + o.x, y: self.y + o.y, x2: self.x2 + o.x2, xy: self.xy + o.xy, y2: self.y2 + o.y2 }
    }
}

impl Sub for Sums {
    type Output = Sums;

    fn sub(self, o: Sums) -> Sums {
        Sums { x: self.x - o.x, y: self.y - o.y, x2: self.x2 - o.x2, xy: self.xy - o.xy, y2: self.y2 - o.y2 }
    }
}

impl Mul<Sums> for f64 {
    type Output = Sums;

    fn mul(self, o: Sums) -> Sums {
        Sums { x: self * o.x, y: self * o.y, x2: self * o.x2, xy: self * o.xy, y2: self * o.y2 }
    }
}

struct PathSums<'a> {
    pt: &'a [(i32, i32)],
    origin: (i32, i32),
    sums: Vec<Sums>,
}

impl PathSums<'_> {
    fn calc_sums(pt: &[(i32, i32)]) -> PathSums<'_> {
        let origin = pt[0];
        let mut total = Sums::default();
        let mut sums = vec![total];
        sums.extend(pt.iter().map(|&(x, y)| {
            let (x, y) = (f64::from(x - origin.0), f64::from(y - origin.1));
            total = total + Sums { x, y, x2: x * x, xy: x * y, y2: y * y };
            total
        }));
        PathSums { pt, origin, sums }
    }

    fn between(&self, i: usize, j: usize) -> (Sums, f64) {
        let n = self.pt.len();
        let turns = if j >= n { 1.0 } else { 0.0 };
        (self.sums[j % n + 1] - self.sums[i] + turns * self.sums[n], (j + 1 - i) as f64)
    }

    fn pointslope(&self, i: usize, j: usize) -> (DPoint, DPoint) {
        let (Sums { x, y, x2, xy, y2 }, k) = self.between(i, j);
        let ctr = DPoint { x: x / k, y: y / k };
        let mut a = (x2 - x * x / k) / k;
        let b = (xy - x * y / k) / k;
        let mut c = (y2 - y * y / k) / k;
        let lambda2 = (a + c + ((a - c) * (a - c) + 4.0 * b * b).sqrt()) / 2.0;
        a -= lambda2;
        c -= lambda2;
        let (x, y) = if a.abs() >= c.abs() { (-b, a) } else { (-c, b) };
        let l = if a.abs() >= c.abs() { (a * a + b * b).sqrt() } else { (c * c + b * b).sqrt() };
        (ctr, if l == 0.0 { DPoint::default() } else { DPoint { x: x / l, y: y / l } })
    }

    fn penalty3(&self, i: usize, j: usize) -> f64 {
        let (Sums { x, y, x2, xy, y2 }, k) = self.between(i, j);
        let (from, to) = (self.pt[i], self.pt[j % self.pt.len()]);
        let px = f64::from(from.0 + to.0) / 2.0 - f64::from(self.origin.0);
        let py = f64::from(from.1 + to.1) / 2.0 - f64::from(self.origin.1);
        let ey = f64::from(to.0 - from.0);
        let ex = -f64::from(to.1 - from.1);
        let a = (x2 - 2.0 * x * px) / k + px * px;
        let b = (xy - x * py - y * px) / k + px * py;
        let c = (y2 - 2.0 * y * py) / k + py * py;
        let s = ex * ex * a + 2.0 * ex * ey * b + ey * ey * c;
        s.sqrt()
    }
}

#[derive(Clone, Copy, Default)]
struct QuadForm {
    xx: f64,
    xy: f64,
    yy: f64,
    xw: f64,
    yw: f64,
    ww: f64,
}

impl QuadForm {
    fn through(point: DPoint, normal: DPoint, d: f64) -> QuadForm {
        let DPoint { x, y } = normal;
        let w = -y * point.y - x * point.x;
        QuadForm { xx: x * x / d, xy: x * y / d, yy: y * y / d, xw: x * w / d, yw: y * w / d, ww: w * w / d }
    }

    fn at(&self, DPoint { x, y }: DPoint) -> f64 {
        x * self.xx * x + x * self.xy * y + x * self.xw + y * self.xy * x + y * self.yy * y + y * self.yw + self.xw * x + self.yw * y + self.ww
    }

    fn minimum_near(mut self, s: DPoint) -> DPoint {
        let w = loop {
            let QuadForm { xx, xy, yy, xw, yw, .. } = self;
            let det = xx * yy - xy * xy;
            if det != 0.0 {
                break DPoint { x: (-xw * yy + yw * xy) / det, y: (xw * xy - yw * xx) / det };
            }
            let v = if xx > yy {
                DPoint { x: -xy, y: xx }
            } else if yy != 0.0 {
                DPoint { x: -yy, y: xy }
            } else {
                DPoint { x: 1.0, y: 0.0 }
            };
            self = self + QuadForm::through(s, v, v.x * v.x + v.y * v.y);
        };
        if (w.x - s.x).abs() <= 0.5 && (w.y - s.y).abs() <= 0.5 {
            return w;
        }
        let mut best = s;
        let mut min = self.at(s);
        let mut offer = |w: DPoint| {
            let cand = self.at(w);
            if cand < min {
                min = cand;
                best = w;
            }
        };
        if self.xx != 0.0 {
            for z in [0.0, 1.0] {
                let y = s.y - 0.5 + z;
                let x = -(self.xy * y + self.xw) / self.xx;
                if (x - s.x).abs() <= 0.5 {
                    offer(DPoint { x, y });
                }
            }
        }
        if self.yy != 0.0 {
            for z in [0.0, 1.0] {
                let x = s.x - 0.5 + z;
                let y = -(self.xy * x + self.yw) / self.yy;
                if (y - s.y).abs() <= 0.5 {
                    offer(DPoint { x, y });
                }
            }
        }
        for l in [0.0, 1.0] {
            for k in [0.0, 1.0] {
                offer(DPoint { x: s.x - 0.5 + l, y: s.y - 0.5 + k });
            }
        }
        best
    }
}

impl Add for QuadForm {
    type Output = QuadForm;

    fn add(self, o: QuadForm) -> QuadForm {
        QuadForm { xx: self.xx + o.xx, xy: self.xy + o.xy, yy: self.yy + o.yy, xw: self.xw + o.xw, yw: self.yw + o.yw, ww: self.ww + o.ww }
    }
}

type Step = (i64, i64);

fn step(from: (i32, i32), to: (i32, i32)) -> Step {
    (i64::from(to.0) - i64::from(from.0), i64::from(to.1) - i64::from(from.1))
}

fn xprod(p1: Step, p2: Step) -> i64 {
    p1.0 * p2.1 - p1.1 * p2.0
}

fn direction((dx, dy): Step) -> usize {
    ((3 + 3 * dx.signum() + dy.signum()) / 2) as usize
}

fn pivot(pt: &[(i32, i32)], next_corner: &[usize], i: usize) -> usize {
    let n = pt.len();
    let mut seen = [false; 4];
    seen[direction(step(pt[i], pt[(i + 1) % n]))] = true;
    let (mut low, mut high) = ((0, 0), (0, 0));
    let mut k = next_corner[i];
    let mut k1 = i;
    loop {
        seen[direction(step(pt[k1], pt[k]))] = true;
        if seen == [true; 4] {
            return k1;
        }
        let cur = step(pt[i], pt[k]);
        if xprod(low, cur) < 0 || xprod(high, cur) > 0 {
            break;
        }
        let (x, y) = cur;
        if x.abs() > 1 || y.abs() > 1 {
            let off = (x + if y >= 0 && (y > 0 || x < 0) { 1 } else { -1 }, y + if x <= 0 && (x < 0 || y < 0) { 1 } else { -1 });
            if xprod(low, off) >= 0 {
                low = off;
            }
            let off = (x + if y <= 0 && (y < 0 || x < 0) { 1 } else { -1 }, y + if x >= 0 && (x > 0 || y < 0) { 1 } else { -1 });
            if xprod(high, off) <= 0 {
                high = off;
            }
        }
        k1 = k;
        k = next_corner[k1];
        if !cyclic(k, i, k1) {
            break;
        }
    }
    let (dx, dy) = step(pt[k1], pt[k]);
    let dk = (dx.signum(), dy.signum());
    let cur = step(pt[i], pt[k1]);
    let product = |p1, p2| i64::from(xprod(p1, p2) as i32);
    let (a, b) = (product(low, cur), product(low, dk));
    let (c, d) = (product(high, cur), product(high, dk));
    let mut j = if b < 0 { a.div_euclid(-b) } else { INFTY };
    if d > 0 {
        j = j.min((-c).div_euclid(d));
    }
    (k1 as i64 + j).rem_euclid(n as i64) as usize
}

fn calc_lon(pt: &[(i32, i32)]) -> Vec<usize> {
    let n = pt.len();
    let mut next_corner = vec![0; n];
    let mut k = 0;
    for (i, corner) in next_corner.iter_mut().enumerate().rev() {
        let (dx, dy) = step(pt[k], pt[i]);
        if dx != 0 && dy != 0 {
            k = i + 1;
        }
        *corner = k;
    }
    let mut lon: Vec<usize> = (0..n).map(|i| pivot(pt, &next_corner, i)).collect();
    let mut j = lon[n - 1];
    for (i, reach) in lon.iter_mut().enumerate().rev().skip(1) {
        if cyclic(i + 1, *reach, j) {
            j = *reach;
        }
        *reach = j;
    }
    for (i, reach) in lon.iter_mut().enumerate().rev() {
        if !cyclic((i + 1) % n, j, *reach) {
            break;
        }
        *reach = j;
    }
    lon
}

fn bestpolygon(path: &PathSums, lon: &[usize]) -> Vec<usize> {
    let n = lon.len();
    let clip0: Vec<usize> = (0..n)
        .map(|i| {
            let c = (lon[(i + n - 1) % n] + n - 1) % n;
            let c = if c == i { (i + 1) % n } else { c };
            if c < i { n } else { c }
        })
        .collect();
    let mut clip1 = vec![0];
    for (i, &reach) in clip0.iter().enumerate() {
        if clip1.len() <= reach {
            clip1.resize(reach + 1, i);
        }
    }
    let mut seg0 = vec![0];
    let mut i = 0;
    while i < n {
        i = clip0[i];
        seg0.push(i);
    }
    let mut seg1 = seg0.clone();
    let mut i = n;
    for earliest in seg1.iter_mut().skip(1).rev() {
        *earliest = i;
        i = clip1[i];
    }
    let mut pen = vec![0.0; n + 1];
    let mut prev = vec![0; n + 1];
    for (segment, (&last, &first)) in seg0.iter().zip(&seg1).enumerate().skip(1) {
        for i in first..=last {
            let mut best = -1.0;
            for k in (clip1[i]..=seg0[segment - 1]).rev() {
                let thispen = path.penalty3(k, i) + pen[k];
                if best < 0.0 || thispen < best {
                    prev[i] = k;
                    best = thispen;
                }
            }
            pen[i] = best;
        }
    }
    let mut po = vec![0; seg0.len() - 1];
    let mut i = n;
    let mut j = po.len();
    while i > 0 {
        i = prev[i];
        j -= 1;
        po[j] = i;
    }
    po
}

fn adjust_vertices(path: &PathSums, po: &[usize]) -> Vec<DPoint> {
    let n = path.pt.len();
    let forms: Vec<QuadForm> = po
        .iter()
        .zip(po.iter().cycle().skip(1))
        .map(|(&from, &to)| {
            let (ctr, dir) = path.pointslope(from, (to + n - from) % n + from);
            let d = dir.x * dir.x + dir.y * dir.y;
            if d == 0.0 { QuadForm::default() } else { QuadForm::through(ctr, DPoint { x: dir.y, y: -dir.x }, d) }
        })
        .collect();
    let (x0, y0) = path.origin;
    let mut before = forms[forms.len() - 1];
    po.iter()
        .zip(&forms)
        .map(|(&at, &form)| {
            let (x, y) = path.pt[at];
            let w = (before + form).minimum_near(DPoint { x: f64::from(x - x0), y: f64::from(y - y0) });
            before = form;
            DPoint { x: w.x + f64::from(x0), y: w.y + f64::from(y0) }
        })
        .collect()
}

pub(super) fn process_path(p: &PrivPath, params: &Params) -> Vec<Segment> {
    let path = PathSums::calc_sums(&p.pt);
    let mut vertex = adjust_vertices(&path, &bestpolygon(&path, &calc_lon(&p.pt)));
    if p.sign == Sign::Minus {
        vertex.reverse();
    }
    let curve = curve_fit::smooth(&vertex, params.alphamax);
    if params.opticurve { curve_fit::opticurve(&curve, params.opttolerance) } else { curve.iter().map(|node| node.segment).collect() }
}
