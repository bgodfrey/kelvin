// Port of KiCad 10.0.8 qa/tests/pcbnew/router/test_pns_walkaround_arcs.cpp.

use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::V2;
use crate::router::pns_line::Line;

fn build_line_with_trailing_arc() -> ShapeLineChain {
    let mut chain = ShapeLineChain::new();
    chain.append(V2::new(0, 0), false);
    chain.append(V2::new(40000000, 0), false);
    chain.append_arc(&ShapeArc::new(V2::new(40000000, 0), V2::new(50000000, 10000000), V2::new(60000000, 0), 0));
    chain.append(V2::new(100000000, 0), false);
    chain
}

fn make_line(chain: &ShapeLineChain) -> Line {
    let mut line = Line::default();
    line.set_width(250000);
    line.set_shape(chain.clone());
    line
}

fn build_obstacle_hull() -> ShapeLineChain {
    let mut hull = ShapeLineChain::new();
    hull.append(V2::new(10000000, -5000000), false);
    hull.append(V2::new(20000000, -5000000), false);
    hull.append(V2::new(20000000, 5000000), false);
    hull.append(V2::new(10000000, 5000000), false);
    hull.set_closed(true);
    hull
}

#[test]
fn walkaround_arc_cases() {
    let cases: [(&str, fn()); 2] = [
        ("arc_outside_the_obstacle_survives", || {
            let original = build_line_with_trailing_arc();
            assert_eq!(original.arc_count(), 1);

            let line = make_line(&original);
            let mut path = ShapeLineChain::new();
            assert!(line.walkaround(&build_obstacle_hull(), &mut path, true));

            assert!(path.arc_count() == 1, "The walkaround flattened an arc it never touched");
            assert!(path.cpoint(-1) == original.cpoint(-1));
        }),
        ("arcless_line_is_unaffected", || {
            let mut original = ShapeLineChain::new();
            original.append(V2::new(0, 0), false);
            original.append(V2::new(100000000, 0), false);

            let line = make_line(&original);
            let mut path = ShapeLineChain::new();
            assert!(line.walkaround(&build_obstacle_hull(), &mut path, true));

            assert_eq!(path.arc_count(), 0);
            assert!(path.cpoint(0) == original.cpoint(0));
            assert!(path.cpoint(-1) == original.cpoint(-1));
        }),
    ];
    crate::test_ref::run_cases(&cases);
}

