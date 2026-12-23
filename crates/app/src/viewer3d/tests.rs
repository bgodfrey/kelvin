use super::*;

#[test]
fn issue_3_a_compass_turn_draws_each_frame_and_rebuilds_the_view_only_when_it_lands() {
    let mut s = crate::shell::State::blank();
    s.viewer3d.camera.interpolation_mode = CameraInterpolation::Bezier;
    s.viewer3d.camera.set_t0_and_t1_current_t();
    s.viewer3d.camera.view_command_t1(View3dType::Front);
    s.viewer3d.request_start_moving_camera(DEFAULT_MOVING_SPEED);
    let mut tx = rune::Tx::default();
    assert!(!s.step_3d_camera(10.0, &mut tx) && !s.step_3d_camera(10.1, &mut tx), "a frame inside the turn moves only the camera");
    assert!(s.viewer3d.moving.is_some());
    assert!(s.step_3d_camera(10.6, &mut tx) && s.viewer3d.moving.is_none(), "the landing frame rebuilds the view once");
    assert!(!s.step_3d_camera(10.7, &mut tx), "a camera at rest asks for nothing");
}

#[test]
fn reload_board_builds_the_3d_view_again_from_the_board_in_memory_even_when_nothing_is_stale() {
    use crate::shell::{State, View, open};
    let path = std::path::Path::new(crate::test_ref::demo("pic_programmer/pic_programmer.kicad_pro"));
    let mut s = State::blank();
    s.install(open::open(path, s.look(), None).unwrap());
    s.set_view(View::Board3d);
    let wait = |s: &mut State| {
        let started = std::time::Instant::now();
        while s.viewer3d.running.is_some() {
            assert!(started.elapsed().as_secs() < 240, "the 3D view was not built in time");
            s.take_3d_build(f64::MAX);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    s.start_3d_build(false);
    wait(&mut s);
    assert!(s.viewer3d.built.is_some() && !s.viewer3d.stale);
    let first = s.viewer3d.generation;
    s.start_3d_build(false);
    assert!(s.viewer3d.running.is_none(), "a built view that is not stale starts no build");
    s.run(Action::V3dReload);
    assert!(s.viewer3d.running.is_some(), "Reload board starts a build at once");
    s.run(Action::V3dReload);
    wait(&mut s);
    assert_eq!(s.viewer3d.generation, first + 1, "a second press while the build runs starts no second build");
    assert!(s.viewer3d.built.is_some());
}

#[test]
fn a_3d_build_that_cannot_start_a_thread_shows_the_failed_state() {
    let label = "a_3d_build_that_cannot_start_a_thread_shows_the_failed_state";
    use crate::shell::{State, View, open};
    let path = std::path::Path::new(crate::test_ref::demo("pic_programmer/pic_programmer.kicad_pro"));
    let mut s = State::blank();
    s.install(open::open(path, s.look(), None).unwrap());
    s.set_view(View::Board3d);
    set_spawn_failure_for_test(true);
    s.start_3d_build(true);
    set_spawn_failure_for_test(false);
    assert_eq!(s.viewer3d.failed.as_deref(), Some("Kelvin could not start a thread for the 3D view. Close other programs and try again."), "{label}");
    assert!(s.viewer3d.running.is_none(), "{label}");
}
