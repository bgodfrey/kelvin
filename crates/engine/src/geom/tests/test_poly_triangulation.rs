// Port of KiCad 10.0.8 qa/tests/libs/kimath/geometry/test_poly_triangulation.cpp.

use crate::geom::V2;
use crate::geom::polygon_triangulation::PolygonTriangulation;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::{ShapePolySet, TriangulatedPolygon};

fn chain(p: &[(i32, i32)]) -> ShapeLineChain {
    let mut chain = ShapeLineChain::new();
    for &(x, y) in p {
        chain.append(V2::new(x, y), false);
    }
    chain.set_closed(true);
    chain
}

fn tesselate(poly: &ShapeLineChain, hint: Option<&TriangulatedPolygon>) -> (bool, TriangulatedPolygon) {
    let mut result = TriangulatedPolygon::new(0);
    let success = PolygonTriangulation::new(&mut result).tesselate_polygon(poly, hint);
    (success, result)
}

#[test]
fn issue18083_self_intersecting_polygon_area() {
    const SCALE: i32 = 1000000;
    let outline = chain(&[(165 * SCALE, 87 * SCALE), (179 * SCALE, 87 * SCALE), (174 * SCALE, 94 * SCALE), (169 * SCALE, 87 * SCALE), (167 * SCALE, 94 * SCALE)]);
    let mut poly_set = ShapePolySet::new();
    poly_set.add_outline(&outline);
    assert!(poly_set.is_self_intersecting());
    poly_set.cache_triangulation(false, false);
    assert!(poly_set.is_triangulation_up_to_date());
    let mut triangulated_area = 0.0;
    for ii in 0..poly_set.triangulated_poly_count() {
        for tri in poly_set.triangulated_polygon(ii as i32).tri_refs() {
            triangulated_area += tri.area().abs();
        }
    }
    let expected_area_mm_sq = 49.0 * SCALE as f64 * SCALE as f64;
    assert!((triangulated_area - expected_area_mm_sq).abs() < expected_area_mm_sq * 0.01, "area {triangulated_area}");
}

#[test]
fn a_ring_that_the_simplification_level_makes_collinear_gives_no_triangles() {
    for ring in [[(20, 80), (20, 200), (0, 200), (20, 40)], [(0, 0), (0, 500), (40, 500), (0, 1000)]] {
        let (success, result) = tesselate(&chain(&ring), None);
        assert!(success);
        assert_eq!(result.get_triangle_count(), 0);
    }
}
