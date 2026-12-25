// Port of KiCad 10.0.8 pcbnew/tools/pcb_grid_helper.cpp (AlignToSegment and AlignToArc) with a grid that does not align a point.

use crate::geom::seg::Seg;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::V2;
use crate::router::pns_tool_base::{align_to_arc, align_to_segment};

#[test]
fn snap_align_segment_cases() {
    let cases: [(&str, fn()); 3] = [
        ("a_point_beside_a_diagonal_segment_snaps_to_the_nearest_axis_crossing", || {
            let seg = Seg::new(V2::new(0, 0), V2::new(1_000_000, 1_000_000));
            assert_eq!(align_to_segment(V2::new(500_000, 500_500), &seg), V2::new(500_250, 500_250));
        }),
        ("a_point_beside_a_horizontal_segment_snaps_onto_its_centre_line", || {
            let seg = Seg::new(V2::new(0, 0), V2::new(1_000_000, 0));
            assert_eq!(align_to_segment(V2::new(400_000, 300), &seg), V2::new(400_000, 0));
        }),
        ("a_point_beyond_the_end_of_a_segment_snaps_to_the_nearest_end", || {
            let seg = Seg::new(V2::new(0, 0), V2::new(1_000, 0));
            assert_eq!(align_to_segment(V2::new(1_100, 50), &seg), V2::new(1_000, 0));
        }),
    ];
    crate::test_ref::run_cases(&cases);
}

#[test]
fn snap_align_arc_cases() {
    let cases: [(&str, fn()); 2] = [
        ("a_point_inside_a_quarter_arc_snaps_to_the_crossing_of_the_diagonal", || {
            let arc = ShapeArc::new(V2::new(1_000_000, 0), V2::new(707_107, 707_107), V2::new(0, 1_000_000), 0);
            let snapped = align_to_arc(V2::new(700_000, 700_000), &arc);
            assert!((snapped - V2::new(707_107, 707_107)).squared_euclidean_norm() <= 8, "{snapped:?}");
        }),
        ("a_point_far_from_an_arc_snaps_to_the_nearest_end", || {
            let arc = ShapeArc::new(V2::new(1_000_000, 0), V2::new(707_107, 707_107), V2::new(0, 1_000_000), 0);
            assert_eq!(align_to_arc(V2::new(1_500_000, -20_000), &arc), arc.p0());
        }),
    ];
    crate::test_ref::run_cases(&cases);
}

