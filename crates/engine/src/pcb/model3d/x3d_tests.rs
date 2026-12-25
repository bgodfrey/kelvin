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

fn load(name: &str, body: &str) -> Option<Scene> {
    load_x3d(&scratch(name, &wrap(body)))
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
