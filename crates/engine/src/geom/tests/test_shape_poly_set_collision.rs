// Port of KiCad 10.0.8 qa/tests/libs/kimath/geometry/test_shape_poly_set_collision.cpp.

use crate::geom::V2;
use crate::geom::seg::Seg;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;

#[test]
fn collide_segment_location_near_miss() {
    let mut square = ShapePolySet::new();
    let mut outline = ShapeLineChain::new();
    outline.append_xy(1000, 1000);
    outline.append_xy(2000, 1000);
    outline.append_xy(2000, 2000);
    outline.append_xy(1000, 2000);
    outline.set_closed(true);
    square.add_outline(&outline);
    let near_misses = [
        Seg::new(V2::new(1400, 950), V2::new(1600, 950)),
        Seg::new(V2::new(1400, 2050), V2::new(1600, 2050)),
        Seg::new(V2::new(950, 1400), V2::new(950, 1600)),
        Seg::new(V2::new(2050, 1400), V2::new(2050, 1600)),
    ];
    for seg in near_misses {
        let mut actual = -1;
        let mut location = V2::new(-1, -1);
        assert!(square.collide_seg(&seg, 100, Some(&mut actual), Some(&mut location)), "{seg:?}");
        assert_ne!(location, V2::ZERO, "{seg:?}");
        assert!(square.point_on_edge(location, 0), "{seg:?}");
        assert_eq!(actual, 50, "{seg:?}");
    }
}
