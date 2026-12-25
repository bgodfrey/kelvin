use super::*;
use crate::pcb::model3d::s3d_model::S3dModel;

const CUBE: &str = include_str!("cube.step");
const SOLID: &str = "#132 = MANIFOLD_SOLID_BREP('',#131);";
const CORNER: &str = "(10.000000,10.000000,10.000000)";
const END: &str = "ENDSEC;\nEND-ISO-10303-21;";

fn model(text: &str) -> S3dModel {
    load_text(text).expect("the cube loads").get_model().expect("the cube has meshes")
}

fn triangles(model: &S3dModel) -> usize {
    model.meshes.iter().map(|mesh| mesh.face_idx.len() / 3).sum()
}

fn facing(model: &S3dModel, side: f32) -> bool {
    model.meshes.iter().all(|mesh| {
        mesh.face_idx.chunks_exact(3).all(|triangle| {
            let [a, b, c] = [0, 1, 2].map(|corner| mesh.positions[triangle[corner] as usize]);
            let [u, v] = [b, c].map(|p| [p[0] - a[0], p[1] - a[1], p[2] - a[2]]);
            let normal = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
            side * (0..3).map(|i| normal[i] * a[i]).sum::<f32>() > 0.0
        })
    })
}

fn assembly(offsets: &[f64]) -> String {
    let mut lines = vec![
        "#200 = AXIS2_PLACEMENT_3D('',#201,#202,#203);".to_string(),
        "#201 = CARTESIAN_POINT('',(0.,0.,0.));".to_string(),
        "#202 = DIRECTION('',(0.,0.,1.));".to_string(),
        "#203 = DIRECTION('',(1.,0.,0.));".to_string(),
        "#220 = ADVANCED_BREP_SHAPE_REPRESENTATION('',(#200,#132),#999);".to_string(),
        "#221 = SHAPE_REPRESENTATION('',(#200),#999);".to_string(),
    ];
    for (n, offset) in offsets.iter().enumerate() {
        let (point, placement, transformation, relation) = (300 + 10 * n, 301 + 10 * n, 302 + 10 * n, 303 + 10 * n);
        lines.push(format!("#{point} = CARTESIAN_POINT('',({offset:.1},0.,0.));"));
        lines.push(format!("#{placement} = AXIS2_PLACEMENT_3D('',#{point},#202,#203);"));
        lines.push(format!("#{transformation} = ITEM_DEFINED_TRANSFORMATION('','',#200,#{placement});"));
        lines.push(format!(
            "#{relation} = ( REPRESENTATION_RELATIONSHIP('','',#220,#221) REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#{transformation}) SHAPE_REPRESENTATION_RELATIONSHIP() );"
        ));
    }
    lines.push(END.to_string());
    CUBE.replace(END, &lines.join("\n"))
}

#[test]
fn a_cube_in_inches_gives_mm_one_default_and_one_red_mesh() {
    let model = model(CUBE);
    assert_eq!(model.meshes.len(), 2);
    assert_eq!(triangles(&model), 12);
    let mut high = [f32::MIN; 3];
    for position in model.meshes.iter().flat_map(|mesh| &mesh.positions) {
        for axis in 0..3 {
            high[axis] = high[axis].max(position[axis]);
        }
    }
    assert!(high.iter().all(|&extent| (extent - 254.0).abs() < 1e-3), "{high:?}");
    let red = model.meshes.iter().find(|mesh| model.materials[mesh.material_idx as usize].diffuse == [1.0, 0.0, 0.0]).expect("the red face");
    assert_eq!(red.face_idx.len() / 3, 2);
    assert!(red.normals.iter().all(|normal| (normal[2] - 1.0).abs() < 1e-6));
    let grey = model.meshes.iter().find(|mesh| mesh.material_idx != red.material_idx).unwrap();
    assert_eq!(model.materials[grey.material_idx as usize].diffuse, [0.6; 3]);
}

#[test]
fn a_shell_that_is_not_a_solid_is_drawn_on_both_sides() {
    assert_eq!(triangles(&model(&CUBE.replace(SOLID, ""))), 24);
}

#[test]
fn an_assembly_places_each_instance_of_a_solid() {
    let one = model(&assembly(&[100.0]));
    let low = one.meshes.iter().flat_map(|mesh| &mesh.positions).map(|p| p[0]).fold(f32::MAX, f32::min);
    assert!((low - 2540.0).abs() < 1e-2, "{low}");
    assert_eq!(triangles(&one), 12);
    assert_eq!(triangles(&model(&assembly(&[100.0, 200.0]))), 24);
    let assembly_first = assembly(&[100.0])
        .replace("('','',#220,#221)", "('','',#221,#220)")
        .replace("('','',#200,#301)", "('','',#301,#200)")
        .replace(END, "#400 = NEXT_ASSEMBLY_USAGE_OCCURRENCE('','','',#401,#402,$);
#401 = PRODUCT_DEFINITION('','',#999,#999);
#402 = PRODUCT_DEFINITION('','',#999,#999);
#403 = PRODUCT_DEFINITION_SHAPE('','',#400);
#404 = PRODUCT_DEFINITION_SHAPE('','',#401);
#405 = PRODUCT_DEFINITION_SHAPE('','',#402);
#406 = SHAPE_DEFINITION_REPRESENTATION(#404,#221);
#407 = SHAPE_DEFINITION_REPRESENTATION(#405,#220);
#408 = CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#303,#403);
ENDSEC;
END-ISO-10303-21;");
    let low = model(&assembly_first).meshes.iter().flat_map(|mesh| &mesh.positions).map(|p| p[0]).fold(f32::MAX, f32::min);
    assert!((low - 2540.0).abs() < 1e-2, "{low}");
}

#[test]
fn a_face_with_a_hyperbola_edge_of_tiny_axes_is_left_out_instead_of_looping_in_truck() {
    let text = CUBE.replace("#19 = LINE('',#1,#18);", "#19 = HYPERBOLA('',#7777,7.79E-06,2.43E-06);");
    assert!(triangles(&model(&text)) < 12);
}

#[test]
fn a_face_on_a_bspline_surface_with_an_unclamped_knot_vector_is_triangulated_in_its_valid_domain() {
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = send.send(load_text(include_str!("unclamped_face.step")).map(|scene| triangles(&scene.get_model().expect("the face has meshes"))));
    });
    let triangles = receive.recv_timeout(std::time::Duration::from_secs(30)).expect("the face finishes").expect("the face loads");
    assert!(triangles > 100, "{triangles} triangles");
}

#[test]
fn a_face_whose_boundary_curves_leave_its_surface_and_is_not_flat_is_meshed_whole_instead_of_hanging_truck() {
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = send.send(load_text(include_str!("boundary_off_surface.step")).map(|scene| triangles(&scene.get_model().expect("the face has meshes"))));
    });
    let triangles = receive.recv_timeout(std::time::Duration::from_secs(30)).expect("the face finishes").expect("the face loads");
    assert_eq!(triangles, 3122);
}

#[test]
fn a_face_whose_boundary_projects_outside_the_surface_domain_is_filled_from_its_boundary_instead_of_hanging_truck() {
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = send.send(load_text(include_str!("boundary_outside_domain.step")).map(|scene| triangles(&scene.get_model().expect("the face has meshes"))));
    });
    let triangles = receive.recv_timeout(std::time::Duration::from_secs(30)).expect("the shell finishes").expect("the shell loads");
    assert!(triangles > 11, "{triangles} triangles");
}

fn normal_sum(positions: &[[f64; 3]], triangles: &[[usize; 3]]) -> [f64; 3] {
    let mut sum = [0.0; 3];
    for [a, b, c] in triangles {
        let (p, q, r) = (positions[*a], positions[*b], positions[*c]);
        let (u, v) = ([q[0] - p[0], q[1] - p[1], q[2] - p[2]], [r[0] - p[0], r[1] - p[1], r[2] - p[2]]);
        sum[0] += u[1] * v[2] - u[2] * v[1];
        sum[1] += u[2] * v[0] - u[0] * v[2];
        sum[2] += u[0] * v[1] - u[1] * v[0];
    }
    sum
}

#[test]
fn a_filled_face_winds_like_the_triangulated_one() {
    let exchange = ruststep::parser::parse(CUBE).expect("the cube parses");
    let table = Table::from_data_section(&exchange.data[0]);
    let (_, shell) = table.shell.iter().next().expect("the cube has a shell");
    for entry in &shell.cfs_faces {
        let one = ShellHolder { label: shell.label.clone(), cfs_faces: vec![entry.clone()] };
        let piece = table.to_compressed_shell(&one).expect("one face");
        let polygon = piece.robust_triangulation(0.01).to_polygon();
        let positions: Vec<[f64; 3]> = polygon.positions().iter().map(|p| [p.x, p.y, p.z]).collect();
        let triangles: Vec<[usize; 3]> = polygon.faces().triangle_iter().map(|triangle| triangle.map(|vertex| vertex.pos)).collect();
        let expected = normal_sum(&positions, &triangles);
        let filled = fill(&piece, 0.01).expect("the face is filled");
        let actual = normal_sum(&filled.positions, &filled.triangles);
        assert!(expected.iter().zip(actual).map(|(a, b)| a * b).sum::<f64>() > 0.0, "{expected:?} against {actual:?}");
    }
}

#[test]
fn step_unclamped_bspline_loads_cases() {
    let cases: [(&str, fn()); 2] = [
        ("a_model_with_unclamped_bspline_curves_loads_instead_of_failing_on_a_curve_that_is_not_finite", || {
            let triangles = triangles(&model(include_str!("unclamped_curves.step")));
            assert!(triangles > 100, "{triangles} triangles");
        }),
        ("a_face_with_a_parameter_curve_on_an_unclamped_spline_loads_instead_of_failing_on_a_curve_that_is_not_finite", || {
            let triangles = triangles(&model(include_str!("unclamped_pcurve_face.step")));
            assert!(triangles > 10, "{triangles} triangles");
        }),
    ];
    crate::test_ref::run_cases(&cases);
}

#[test]
fn a_solid_behind_a_plain_representation_relationship_takes_the_placement_of_its_parent() {
    let text = assembly(&[100.0]).replace("#220 = ADVANCED_BREP_SHAPE_REPRESENTATION('',(#200,#132),#999);", "#220 = SHAPE_REPRESENTATION('',(#200),#999);
#222 = ADVANCED_BREP_SHAPE_REPRESENTATION('',(#200,#132),#999);
#223 = SHAPE_REPRESENTATION_RELATIONSHIP('','',#220,#222);");
    let placed = model(&text);
    let low = placed.meshes.iter().flat_map(|mesh| &mesh.positions).map(|p| p[0]).fold(f32::MAX, f32::min);
    assert!((low - 2540.0).abs() < 1e-2, "{low}");
    assert_eq!(triangles(&placed), 12);
}

#[test]
fn a_face_whose_pcurve_edges_run_far_past_their_vertices_is_meshed_between_the_vertices_instead_of_blown_up() {
    let (low, high) = extent(&model(include_str!("blown_up_face.step")));
    assert!((0..3).all(|axis| high[axis] - low[axis] < 1.0), "{low:?} {high:?}");
}

fn longest_edge(model: &S3dModel) -> f32 {
    model
        .meshes
        .iter()
        .flat_map(|mesh| {
            mesh.face_idx.chunks(3).map(|triangle| {
                let at = |i: usize| mesh.positions[triangle[i] as usize];
                let distance = |a: [f32; 3], b: [f32; 3]| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
                distance(at(0), at(1)).max(distance(at(1), at(2))).max(distance(at(2), at(0)))
            })
        })
        .fold(0.0, f32::max)
}

#[test]
fn a_strip_that_winds_around_a_cylinder_is_triangulated_in_slabs_of_its_unrolled_surface() {
    let strip = model(include_str!("coil_cylinder_strip.step"));
    assert!(triangles(&strip) > 40, "{} triangles", triangles(&strip));
    assert!(longest_edge(&strip) < 8.0, "longest edge {}", longest_edge(&strip));
}

#[test]
fn a_helical_strip_whose_edges_run_past_its_ends_is_drawn_as_a_spiral_and_not_as_a_tube() {
    let strip = model(include_str!("coil_strip_face.step"));
    assert_eq!(triangles(&strip), 512);
    assert!(longest_edge(&strip) < 8.0, "longest edge {}", longest_edge(&strip));
}

#[test]
fn a_vertex_that_is_not_finite_gives_no_model_instead_of_a_loop_in_truck() {
    let text = CUBE.replace(CORNER, "(1.E999,10.000000,10.000000)");
    assert_eq!(load_text(&text).unwrap_err(), StepError::NonFinite);
}

#[test]
fn text_that_is_not_step_gives_no_model() {
    assert_eq!(load_text("not a STEP file").unwrap_err(), StepError::Syntax);
}

fn cube_file(name: &str) -> std::path::PathBuf {
    let folder = crate::test_ref::scratch("step-model");
    let path = folder.join(name);
    std::fs::write(&path, CUBE).expect("the cube is written");
    path
}

#[test]
fn a_saved_cube_loads_again_with_its_box_scaled_and_moved_and_keeps_its_red_top() {
    let model = load_model(&cube_file("source.step")).expect("the cube loads");
    let saved = cube_file("source.step").with_file_name("saved.step");
    model.save(Placement { scale: 2.0, offset: [1.0, 2.0, 3.0] }, &saved).expect("the cube is saved");
    let again = load_model(&saved).expect("the saved cube loads");
    assert_eq!(again.bounding_box(), Box3 { min: [1.0, 2.0, 3.0], max: [509.0, 510.0, 511.0] });
    let scene = load_step(&saved).expect("the saved cube loads as a scene");
    let reds = scene.appearances.iter().filter(|appearance| appearance.diffuse[0] > 0.9 && appearance.diffuse[1] < 0.1).count();
    assert_eq!((scene.shapes.len(), reds), (2, 1));
}

#[test]
fn a_scale_of_zero_has_no_solid_to_save_and_a_folder_is_not_a_file_to_write() {
    let model = load_model(&cube_file("zero.step")).expect("the cube loads");
    let saved = cube_file("zero.step").with_file_name("zero-saved.step");
    assert_eq!(model.save(Placement { scale: 0.0, offset: [0.0; 3] }, &saved), Err(SaveError::NoSolid));
    assert_eq!(model.save(Placement { scale: f64::NAN, offset: [0.0; 3] }, &saved), Err(SaveError::NonFinite));
    assert_eq!(model.save(Placement { scale: 1.0, offset: [0.0; 3] }, saved.parent().expect("a folder")), Err(SaveError::Unwritable));
}

fn extent(model: &S3dModel) -> ([f32; 3], [f32; 3]) {
    let mut low = [f32::MAX; 3];
    let mut high = [f32::MIN; 3];
    for position in model.meshes.iter().flat_map(|mesh| &mesh.positions) {
        for axis in 0..3 {
            low[axis] = low[axis].min(position[axis]);
            high[axis] = high[axis].max(position[axis]);
        }
    }
    (low, high)
}

#[test]
fn a_round_face_is_meshed_on_its_surface_between_its_boundary_circles_or_as_a_whole_sphere() {
    {
        let (low, high) = extent(&model(include_str!("revolved_band_face.step")));
        assert!(high[2] < 3.4001 && low[2] > -3.4001, "{low:?} {high:?}");
    }
    {
        let sphere = [
            "#400 = CARTESIAN_POINT('',(0.,0.,-1.));",
            "#401 = VERTEX_POINT('',#400);",
            "#402 = VERTEX_LOOP('',#401);",
            "#403 = FACE_BOUND('',#402,.T.);",
            "#404 = CARTESIAN_POINT('',(0.,0.,0.));",
            "#405 = DIRECTION('',(0.,0.,1.));",
            "#406 = DIRECTION('',(1.,0.,0.));",
            "#407 = AXIS2_PLACEMENT_3D('',#404,#405,#406);",
            "#408 = SPHERICAL_SURFACE('',#407,1.);",
            "#409 = ADVANCED_FACE('',(#403),#408,.T.);",
            "#131 = CLOSED_SHELL('',(#409));",
        ]
        .join("\n");
        let shell = "#131 = CLOSED_SHELL('',(#75,#86,#97,#108,#119,#130));";
        assert!(CUBE.contains(shell));
        let model = model(&CUBE.replace(shell, &sphere));
        let radii: Vec<f32> = model.meshes.iter().flat_map(|mesh| &mesh.positions).map(|p| p.iter().map(|c| c * c).sum::<f32>().sqrt()).collect();
        assert!(triangles(&model) > 100);
        assert!(radii.iter().all(|radius| (radius - 25.4).abs() < 1e-3), "{radii:?}");
        assert!(facing(&model, 1.0));
        let reversed = sphere.replace("#408,.T.)", "#408,.F.)");
        assert!(facing(&self::model(&CUBE.replace(shell, &reversed)), -1.0));
    }
}

#[test]
fn an_edge_keeps_to_its_vertices_and_to_its_curve_in_space() {
    {
        let (low, high) = extent(&model(include_str!("overlong_pcurve_face.step")));
        assert!(high[2] < 14.0001 && low[1] > -3.7501, "{low:?} {high:?}");
    }
    {
        let edge = "#20 = EDGE_CURVE('',#2,#4,#19,.T.);";
        assert!(CUBE.contains(edge));
        let on_surface = "#20 = EDGE_CURVE('',#2,#4,#900,.T.);\n#900 = SURFACE_CURVE('',#19,(#74),.PCURVE_S1.);";
        assert_eq!(triangles(&model(&CUBE.replace(edge, on_surface))), 12);
    }
}

#[test]
fn the_two_faces_of_a_stock_toroid_lead_whose_meshes_leave_the_extent_of_their_shell_by_a_diameter_are_left_out() {
    assert!(matches!(load_text(include_str!("toroid_shell.step")), Err(StepError::NoGeometry)));
}

#[test]
fn the_data_section_parsed_in_chunks_equals_the_whole_file_parse_and_a_comment_between_statements_falls_back() {
    let files = [CUBE, include_str!("unclamped_curves.step"), include_str!("coil_strip_face.step"), include_str!("revolved_band_face.step"), include_str!("toroid_shell.step")];
    for text in files {
        let chunked = parse_in_chunks(text).expect("the data section splits into statements");
        assert_eq!(chunked, ruststep::parser::parse(text).expect("the file parses"));
    }
    let quoted = CUBE.replacen("MANIFOLD_SOLID_BREP(''", "MANIFOLD_SOLID_BREP('a;b''c'", 1);
    assert_eq!(parse_in_chunks(&quoted), ruststep::parser::parse(&quoted).ok());
    let commented = CUBE.replacen("\n#132 =", "\n/* note; */ #132 =", 1);
    assert_eq!(parse_exchange(&commented).ok(), ruststep::parser::parse(&commented).ok());
}

#[test]
fn a_spiral_band_whose_edges_run_past_its_ends_and_a_closed_spline_collar_between_two_rings_are_drawn_whole() {
    const BAND: f64 = 11.310;
    const COLLAR: f64 = 20.076;
    let model = model(include_str!("spiral_band_and_closed_collar.step"));
    let (mut band, mut collar) = (0.0, 0.0);
    for mesh in &model.meshes {
        for corners in mesh.face_idx.chunks(3) {
            let [a, b, c] = [0, 1, 2].map(|k| mesh.positions[corners[k] as usize].map(f64::from));
            let normal = Vector3::new(b[0] - a[0], b[1] - a[1], b[2] - a[2]).cross(Vector3::new(c[0] - a[0], c[1] - a[1], c[2] - a[2]));
            *(if a[0] < 10.0 { &mut band } else { &mut collar }) += normal.magnitude() / 4.0;
        }
    }
    assert!((band - BAND).abs() < BAND * 0.01 && (collar - COLLAR).abs() < COLLAR * 0.01, "{band} {collar}");
}

#[test]
fn the_box_of_a_cube_in_inches_is_its_corners_in_millimetres() {
    let found = load_model(&cube_file("box.step")).expect("the cube loads").bounding_box();
    assert_eq!(found, Box3 { min: [0.0; 3], max: [254.0; 3] });
}
