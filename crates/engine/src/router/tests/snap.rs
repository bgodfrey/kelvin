// Port of KiCad 10.0.8 pcbnew/tools/pcb_grid_helper.cpp (AlignToSegment and AlignToArc) with a grid that does not align a point.

use crate::geom::seg::Seg;
use crate::geom::V2;
use crate::router::pns_tool_base::align_to_segment;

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
