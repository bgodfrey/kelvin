use std::path::PathBuf;

use super::sg::Scene;
use super::x3d::load_x3d;

fn scratch(name: &str, text: &str) -> PathBuf {
    let directory = crate::test_ref::scratch("x3d");
    let path = directory.join(name);
    std::fs::write(&path, text).unwrap();
    path
}

fn wrap(body: &str) -> String {
    format!("<?xml version=\"1.0\"?>\n<X3D version=\"3.0\"><Scene>{body}</Scene></X3D>")
}

const TRIANGLE: &str = "<Shape><Appearance><Material diffuseColor=\"0.2 0.4 0.6\"/></Appearance>\
                        <IndexedFaceSet coordIndex=\"0 1 2 -1\"><Coordinate point=\"0 0 0 1 0 0 0 1 0\"/></IndexedFaceSet></Shape>";

fn load(name: &str, body: &str) -> Option<Scene> {
    load_x3d(&scratch(name, &wrap(body)))
}

#[test]
fn a_transform_unit_is_2_54_mm_and_its_children_become_one_shape() {
    let scene = load("triangle.x3d", &format!("<Transform translation=\"1 2 3\">{TRIANGLE}</Transform>")).unwrap();
    assert_eq!(scene.transforms.len(), 2);
    assert_eq!(scene.shapes.len(), 1);
    assert_eq!(scene.face_sets.len(), 1);
    assert_eq!(scene.appearances.len(), 1);
    assert_eq!(scene.appearances[0].diffuse, [0.2, 0.4, 0.6]);
    let inner = scene.transforms.iter().find(|transform| transform.translation != [0.0; 3]).unwrap();
    let near = |a: f64, b: f64| (a - b).abs() < 1e-5;
    assert!(near(inner.translation[0], 2.54) && near(inner.translation[1], 5.08) && near(inner.translation[2], 7.62), "{:?}", inner.translation);
    assert_eq!(scene.coords[0].len(), 3);
}

#[test]
fn def_and_use_share_one_node_in_the_scene() {
    let body = "<Transform DEF=\"T\"><Shape DEF=\"S\"><Appearance DEF=\"A\"><Material diffuseColor=\"0.9 0.1 0.1\"/></Appearance>\
                <IndexedFaceSet coordIndex=\"0 1 2 -1\"><Coordinate DEF=\"C\" point=\"0 0 0 1 0 0 0 1 0\"/></IndexedFaceSet></Shape>\
                <Shape><Appearance USE=\"A\"/><IndexedFaceSet coordIndex=\"0 1 2 -1\"><Coordinate USE=\"C\"/></IndexedFaceSet></Shape></Transform>\
                <Transform USE=\"T\"/>";
    let scene = load("use.x3d", body).unwrap();
    assert_eq!(scene.appearances.len(), 1);
    assert_eq!(scene.coords.len(), 2);
    assert_eq!(scene.shapes.len(), 2);
    assert_eq!(scene.face_sets.len(), 2);
}

#[test]
fn a_file_without_a_usable_scene_gives_no_model() {
    let directory = crate::test_ref::scratch("x3d");
    let not_x3d = directory.join("not-x3d.x3d");
    std::fs::write(&not_x3d, "<?xml version=\"1.0\"?><X3Dx><Scene/></X3Dx>").unwrap();
    let no_scene = directory.join("no-scene.x3d");
    std::fs::write(&no_scene, "<?xml version=\"1.0\"?><X3D version=\"3.0\"/>").unwrap();
    assert!(load_x3d(&not_x3d).is_none());
    assert!(load_x3d(&no_scene).is_none());
    assert!(load_x3d(&directory.join("missing.x3d")).is_none());
    assert!(load("empty-scene.x3d", "").is_none());
    assert!(load("switch.x3d", &format!("<Switch>{TRIANGLE}</Switch>")).is_none());
    assert!(load("bare-shape.x3d", TRIANGLE).is_none());
}

#[test]
fn a_face_set_with_too_few_points_or_a_bad_index_gives_no_shape() {
    let face_set = |index: &str, points: &str| {
        format!("<Transform><Shape><Appearance><Material diffuseColor=\"0.2 0.4 0.6\"/></Appearance><IndexedFaceSet coordIndex=\"{index}\"><Coordinate point=\"{points}\"/></IndexedFaceSet></Shape></Transform>")
    };
    assert!(load("two-points.x3d", &face_set("0 1 2 -1", "0 0 0 1 0 0")).is_none());
    assert!(load("bad-index.x3d", &face_set("0 1 5 -1", "0 0 0 1 0 0 0 1 0")).is_none());
    assert!(load("bad-number.x3d", &face_set("0 1 2 -1", "0 0 0 1 x 0 0 1 0")).is_none());
    assert!(load("good.x3d", &face_set("0 1 2 -1", "0 0 0 1 0 0 0 1 0")).is_some());
}
