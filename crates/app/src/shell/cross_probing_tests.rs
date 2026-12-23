
use super::workspace::split;
use super::{BOARD, State, View};

fn project() -> State {
    let mut s = crate::test_ref::installed_pic();
    s.manager.shown = false;
    s.ui.window_size = [1440.0, 900.0];
    s.reduced_motion.set(true);
    s.ui.eeschema.base.params.cross_probing_on_selection = true;
    s.ui.pcbnew.base.params.cross_probing_on_selection = true;
    s.ui.pcbnew.base.params.cross_probing_center_on_items = true;
    s.ui.pcbnew.base.params.cross_probing_flash_selection = true;
    s
}

#[test]
fn a_symbol_without_a_footprint_leaves_the_board_in_place_and_names_the_gap() {
    let mut s = project();
    s.set_view(View::Schematic);
    split::toggle(&mut s);
    let part = s.doc.components.iter_mut().find(|c| c.reference == "U3").unwrap();
    part.footprint_id = None;
    let symbol = part.symbols[0].id;
    s.set_selection([symbol].into());
    s.probe_other = true;
    s.canvases[BOARD].center = [123.0, 456.0];
    assert!(split::follow(&mut s));
    assert_eq!(s.canvases[BOARD].center, [123.0, 456.0]);
    assert_eq!(s.split.missing, Some((View::Board, symbol)));
    s.set_selection(Default::default());
    s.probe_other = true;
    assert!(split::follow(&mut s));
    assert_eq!(s.split.missing, None, "a selection with no part in it names no gap");
}
