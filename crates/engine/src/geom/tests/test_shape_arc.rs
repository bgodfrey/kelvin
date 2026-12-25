// Port of KiCad 10.0.8 qa/tests/libs/kimath/geometry/test_shape_arc.cpp.

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::convert_basic_shapes_to_polygon::transform_arc_to_polygon;
use crate::geom::eda_angle::EdaAngle;
use crate::geom::seg::Seg;
use crate::geom::shape::{ErrorLoc, MIN_PRECISION_IU, ShapeRef, ShapeType};
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_circle::ShapeCircle;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;

struct ArcProperties {
    center_point: V2,
    start_point: V2,
    end_point: V2,
    center_angle: f64,
    start_angle: f64,
    end_angle: f64,
    radius: i32,
    bbox: Box2I,
}

fn props(
    center: (i32, i32),
    start: (i32, i32),
    end: (i32, i32),
    angles: (f64, f64, f64),
    radius: i32,
    bbox: ((i32, i32), (i32, i32)),
) -> ArcProperties {
    ArcProperties {
        center_point: V2::new(center.0, center.1),
        start_point: V2::new(start.0, start.1),
        end_point: V2::new(end.0, end.1),
        center_angle: angles.0,
        start_angle: angles.1,
        end_angle: angles.2,
        radius,
        bbox: Box2I::from_size(V2::new(bbox.0.0, bbox.0.1), V2::new(bbox.1.0, bbox.1.1)),
    }
}

fn is_within(value: i64, nominal: i64, error: i64) -> bool {
    value >= nominal - error && value <= nominal + error
}

fn is_vec_within_tol(v: V2, exp: V2, tol: i32) -> bool {
    is_within(v.x as i64, exp.x as i64, tol as i64) && is_within(v.y as i64, exp.y as i64, tol as i64)
}

fn is_within_wrapped(value: f64, nominal: f64, wrap: f64, error: f64) -> bool {
    let mut diff = (value - nominal) % wrap;
    if diff > wrap / 2.0 {
        diff -= wrap;
    } else if diff < -wrap / 2.0 {
        diff += wrap;
    }
    diff.abs() <= error
}

fn is_box_within_tol(b: &Box2I, exp: &Box2I, tol: i32) -> bool {
    let (size, exp_size) = (b.size(), exp.size());
    is_vec_within_tol(b.position(), exp.position(), tol)
        && is_within(size.x, exp_size.x, tol as i64 * 2)
        && is_within(size.y, exp_size.y, tol as i64 * 2)
}

fn check_arc_geom(arc: &ShapeArc, p: &ArcProperties, syn_err_iu: i32) {
    let angle_tol_deg = 2.0;
    let pos_tol = 1;
    assert!(is_vec_within_tol(arc.p1(), p.end_point, pos_tol), "end {:?}", arc.p1());
    assert!(is_vec_within_tol(arc.center(), p.center_point, syn_err_iu), "center {:?}", arc.center());
    let central = arc.central_angle().as_degrees();
    let start = arc.start_angle().as_degrees();
    let end = arc.end_angle().as_degrees();
    assert!(is_within_wrapped(central, p.center_angle, 360.0, angle_tol_deg), "central {central}");
    assert!(is_within_wrapped(start, p.start_angle, 360.0, angle_tol_deg), "start {start}");
    assert!(is_within_wrapped(end, p.end_angle, 360.0, angle_tol_deg), "end angle {end}");
    let radius = arc.radius();
    assert!(radius >= (p.radius - syn_err_iu) as f64 && radius <= (p.radius + syn_err_iu) as f64, "radius {radius}");
    assert!((0.0..=360.0).contains(&start));
    assert!((0.0..=360.0).contains(&end));
    assert!((-360.0..=360.0).contains(&central));
    let chord = arc.chord();
    assert!(is_vec_within_tol(chord.a, p.start_point, pos_tol));
    assert!(is_vec_within_tol(chord.b, p.end_point, pos_tol));
    assert!(ShapeRef::Arc(arc).is_solid());
    assert!(is_box_within_tol(&arc.bbox(0), &p.bbox, pos_tol), "bbox {:?}", arc.bbox(0));
}

fn check_arc(arc: &ShapeArc, p: &ArcProperties, syn_err_iu: i32) {
    check_arc_geom(arc, p, syn_err_iu);
    let new_arc = arc.clone();
    assert_eq!(ShapeRef::Arc(&new_arc).shape_type(), ShapeType::Arc);
    check_arc_geom(&new_arc, p, syn_err_iu);
}

fn v(p: (i32, i32)) -> V2 {
    V2::new(p.0, p.1)
}

fn cpa(center: (i32, i32), start: (i32, i32), angle: f64, width: i32) -> ShapeArc {
    ShapeArc::from_center(v(center), v(start), EdaAngle::degrees(angle), width)
}

#[test]
fn basic_sme_geom() {
    let cases = [
        (
            "S(-100,0), M(0,100), E(100,0)",
            [(-100, 0), (0, 100), (100, 0)],
            props((0, 0), (-100, 0), (100, 0), (180.0, 180.0, 0.0), 100, ((-100, 0), (200, 100))),
        ),
        (
            "S(100,0), M(0,100), E(-100,0) (reversed)",
            [(100, 0), (0, 100), (-100, 0)],
            props((0, 0), (100, 0), (-100, 0), (-180.0, 0.0, 180.0), 100, ((-100, 0), (200, 100))),
        ),
        (
            "S(100,0), M(-100,0), E(0,100) (bad midpoint)",
            [(100, 0), (-100, 0), (0, 100)],
            props((0, 0), (100, 0), (0, 100), (-270.0, 0.0, 90.0), 100, ((-100, -100), (200, 200))),
        ),
    ];
    for (name, [s, m, e], p) in cases {
        println!("{name}");
        check_arc(&ShapeArc::new(v(s), v(m), v(e), 0), &p, 1);
    }
}

#[test]
fn basic_cpa_geom() {
    let cases = [
        (
            "C(0,0) 114 + 360 degree",
            ((0, 0), (-306451, 687368), 360.0),
            props(
                (0, 0),
                (-306451, 687368),
                (-306451, 687368),
                (360.0, 113.95929, 113.95929),
                752587,
                ((-752587, -752587), (1505174, 1505174)),
            ),
        ),
        (
            "C(0,0) 180 + 360 degree",
            ((0, 0), (-100, 0), 360.0),
            props((0, 0), (-100, 0), (-100, 0), (360.0, 180.0, 180.0), 100, ((-100, -100), (200, 200))),
        ),
        (
            "C(0,0) 180 + 90 degree",
            ((0, 0), (-100, 0), 90.0),
            props((0, 0), (-100, 0), (0, -100), (90.0, 180.0, 270.0), 100, ((-100, -100), (100, 100))),
        ),
        (
            "C(100,200)  0 - 30 degree",
            ((100, 200), (300, 200), -30.0),
            props((100, 200), (300, 200), (273, 100), (-30.0, 0.0, 330.0), 200, ((273, 100), (27, 100))),
        ),
        (
            "C(0,0) 30 + 120 degree",
            ((0, 0), (17320, 10000), 120.0),
            props((0, 0), (17320, 10000), (-17320, 10000), (120.0, 30.0, 150.0), 20000, ((-17320, 10000), (17320 * 2, 10000))),
        ),
        (
            "C(0,0) 150 + 240 degree",
            ((0, 0), (-17320, 10000), 240.0),
            props((0, 0), (-17320, 10000), (17320, 10000), (240.0, 150.0, 30.0), 20000, ((-20000, -20000), (40000, 30000))),
        ),
        (
            "C(0,0) 30 - 300 degree",
            ((0, 0), (17320, 10000), -240.0),
            props((0, 0), (17320, 10000), (-17320, 10000), (-240.0, 30.0, 150.0), 20000, ((-20000, -20000), (40000, 30000))),
        ),
    ];
    for (name, (center, start, angle), p) in cases {
        println!("{name}");
        check_arc(&cpa(center, start, angle, 0), &p, 1);
    }
}

#[test]
fn basic_ttr_geom() {
    let cases = [
        (
            "90 degree segments intersecting",
            (Seg::new(v((0, 0)), v((0, 1000))), Seg::new(v((0, 0)), v((1000, 0))), 1000),
            props((1000, 1000), (0, 1000), (1000, 0), (90.0, 180.0, 270.0), 1000, ((0, 0), (1000, 1000))),
        ),
        (
            "45 degree segments intersecting",
            (Seg::new(v((0, 0)), v((0, 1000))), Seg::new(v((0, 0)), v((1000, 1000))), 1000),
            props((1000, 2414), (0, 2414), (1707, 1707), (135.0, 180.0, 315.0), 1000, ((0, 1414), (1707, 1000))),
        ),
        (
            "135 degree segments intersecting",
            (Seg::new(v((0, 0)), v((0, 1000))), Seg::new(v((0, 0)), v((1000, -1000))), 1000),
            props((1000, 414), (0, 414), (293, -293), (45.0, 180.0, 225.0), 1000, ((0, -293), (293, 707))),
        ),
    ];
    for (name, (segment_1, segment_2, radius), base) in cases {
        for test_case in 0..8 {
            println!("{name} {test_case}");
            let (mut seg1, mut seg2) = (segment_1, segment_2);
            let mut p = props((0, 0), (0, 0), (0, 0), (0.0, 0.0, 0.0), base.radius, ((0, 0), (0, 0)));
            p.center_point = base.center_point;
            p.bbox = base.bbox;
            if test_case > 3 {
                seg1 = segment_2;
                seg2 = segment_1;
                p.end_point = base.start_point;
                p.start_point = base.end_point;
                p.start_angle = base.end_angle;
                p.end_angle = base.start_angle;
                p.center_angle = -base.center_angle;
            } else {
                p.start_point = base.start_point;
                p.end_point = base.end_point;
                p.start_angle = base.start_angle;
                p.end_angle = base.end_angle;
                p.center_angle = base.center_angle;
            }
            if test_case % 4 == 1 || test_case % 4 == 3 {
                std::mem::swap(&mut seg1.a, &mut seg1.b);
            }
            if test_case % 4 == 2 || test_case % 4 == 3 {
                std::mem::swap(&mut seg2.a, &mut seg2.b);
            }
            check_arc(&ShapeArc::from_segments(&seg1, &seg2, radius, 0), &p, MIN_PRECISION_IU);
        }
    }
}

#[test]
fn basic_sec_geom() {
    let cases = [
        ("180 deg, clockwise", ((100, 0), (0, 0), (50, 0)), true, (50, -50)),
        ("180 deg, anticlockwise", ((100, 0), (0, 0), (50, 0)), false, (50, 50)),
        ("180 deg flipped, clockwise", ((0, 0), (100, 0), (50, 0)), true, (50, 50)),
        ("180 deg flipped, anticlockwise", ((0, 0), (100, 0), (50, 0)), false, (50, -50)),
        ("90 deg, clockwise", ((-100, 0), (0, 100), (0, 0)), true, (-71, 71)),
        ("90 deg, anticlockwise", ((-100, 0), (0, 100), (0, 0)), false, (71, -71)),
    ];
    for (name, (start, end, center), cw, expected_mid) in cases {
        let mut arc = ShapeArc::default();
        arc.construct_from_start_end_center(v(start), v(end), v(center), cw, 0.0);
        assert_eq!(arc.arc_mid(), v(expected_mid), "{name}");
    }
}

#[test]
fn collide_circle() {
    let (s, m, e) = ((183000000, 65710001), (150496913, 147587363), (116291153, 66406583));
    let arc_clearance = 2000000 / 2;
    let circle = ShapeCircle::new(V2::new(116300000, 133100000), 300000);
    let (exp_result, exp_distance) = (true, 53319);
    let mut arc = ShapeArc::new(v(s), v(m), v(e), 0);
    let mut dist = -1;
    assert_eq!(ShapeRef::Arc(&arc).collide(&ShapeRef::Circle(&circle), arc_clearance, Some(&mut dist), None), exp_result);
    assert_eq!(dist, exp_distance);
    let mut dist = -1;
    arc.set_width(arc_clearance * 2);
    assert_eq!(ShapeRef::Arc(&arc).collide(&ShapeRef::Circle(&circle), 0, Some(&mut dist), None), exp_result);
    assert_eq!(dist, if exp_result { 0 } else { -1 });
}

#[test]
fn collide_pt() {
    let cases: &[(&str, ((i32, i32), (i32, i32), f64), i32, (i32, i32), bool, i32)] = &[
        (" 270deg, 0 cl, 0   deg    ", ((0, 0), (100, 0), 270.0), 0, (100, 0), true, 0),
        (" 270deg, 0 cl, 90  deg    ", ((0, 0), (100, 0), 270.0), 0, (0, 100), true, 0),
        (" 270deg, 0 cl, 180 deg    ", ((0, 0), (100, 0), 270.0), 0, (-100, 0), true, 0),
        (" 270deg, 0 cl, 270 deg    ", ((0, 0), (100, 0), 270.0), 0, (0, -100), true, 0),
        (" 270deg, 0 cl, 45  deg    ", ((0, 0), (100, 0), 270.0), 0, (71, 71), true, 0),
        (" 270deg, 0 cl, -45 deg    ", ((0, 0), (100, 0), 270.0), 0, (71, -71), false, -1),
        ("-270deg, 0 cl, 0   deg    ", ((0, 0), (100, 0), -270.0), 0, (100, 0), true, 0),
        ("-270deg, 0 cl, 90  deg    ", ((0, 0), (100, 0), -270.0), 0, (0, 100), true, 0),
        ("-270deg, 0 cl, 180 deg    ", ((0, 0), (100, 0), -270.0), 0, (-100, 0), true, 0),
        ("-270deg, 0 cl, 270 deg    ", ((0, 0), (100, 0), -270.0), 0, (0, -100), true, 0),
        ("-270deg, 0 cl, 45  deg    ", ((0, 0), (100, 0), -270.0), 0, (71, 71), false, -1),
        ("-270deg, 0 cl, -45 deg    ", ((0, 0), (100, 0), -270.0), 0, (71, -71), true, 0),
        (" 270deg, 5 cl, 0   deg, 5 pos X", ((0, 0), (100, 0), 270.0), 5, (105, 0), true, 5),
        (" 270deg, 5 cl, 0  deg, 5 pos Y", ((0, 0), (100, 0), 270.0), 5, (100, -5), true, 5),
        (" 270deg, 5 cl, 90  deg, 5 pos", ((0, 0), (100, 0), 270.0), 5, (0, 105), true, 5),
        (" 270deg, 5 cl, 180 deg, 5 pos", ((0, 0), (100, 0), 270.0), 5, (-105, 0), true, 5),
        (" 270deg, 5 cl, 270 deg, 5 pos", ((0, 0), (100, 0), 270.0), 5, (0, -105), true, 5),
        (" 270deg, 5 cl, 0   deg, 5 neg", ((0, 0), (100, 0), 270.0), 5, (105, 0), true, 5),
        (" 270deg, 5 cl, 90  deg, 5 neg", ((0, 0), (100, 0), 270.0), 5, (0, 105), true, 5),
        (" 270deg, 5 cl, 180 deg, 5 neg", ((0, 0), (100, 0), 270.0), 5, (-105, 0), true, 5),
        (" 270deg, 5 cl, 270 deg, 5 neg", ((0, 0), (100, 0), 270.0), 5, (0, -105), true, 5),
        (" 270deg, 5 cl, 45  deg, 5 pos", ((0, 0), (100, 0), 270.0), 5, (74, 75), true, 5),
        (" 270deg, 5 cl, -45 deg, 5 pos", ((0, 0), (100, 0), 270.0), 5, (74, -75), false, -1),
        (" 270deg, 5 cl, 45  deg, 5 neg", ((0, 0), (100, 0), 270.0), 5, (67, 67), true, 5),
        (" 270deg, 5 cl, -45 deg, 5 neg", ((0, 0), (100, 0), 270.0), 5, (67, -67), false, -1),
        (" 270deg, 4 cl, 0   deg pos", ((0, 0), (100, 0), 270.0), 4, (105, 0), false, -1),
        (" 270deg, 4 cl, 90  deg pos", ((0, 0), (100, 0), 270.0), 4, (0, 105), false, -1),
        (" 270deg, 4 cl, 180 deg pos", ((0, 0), (100, 0), 270.0), 4, (-105, 0), false, -1),
        (" 270deg, 4 cl, 270 deg pos", ((0, 0), (100, 0), 270.0), 4, (0, -105), false, -1),
        ("  90deg, 0 cl,   0 deg    ", ((0, 0), (71, -71), 90.0), 0, (71, -71), true, 0),
        ("  90deg, 0 cl,  45 deg    ", ((0, 0), (71, -71), 90.0), 0, (100, 0), true, 0),
        ("  90deg, 0 cl,  90 deg    ", ((0, 0), (71, -71), 90.0), 0, (71, 71), true, 0),
        ("  90deg, 0 cl, 135 deg    ", ((0, 0), (71, -71), 90.0), 0, (0, -100), false, -1),
        ("  90deg, 0 cl, -45 deg    ", ((0, 0), (71, -71), 90.0), 0, (0, 100), false, -1),
        (" -90deg, 0 cl,   0 deg    ", ((0, 0), (71, 71), -90.0), 0, (71, -71), true, 0),
        (" -90deg, 0 cl,  45 deg    ", ((0, 0), (71, 71), -90.0), 0, (100, 0), true, 0),
        (" -90deg, 0 cl,  90 deg    ", ((0, 0), (71, 71), -90.0), 0, (71, 71), true, 0),
        (" -90deg, 0 cl, 135 deg    ", ((0, 0), (71, 71), -90.0), 0, (0, -100), false, -1),
        (" -90deg, 0 cl, -45 deg    ", ((0, 0), (71, 71), -90.0), 0, (0, 100), false, -1),
        ("issue 11358 collide", ((119888000, 60452000), (120904000, 60452000), 360.0), 0, (120395500, 59571830), true, 0),
        ("issue 11358 dist", ((119888000, 60452000), (120904000, 60452000), 360.0), 100, (118872050, 60452000), true, 50),
    ];
    for &(name, (center, start, angle), clearance, point, exp_result, exp_distance) in cases {
        let mut arc = cpa(center, start, angle, 0);
        let mut dist = -1;
        assert_eq!(arc.collide_point(v(point), clearance, Some(&mut dist), None), exp_result, "{name} clearance");
        assert_eq!(dist, exp_distance, "{name} clearance");
        let mut dist = -1;
        arc.set_width(clearance * 2);
        assert_eq!(arc.collide_point(v(point), 0, Some(&mut dist), None), exp_result, "{name} width");
        assert_eq!(dist, if exp_result { 0 } else { -1 }, "{name} width");
    }
}

#[test]
fn collide_seg() {
    let cases: &[(&str, ((i32, i32), (i32, i32), f64), i32, ((i32, i32), (i32, i32)), bool, i32, (i32, i32))] = &[
        ("0   deg    ", ((0, 0), (100, 0), 270.0), 0, ((100, 0), (50, 0)), true, 0, (100, 0)),
        ("90  deg    ", ((0, 0), (100, 0), 270.0), 0, ((0, 100), (0, 50)), true, 0, (0, 100)),
        ("180 deg    ", ((0, 0), (100, 0), 270.0), 0, ((-100, 0), (-50, 0)), true, 0, (-100, 0)),
        ("270 deg    ", ((0, 0), (100, 0), 270.0), 0, ((0, -100), (0, -50)), true, 0, (0, -100)),
        ("45  deg    ", ((0, 0), (100, 0), 270.0), 0, ((71, 71), (35, 35)), true, 0, (70, 70)),
        ("-45 deg    ", ((0, 0), (100, 0), 270.0), 0, ((71, -71), (35, -35)), false, -1, (0, 0)),
        ("seg inside arc start", ((0, 0), (71, -71), 90.0), 10, ((90, 0), (-35, 0)), true, 10, (100, 0)),
        ("seg inside arc end", ((0, 0), (71, -71), 90.0), 10, ((-35, 0), (90, 0)), true, 10, (100, 0)),
        (
            "large diameter arc",
            ((172367922, 82282076), (162530000, 92120000), -45.0),
            433300,
            ((162096732, 92331236), (162096732, 78253268)),
            true,
            433268,
            (162530000, 92120000),
        ),
        (
            "upside down collide",
            ((26250000, 16520000), (28360000, 16520000), 90.0),
            0,
            ((27545249, 18303444), (27545249, 18114500)),
            true,
            0,
            (27545249, 18185662),
        ),
    ];
    for &(name, (center, start, angle), clearance, (sa, sb), exp_result, exp_distance, collide_point) in cases {
        let seg = Seg::new(v(sa), v(sb));
        let mut arc = cpa(center, start, angle, 0);
        let mut dist = -1;
        assert_eq!(arc.collide_seg(&seg, clearance, Some(&mut dist), None), exp_result, "{name} clearance");
        assert_eq!(dist, exp_distance, "{name} clearance");
        if exp_result {
            let mut dist = -1;
            let mut location = V2::ZERO;
            arc.collide_seg(&seg, clearance, Some(&mut dist), Some(&mut location));
            assert_eq!(location, v(collide_point), "{name} collide point");
        }
        let mut dist = -1;
        arc.set_width(clearance * 2);
        assert_eq!(arc.collide_seg(&seg, 0, Some(&mut dist), None), exp_result, "{name} width");
        assert_eq!(dist, if exp_result { 0 } else { -1 }, "{name} width");
    }
}

fn mm_to_iu(mm: f64) -> i32 {
    (if mm < 0.0 { mm * 1e6 - 0.5 } else { mm * 1e6 + 0.5 }) as i32
}

fn arc_mm(d: [f64; 6]) -> ShapeArc {
    ShapeArc::from_center(
        V2::new(mm_to_iu(d[0]), mm_to_iu(d[1])),
        V2::new(mm_to_iu(d[2]), mm_to_iu(d[3])),
        EdaAngle::degrees(d[4]),
        mm_to_iu(d[5]),
    )
}

#[test]
fn collide_arc() {
    let cases: &[(&str, [f64; 6], [f64; 6], f64, bool)] = &[
        (
            "case 1: No intersection",
            [73.843527, 74.355869, 71.713528, 72.965869, -76.36664803, 0.2],
            [71.236473, 74.704131, 73.366472, 76.094131, -76.36664803, 0.2],
            0.0,
            false,
        ),
        (
            "case 2: No intersection",
            [82.542335, 74.825975, 80.413528, 73.435869, -76.4, 0.2],
            [76.491192, 73.839894, 78.619999, 75.23, -76.4, 0.2],
            0.0,
            false,
        ),
        (
            "case 3: No intersection",
            [89.318807, 74.810106, 87.19, 73.42, -76.4, 0.2],
            [87.045667, 74.632941, 88.826472, 75.794131, -267.9, 0.2],
            0.0,
            false,
        ),
        (
            "case 4: Co-centered not intersecting",
            [94.665667, 73.772941, 96.446472, 74.934131, -267.9, 0.2],
            [94.665667, 73.772941, 93.6551, 73.025482, -255.5, 0.2],
            0.0,
            false,
        ),
        (
            "case 5: Not intersecting, but end points very close",
            [72.915251, 80.493054, 73.570159, 81.257692, -260.5, 0.2],
            [73.063537, 82.295989, 71.968628, 81.581351, -255.5, 0.2],
            0.0,
            false,
        ),
        (
            "case 6: Coincident centers, colliding due to arc thickness",
            [79.279991, 80.67988, 80.3749, 81.394518, -255.5, 0.3],
            [79.279991, 80.67988, 80.3749, 81.694518, -255.5, 0.3],
            0.0,
            true,
        ),
        (
            "case 7: Single intersection",
            [88.495265, 81.766089, 90.090174, 82.867869, -255.5, 0.2],
            [86.995265, 81.387966, 89.090174, 82.876887, -255.5, 0.2],
            0.0,
            true,
        ),
        (
            "case 8: Double intersection",
            [96.149734, 81.792126, 94.99, 83.37, -347.2, 0.2],
            [94.857156, 81.240589, 95.91, 83.9, -288.5, 0.2],
            0.0,
            true,
        ),
        (
            "case 9: Endpoints within arc width",
            [72.915251, 86.493054, 73.970159, 87.257692, -260.5, 0.2],
            [73.063537, 88.295989, 71.968628, 87.581351, -255.5, 0.2],
            0.0,
            true,
        ),
        (
            "case 10: Endpoints close, outside, no collision",
            [78.915251, 86.393054, 79.970159, 87.157692, 99.5, 0.2],
            [79.063537, 88.295989, 77.968628, 87.581351, -255.5, 0.2],
            0.0,
            false,
        ),
        (
            "case 11: Endpoints close, inside, collision due to arc width",
            [85.915251, 86.993054, 86.970159, 87.757692, 99.5, 0.2],
            [86.063537, 88.295989, 84.968628, 87.581351, -255.5, 0.2],
            0.0,
            true,
        ),
        (
            "case 12: Simulated differential pair length-tuning",
            [94.6551, 88.296, 95.6551, 88.296, 90.0, 0.1],
            [94.6551, 88.296, 95.8551, 88.296, 90.0, 0.1],
            0.1,
            false,
        ),
        (
            "case 13: One arc fully enclosed in other, non-concentric",
            [73.77532, 93.413654, 75.70532, 93.883054, 60.0, 0.1],
            [73.86532, 93.393054, 75.86532, 93.393054, 90.0, 0.3],
            0.0,
            true,
        ),
        (
            "case 14: One arc fully enclosed in other, concentric",
            [79.87532, 93.413654, 81.64532, 94.113054, 60.0, 0.1],
            [79.87532, 93.413654, 81.86532, 93.393054, 90.0, 0.3],
            0.0,
            true,
        ),
        (
            "case 15: Arcs separated by clearance",
            [303.7615, 149.9252, 303.695968, 149.925237, 90.0262, 0.065],
            [303.6345, 149.2637, 303.634523, 148.85619, 89.9957, 0.065],
            0.15,
            false,
        ),
    ];
    for &(name, d1, d2, clearance_mm, exp_result) in cases {
        let arc1 = arc_mm(d1);
        let arc2 = arc_mm(d2);
        let mut arc1_slc = ShapeLineChain::from_arc(&arc_mm(d1), false, None);
        arc1_slc.set_width(0);
        let mut arc2_slc = ShapeLineChain::from_arc(&arc_mm(d2), false, None);
        arc2_slc.set_width(0);
        let (a1, a2) = (ShapeRef::Arc(&arc1), ShapeRef::Arc(&arc2));
        let (c1, c2) = (ShapeRef::LineChain(&arc1_slc), ShapeRef::LineChain(&arc2_slc));
        let mut actual = 0;
        let mut location = V2::ZERO;
        let cl = mm_to_iu(clearance_mm);
        let arc_to_arc = a1.collide(&a2, cl, Some(&mut actual), Some(&mut location));
        let arc_to_chain = a1.collide(&c2, cl + arc2.width() / 2, Some(&mut actual), Some(&mut location));
        let chain_to_arc = c1.collide(&a2, cl + arc1.width() / 2, Some(&mut actual), Some(&mut location));
        let chain_to_chain =
            c1.collide(&c2, arc1.width() / 2 + arc2.width() / 2, Some(&mut actual), Some(&mut location));
        assert_eq!(arc_to_arc, exp_result, "{name} arc to arc");
        assert_eq!(arc_to_chain, exp_result, "{name} arc to chain");
        assert_eq!(chain_to_arc, exp_result, "{name} chain to arc");
        assert_eq!(chain_to_chain, exp_result, "{name} chain to chain");
    }
}

#[test]
fn collide_arc_to_shape_line_chain() {
    let arc = ShapeArc::new(V2::new(206000000, 140110000), V2::new(201574617, 139229737), V2::new(197822958, 136722959), 250000);
    let lc = ShapeLineChain::from_points(
        &[
            V2::new(159600000, 142500000),
            V2::new(159600000, 142600000),
            V2::new(166400000, 135800000),
            V2::new(166400000, 111600000),
            V2::new(190576804, 111600000),
            V2::new(192242284, 113265480),
            V2::new(192255720, 113265480),
            V2::new(203682188, 124691948),
            V2::new(203682188, 140332188),
            V2::new(206000000, 142650000),
        ],
        false,
    );
    assert!(ShapeRef::Arc(&arc).collide(&ShapeRef::LineChain(&lc), 100000, None, None));
    assert!(ShapeRef::LineChain(&lc).collide(&ShapeRef::Arc(&arc), 100000, None, None));
    let seg = Seg::new(V2::new(203682188, 124691948), V2::new(203682188, 140332188));
    assert!(arc.collide_seg(&seg, 0, None, None));
}

#[test]
fn collide_arc_to_polygon_approximation() {
    let arc = ShapeArc::from_center(V2::new(73843527, 74355869), V2::new(71713528, 72965869), EdaAngle::degrees(-76.36664803), 1000000);
    let mut arc_buffer = ShapePolySet::new();
    let clearance = (arc.width() * 3) / 2;
    let polygon_approximation_error = ShapeArc::default_accuracy_for_pcb();
    transform_arc_to_polygon(
        &mut arc_buffer,
        arc.p0(),
        arc.arc_mid(),
        arc.p1(),
        arc.width() + 2 * clearance,
        polygon_approximation_error,
        ErrorLoc::Outside,
    );
    assert_eq!(arc_buffer.outline_count(), 1);
    assert_eq!(arc_buffer.hole_count(0), 0);
    let arcbbox = arc.bbox(clearance * 4);
    let w = arcbbox.width() as i32;
    let zone_outline = ShapeLineChain::from_points(
        &[arcbbox.position(), arcbbox.position() + V2::new(w, 0), arcbbox.end(), arcbbox.end() - V2::new(w, 0)],
        true,
    );
    let mut zone_fill = ShapePolySet::new();
    zone_fill.add_outline(&zone_outline);
    zone_fill.add_hole(arc_buffer.coutline(0), -1);
    zone_fill.cache_triangulation(false, false);
    let mut actual = 0;
    let mut location = V2::ZERO;
    let epsilon = polygon_approximation_error / 10;
    let arc_ref = ShapeRef::Arc(&arc);
    assert!(ShapeRef::PolySet(&zone_fill).collide(&arc_ref, clearance + epsilon, Some(&mut actual), Some(&mut location)));
    assert!(!ShapeRef::PolySet(&zone_fill).collide(&arc_ref, clearance - epsilon, Some(&mut actual), Some(&mut location)));
}

fn are_points_near_circle(points: &[V2], centre: V2, rad: i32, tol: i32) -> bool {
    points.iter().all(|&p| is_within((centre - p).euclidean_norm() as i64, rad as i64, tol as i64))
}

#[test]
fn arc_to_polyline() {
    let cases = [
        ("Zero rad", ((0, 0), (0, 0), 180.0)),
        ("Semicircle", ((0, 0), (-1000000, 0), 180.0)),
        ("Extremely small semicircle", ((0, 0), (-1000, 0), -180.0)),
        ("Non-round geometry", ((0, 0), (1234567, 0), 42.22)),
    ];
    let accuracy = 100;
    let epsilon = 1;
    for (name, (center, start, angle)) in cases {
        let this_arc = cpa(center, start, angle, 0);
        let chain = this_arc.convert_to_polyline(accuracy, None);
        assert_eq!(chain.cpoint(0), v(start), "{name}");
        assert_eq!(chain.clast_point(), this_arc.p1(), "{name}");
        let radius = (v(center) - v(start)).euclidean_norm();
        let ends: Vec<V2> = (0..chain.point_count()).map(|i| chain.cpoint(i)).collect();
        assert!(are_points_near_circle(&ends, v(center), radius, accuracy + epsilon), "{name} ends");
        let mids: Vec<V2> = (0..chain.point_count() - 1).map(|i| (chain.cpoint(i) + chain.cpoint(i + 1)) / 2.0).collect();
        assert!(are_points_near_circle(&mids, v(center), radius, accuracy + epsilon), "{name} mids");
    }
}

fn transform_arc(start: V2, mid: V2, end: V2, width: i32) -> ShapePolySet {
    let mut buffer = ShapePolySet::new();
    transform_arc_to_polygon(&mut buffer, start, mid, end, width, 5000, ErrorLoc::Inside);
    buffer
}

#[test]
fn transform_shallow_arc_to_polygon() {
    let (end, width) = (V2::new(10000000, 0), 250000);
    let buffer = transform_arc(V2::new(0, 0), V2::new(5000000, 5), end, width);
    assert!(buffer.outline_count() >= 1);
    let outline = buffer.coutline(0);
    assert!(outline.is_closed());
    assert!(outline.point_count() >= 3);
    let bbox = outline.bbox(0);
    assert!(bbox.width() <= (end.x + width * 2) as i64);
    assert!(bbox.height() <= (width * 2 + 100) as i64);
}

#[test]
fn transform_issue22475_arc_to_polygon() {
    let buffer = transform_arc(V2::new(0, 0), V2::new(810000, 12960), V2::new(1620000, 0), 200000);
    assert!(buffer.outline_count() >= 1);
    let outline = buffer.coutline(0);
    assert!(outline.is_closed());
    assert!(outline.point_count() >= 3);
    let bbox = outline.bbox(0);
    assert!(bbox.width() <= 3000000, "width {}", bbox.width());
    assert!(bbox.height() <= 1000000, "height {}", bbox.height());
}

#[test]
fn collide_nearly_flat_arc_does_not_overflow() {
    let arc = ShapeArc::new(V2::new(68208364, -8000), V2::new(771364, 500000), V2::new(35224335, -7999), 1270000);
    assert!(arc.radius() >= i32::MAX as f64 / 2.0);
    let mut actual = 0;
    let mut location = V2::ZERO;
    arc.collide_point(V2::new(35224298, -5381), 635000, Some(&mut actual), Some(&mut location));
    let test_seg = Seg::new(V2::new(35224298, -5381), V2::new(35696364, -32988651));
    arc.collide_seg(&test_seg, 635000, Some(&mut actual), Some(&mut location));
}

#[test]
fn degenerate_arc_coincident_points() {
    let arc = ShapeArc::new(V2::new(135674000, 84576744), V2::new(135673999, 84576744), V2::new(135673998, 84576744), 100000);
    assert!(arc.radius() < 10.0);
    let poly = arc.convert_to_polyline(ShapeArc::default_accuracy_for_pcb(), None);
    assert!(poly.bbox(0).width() < 1000);
    assert!(poly.bbox(0).height() < 1000);
    assert!(arc.length() < 1000.0);
}
