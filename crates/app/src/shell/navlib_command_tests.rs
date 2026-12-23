use std::path::Path;

use super::keymap::Action;
use super::{State, View, open};
use super::viewer3d::navlib::{NavError, set_active_command};

use crate::test_ref::pic_project as pic_path;

fn opened() -> State {
    let mut s = State::blank();
    s.install(open::open(Path::new(pic_path()), s.look(), None).unwrap());
    s.run(Action::View3d);
    assert_eq!(s.ui.view, View::Board3d);
    s
}

#[test]
fn a_command_of_the_device_is_refused_while_a_dialog_is_open() {
    let mut s = opened();
    s.open_preferences();
    assert!(super::modal_open(&s));
    let before = s.viewer3d.camera.projection_type;
    assert_eq!(set_active_command(&mut s, "3DViewer.Control.toggleOrtho"), Err(NavError::InvalidOperation));
    assert_eq!(s.viewer3d.camera.projection_type, before);
}
