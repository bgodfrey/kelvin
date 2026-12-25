// Port of KiCad 10.0.8 libs/kimath/include/geometry/seg.h and src/geometry/seg.cpp.

use super::eda_angle::EdaAngle;
use super::util::{ki_round, ki_round_l, rescale, rescale_l, sign};
use super::vector2d::{ECOORD_MAX, V2, V2L};

pub type Ecoord = i64;

#[derive(Debug, Clone, Copy)]
pub struct Seg {
    pub a: V2,
    pub b: V2,
    pub index: i32,
}

impl Default for Seg {
    fn default() -> Seg {
        Seg { a: V2::ZERO, b: V2::ZERO, index: -1 }
    }
}

impl PartialEq for Seg {
    fn eq(&self, o: &Seg) -> bool {
        self.a == o.a && self.b == o.b
    }
}

impl Eq for Seg {}

const SQRT_MAX_I64: i64 = 3_037_000_499;

pub fn isqrt(x: i64) -> i64 {
    if x < 0 {
        return SQRT_MAX_I64;
    }
    let mut r = (x as f64).sqrt() as i64;
    while r < SQRT_MAX_I64 && r * r < x {
        r += 1;
    }
    while r > SQRT_MAX_I64 || r.wrapping_mul(r) > x {
        r -= 1;
    }
    r
}

impl Seg {
    pub const fn new(a: V2, b: V2) -> Seg {
        Seg { a, b, index: -1 }
    }

    pub const fn with_index(a: V2, b: V2, index: i32) -> Seg {
        Seg { a, b, index }
    }

    pub const fn from_coords(x1: i32, y1: i32, x2: i32, y2: i32) -> Seg {
        Seg::new(V2::new(x1, y1), V2::new(x2, y2))
    }

    pub const fn square(a: i32) -> Ecoord {
        a as i64 * a as i64
    }

    pub fn line_project(&self, p: V2) -> V2 {
        let d = self.b - self.a;
        let l_squared = d.dot(d);
        if l_squared == 0 {
            return self.a;
        }
        let t = d.dot(p - self.a);
        let xp = rescale_l(t, i64::from(d.x), l_squared);
        let yp = rescale_l(t, i64::from(d.y), l_squared);
        V2L::new(i64::from(self.a.x) + xp, i64::from(self.a.y) + yp).to_v2()
    }

    pub fn side(&self, p: V2) -> i32 {
        let det = (self.b - self.a).cross(p - self.a);
        if det < 0 {
            -1
        } else if det > 0 {
            1
        } else {
            0
        }
    }

    pub fn line_distance(&self, p: V2, determine_side: bool) -> i32 {
        let pp = i64::from(self.a.y) - i64::from(self.b.y);
        let q = i64::from(self.b.x) - i64::from(self.a.x);
        let r = -pp * i64::from(self.a.x) - q * i64::from(self.a.y);
        let l = pp * pp + q * q;
        let det = pp * i64::from(p.x) + q * i64::from(p.y) + r;
        let mut dist_sq = 0;
        if l > 0 {
            dist_sq = rescale_l(det, det, l);
        }
        let dist = isqrt(dist_sq);
        (if determine_side { i64::from(sign(det)) * dist } else { dist.abs() }) as i32
    }

    pub fn angle(&self, other: &Seg) -> EdaAngle {
        let this_angle = EdaAngle::from_vector(self.a - self.b).normalized180();
        let other_angle = EdaAngle::from_vector(other.a - other.b).normalized180();
        (this_angle - other_angle).normalized180().abs()
    }

    pub fn nearest_point(&self, p: V2) -> V2 {
        let d = V2L::new(i64::from(self.b.x) - i64::from(self.a.x), i64::from(self.b.y) - i64::from(self.a.y));
        let l_squared = d.squared_euclidean_norm();
        if l_squared == 0 {
            return self.a;
        }
        let pa = V2L::new(i64::from(p.x) - i64::from(self.a.x), i64::from(p.y) - i64::from(self.a.y));
        let t = d.dot(pa);
        if t < 0 {
            return self.a;
        } else if t > l_squared {
            return self.b;
        }
        let xp = rescale_l(t, d.x, l_squared);
        let yp = rescale_l(t, d.y, l_squared);
        V2L::new(i64::from(self.a.x) + xp, i64::from(self.a.y) + yp).to_v2()
    }

    pub fn nearest_point_seg(&self, seg: &Seg) -> V2 {
        self.nearest_points(seg).0
    }

    pub fn nearest_points(&self, seg: &Seg) -> (V2, V2, i64) {
        if let Some(p) = self.intersect(seg, false, false) {
            return (p, p, 0);
        }
        let pts_origin = [
            seg.nearest_point(self.a),
            seg.nearest_point(self.b),
            self.nearest_point(seg.a),
            self.nearest_point(seg.b),
        ];
        let pts_a_out = [self.a, self.b, pts_origin[2], pts_origin[3]];
        let pts_b_out = [pts_origin[0], pts_origin[1], seg.a, seg.b];
        let pts_dist = [
            (pts_origin[0] - self.a).squared_euclidean_norm(),
            (pts_origin[1] - self.b).squared_euclidean_norm(),
            (pts_origin[2] - seg.a).squared_euclidean_norm(),
            (pts_origin[3] - seg.b).squared_euclidean_norm(),
        ];
        let mut min_i = 0;
        for i in 0..4 {
            if pts_dist[i] < pts_dist[min_i] {
                min_i = i;
            }
        }
        (pts_a_out[min_i], pts_b_out[min_i], pts_dist[min_i])
    }

    pub fn reflect_point(&self, p: V2) -> V2 {
        let d = self.b - self.a;
        let l_squared = d.dot(d);
        let t = d.dot(p - self.a);
        let c = if l_squared == 0 {
            p.to_v2l()
        } else {
            V2L::new(
                i64::from(self.a.x) + rescale_l(t, i64::from(d.x), l_squared),
                i64::from(self.a.y) + rescale_l(t, i64::from(d.y), l_squared),
            )
        };
        V2L::new(2 * c.x - i64::from(p.x), 2 * c.y - i64::from(p.y)).to_v2()
    }

    pub fn intersect(&self, seg: &Seg, ignore_endpoints: bool, lines: bool) -> Option<V2> {
        let mut ip = V2::ZERO;
        if self.intersects_impl(seg, ignore_endpoints, lines, Some(&mut ip)) {
            Some(ip)
        } else {
            None
        }
    }

    pub fn intersects(&self, seg: &Seg) -> bool {
        self.intersects_impl(seg, false, false, None)
    }

    pub fn intersect_lines(&self, seg: &Seg) -> Option<V2> {
        self.intersect(seg, false, true)
    }

    pub fn intersects_line(&self, slope: f64, offset: f64) -> Option<V2> {
        let seg_a = self.a.to_v2l();
        let seg_b = self.b.to_v2l();
        let seg_dir = seg_b - seg_a;
        if seg_dir.x == 0 {
            let intersect_y = slope * f64::from(self.a.x) + offset;
            let seg_min_y = self.a.y.min(self.b.y);
            let seg_max_y = self.a.y.max(self.b.y);
            if intersect_y >= f64::from(seg_min_y) && intersect_y <= f64::from(seg_max_y) {
                return Some(V2::new(self.a.x, ki_round(intersect_y)));
            }
            return None;
        }
        let line_dir = V2L::new(1000, (slope * 1000.0) as i64);
        let cross_product = seg_dir.cross(line_dir);
        if cross_product == 0 {
            let expected_y = slope * f64::from(self.a.x) + offset;
            let diff = (f64::from(self.a.y) - expected_y).abs();
            if diff < 0.5 {
                return Some((self.a + self.b) / 2.0);
            }
            return None;
        }
        let numerator = slope * seg_a.x as f64 + offset - seg_a.y as f64;
        let denominator = seg_dir.y as f64 - slope * seg_dir.x as f64;
        let t = numerator / denominator;
        if (0.0..=1.0).contains(&t) {
            return Some(V2::new(
                ki_round(seg_a.x as f64 + t * seg_dir.x as f64),
                ki_round(seg_a.y as f64 + t * seg_dir.y as f64),
            ));
        }
        None
    }

    pub fn perpendicular_seg(&self, p: V2) -> Seg {
        let slope = self.b - self.a;
        Seg::new(p, slope.perpendicular() + p)
    }

    pub fn parallel_seg(&self, p: V2) -> Seg {
        let slope = self.b - self.a;
        Seg::new(p, slope + p)
    }

    pub fn collide(&self, seg: &Seg, clearance: i32, actual: Option<&mut i32>) -> bool {
        let (hit, dist) = self.collide_dist(seg, clearance);
        if let Some(a) = actual {
            *a = dist;
        }
        hit
    }

    fn collide_dist(&self, seg: &Seg, clearance: i32) -> (bool, i32) {
        if clearance < 0 {
            return (false, 0);
        }
        if self.a == self.b {
            let dist = seg.distance(self.a);
            return (dist == 0 || dist < clearance, dist);
        }
        if seg.a == seg.b {
            let dist = self.distance(seg.a);
            return (dist == 0 || dist < clearance, dist);
        }
        if self.intersects_impl(seg, false, false, None) {
            return (true, 0);
        }
        let clearance_sq = i64::from(clearance) * i64::from(clearance);
        let mut min_dist_sq = ECOORD_MAX;
        for dist in [
            self.squared_distance(seg.a),
            self.squared_distance(seg.b),
            seg.squared_distance(self.a),
            seg.squared_distance(self.b),
        ] {
            if dist == 0 {
                return (true, 0);
            }
            min_dist_sq = min_dist_sq.min(dist);
        }
        (min_dist_sq < clearance_sq, isqrt(min_dist_sq) as i32)
    }

    pub fn squared_distance_seg(&self, seg: &Seg) -> Ecoord {
        if self.a == self.b {
            return seg.squared_distance(self.a);
        }
        if seg.a == seg.b {
            return self.squared_distance(seg.a);
        }
        if self.intersects(seg) {
            return 0;
        }
        let pts = [
            seg.nearest_point(self.a) - self.a,
            seg.nearest_point(self.b) - self.b,
            self.nearest_point(seg.a) - seg.a,
            self.nearest_point(seg.b) - seg.b,
        ];
        let mut m = ECOORD_MAX;
        for p in pts {
            m = m.min(p.squared_euclidean_norm());
        }
        m
    }

    pub fn distance_seg(&self, seg: &Seg) -> i32 {
        isqrt(self.squared_distance_seg(seg)) as i32
    }

    pub fn squared_distance(&self, p: V2) -> Ecoord {
        let ab = V2L::new(i64::from(self.b.x) - i64::from(self.a.x), i64::from(self.b.y) - i64::from(self.a.y));
        let ap = V2L::new(i64::from(p.x) - i64::from(self.a.x), i64::from(p.y) - i64::from(self.a.y));
        let e = ap.dot(ab);
        if e <= 0 {
            return ap.squared_euclidean_norm();
        }
        let f = ab.squared_euclidean_norm();
        if e >= f {
            let bp = V2L::new(i64::from(p.x) - i64::from(self.b.x), i64::from(p.y) - i64::from(self.b.y));
            return bp.dot(bp);
        }
        let g = ap.squared_euclidean_norm() as f64 - (e as f64 * e as f64) / f as f64;
        if g < 0.0 || g > i64::MAX as f64 {
            return 0;
        }
        ki_round_l(g)
    }

    pub fn distance(&self, p: V2) -> i32 {
        isqrt(self.squared_distance(p)) as i32
    }

    pub fn canonical_coefs(&self) -> (Ecoord, Ecoord, Ecoord) {
        let qa = i64::from(self.a.y) - i64::from(self.b.y);
        let qb = i64::from(self.b.x) - i64::from(self.a.x);
        let qc = -qa * i64::from(self.a.x) - qb * i64::from(self.a.y);
        (qa, qb, qc)
    }

    pub fn collinear(&self, seg: &Seg) -> bool {
        let (qa, qb, qc) = self.canonical_coefs();
        let d1 = (i64::from(seg.a.x) * qa + i64::from(seg.a.y) * qb + qc).abs();
        let d2 = (i64::from(seg.b.x) * qa + i64::from(seg.b.y) * qb + qc).abs();
        d1 <= 1 && d2 <= 1
    }

    pub fn approx_collinear(&self, seg: &Seg, distance_threshold: i32) -> bool {
        let threshold_squared = Seg::square(distance_threshold);
        let Some((d1_sq, d2_sq)) = self.mutual_distance_squared(seg) else {
            return false;
        };
        d1_sq.abs() <= threshold_squared && d2_sq.abs() <= threshold_squared
    }

    pub fn approx_parallel(&self, seg: &Seg, distance_threshold: i32) -> bool {
        let threshold_squared = Seg::square(distance_threshold);
        let Some((d1_sq, d2_sq)) = self.mutual_distance_squared(seg) else {
            return false;
        };
        (d1_sq - d2_sq).abs() <= threshold_squared
    }

    pub fn approx_perpendicular(&self, seg: &Seg) -> bool {
        let perp = self.perpendicular_seg(self.a);
        seg.approx_parallel(&perp, 1)
    }

    pub fn overlaps(&self, seg: &Seg) -> bool {
        if seg.a == seg.b {
            if self.a == seg.a || self.b == seg.a {
                return false;
            }
            return self.contains(seg.a);
        }
        if !self.collinear(seg) {
            return false;
        }
        if self.contains(seg.a) || self.contains(seg.b) {
            return true;
        }
        seg.contains(self.a) || seg.contains(self.b)
    }

    pub fn contains_seg(&self, seg: &Seg) -> bool {
        if seg.a == seg.b {
            return self.contains(seg.a);
        }
        if !self.collinear(seg) {
            return false;
        }
        self.contains(seg.a) && self.contains(seg.b)
    }

    pub fn length(&self) -> i32 {
        (self.a - self.b).euclidean_norm()
    }

    pub fn squared_length(&self) -> Ecoord {
        (self.a - self.b).squared_euclidean_norm()
    }

    pub fn tcoef(&self, p: V2) -> Ecoord {
        let d = self.b - self.a;
        d.dot(p - self.a)
    }

    pub fn contains(&self, p: V2) -> bool {
        self.squared_distance(p) <= 3
    }

    pub fn reverse(&mut self) {
        std::mem::swap(&mut self.a, &mut self.b);
    }

    pub fn reversed(&self) -> Seg {
        Seg::new(self.b, self.a)
    }

    pub fn center(&self) -> V2 {
        self.a + (self.b - self.a) / 2.0
    }

    pub fn less(&self, seg: &Seg) -> bool {
        if self.a == seg.a {
            return self.b.norm_less(seg.b);
        }
        self.a.norm_less(seg.a)
    }

    fn check_collinear_overlap(
        &self,
        seg: &Seg,
        use_x_axis: bool,
        ignore_endpoints: bool,
        pt: Option<&mut V2>,
    ) -> bool {
        let (seg1_start, seg1_end, seg2_start, seg2_end, coord1_start, coord1_end) = if use_x_axis {
            (self.a.x, self.b.x, seg.a.x, seg.b.x, self.a.y, self.b.y)
        } else {
            (self.a.y, self.b.y, seg.a.y, seg.b.y, self.a.x, self.b.x)
        };
        let seg1_min = seg1_start.min(seg1_end);
        let seg1_max = seg1_start.max(seg1_end);
        let seg2_min = seg2_start.min(seg2_end);
        let seg2_max = seg2_start.max(seg2_end);
        let overlaps = seg1_max >= seg2_min && seg2_max >= seg1_min;
        if !overlaps {
            return false;
        }
        let overlap_start = seg1_min.max(seg2_min);
        let overlap_end = seg1_max.min(seg2_max);
        if ignore_endpoints
            && overlap_start == overlap_end
            && (overlap_start == seg1_min || overlap_start == seg1_max)
            && (overlap_start == seg2_min || overlap_start == seg2_max)
        {
            return false;
        }
        if let Some(pt) = pt {
            let intersection_proj = overlap_start.wrapping_add(overlap_end) / 2;
            let intersection_other = if seg1_end != seg1_start {
                coord1_start.wrapping_add(rescale(
                    intersection_proj.wrapping_sub(seg1_start),
                    coord1_end.wrapping_sub(coord1_start),
                    seg1_end.wrapping_sub(seg1_start),
                ))
            } else {
                coord1_start
            };
            *pt = if use_x_axis {
                V2::new(intersection_proj, intersection_other)
            } else {
                V2::new(intersection_other, intersection_proj)
            };
        }
        true
    }

    fn intersects_impl(
        &self,
        seg: &Seg,
        ignore_endpoints: bool,
        lines: bool,
        pt: Option<&mut V2>,
    ) -> bool {
        if !lines {
            let this_min_x = self.a.x.min(self.b.x);
            let this_max_x = self.a.x.max(self.b.x);
            let this_min_y = self.a.y.min(self.b.y);
            let this_max_y = self.a.y.max(self.b.y);
            let other_min_x = seg.a.x.min(seg.b.x);
            let other_max_x = seg.a.x.max(seg.b.x);
            let other_min_y = seg.a.y.min(seg.b.y);
            let other_max_y = seg.a.y.max(seg.b.y);
            if this_max_x < other_min_x
                || other_max_x < this_min_x
                || this_max_y < other_min_y
                || other_max_y < this_min_y
            {
                return false;
            }
        }
        let dir1 = self.b.to_v2l() - self.a.to_v2l();
        let dir2 = seg.b.to_v2l() - seg.a.to_v2l();
        let offset = seg.a.to_v2l() - self.a.to_v2l();
        let determinant = dir2.cross(dir1);
        if determinant == 0 {
            let collinear_test = dir1.cross(offset);
            if collinear_test != 0 {
                return false;
            }
            if lines {
                if let Some(pt) = pt {
                    *pt = if seg.a == seg.b {
                        seg.a
                    } else if self.a == self.b {
                        self.a
                    } else {
                        (self.a + seg.a) / 2.0
                    };
                }
                return true;
            }
            let use_x_axis = dir1.x.abs() >= dir1.y.abs();
            return self.check_collinear_overlap(seg, use_x_axis, ignore_endpoints, pt);
        }
        let param2_num = dir2.cross(offset);
        let param1_num = dir1.cross(offset);
        if !lines {
            if determinant > 0 {
                if param1_num < 0
                    || param1_num > determinant
                    || param2_num < 0
                    || param2_num > determinant
                {
                    return false;
                }
            } else if param1_num > 0
                || param1_num < determinant
                || param2_num > 0
                || param2_num < determinant
            {
                return false;
            }
            if ignore_endpoints
                && (param1_num == 0 || param1_num == determinant)
                && (param2_num == 0 || param2_num == determinant)
            {
                return false;
            }
        }
        if let Some(pt) = pt {
            let scaled_dir2 = V2L::new(
                rescale_l(param1_num, dir2.x, determinant),
                rescale_l(param1_num, dir2.y, determinant),
            );
            let result = seg.a.to_v2l() + scaled_dir2;
            let max_coord = i64::from(i32::MAX);
            let min_coord = i64::from(i32::MIN);
            if result.x > max_coord
                || result.x < min_coord
                || result.y > max_coord
                || result.y < min_coord
            {
                return false;
            }
            *pt = V2::new(result.x as i32, result.y as i32);
        }
        true
    }

    fn mutual_distance_squared(&self, seg: &Seg) -> Option<(Ecoord, Ecoord)> {
        let mut a = *self;
        let mut b = *seg;
        if a.squared_length() < b.squared_length() {
            std::mem::swap(&mut a, &mut b);
        }
        let p = i64::from(a.a.y) - i64::from(a.b.y);
        let q = i64::from(a.b.x) - i64::from(a.a.x);
        let r = p.wrapping_neg().wrapping_mul(i64::from(a.a.x)).wrapping_sub(q.wrapping_mul(i64::from(a.a.y)));
        let l = p.wrapping_mul(p).wrapping_add(q.wrapping_mul(q));
        if l == 0 {
            return None;
        }
        let det = |at: V2| p.wrapping_mul(i64::from(at.x)).wrapping_add(q.wrapping_mul(i64::from(at.y))).wrapping_add(r);
        let det1 = det(b.a);
        let det2 = det(b.b);
        let dsq1 = rescale_l(det1, det1, l);
        let dsq2 = rescale_l(det2, det2, l);
        Some((i64::from(sign(det1)).wrapping_mul(dsq1), i64::from(sign(det2)).wrapping_mul(dsq2)))
    }
}
