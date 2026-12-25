// Port of KiCad 10.0.8 qa/tests/libs/kimath/geometry/test_arc_chord_params.cpp.

use crate::geom::V2;
use crate::geom::arc_chord_params::ArcChordParams;

#[test]
fn degenerate_cases() {
    let mut params = ArcChordParams::default();
    assert!(!params.compute(V2::new(0, 0), V2::new(500000, 0), V2::new(1000000, 0)));
    assert!(!params.is_valid());
    assert!(!params.compute(V2::new(0, 0), V2::new(500000, 500000), V2::new(0, 0)));
    assert!(!params.is_valid());
    assert!(!params.compute(V2::new(100, 100), V2::new(100, 100), V2::new(100, 100)));
    assert!(!params.is_valid());
}
