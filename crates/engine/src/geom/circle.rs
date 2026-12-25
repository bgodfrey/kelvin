// Port of KiCad 10.0.8 libs/kimath/src/geometry/circle.cpp.

use super::eda_angle::EdaAngle;
use super::seg::Seg;
use super::shape::MIN_PRECISION_IU;
use super::trigo::{calc_arc_mid, rotate_point};
use super::util::ki_round;
use super::vector2d::{V2, V2D, V2L};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Circle {
    pub radius: i32,
    pub center: V2,
}

impl Circle {
    pub const fn new(center: V2, radius: i32) -> Circle {
        Circle { radius, center }
    }

    pub fn construct_from_tan_tan_pt(&mut self, line_a: &Seg, line_b: &Seg, p: V2) -> &mut Circle {
        let furthest_from_intersect = |ip: V2, p1: V2, p2: V2| {
            if (p1 - ip).euclidean_norm() > (p2 - ip).euclidean_norm() { p1 } else { p2 }
        };
        let closest_to_intersect = |ip: V2, p1: V2, p2: V2| {
            if (p1 - ip).euclidean_norm() <= (p2 - ip).euclidean_norm() { p1 } else { p2 }
        };
        if line_a.approx_parallel(line_b, 1) {
            let perpendicular_a_to_b = Seg::new(line_a.a, line_b.line_project(line_a.a));
            let mid_pt = perpendicular_a_to_b.center();
            self.radius = (mid_pt - line_a.a).euclidean_norm();
            let anglebisector = line_a.parallel_seg(mid_pt);
            self.center = p;
            let possible_centers = self.intersect_line(&anglebisector);
            if possible_centers.is_empty() {
                return self;
            }
            self.center = closest_to_intersect(
                line_a.a,
                possible_centers[0],
                *possible_centers.last().unwrap(),
            );
            return self;
        }
        let Some(ic) = line_a.intersect_lines(line_b) else {
            return self;
        };
        let intersect_point = ic;
        if p == intersect_point {
            self.center = p;
            self.radius = 0;
            return self;
        }
        let line_a_pt = furthest_from_intersect(intersect_point, line_a.a, line_a.b);
        let line_b_pt = furthest_from_intersect(intersect_point, line_b.a, line_b.b);
        let bisector_pt = calc_arc_mid(line_a_pt, line_b_pt, intersect_point, true);
        let anglebisector = Seg::new(intersect_point, bisector_pt);
        let mut h_solution = Circle::default();
        h_solution.center = anglebisector.line_project(p);
        h_solution.radius = line_a.line_distance(h_solution.center, false);
        let through_a_p = Seg::new(intersect_point, p);
        let h_projections = h_solution.intersect_line(&through_a_p);
        if h_projections.is_empty() {
            return self;
        }
        let h_selected =
            closest_to_intersect(intersect_point, h_projections[0], *h_projections.last().unwrap());
        let h_tan_line_a = line_a.line_project(h_solution.center);
        let h_tan_line_b = line_b.line_project(h_solution.center);
        let (line, h_tan) = if (h_tan_line_a - p).squared_euclidean_norm()
            > (h_tan_line_b - p).squared_euclidean_norm()
        {
            (line_a, h_tan_line_a)
        } else {
            (line_b, h_tan_line_b)
        };
        let h_t = Seg::new(h_tan, h_selected);
        let Some(act_tan) = h_t.parallel_seg(p).intersect_lines(line) else {
            return self;
        };
        let perpendicular_to_tan = line.perpendicular_seg(act_tan);
        let Some(act_center) = perpendicular_to_tan.intersect_lines(&anglebisector) else {
            return self;
        };
        self.center = act_center;
        self.radius = line.line_distance(self.center, false);
        self
    }

    pub fn contains(&self, p: V2) -> bool {
        let distance = (p.to_v2l() - self.center.to_v2l()).euclidean_norm();
        distance <= i64::from(self.radius) + i64::from(MIN_PRECISION_IU)
            && distance >= i64::from(self.radius) - i64::from(MIN_PRECISION_IU)
    }

    pub fn contains_mut(&mut self, p: V2) -> bool {
        (p - self.center).euclidean_norm() < self.radius
    }

    pub fn nearest_point(&self, p: V2) -> V2 {
        let mut vec = p - self.center;
        if vec.x == 0 && vec.y == 0 {
            vec.x = 1;
        }
        vec.resize(self.radius) + self.center
    }

    pub fn nearest_point_d(&self, p: V2D) -> V2D {
        let mut vec = p - self.center.to_v2d();
        if vec.x == 0.0 && vec.y == 0.0 {
            vec.x = 1.0;
        }
        vec.resize(f64::from(self.radius)) + self.center.to_v2d()
    }

    pub fn furthest_point(&self, p: V2) -> V2 {
        let mut vec = self.center - p;
        if vec.x == 0 && vec.y == 0 {
            vec.x = 1;
        }
        vec.resize(self.radius) + self.center
    }

    pub fn intersect(&self, circle: &Circle) -> Vec<V2> {
        let mut retval = Vec::new();
        let vec_c_to_c = circle.center.to_v2l() - self.center.to_v2l();
        let d = vec_c_to_c.euclidean_norm();
        let r1 = i64::from(self.radius);
        let r2 = i64::from(circle.radius);
        if d > r1 + r2 || d < (r1 - r2).abs() {
            return retval;
        }
        if d == 0 {
            return retval;
        }
        let x = (d * d + r1 * r1 - r2 * r2) / (2 * d);
        let r1sq_minus_xsq = r1 * r1 - x * x;
        if r1sq_minus_xsq < 0 {
            return retval;
        }
        let y = i64::from(ki_round((r1sq_minus_xsq as f64).sqrt()));
        let rot_angle = EdaAngle::from_vector_d(vec_c_to_c.to_v2d());
        let mut solution1 = V2::new(x as i32, y as i32);
        rotate_point(&mut solution1, -rot_angle);
        solution1 += self.center;
        retval.push(solution1);
        if y != 0 {
            let mut solution2 = V2::new(x as i32, -y as i32);
            rotate_point(&mut solution2, -rot_angle);
            solution2 += self.center;
            retval.push(solution2);
        }
        retval
    }

    pub fn intersect_seg(&self, seg: &Seg) -> Vec<V2> {
        self.intersect_line(seg).into_iter().filter(|p| seg.contains(*p)).collect()
    }

    pub fn intersect_line(&self, line: &Seg) -> Vec<V2> {
        let mut retval = Vec::new();
        let m = line.line_project(self.center);
        let om_dist = (m.to_v2l() - V2L::from(self.center)).euclidean_norm();
        let r = i64::from(self.radius);
        let prec = i64::from(MIN_PRECISION_IU);
        if om_dist > r + prec {
            return retval;
        } else if om_dist <= r + prec && om_dist >= r - prec {
            retval.push(m);
            return retval;
        }
        let radius_squared = r * r;
        let om_dist_squared = om_dist * om_dist;
        let m_to1dist = ((radius_squared - om_dist_squared) as f64).sqrt() as i32;
        let m_to1vec = (line.b - line.a).resize(m_to1dist);
        let m_to2vec = -m_to1vec;
        retval.push(m_to1vec + m);
        retval.push(m_to2vec + m);
        retval
    }
}
