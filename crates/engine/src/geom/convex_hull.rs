// Port of KiCad 10.0.8 libs/kimath/src/geometry/convex_hull.cpp and include/geometry/convex_hull.h.

use super::eda_angle::EdaAngle;
use super::shape_poly_set::ShapePolySet;
use super::stl_sort;
use super::trigo::rotate_point;
use super::vector2d::V2;

fn compare_point(reference: &V2, p: &V2) -> bool {
    reference.x < p.x || (reference.x == p.x && reference.y < p.y)
}

fn cross_product(o: V2, a: V2, b: V2) -> i64 {
    i64::from(a.x.wrapping_sub(o.x)) * i64::from(b.y.wrapping_sub(o.y)) - i64::from(a.y.wrapping_sub(o.y)) * i64::from(b.x.wrapping_sub(o.x))
}

pub fn build_convex_hull(result: &mut Vec<V2>, poly: &[V2]) {
    let mut poly = poly.to_vec();
    let point_count = poly.len();
    if point_count < 2 {
        return;
    }
    stl_sort::sort_by(&mut poly, compare_point);
    let mut k = 0;
    result.resize(2 * point_count, V2::default());
    for &p in &poly {
        while k >= 2 && cross_product(result[k - 2], result[k - 1], p) <= 0 {
            k -= 1;
        }
        result[k] = p;
        k += 1;
    }
    let t = k + 1;
    for &p in poly[..point_count - 1].iter().rev() {
        while k >= t && cross_product(result[k - 2], result[k - 1], p) <= 0 {
            k -= 1;
        }
        result[k] = p;
        k += 1;
    }
    if k > 1 && result[0] == result[k - 1] {
        k -= 1;
    }
    result.truncate(k);
}

pub fn build_convex_hull_of_poly_set(result: &mut Vec<V2>, polygons: &ShapePolySet, position: V2, rotation: EdaAngle) {
    let buf: Vec<V2> = (0..polygons.outline_count()).flat_map(|cnt| polygons.coutline(cnt).cpoints().to_vec()).collect();
    build_convex_hull(result, &buf);
    for p in result.iter_mut() {
        rotate_point(p, rotation);
        *p += position;
    }
}
