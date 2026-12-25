// Port of KiCad 10.0.8 pcbnew/tools/pcb_grid_helper.cpp (AlignToSegment, AlignToArc, GetItemGrid, GetArcAnchors) on the state of common/tool/grid_helper.cpp.

use super::grid_helper::{CORNER, GridHelper, GridHelperGrids, ORIGIN, OUTLINE, SNAPPABLE};
use crate::geom::V2;
use crate::geom::circle::Circle;
use crate::geom::oval::{OVAL_CAP_TIPS, OVAL_CARDINAL_EXTREMES, OVAL_CENTER, OVAL_SIDE_MIDPOINTS, get_oval_key_points};
use crate::geom::point_types::{PT_CENTER, PT_CORNER, PT_END, PT_MID, PT_NONE};
use crate::geom::seg::Seg;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::shape_segment::ShapeSegment;
use crate::geom::shape_utils::get_circle_key_points;
use crate::geom::trigo::{calc_arc_center, rotate_point};
use crate::pcb::layer::{F_CU, PcbLayerId};
use crate::pcb::pad::Pad;
use crate::pcb::padstack::PadShape;
use crate::pcb::shape_geom::geom_angle;
use crate::pcb::track::Track;
use crate::properties::ItemRef;

const GRID_SNAP_EPSILON_SQ: i64 = 4;
const OVAL_KEY_POINT_FLAGS: u32 = OVAL_CENTER | OVAL_CAP_TIPS | OVAL_SIDE_MIDPOINTS | OVAL_CARDINAL_EXTREMES;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnchorSpec {
    pub pos: V2,
    pub flags: i32,
    pub point_type: i32,
}

fn snap_axes(aligned: V2) -> [Seg; 4] {
    [
        Seg::new(aligned, aligned + V2::new(1, 0)),
        Seg::new(aligned, aligned + V2::new(0, 1)),
        Seg::new(aligned, aligned + V2::new(1, 1)),
        Seg::new(aligned, aligned + V2::new(1, -1)),
    ]
}

fn nearest_snap(point: V2, aligned: V2, ends: [V2; 2], intersections: &[V2]) -> V2 {
    let mut nearest = aligned;
    let mut min_d_sq = i64::MAX;

    for end in ends {
        let d_sq = (end - point).squared_euclidean_norm();

        if d_sq < min_d_sq {
            min_d_sq = d_sq;
            nearest = end;
        }
    }

    for &intersection in intersections {
        let d_sq = (intersection - aligned).squared_euclidean_norm();

        if d_sq < min_d_sq {
            min_d_sq = d_sq;
            nearest = intersection;
        }
    }

    nearest
}

pub fn align_to_segment(helper: &GridHelper, point: V2, seg: &Seg) -> V2 {
    let aligned = helper.align(point);

    if !helper.enable_snap {
        return aligned;
    }

    let intersections: Vec<V2> = snap_axes(aligned)
        .iter()
        .filter_map(|axis| seg.intersect_lines(axis))
        .filter(|hit| seg.squared_distance(*hit) <= GRID_SNAP_EPSILON_SQ)
        .collect();

    nearest_snap(point, aligned, [seg.a, seg.b], &intersections)
}

pub fn align_to_arc(helper: &GridHelper, point: V2, arc: &ShapeArc) -> V2 {
    let aligned = helper.align(point);

    if !helper.enable_snap {
        return aligned;
    }

    let mut intersections = Vec::new();

    for axis in snap_axes(aligned) {
        arc.intersect_line(&axis, &mut intersections);
    }

    nearest_snap(point, aligned, [arc.p0(), arc.p1()], &intersections)
}

pub fn get_item_grid(item: Option<&ItemRef>) -> GridHelperGrids {
    match item {
        Some(ItemRef::Footprint(_) | ItemRef::Pad(_)) => GridHelperGrids::Connectable,
        Some(ItemRef::PcbText(_) | ItemRef::PcbField(_)) => GridHelperGrids::Text,
        Some(
            ItemRef::PcbShape(_) | ItemRef::Dimension(_) | ItemRef::ReferenceImage(_) | ItemRef::PcbTextBox(_) | ItemRef::Barcode(_),
        ) => GridHelperGrids::Graphics,
        Some(ItemRef::Track(_)) => GridHelperGrids::Wires,
        Some(ItemRef::Via(_)) => GridHelperGrids::Vias,
        _ => GridHelperGrids::Current,
    }
}

pub fn get_arc_anchors(arc: &Track, from: bool) -> Vec<AnchorSpec> {
    let mid = arc.mid.expect("an arc track has a midpoint");
    let mut anchors = vec![AnchorSpec { pos: mid, flags: CORNER | SNAPPABLE, point_type: PT_MID }];

    if !from {
        anchors.push(AnchorSpec { pos: calc_arc_center(arc.start, mid, arc.end), flags: ORIGIN, point_type: PT_CENTER });
    }

    anchors
}

pub fn track_anchors(track: &Track, from: bool) -> Vec<AnchorSpec> {
    let mut anchors = vec![
        AnchorSpec { pos: track.start, flags: CORNER | SNAPPABLE, point_type: PT_END },
        AnchorSpec { pos: track.end, flags: CORNER | SNAPPABLE, point_type: PT_END },
    ];

    if track.mid.is_some() {
        anchors.extend(get_arc_anchors(track, from));
    } else {
        anchors.push(AnchorSpec { pos: Seg::new(track.start, track.end).center(), flags: ORIGIN, point_type: PT_MID });
    }

    anchors
}

pub fn pad_anchors(pad: &Pad, layer: PcbLayerId, max_error: i32, from: bool) -> Vec<AnchorSpec> {
    let outline = |points: Vec<crate::geom::point_types::TypedPoint2I>| {
        points.into_iter().map(|point| AnchorSpec { pos: point.point, flags: OUTLINE | SNAPPABLE, point_type: point.types })
    };

    let mut anchors = vec![AnchorSpec { pos: pad.pos, flags: ORIGIN | SNAPPABLE, point_type: PT_CENTER }];

    if from {
        return anchors;
    }

    let orientation = geom_angle(pad.padstack.orientation);

    match pad.shape(layer) {
        PadShape::Circle => {
            let circle = Circle { center: pad.shape_pos(layer), radius: pad.size(F_CU).x / 2 };
            anchors.extend(outline(get_circle_key_points(&circle, false)));
        }
        PadShape::Oval => {
            let oval = ShapeSegment::by_size_and_center(pad.size(layer), pad.pos, orientation);
            anchors.extend(outline(get_oval_key_points(&oval, OVAL_KEY_POINT_FLAGS)));
        }
        PadShape::Rectangle | PadShape::Trapezoid | PadShape::RoundRect | PadShape::ChamferedRect => {
            let half = pad.size(layer) / 2.0;
            let delta = match pad.shape(layer) {
                PadShape::Trapezoid => pad.padstack.copper_layer(layer).shape.trapezoid_delta_size / 2.0,
                _ => V2::default(),
            };
            let mut corners = [
                V2::new(-half.x - delta.y, half.y + delta.x),
                V2::new(half.x + delta.y, half.y - delta.x),
                V2::new(half.x - delta.y, -half.y + delta.x),
                V2::new(-half.x + delta.y, -half.y - delta.x),
            ];

            for corner in &mut corners {
                rotate_point(corner, orientation);
                *corner = *corner + pad.shape_pos(layer);
            }

            for ii in 0..4 {
                let seg = Seg::new(corners[ii], corners[(ii + 1) % 4]);
                anchors.push(AnchorSpec { pos: seg.a, flags: OUTLINE | SNAPPABLE, point_type: PT_CORNER });
                anchors.push(AnchorSpec { pos: seg.center(), flags: OUTLINE | SNAPPABLE, point_type: PT_MID });

                if ii == 3 {
                    anchors.push(AnchorSpec { pos: seg.b, flags: OUTLINE | SNAPPABLE, point_type: PT_CORNER });
                }
            }
        }
        PadShape::Custom => {
            let mut polygon = ShapePolySet::new();
            pad.transform_shape_to_polygon(&mut polygon, layer, 0, max_error, ErrorLoc::Inside, max_error);

            if polygon.outline_count() > 0 {
                anchors.extend(
                    polygon.coutline(0).cpoints().iter().map(|&pos| AnchorSpec { pos, flags: OUTLINE | SNAPPABLE, point_type: PT_NONE }),
                );
            }
        }
    }

    let hole = pad.padstack.drill.size;

    if hole.x > 0 && hole.y > 0 {
        if hole.x == hole.y {
            anchors.extend(outline(get_circle_key_points(&Circle { center: pad.pos, radius: hole.x / 2 }, true)));
        } else {
            anchors.extend(outline(get_oval_key_points(&ShapeSegment::by_size_and_center(hole, pad.pos, orientation), OVAL_KEY_POINT_FLAGS)));
        }
    }

    anchors
}

#[cfg(test)]
mod tests {
    use crate::kiid::Kiid;
    use crate::geom::vector2d::V2D;
    use crate::pcb::footprint::Footprint;
    use crate::pcb::pad::Pad;
    use crate::pcb::track::Via;
    use crate::pcb::units::mm_to_iu;
    use crate::pcb::zone::Zone;

    use super::*;

    fn helper_with_grid(grid: f64) -> GridHelper {
        GridHelper { manual_grid: V2D::new(grid, grid), ..GridHelper::default() }
    }

    fn seg(a: (i32, i32), b: (i32, i32)) -> Seg {
        Seg::new(V2::new(a.0, a.1), V2::new(b.0, b.1))
    }

    fn track(start: V2, mid: Option<V2>, end: V2) -> Track {
        Track {
            start,
            mid,
            end,
            width: 0,
            layer: crate::pcb::layer::F_CU,
            has_solder_mask: false,
            local_solder_mask_margin: None,
            net: 0,
            locked: false,
            uuid: Kiid::random(),
        }
    }

    #[test]
    fn pcb_segment_align_cases() {
        let cases: [(&str, fn()); 9] = [("align_to_segment_basic", || {
                    let helper = helper_with_grid(100.0);
                    assert_eq!(align_to_segment(&helper, V2::new(150, 50), &seg((0, 0), (300, 0))), V2::new(200, 0));
                                        }),
            ("align_to_segment_vertical", || {
                    let helper = helper_with_grid(100.0);
                    assert_eq!(align_to_segment(&helper, V2::new(150, 150), &seg((200, 0), (200, 400))), V2::new(200, 200));
                                        }),
            ("align_to_segment_diagonal", || {
                    let helper = helper_with_grid(100.0);
                    assert_eq!(align_to_segment(&helper, V2::new(150, 250), &seg((0, 0), (400, 400))), V2::new(250, 250));
                                        }),
            ("align_to_segment_endpoints", || {
                    let helper = helper_with_grid(100.0);
                    let segment = seg((50, 50), (150, 50));
                    assert_eq!(align_to_segment(&helper, V2::new(55, 55), &segment), V2::new(50, 50));
                    assert_eq!(align_to_segment(&helper, V2::new(145, 55), &segment), V2::new(150, 50));
                                        }),
            ("align_to_segment_snap_disabled", || {
                    let mut helper = helper_with_grid(100.0);
                    helper.enable_snap = false;
                    let point = V2::new(150, 50);
                    assert_eq!(align_to_segment(&helper, point, &seg((0, 0), (300, 0))), helper.align(point));
                                        }),
            ("a_point_far_from_a_segment_snaps_to_its_middle_grid_crossing", || {
                    let helper = helper_with_grid(100.0);
                    assert_eq!(align_to_segment(&helper, V2::new(50, 100_000), &seg((0, 0), (200, 0))), V2::new(100, 0));
                                        }),
            ("a_segment_through_a_grid_line_snaps_to_the_crossing", || {
                    let helper = helper_with_grid(50.0);
                    assert_eq!(align_to_segment(&helper, V2::new(48, 27), &seg((0, 25), (100, 25))), V2::new(50, 25));
                                        }),
            ("a_large_grid_snaps_a_segment_to_the_crossing", || {
                    let helper = helper_with_grid(1000.0);
                    assert_eq!(align_to_segment(&helper, V2::new(400, 800), &seg((500, 0), (500, 2000))), V2::new(500, 1000));
                                        }),
            ("a_zero_length_segment_snaps_to_itself", || {
                    let helper = helper_with_grid(100.0);
                    assert_eq!(align_to_segment(&helper, V2::new(95, 95), &seg((100, 100), (100, 100))), V2::new(100, 100));
                                        }),
        ];
        crate::test_ref::run_cases(&cases);
    }

    #[test]
    fn the_item_grid_follows_the_kind_of_item() {
        let footprint = Footprint::new();
        let pad = Pad::new(V2::ZERO, 2);
        let wire = track(V2::ZERO, None, V2::new(10, 0));
        let arc = track(V2::ZERO, Some(V2::new(5, 5)), V2::new(10, 0));
        let via = Via::new();
        let zone = Zone::new();
        assert_eq!(get_item_grid(Some(&ItemRef::Footprint(&footprint))), GridHelperGrids::Connectable);
        assert_eq!(get_item_grid(Some(&ItemRef::Pad(&pad))), GridHelperGrids::Connectable);
        assert_eq!(get_item_grid(Some(&ItemRef::Track(&wire))), GridHelperGrids::Wires);
        assert_eq!(get_item_grid(Some(&ItemRef::Track(&arc))), GridHelperGrids::Wires);
        assert_eq!(get_item_grid(Some(&ItemRef::Via(&via))), GridHelperGrids::Vias);
        assert_eq!(get_item_grid(Some(&ItemRef::Zone(&zone))), GridHelperGrids::Current);
        assert_eq!(get_item_grid(None), GridHelperGrids::Current);
    }

    #[test]
    fn an_arc_crossing_the_grid_snaps_to_its_midpoint() {
        let helper = helper_with_grid(50.0);
        let arc = ShapeArc::new(V2::new(50, 0), V2::new(50, 50), V2::new(0, 50), 0);
        assert_eq!(align_to_arc(&helper, V2::new(25, 25), &arc), V2::new(50, 50));
    }

    #[test]
    fn the_drag_origin_of_a_grid_aligned_arc_stays_on_the_grid() {
        let grid = mm_to_iu(1.0);
        let start = V2::new(grid * 30, grid * 50);
        let mid = V2::new(grid * 35, grid * 47);
        let end = V2::new(grid * 45, grid * 50);
        let arc = track(start, Some(mid), end);
        let center = calc_arc_center(start, mid, end);
        assert!(center.x % grid != 0 || center.y % grid != 0, "the centre of the fixture arc is off the grid");

        let from_source = get_arc_anchors(&arc, true);
        assert!(from_source.iter().all(|spec| spec.flags & ORIGIN == 0));
        assert!(from_source.iter().any(|spec| spec.pos == mid && spec.flags & CORNER != 0));

        let as_target = get_arc_anchors(&arc, false);
        let centre = as_target.iter().find(|spec| spec.pos == center).expect("the centre is a drag origin of other items");
        assert!(centre.flags & ORIGIN != 0);
        assert_eq!(centre.flags & SNAPPABLE, 0);
    }

    #[test]
    fn a_straight_track_offers_its_ends_and_an_unsnappable_middle_and_an_arc_its_midpoint() {
        let wire = track_anchors(&track(V2::new(0, 0), None, V2::new(10, 4)), false);
        let ends: Vec<_> = wire.iter().filter(|spec| spec.flags & SNAPPABLE != 0).map(|spec| (spec.pos, spec.point_type)).collect();
        assert_eq!(ends, [(V2::new(0, 0), PT_END), (V2::new(10, 4), PT_END)]);
        assert!(wire.iter().any(|spec| spec.pos == V2::new(5, 2) && spec.flags == ORIGIN && spec.point_type == PT_MID));

        let arc = track_anchors(&track(V2::new(0, 0), Some(V2::new(5, 5)), V2::new(10, 0)), false);
        let snappable: Vec<_> = arc.iter().filter(|spec| spec.flags & SNAPPABLE != 0).map(|spec| spec.pos).collect();
        assert_eq!(snappable, [V2::new(0, 0), V2::new(10, 0), V2::new(5, 5)]);
    }

    #[test]
    fn a_rectangular_pad_offers_its_centre_and_nine_outline_points_and_a_drag_source_only_the_centre() {
        let mut pad = Pad::new(V2::new(1000, 2000), 2);
        pad.pos = V2::new(1000, 2000);
        pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Rectangle;
        pad.padstack.copper_layer_mut(F_CU).shape.size = V2::new(400, 200);
        pad.padstack.drill.size = V2::ZERO;
        let to = pad_anchors(&pad, F_CU, 1000, false);
        assert_eq!(to[0], AnchorSpec { pos: V2::new(1000, 2000), flags: ORIGIN | SNAPPABLE, point_type: PT_CENTER });
        let outline: Vec<_> = to[1..].iter().collect();
        assert_eq!(outline.len(), 9);
        assert!(outline.iter().all(|spec| spec.flags == OUTLINE | SNAPPABLE));
        assert_eq!(outline.iter().filter(|spec| spec.point_type == PT_CORNER).count(), 5);
        assert_eq!(outline.iter().filter(|spec| spec.point_type == PT_MID).count(), 4);
        assert_eq!(pad_anchors(&pad, F_CU, 1000, true).len(), 1);
        pad.padstack.drill.size = V2::new(300, 300);
        let drilled = pad_anchors(&pad, F_CU, 1000, false);
        assert!(drilled[10..].iter().all(|spec| spec.flags == OUTLINE | SNAPPABLE) && drilled.len() > 10, "the hole adds its key points");
    }
}
