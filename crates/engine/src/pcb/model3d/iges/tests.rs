use super::*;
use crate::pcb::model3d::s3d_model::S3dModel;

const BOX: &str = include_str!("../../../../../../xtask/fixtures/render3d/iges/box.igs");
const PLATE: &str = include_str!("../../../../../../xtask/fixtures/render3d/iges/plate.igs");
const BREP: &str = include_str!("../../../../../../xtask/fixtures/render3d/iges/brep.igs");
const QUADRICS: &str = include_str!("../../../../../../xtask/fixtures/render3d/iges/quadrics.igs");
const RING: &str = include_str!("../../../../../../xtask/fixtures/render3d/iges/ring.igs");
const BALL: &str = include_str!("../../../../../../xtask/fixtures/render3d/iges/ball.igs");
const BARREL: &str = include_str!("../../../../../../xtask/fixtures/render3d/iges/barrel.igs");
const FAN: &str = include_str!("../../../../../../xtask/fixtures/render3d/iges/fan.igs");
const SHEET: &str = include_str!("../../../../../../xtask/fixtures/render3d/iges/sheet.igs");
const ELLIPSE: &str = include_str!("../../../../../../xtask/fixtures/render3d/iges/ellipse.igs");
const SWEEP: &str = include_str!("../../../../../../xtask/fixtures/render3d/iges/sweep.igs");
const BOUNDED: &str = include_str!("../../../../../../xtask/fixtures/render3d/iges/bounded.igs");
const BOUNDED_HOLE: &str = include_str!("../../../../../../xtask/fixtures/render3d/iges/bounded_hole.igs");
const BOUNDED_INNER: &str = include_str!("../../../../../../xtask/fixtures/render3d/iges/bounded_inner.igs");
const BOUNDED_ZERO: &str = include_str!("../../../../../../xtask/fixtures/render3d/iges/bounded_zero.igs");
const BOUNDED_MODEL: &str = include_str!("../../../../../../xtask/fixtures/render3d/iges/bounded_model.igs");
const SPLINE: &str = include_str!("../../../../../../xtask/fixtures/render3d/iges/spline.igs");

fn model(text: &str) -> S3dModel {
    load_text(text).expect("the model loads").get_model().expect("the model has meshes")
}

fn triangles(model: &S3dModel) -> usize {
    model.meshes.iter().map(|mesh| mesh.face_idx.len() / 3).sum()
}

fn extent(model: &S3dModel, axis: usize) -> (f32, f32) {
    let values = model.meshes.iter().flat_map(|mesh| &mesh.positions).map(|p| p[axis]);
    (values.clone().fold(f32::MAX, f32::min), values.fold(f32::MIN, f32::max))
}

fn colours(model: &S3dModel) -> Vec<[f32; 3]> {
    let mut all: Vec<[f32; 3]> = model.meshes.iter().map(|mesh| model.materials[mesh.material_idx as usize].diffuse).collect();
    all.sort_by(|a, b| a.partial_cmp(b).unwrap());
    all
}

#[test]
fn a_box_of_six_trimmed_patches_is_drawn_on_both_sides_with_the_colours_of_its_faces() {
    let model = model(BOX);
    assert_eq!(triangles(&model), 6 * 2 * 2);
    assert_eq!(extent(&model, 0), (-5.0, 5.0));
    assert_eq!(extent(&model, 2), (0.0, 4.0));
    let colours = colours(&model);
    assert!(colours.contains(&[1.0, 0.0, 0.0]) && colours.contains(&[0.0, 1.0, 0.0]) && colours.contains(&[1.0, 0.5, 0.0]), "{colours:?}");
}

#[test]
fn a_plate_with_a_round_hole_has_the_hole_and_the_wall_of_a_rational_cylinder() {
    let model = model(PLATE);
    let (low, high) = extent(&model, 0);
    assert!((low + 5.0).abs() < 1e-3 && (high - 5.0).abs() < 1e-3, "{low} {high}");
    let wall = model.meshes.iter().find(|mesh| model.materials[mesh.material_idx as usize].diffuse == [0.0, 1.0, 0.0]).expect("the green wall");
    for position in &wall.positions {
        let radius = (position[0] - 1.0).hypot(position[1] - 0.5);
        assert!((radius - 2.0).abs() < 0.01, "{radius}");
    }
    let top_area: f32 = model.meshes.iter().filter(|mesh| model.materials[mesh.material_idx as usize].diffuse == [0.6; 3]).map(mesh_area_facing_up).sum();
    let expected = 10.0 * 8.0 - std::f32::consts::PI * 4.0;
    assert!((top_area - 4.0 * expected).abs() < 0.05 * expected, "{top_area}");
}

fn mesh_area_facing_up(mesh: &crate::pcb::model3d::s3d_model::SMesh) -> f32 {
    let mut area = 0.0;
    for triangle in mesh.face_idx.chunks(3) {
        let [a, b, c] = [triangle[0], triangle[1], triangle[2]].map(|i| mesh.positions[i as usize]);
        if (a[2] - b[2]).abs() < 1e-6 && (b[2] - c[2]).abs() < 1e-6 {
            area += ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() / 2.0;
        }
    }
    area
}

#[test]
fn a_solid_of_edge_loop_faces_gives_its_triangles_once_per_side() {
    let model = model(BREP);
    assert_eq!(triangles(&model), 6 * 2 * 2);
}

fn coloured<'a>(model: &'a S3dModel, colour: [f32; 3]) -> &'a crate::pcb::model3d::s3d_model::SMesh {
    model.meshes.iter().find(|mesh| model.materials[mesh.material_idx as usize].diffuse == colour).unwrap_or_else(|| panic!("a mesh of the colour {colour:?}"))
}

#[test]
fn a_cylinder_and_a_cone_of_the_analytic_surfaces_have_their_radius_at_every_height() {
    let model = model(QUADRICS);
    assert_eq!(extent(&model, 2), (0.0, 5.0));
    let wall = coloured(&model, [1.0, 0.0, 0.0]);
    assert!(wall.positions.len() > 16);
    for position in &wall.positions {
        assert!(((position[0].hypot(position[1])) - 2.0).abs() < 0.01 && (0.0..=3.0).contains(&position[2]), "{position:?}");
    }
    let cone = coloured(&model, [1.0, 1.0, 0.0]);
    assert!(cone.positions.len() > 16);
    let tilt = 20f32.to_radians().tan();
    for position in &cone.positions {
        let expected = 2.0 - (position[2] - 3.0) * tilt;
        assert!((position[0].hypot(position[1]) - expected).abs() < 0.01 && (2.99..=5.01).contains(&position[2]), "{position:?}");
    }
}

#[test]
fn the_unit_flag_of_the_global_section_gives_millimetres_per_unit() {
    let fields = |flag: &str, name: &str| {
        let mut fields = vec![String::new(); 13];
        fields.extend([flag.to_string(), name.to_string()]);
        records::unit_millimetres(&fields)
    };
    assert_eq!(fields("2", "MM"), 1.0);
    assert_eq!(fields("1", "INCH"), 25.4);
    assert_eq!(fields("3", "CM"), 10.0);
    assert_eq!(fields("8", ""), 0.0254);
    assert_eq!(records::parse(BOX).map(|iges| iges.millimetres_per_unit), Ok(1.0));
}

#[test]
fn a_file_that_is_not_iges_gives_a_syntax_error() {
    assert_eq!(load_text("not an iges file\n").err(), Some(StepError::Syntax));
}

#[test]
fn a_spherical_zone_has_the_radius_of_the_sphere_at_every_point_and_spans_its_latitudes() {
    let model = model(BALL);
    let zone = coloured(&model, [1.0, 0.0, 0.0]);
    assert!(zone.positions.len() > 40, "{}", zone.positions.len());
    let (mut low, mut high) = (f32::MAX, f32::MIN);
    for position in &zone.positions {
        let radius = (position[0].powi(2) + position[1].powi(2) + (position[2] - 3.5).powi(2)).sqrt();
        assert!((radius - 3.0).abs() < 0.02, "{position:?} {radius}");
        low = low.min(position[2]);
        high = high.max(position[2]);
    }
    assert!((low - 2.0).abs() < 0.01 && (high - 5.5).abs() < 0.01, "{low} {high}");
    let area: f32 = zone.face_idx.chunks(3).map(|t| {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| zone.positions[i as usize]);
        let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
        let cross = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        (cross[0].powi(2) + cross[1].powi(2) + cross[2].powi(2)).sqrt() / 2.0
    }).sum();
    let expected = 2.0 * std::f32::consts::PI * 3.0 * 3.5;
    assert!((area - 2.0 * expected).abs() < 0.03 * expected, "{area} {expected}");
}

fn surface_area(mesh: &crate::pcb::model3d::s3d_model::SMesh) -> f32 {
    mesh.face_idx.chunks(3).map(|t| {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| mesh.positions[i as usize]);
        let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
        let cross = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        (cross[0].powi(2) + cross[1].powi(2) + cross[2].powi(2)).sqrt() / 2.0
    }).sum()
}

#[test]
fn the_two_halves_of_a_torus_lie_on_the_surface_on_either_side_of_the_central_circle() {
    let model = model(RING);
    for (colour, outside) in [([1.0, 0.0, 0.0], true), ([0.0, 0.0, 1.0], false)] {
        let half = coloured(&model, colour);
        assert!(half.positions.len() > 100, "{}", half.positions.len());
        for position in &half.positions {
            let ring = position[0].hypot(position[1]);
            let distance = ((ring - 3.0).powi(2) + (position[2] - 2.0).powi(2)).sqrt();
            assert!((distance - 1.0).abs() < 0.02, "{position:?} {distance}");
            assert!(if outside { ring >= 2.99 } else { ring <= 3.01 }, "{position:?}");
        }
        let pi = std::f32::consts::PI;
        let expected = 2.0 * pi * (3.0 * pi + if outside { 2.0 } else { -2.0 });
        assert!((surface_area(half) - 2.0 * expected).abs() < 0.04 * expected, "{} {expected}", surface_area(half));
    }
}

#[test]
fn a_surface_of_revolution_turns_its_arc_round_the_axis_and_a_tabulated_cylinder_lifts_its_arc_along_the_vector() {
    let barrel = model(BARREL);
    let band = coloured(&barrel, [1.0, 0.0, 0.0]);
    assert!(band.positions.len() > 100, "{}", band.positions.len());
    for position in &band.positions {
        let radius = (position[0].powi(2) + position[1].powi(2) + (position[2] - 2.0).powi(2)).sqrt();
        assert!((radius - 3.0).abs() < 0.02, "{position:?} {radius}");
    }
    let half = 40f32.to_radians();
    assert!((surface_area(band) - 2.0 * 2.0 * std::f32::consts::PI * 3.0 * 3.0 * half.sin() * 2.0).abs() < 0.04 * surface_area(band), "{}", surface_area(band));
    let fan = model(FAN);
    let wall = coloured(&fan, [0.0, 1.0, 0.0]);
    assert!(wall.positions.len() > 20, "{}", wall.positions.len());
    for position in &wall.positions {
        assert!((position[0].hypot(position[1]) - 3.0).abs() < 0.01 && position[1] >= -0.01 && (0.0..=2.0).contains(&position[2]), "{position:?}");
    }
    let expected = std::f32::consts::PI * 3.0 * 2.0;
    assert!((surface_area(wall) - 2.0 * expected).abs() < 0.03 * expected, "{} {expected}", surface_area(wall));
}

#[test]
fn a_ruled_surface_joins_the_points_of_its_two_lines_at_equal_parameters() {
    let sheet = model(SHEET);
    let patch = coloured(&sheet, [0.0, 0.0, 1.0]);
    assert!(patch.positions.len() >= 4, "{}", patch.positions.len());
    for position in &patch.positions {
        let across = (position[1] + 3.0) / 6.0;
        let expected = across * (2.0 - (position[0] + 4.0) * 3.0 / 8.0);
        assert!((position[2] - expected).abs() < 0.01 && position[0].abs() <= 4.01 && position[1].abs() <= 3.01, "{position:?} {expected}");
    }
}

#[test]
fn a_conic_arc_of_form_one_is_a_rotated_ellipse_and_the_face_it_closes_with_its_chord_has_half_the_ellipse_area() {
    let model = model(ELLIPSE);
    let mesh = &model.meshes[0];
    let (a, b, turn, centre) = (4.0_f64, 2.2_f64, 30.0_f64.to_radians(), [1.0_f64, 0.5]);
    let mut area = 0.0_f64;
    for position in &mesh.positions {
        assert!((position[2] - 1.5).abs() < 1e-4, "{position:?}");
        let offset = [f64::from(position[0]) - centre[0], f64::from(position[1]) - centre[1]];
        let along = offset[0] * turn.cos() + offset[1] * turn.sin();
        let across = -offset[0] * turn.sin() + offset[1] * turn.cos();
        assert!((along / a).powi(2) + (across / b).powi(2) <= 1.0 + 1e-3 && across >= -1e-3, "{position:?}");
    }
    for triangle in mesh.face_idx.chunks(3) {
        let [p, q, r] = [triangle[0], triangle[1], triangle[2]].map(|i| mesh.positions[i as usize]);
        area += f64::from((q[0] - p[0]) * (r[1] - p[1]) - (r[0] - p[0]) * (q[1] - p[1])).abs() / 2.0;
    }
    let expected = std::f64::consts::PI * a * b;
    assert!((area - expected).abs() < 0.02 * expected, "{area} {expected}");
}

#[test]
fn a_parametric_spline_of_two_cubic_segments_bounds_a_face_of_the_area_under_its_curve() {
    let model = model(SPLINE);
    let mesh = &model.meshes[0];
    let mut area = 0.0_f64;
    for position in &mesh.positions {
        assert!((position[2] - 1.5).abs() < 1e-4 && position[1] >= -1e-3 && position[1] <= 2.01 && position[0].abs() <= 3.01, "{position:?}");
    }
    for triangle in mesh.face_idx.chunks(3) {
        let [p, q, r] = [triangle[0], triangle[1], triangle[2]].map(|i| mesh.positions[i as usize]);
        area += f64::from((q[0] - p[0]) * (r[1] - p[1]) - (r[0] - p[0]) * (q[1] - p[1])).abs() / 2.0;
    }
    assert!((area - 2.0 * 7.75).abs() < 0.3, "{area}");
}

#[test]
fn a_trim_on_a_swept_surface_with_a_curved_generatrix_that_winds_over_half_a_turn_keeps_the_patch_between_its_edges() {
    let model = model(SWEEP);
    let mesh = &model.meshes[0];
    let (big, small, lo, hi, first, last) = (4.0_f64, 1.5_f64, -1.0_f64, 2.2_f64, 0.6_f64, 4.2_f64);
    for position in &mesh.positions {
        let (x, y, z) = (f64::from(position[0]), f64::from(position[1]), f64::from(position[2]));
        let ring = x.hypot(y);
        assert!(((ring - big).hypot(z) - small).abs() < 1e-2, "{position:?} lies on the tube");
        let turn = y.atan2(x).rem_euclid(std::f64::consts::TAU);
        assert!(turn >= first - 1e-2 && turn <= last + 1e-2, "{position:?} turns {turn}");
        let around = z.atan2(ring - big);
        assert!(around >= lo - 1e-2 && around <= hi + 1e-2, "{position:?} is at {around} round the tube");
    }
    let mut area = 0.0_f64;
    for triangle in mesh.face_idx.chunks(3) {
        let [p, q, r] = [triangle[0], triangle[1], triangle[2]].map(|i| mesh.positions[i as usize].map(f64::from));
        let (u, v) = ([q[0] - p[0], q[1] - p[1], q[2] - p[2]], [r[0] - p[0], r[1] - p[1], r[2] - p[2]]);
        let cross = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        area += (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt() / 2.0;
    }
    let expected = 2.0 * small * (last - first) * (big * (hi - lo) + small * (hi.sin() - lo.sin()));
    assert!((area - expected).abs() < 0.03 * expected, "{area} {expected}");
}

fn model_area(model: &S3dModel) -> f64 {
    let mesh = &model.meshes[0];
    mesh.face_idx
        .chunks(3)
        .map(|triangle| {
            let [p, q, r] = [triangle[0], triangle[1], triangle[2]].map(|i| mesh.positions[i as usize].map(f64::from));
            let (u, v) = ([q[0] - p[0], q[1] - p[1], q[2] - p[2]], [r[0] - p[0], r[1] - p[1], r[2] - p[2]]);
            let cross = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
            (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt() / 2.0
        })
        .sum()
}

#[test]
fn a_bounded_surface_keeps_the_part_of_its_surface_inside_the_boundary_with_or_without_curves_in_parameter_space() {
    let expected = 2.0 * 0.33 * 1000.0_f64.sqrt();
    for (name, text) in [("with parameter space curves", BOUNDED), ("with model space curves only", BOUNDED_MODEL)] {
        let model = model(text);
        assert_eq!(model.meshes.len(), 1, "{name}");
        assert_eq!(colours(&model), [[0.0, 1.0, 0.0]], "{name}: the colour of the bounded surface entity");
        let area = model_area(&model);
        assert!((area - expected).abs() < 0.02 * expected, "{name}: {area} {expected}");
    }
}

#[test]
fn a_bounded_surface_with_an_inner_boundary_has_a_hole_and_a_boundary_type_of_zero_keeps_the_boundary_region() {
    let scale = 2.0 * 1000.0_f64.sqrt();
    for (name, text, expected) in [("outer boundary and a hole", BOUNDED_HOLE, 0.31), ("type 0 with the pentagon", BOUNDED_ZERO, 0.33), ("type 0 with the triangle", BOUNDED_INNER, 0.02)] {
        let area = model_area(&model(text));
        assert!((area - expected * scale).abs() < 0.03 * expected * scale, "{name}: {area} {}", expected * scale);
    }
}
