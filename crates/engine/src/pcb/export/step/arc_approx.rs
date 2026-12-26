// Port of KiCad 10.0.8 pcbnew/exporters/step/step_pcb_model.cpp (CircleCenterFrom3Points, approximateLineChainWithArcs).

use crate::geom::eda_angle::{EdaAngle, FULL_CIRCLE};
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::vector2d::V2D;

const RADIUS_DEVIATION: f64 = 1000.0;
const ARC_CENTER_DEVIATION: f64 = 1000.0;
const REL_LENGTH_DEVIATION: f64 = 0.8;
const LAST_NONE: i32 = -1000;
const SMALL_SIZE: f64 = 100_000.0;
const CIRCLE_CLOSE_GAP: f64 = 1_000_000.0;
const MIN_ARC_CENTRAL_ANGLE: f64 = 10.0;

fn circle_center_from_3_points(p1: V2D, p2: V2D, p3: V2D) -> V2D {
    let b = p1 - p2;
    let d = p3 - p2;
    let bc = (b.x * b.x + b.y * b.y) / 2.0;
    let cd = (-d.x * d.x - d.y * d.y) / 2.0;
    let det = 1.0 / (-b.x * d.y + d.x * b.y);
    V2D { x: (-bc * d.y - cd * b.y) * det + p2.x, y: (b.x * cd + d.x * bc) * det + p2.y }
}

fn angle_difference(a: EdaAngle, b: EdaAngle) -> f64 {
    (a - b).normalized180().as_degrees()
}

pub fn approximate_line_chain_with_arcs(src: &ShapeLineChain) -> ShapeLineChain {
    if src.point_count() < 4 || !src.is_closed() {
        return src.clone();
    }
    let count = src.point_count();
    let mut dst = ShapeLineChain::new();
    let mut j_end_idx = count - 3;
    let mut checked = false;
    let mut i = 0;
    while i < count {
        let first = i - 3;
        let mut last = LAST_NONE;
        let p0 = src.cpoint(i - 3).to_v2d();
        let p1 = src.cpoint(i - 2).to_v2d();
        let p2 = src.cpoint(i - 1).to_v2d();
        let v01 = p1 - p0;
        let v12 = p2 - p1;
        let d01 = v01.euclidean_norm();
        let d12 = v12.euclidean_norm();
        let mut defective = (d01 - d12).abs() > d01.max(d12) * REL_LENGTH_DEVIATION;
        if !defective {
            let a_diff = angle_difference(EdaAngle::from_vector_d(v01), EdaAngle::from_vector_d(v12));
            defective |= a_diff.abs() < 0.1;
            let max_angle_diff = if d01.max(d12) < SMALL_SIZE { 46.0 } else { 30.0 };
            defective |= a_diff.abs() >= max_angle_diff;
        }
        if !defective {
            let center = circle_center_from_3_points(p0, p1, p2);
            let radius = (p0 - center).euclidean_norm();
            let mut p_prev = p2;
            let mut a_prev = EdaAngle::from_vector_d(v12);
            let mut j = i;
            while j <= j_end_idx {
                let p_test = src.cpoint(j).to_v2d();
                let a_test = EdaAngle::from_vector_d(p_test - p_prev);
                let rad_test = (p_test - center).euclidean_norm();
                let d_tl = (p_test - p_prev).euclidean_norm();
                if (radius - rad_test).abs() > RADIUS_DEVIATION {
                    break;
                }
                let max_angle_diff = if d01.max(d12).max(d_tl) < SMALL_SIZE { 46.0 } else { 30.0 };
                if angle_difference(a_prev, a_test).abs() >= max_angle_diff {
                    break;
                }
                if (d_tl - d01).abs() > d_tl.max(d01) * REL_LENGTH_DEVIATION {
                    break;
                }
                last = j;
                p_prev = p_test;
                a_prev = a_test;
                j += 1;
            }
        }
        if last != LAST_NONE {
            let arc = ShapeArc::new(src.cpoint(first), src.cpoint((first + last) / 2), src.cpoint(last), 0);
            if arc.central_angle().as_degrees().abs() < MIN_ARC_CENTRAL_ANGLE {
                last = LAST_NONE;
            }
            let mut k = first + 1;
            while last != LAST_NONE && k < last {
                let point = src.cpoint(k);
                let nearest = arc.nearest_point(point);
                if (point.to_v2d() - nearest.to_v2d()).euclidean_norm() > RADIUS_DEVIATION {
                    last = LAST_NONE;
                }
                k += 1;
            }
            if last != LAST_NONE {
                if last > count - 3 && !(dst.point_count() > 0 && dst.is_arc_segment(0)) {
                    let mut to_remove = last - (count - 3);
                    while to_remove > 0 {
                        dst.remove_shape(0);
                        to_remove -= 1;
                    }
                }
                let mut test_chain = dst.clone();
                test_chain.append_arc(&arc);
                test_chain.append_chain(&src.slice(last, last.max(count - 3)));
                test_chain.set_closed(src.is_closed());
                let added = dst.arc_count();
                let intersects = if checked && last <= count - 3 && test_chain.arc_count() > added {
                    test_chain.arc_intersects_rest(added)
                } else {
                    test_chain.self_intersecting_with_arcs().is_some()
                };
                if !intersects {
                    checked = true;
                    dst.append_arc(&arc);
                    i = last + 3;
                } else {
                    last = LAST_NONE;
                }
            }
        }
        if last == LAST_NONE {
            if first < 0 {
                j_end_idx = first + count;
            }
            dst.append(p0.to_v2(), false);
        }
        i += 1;
    }
    dst.set_closed(true);
    let arc_index = |chain: &ShapeLineChain, segment: i32| -> isize {
        if segment < 0 || segment as usize >= chain.point_count() as usize { -1 } else { chain.arc_index(segment as usize) }
    };
    let iarc0 = arc_index(&dst, 0);
    let iarc1 = arc_index(&dst, dst.segment_count() - 1);
    if iarc0 != -1 && iarc1 != -1 {
        if iarc0 == iarc1 {
            let arc = dst.arc(iarc0 as usize).clone();
            if (arc.p1().to_v2d() - arc.p0().to_v2d()).euclidean_norm() < CIRCLE_CLOSE_GAP {
                dst.clear();
                dst.append_arc(&ShapeArc::from_center(arc.center(), arc.p0(), FULL_CIRCLE, 0));
            }
        } else {
            let arc0 = dst.arc(iarc0 as usize).clone();
            let arc1 = dst.arc(iarc1 as usize).clone();
            if (arc0.radius() - arc1.radius()).abs() <= RADIUS_DEVIATION && (arc0.center().to_v2d() - arc1.center().to_v2d()).euclidean_norm() <= ARC_CENTER_DEVIATION {
                dst.remove_shape(0);
                dst.remove_shape(-1);
                let merged = ShapeArc::new(arc1.p0(), arc1.arc_mid(), arc0.p1(), 0);
                dst.append_arc(&merged);
            }
        }
    }
    dst
}
