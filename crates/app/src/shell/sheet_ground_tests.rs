use std::path::Path;

use crate::shell::{SHEET, State, View, open};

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
