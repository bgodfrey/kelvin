use std::path::Path;

use super::{SHEET, State, View, open};

fn groups_path() -> &'static str {
    crate::test_ref::corpus("kicad/qa/data/eeschema/groups_load_save.kicad_pro")
}
use crate::test_ref::pic_project as pic_path;

#[test]
fn a_sheet_painted_before_it_was_shown_has_no_wider_ground_behind_its_texts() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../xtask/fixtures/sch-scene/cross_reference/cross_reference.kicad_sch");
    let mut s = State::blank();
    s.install(open::open(Path::new(file), s.look(), None).unwrap());
    s.set_view(View::Schematic);
    let size = |s: &State| {
        let sheets = s.sheets.as_ref().unwrap();
        let ids = sheets.items.iter().map(|item| item.uuid).collect();
        sheets.bounds(&s.canvases[SHEET].scene, &ids).unwrap()
    };
    let first = size(&s);
    s.canvases[SHEET].points_per_nm = 1e-9;
    s.rebuild_sheet();
    assert_eq!(size(&s), first);
}

fn opened(path: &str) -> State {
    let mut s = State::blank();
    s.install(open::open(Path::new(path), s.look(), None).unwrap());
    s.set_view(View::Schematic);
    s
}

#[test]
    fn sheet_zoom_repaint() {
        let label = "a_sheet_with_a_named_group_draws_again_when_the_zoom_changes_by_a_step_and_not_for_a_small_change";
    let mut s = opened(groups_path());
    let schematic = s.engine.as_ref().unwrap().design().schematic.as_ref().unwrap();
    assert!(s.sheets.as_ref().unwrap().zoom_dependent(schematic), "{label}: the sheet holds a group with a name");
    let zoom = s.canvases[SHEET].points_per_nm;
    s.rebuild_sheet();
    assert_eq!(s.sheets.as_ref().unwrap().zoom, zoom, "{label}: the scene is built for the zoom of the canvas");
    assert!(!s.repaint_sheet_detail(), "{label}");
    s.canvases[SHEET].points_per_nm = zoom * 1.02;
    assert!(!s.repaint_sheet_detail(), "{label}: a change of 2 percent keeps the scene");
    s.canvases[SHEET].points_per_nm = zoom * 2.0;
    s.ui.now = 10.0;
    assert!(s.repaint_sheet_detail(), "{label}: a change of a factor of 2 waits for the zoom to settle");
    assert_eq!(s.sheets.as_ref().unwrap().zoom, zoom, "{label}: the zoom step itself changes the camera only");
    s.ui.now = 10.0 + super::sheets::ZOOM_SETTLE / 2.0;
    assert!(s.repaint_sheet_detail(), "{label}");
    assert_eq!(s.sheets.as_ref().unwrap().zoom, zoom, "{label}: a zoom that still moves keeps the scene");
    s.canvases[SHEET].points_per_nm = zoom * 2.1;
    s.ui.now = 10.0 + super::sheets::ZOOM_SETTLE;
    assert!(s.repaint_sheet_detail(), "{label}");
    assert_eq!(s.sheets.as_ref().unwrap().zoom, zoom, "{label}: each move of the zoom restarts the wait");
    s.ui.now = 10.0 + 3.0 * super::sheets::ZOOM_SETTLE;
    assert!(s.repaint_sheet_detail(), "{label}: once the zoom has rested the tab text is drawn again");
    assert_eq!(s.sheets.as_ref().unwrap().zoom, zoom * 2.1, "{label}");
    assert!(!s.repaint_sheet_detail(), "{label}");
        let label = "a_sheet_without_a_named_group_or_an_operating_point_keeps_its_scene_at_any_zoom";
    let mut s = opened(pic_path());
    s.rebuild_sheet();
    let zoom = s.canvases[SHEET].points_per_nm;
    s.canvases[SHEET].points_per_nm = zoom * 4.0;
    assert!(!s.repaint_sheet_detail(), "{label}");
    }

