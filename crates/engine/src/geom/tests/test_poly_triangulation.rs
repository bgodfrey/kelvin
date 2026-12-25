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

fn create_square(size: i32, offset: V2) -> ShapeLineChain {
    let (x, y) = (offset.x, offset.y);
    chain(&[(x, y), (x + size, y), (x + size, y + size), (x, y + size)])
}

fn create_triangle(size: i32, offset: V2) -> ShapeLineChain {
    let (x, y) = (offset.x, offset.y);
    chain(&[(x, y), (x + size, y), (x + size / 2, y + size)])
}

fn create_concave_polygon(size: i32) -> ShapeLineChain {
    chain(&[(0, 0), (size, 0), (size, size / 2), (size / 2, size / 2), (size / 2, size), (0, size)])
}

fn tesselate(poly: &ShapeLineChain, hint: Option<&TriangulatedPolygon>) -> (bool, TriangulatedPolygon) {
    let mut result = TriangulatedPolygon::new(0);
    let success = PolygonTriangulation::new(&mut result).tesselate_polygon(poly, hint);
    (success, result)
}

fn validate_triangulation(result: &TriangulatedPolygon, original: &ShapeLineChain, strict: bool) -> bool {
    if result.get_vertex_count() == 0 || result.get_triangle_count() == 0 {
        return false;
    }
    for tri in result.tri_refs() {
        let t = tri.tri;
        let n = result.get_vertex_count() as i32;
        if t.a >= n || t.b >= n || t.c >= n {
            return false;
        }
        if t.a == t.b || t.b == t.c || t.a == t.c {
            return false;
        }
        if strict && tri.area() <= 0.0 {
            return false;
        }
    }
    if strict && result.get_vertex_count() >= original.point_count() as usize {
        return (0..original.point_count()).all(|i| result.vertices().contains(&original.cpoint(i)));
    }
    true
}

#[test]
fn triangulation_basic_cases() {
    let cases: &[(&str, fn())] = &[
        ("basic_triangle_triangulation", || {
    let triangle = create_triangle(100, V2::ZERO);
    let (success, result) = tesselate(&triangle, None);
    assert!(success);
    assert_eq!(result.get_vertex_count(), 3);
    assert_eq!(result.get_triangle_count(), 1);
    assert!(validate_triangulation(&result, &triangle, true));
}),
        ("basic_square_triangulation", || {
    let square = create_square(100, V2::ZERO);
    let (success, result) = tesselate(&square, None);
    assert!(success);
    assert_eq!(result.get_vertex_count(), 4);
    assert_eq!(result.get_triangle_count(), 2);
    assert!(validate_triangulation(&result, &square, true));
}),
        ("concave_polygon_triangulation", || {
    let concave = create_concave_polygon(100000);
    let (success, result) = tesselate(&concave, None);
    assert!(success);
    assert!(validate_triangulation(&result, &concave, true));
    assert_eq!(result.get_triangle_count(), 4);
}),
    ];
    crate::test_ref::run_cases(cases);
}

#[test]
fn hint_data_optimization() {
    let square = create_square(100, V2::ZERO);
    let (success1, result1) = tesselate(&square, None);
    assert!(success1);
    let (success2, result2) = tesselate(&square, Some(&result1));
    assert!(success2);
    assert_eq!(result1.get_vertex_count(), result2.get_vertex_count());
    assert_eq!(result1.get_triangle_count(), result2.get_triangle_count());
}

#[test]
fn hint_data_invalidation() {
    let (_, hint) = tesselate(&create_triangle(100, V2::ZERO), None);
    let square = create_square(100, V2::ZERO);
    let (success, result) = tesselate(&square, Some(&hint));
    assert!(success);
    assert!(validate_triangulation(&result, &square, true));
}

#[test]
fn triangulation_degenerate_cases() {
    let cases: &[(&str, fn())] = &[
        ("degenerate_polygons", || {
    assert!(tesselate(&ShapeLineChain::new(), None).0);
    assert!(tesselate(&chain(&[(0, 0)]), None).0);
    assert!(tesselate(&chain(&[(0, 0), (100, 0)]), None).0);
}),
        ("zero_area_polygon", || {
    assert!(tesselate(&chain(&[(0, 0), (100, 0), (50, 0), (25, 0)]), None).0);
}),
    ];
    crate::test_ref::run_cases(cases);
}

#[test]
fn self_intersecting_polygon() {
    let bowtie = chain(&[(0, 0), (100, 100), (100, 0), (0, 100)]);
    let (success, result) = tesselate(&bowtie, None);
    assert!(success);
    assert!(validate_triangulation(&result, &bowtie, false));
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
fn triangulation_edge_inputs() {
    let cases: &[(&str, fn())] = &[
        ("nearly_collinear_vertices", || {
    let nearly_collinear = chain(&[(0, 0), (1000000, 0), (2000000, 1), (3000000, 0), (1500000, 1000000)]);
    let (success, result) = tesselate(&nearly_collinear, None);
    assert!(success);
    assert!(validate_triangulation(&result, &nearly_collinear, false));
}),
        ("duplicate_vertices", || {
    let mut duplicate = ShapeLineChain::new();
    for (x, y) in [(0, 0), (0, 0), (100, 0), (100, 0), (100, 100), (100, 100), (0, 100), (0, 100)] {
        duplicate.append(V2::new(x, y), false);
    }
    duplicate.set_closed(true);
    let (success, result) = tesselate(&duplicate, None);
    assert!(success);
    assert!(validate_triangulation(&result, &duplicate, false));
}),
        ("extreme_coordinates", || {
    let large = 1000000000;
    let extreme = chain(&[(0, 0), (large, 0), (large, large), (0, large)]);
    let (success, result) = tesselate(&extreme, None);
    assert!(success);
    assert!(validate_triangulation(&result, &extreme, false));
}),
    ];
    crate::test_ref::run_cases(cases);
}

#[test]
fn source_outline_index_tracking() {
    let expected_outline_index = 5;
    let mut result = TriangulatedPolygon::new(expected_outline_index);
    let success = PolygonTriangulation::new(&mut result).tesselate_polygon(&create_triangle(100, V2::ZERO), None);
    assert!(success);
    assert_eq!(result.get_source_outline_index(), expected_outline_index);
}

#[test]
fn cache_triangulation_after_move_fresh_poly() {
    let mut poly_set = ShapePolySet::new();
    poly_set.add_outline(&chain(&[(0, 0), (10000, 0), (10000, 10000), (0, 10000)]));
    assert!(!poly_set.is_triangulation_up_to_date());
    poly_set.move_by(V2::new(1, 1));
    poly_set.cache_triangulation(true, false);
    assert!(poly_set.is_triangulation_up_to_date());
    assert!(poly_set.triangulated_poly_count() > 0);
}

#[test]
fn deleting_an_island_keeps_the_triangulation_and_updates_the_stored_hash() {
    let mut poly_set = ShapePolySet::new();
    poly_set.add_outline(&chain(&[(0, 0), (10000, 0), (10000, 10000), (0, 10000)]));
    poly_set.add_outline(&chain(&[(20000, 0), (30000, 0), (30000, 10000), (20000, 10000)]));
    poly_set.cache_triangulation(true, false);
    poly_set.delete_polygon_and_triangulation_data(0, false);
    poly_set.update_triangulation_data_hash();
    let mut remaining = ShapePolySet::new();
    remaining.add_outline(&chain(&[(20000, 0), (30000, 0), (30000, 10000), (20000, 10000)]));
    assert!(poly_set.is_triangulation_up_to_date());
    assert_eq!(poly_set.triangulated_poly_count(), 1);
    assert_eq!(poly_set.get_hash(), remaining.get_hash());
}

#[test]
fn a_ring_that_the_simplification_level_makes_collinear_gives_no_triangles() {
    for ring in [[(20, 80), (20, 200), (0, 200), (20, 40)], [(0, 0), (0, 500), (40, 500), (0, 1000)]] {
        let (success, result) = tesselate(&chain(&ring), None);
        assert!(success);
        assert_eq!(result.get_triangle_count(), 0);
    }
}
