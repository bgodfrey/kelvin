// Port of KiCad 10.0.8 thirdparty/delaunator/delaunator.cpp and delaunator.hpp.
// delaunator-cpp is copyright (c) 2018 Volodymyr Bilonenko and is under the MIT licence (thirdparty/delaunator/LICENSE.MIT).

use crate::geom::stl_sort;
use crate::geom::util::llround;

pub const INVALID_INDEX: usize = usize::MAX;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NotTriangulation;

#[derive(Debug, Clone, Copy)]
struct Point {
    x: f64,
    y: f64,
}

impl Point {
    fn magnitude2(self) -> f64 {
        self.x * self.x + self.y * self.y
    }

    fn determinant(p1: Point, p2: Point) -> f64 {
        p1.x * p2.y - p1.y * p2.x
    }

    fn vector(p1: Point, p2: Point) -> Point {
        Point { x: p2.x - p1.x, y: p2.y - p1.y }
    }

    fn dist2(p1: Point, p2: Point) -> f64 {
        let vec = Point::vector(p1, p2);
        vec.x * vec.x + vec.y * vec.y
    }

    fn equal(p1: Point, p2: Point, span: f64) -> bool {
        Point::dist2(p1, p2) / span < 1e-20
    }
}

fn fast_mod(i: usize, c: usize) -> usize {
    if i >= c { i % c } else { i }
}

fn dist(ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    let dx = ax - bx;
    let dy = ay - by;
    dx * dx + dy * dy
}

fn circumradius(p1: Point, p2: Point, p3: Point) -> f64 {
    let d = Point::vector(p1, p2);
    let e = Point::vector(p1, p3);
    let bl = d.magnitude2();
    let cl = e.magnitude2();
    let det = Point::determinant(d, e);
    let radius = Point { x: (e.y * bl - d.y * cl) * 0.5 / det, y: (d.x * cl - e.x * bl) * 0.5 / det };
    if (bl > 0.0 || bl < 0.0) && (cl > 0.0 || cl < 0.0) && (det > 0.0 || det < 0.0) {
        return radius.magnitude2();
    }
    f64::MAX
}

fn counterclockwise_pts(p0: Point, p1: Point, p2: Point) -> bool {
    let v0 = Point::vector(p0, p1);
    let v1 = Point::vector(p0, p2);
    let det = Point::determinant(v0, v1);
    let dist = v0.magnitude2() + v1.magnitude2();
    if det == 0.0 {
        return false;
    }
    let reldet = (dist / det).abs();
    if reldet > 1e14 {
        return false;
    }
    det > 0.0
}

fn counterclockwise(px: f64, py: f64, qx: f64, qy: f64, rx: f64, ry: f64) -> bool {
    counterclockwise_pts(Point { x: px, y: py }, Point { x: qx, y: qy }, Point { x: rx, y: ry })
}

fn circumcenter(ax: f64, ay: f64, bx: f64, by: f64, cx: f64, cy: f64) -> Point {
    let dx = bx - ax;
    let dy = by - ay;
    let ex = cx - ax;
    let ey = cy - ay;
    let bl = dx * dx + dy * dy;
    let cl = ex * ex + ey * ey;
    let d = dx * ey - dy * ex;
    Point { x: ax + (ey * bl - dy * cl) * 0.5 / d, y: ay + (dx * cl - ex * bl) * 0.5 / d }
}

#[allow(clippy::too_many_arguments)]
fn in_circle(ax: f64, ay: f64, bx: f64, by: f64, cx: f64, cy: f64, px: f64, py: f64) -> bool {
    let dx = ax - px;
    let dy = ay - py;
    let ex = bx - px;
    let ey = by - py;
    let fx = cx - px;
    let fy = cy - py;
    let ap = dx * dx + dy * dy;
    let bp = ex * ex + ey * ey;
    let cp = fx * fx + fy * fy;
    (dx * (ey * cp - bp * fy) - dy * (ex * cp - bp * fx) + ap * (ex * fy - ey * fx)) < 0.0
}

fn check_pts_equal(x1: f64, y1: f64, x2: f64, y2: f64) -> bool {
    (x1 - x2).abs() <= f64::EPSILON && (y1 - y2).abs() <= f64::EPSILON
}

fn pseudo_angle(dx: f64, dy: f64) -> f64 {
    let p = dx / (dx.abs() + dy.abs());
    (if dy > 0.0 { 3.0 - p } else { 1.0 + p }) / 4.0
}

pub struct Delaunator<'a> {
    coords: &'a [f64],
    pub triangles: Vec<usize>,
    pub halfedges: Vec<usize>,
    pub hull_prev: Vec<usize>,
    pub hull_next: Vec<usize>,
    pub hull_tri: Vec<usize>,
    pub hull_start: usize,
    hash: Vec<usize>,
    center: Point,
    hash_size: usize,
    edge_stack: Vec<usize>,
}

impl<'a> Delaunator<'a> {
    pub fn new(coords: &'a [f64]) -> Result<Delaunator<'a>, NotTriangulation> {
        let n = coords.len() >> 1;
        let point = |i: usize| Point { x: coords[2 * i], y: coords[2 * i + 1] };
        let mut ids: Vec<usize> = (0..n).collect();

        let mut max_x = f64::MIN;
        let mut max_y = f64::MIN;
        let mut min_x = f64::MAX;
        let mut min_y = f64::MAX;
        for i in 0..n {
            let p = point(i);
            min_x = p.x.min(min_x);
            min_y = p.y.min(min_y);
            max_x = p.x.max(max_x);
            max_y = p.y.max(max_y);
        }
        let width = max_x - min_x;
        let height = max_y - min_y;
        let span = width * width + height * height;
        let center = Point { x: (min_x + max_x) / 2.0, y: (min_y + max_y) / 2.0 };

        let mut i0 = INVALID_INDEX;
        let mut i1 = INVALID_INDEX;
        let mut i2 = INVALID_INDEX;

        let mut min_dist = f64::MAX;
        for i in 0..n {
            let d = Point::dist2(center, point(i));
            if d < min_dist {
                i0 = i;
                min_dist = d;
            }
        }
        let p0 = point(i0);

        min_dist = f64::MAX;
        for i in 0..n {
            if i == i0 {
                continue;
            }
            let d = Point::dist2(p0, point(i));
            if d < min_dist && d > 0.0 {
                i1 = i;
                min_dist = d;
            }
        }
        let p1 = point(i1);

        let mut min_radius = f64::MAX;
        for i in 0..n {
            if i == i0 || i == i1 {
                continue;
            }
            let r = circumradius(p0, p1, point(i));
            if r < min_radius {
                i2 = i;
                min_radius = r;
            }
        }
        if !(min_radius < f64::MAX) {
            return Err(NotTriangulation);
        }
        let p2 = point(i2);
        if counterclockwise_pts(p0, p1, p2) {
            std::mem::swap(&mut i1, &mut i2);
        }

        let (i0x, i0y) = (p0.x, p0.y);
        let (i1x, i1y) = (coords[2 * i1], coords[2 * i1 + 1]);
        let (i2x, i2y) = (coords[2 * i2], coords[2 * i2 + 1]);

        let center = circumcenter(i0x, i0y, i1x, i1y, i2x, i2y);
        let dists: Vec<f64> = (0..n).map(|i| dist(coords[2 * i], coords[2 * i + 1], center.x, center.y)).collect();
        stl_sort::sort_by(&mut ids, |&i, &j| dists[i] < dists[j]);

        let hash_size = (n as f64).sqrt().ceil() as usize;
        let mut d = Delaunator {
            coords,
            triangles: Vec::new(),
            halfedges: Vec::new(),
            hull_prev: vec![0; n],
            hull_next: vec![0; n],
            hull_tri: vec![0; n],
            hull_start: i0,
            hash: vec![INVALID_INDEX; hash_size],
            center,
            hash_size,
            edge_stack: Vec::new(),
        };

        d.hull_next[i0] = i1;
        d.hull_prev[i2] = i1;
        d.hull_next[i1] = i2;
        d.hull_prev[i0] = i2;
        d.hull_next[i2] = i0;
        d.hull_prev[i1] = i0;

        d.hull_tri[i0] = 0;
        d.hull_tri[i1] = 1;
        d.hull_tri[i2] = 2;

        let k0 = d.hash_key(i0x, i0y);
        d.hash[k0] = i0;
        let k1 = d.hash_key(i1x, i1y);
        d.hash[k1] = i1;
        let k2 = d.hash_key(i2x, i2y);
        d.hash[k2] = i2;

        let max_triangles = if n < 3 { 1 } else { 2 * n - 5 };
        d.triangles.reserve(max_triangles * 3);
        d.halfedges.reserve(max_triangles * 3);
        d.add_triangle(i0, i1, i2, INVALID_INDEX, INVALID_INDEX, INVALID_INDEX);

        let mut xp = f64::NAN;
        let mut yp = f64::NAN;

        for (k, &i) in ids.iter().enumerate() {
            let x = coords[2 * i];
            let y = coords[2 * i + 1];

            if k > 0 && check_pts_equal(x, y, xp, yp) {
                continue;
            }
            xp = x;
            yp = y;

            if check_pts_equal(x, y, i0x, i0y) || check_pts_equal(x, y, i1x, i1y) || check_pts_equal(x, y, i2x, i2y) {
                continue;
            }

            let mut start = 0;
            let key = d.hash_key(x, y);
            for j in 0..d.hash_size {
                start = d.hash[fast_mod(key + j, d.hash_size)];
                if start != INVALID_INDEX && start != d.hull_next[start] {
                    break;
                }
            }

            start = d.hull_prev[start];
            let mut e = start;
            let mut q;

            loop {
                q = d.hull_next[e];
                if Point::equal(point(i), point(e), span) || Point::equal(point(i), point(q), span) {
                    e = INVALID_INDEX;
                    break;
                }
                if counterclockwise(x, y, coords[2 * e], coords[2 * e + 1], coords[2 * q], coords[2 * q + 1]) {
                    break;
                }
                e = q;
                if e == start {
                    e = INVALID_INDEX;
                    break;
                }
            }

            if e == INVALID_INDEX {
                continue;
            }

            let mut t = d.add_triangle(e, i, d.hull_next[e], INVALID_INDEX, INVALID_INDEX, d.hull_tri[e]);

            d.hull_tri[i] = d.legalize(t + 2);
            d.hull_tri[e] = t;

            let mut next = d.hull_next[e];
            loop {
                q = d.hull_next[next];
                if !counterclockwise(x, y, coords[2 * next], coords[2 * next + 1], coords[2 * q], coords[2 * q + 1]) {
                    break;
                }
                t = d.add_triangle(next, i, q, d.hull_tri[i], INVALID_INDEX, d.hull_tri[next]);
                d.hull_tri[i] = d.legalize(t + 2);
                d.hull_next[next] = next;
                next = q;
            }

            if e == start {
                loop {
                    q = d.hull_prev[e];
                    if !counterclockwise(x, y, coords[2 * q], coords[2 * q + 1], coords[2 * e], coords[2 * e + 1]) {
                        break;
                    }
                    t = d.add_triangle(q, i, e, INVALID_INDEX, d.hull_tri[e], d.hull_tri[q]);
                    d.legalize(t + 2);
                    d.hull_tri[q] = t;
                    d.hull_next[e] = e;
                    e = q;
                }
            }

            d.hull_prev[i] = e;
            d.hull_start = e;
            d.hull_prev[next] = i;
            d.hull_next[e] = i;
            d.hull_next[i] = next;

            let ki = d.hash_key(x, y);
            d.hash[ki] = i;
            let ke = d.hash_key(coords[2 * e], coords[2 * e + 1]);
            d.hash[ke] = e;
        }
        Ok(d)
    }

    fn legalize(&mut self, mut a: usize) -> usize {
        let coords = self.coords;
        let mut i = 0;
        let mut ar;
        self.edge_stack.clear();

        loop {
            let b = self.halfedges[a];
            let a0 = 3 * (a / 3);
            ar = a0 + (a + 2) % 3;

            if b == INVALID_INDEX {
                if i > 0 {
                    i -= 1;
                    a = self.edge_stack[i];
                    continue;
                }
                break;
            }

            let b0 = 3 * (b / 3);
            let al = a0 + (a + 1) % 3;
            let bl = b0 + (b + 2) % 3;

            let p0 = self.triangles[ar];
            let pr = self.triangles[a];
            let pl = self.triangles[al];
            let p1 = self.triangles[bl];

            let illegal = in_circle(
                coords[2 * p0],
                coords[2 * p0 + 1],
                coords[2 * pr],
                coords[2 * pr + 1],
                coords[2 * pl],
                coords[2 * pl + 1],
                coords[2 * p1],
                coords[2 * p1 + 1],
            );

            if illegal {
                self.triangles[a] = p1;
                self.triangles[b] = p0;

                let hbl = self.halfedges[bl];

                if hbl == INVALID_INDEX {
                    let mut e = self.hull_start;
                    loop {
                        if self.hull_tri[e] == bl {
                            self.hull_tri[e] = a;
                            break;
                        }
                        e = self.hull_prev[e];
                        if e == self.hull_start {
                            break;
                        }
                    }
                }
                self.link(a, hbl);
                let har = self.halfedges[ar];
                self.link(b, har);
                self.link(ar, bl);
                let br = b0 + (b + 1) % 3;

                if i < self.edge_stack.len() {
                    self.edge_stack[i] = br;
                } else {
                    self.edge_stack.push(br);
                }
                i += 1;
            } else if i > 0 {
                i -= 1;
                a = self.edge_stack[i];
                continue;
            } else {
                break;
            }
        }
        ar
    }

    fn hash_key(&self, x: f64, y: f64) -> usize {
        let dx = x - self.center.x;
        let dy = y - self.center.y;
        let key = llround((pseudo_angle(dx, dy) * self.hash_size as f64).floor()) as usize;
        fast_mod(key, self.hash_size)
    }

    fn add_triangle(&mut self, i0: usize, i1: usize, i2: usize, a: usize, b: usize, c: usize) -> usize {
        let t = self.triangles.len();
        self.triangles.push(i0);
        self.triangles.push(i1);
        self.triangles.push(i2);
        self.link(t, a);
        self.link(t + 1, b);
        self.link(t + 2, c);
        t
    }

    fn link(&mut self, a: usize, b: usize) {
        let s = self.halfedges.len();
        if a == s {
            self.halfedges.push(b);
        } else if a < s {
            self.halfedges[a] = b;
        } else {
            panic!("Cannot link edge");
        }
        if b != INVALID_INDEX {
            let s2 = self.halfedges.len();
            if b == s2 {
                self.halfedges.push(a);
            } else if b < s2 {
                self.halfedges[b] = a;
            } else {
                panic!("Cannot link edge");
            }
        }
    }
}
