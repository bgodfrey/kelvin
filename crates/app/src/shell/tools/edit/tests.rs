use kelvin_engine::sch::items::LineLayer;
use kelvin_engine::sch::screen::SchItem;

use super::*;
use crate::shell::keymap::Action;

use crate::test_ref::pic_project as pic_path;

fn items(s: &State) -> Vec<SchItem> {
    let design = s.engine.as_ref().unwrap().design();
    let document = sheet_of(s).0.unwrap();
    design.screen(design.document(&document).unwrap()).items.clone()
}

#[test]
fn a_move_that_ends_over_a_sheet_drops_the_items_into_it_and_undo_brings_them_back() {
    let path = std::path::Path::new(pic_path());
    let mut s = State::blank();
    s.install(crate::shell::open::open(path, s.look(), None).unwrap());
    s.set_view(View::Schematic);
    s.ui.move_keeps_wires = false;
    let (sheet, body) = items(&s)
        .into_iter()
        .find_map(|item| match item {
            SchItem::Sheet(sheet) => Some((sheet.uuid, [sheet.position, sheet.position + sheet.size])),
            _ => None,
        })
        .expect("the root sheet of the project holds a sheet");
    let wire = items(&s)
        .into_iter()
        .filter_map(|item| match item {
            SchItem::Line(line) if line.layer == LineLayer::Wire => Some(line),
            _ => None,
        })
        .min_by_key(|line| (line.end.x - line.start.x).abs() + (line.end.y - line.start.y).abs())
        .unwrap();
    let on_root = |s: &State, id: Kiid| items(s).iter().any(|item| item.uuid() == id);
    s.set_selection([wire.uuid].into_iter().collect());
    s.ui.pointer = Some(screen(&s, wire.start));
    s.run(Action::Move);
    assert!(matches!(&s.tools.active, Some(Active::Move(_))));
    let outside = screen(&s, V2::new(body[1].x + 200_000, body[1].y + 200_000));
    moved(&mut s, outside, Mods::default());
    let Some(Active::Move(m)) = &s.tools.active else { unreachable!() };
    assert!(m.drop.is_none(), "no sheet under the cursor");
    let plain = overlay(&s, m).len();
    let centre = screen(&s, V2::new((body[0].x + body[1].x) / 2, (body[0].y + body[1].y) / 2));
    moved(&mut s, centre, Mods::default());
    assert!(matches!(&s.tools.active, Some(Active::Move(m)) if m.drop.map(|(id, _)| id) == Some(sheet)), "the sheet under the cursor is the target");
    let Some(Active::Move(m)) = &s.tools.active else { unreachable!() };
    assert_eq!(overlay(&s, m).len(), plain + 1, "the sheet is outlined");
    commit(&mut s);
    assert!(!on_root(&s, wire.uuid), "the wire left the root sheet");
    let found = s.engine.as_ref().unwrap().design().find(wire.uuid);
    assert_eq!(found.len(), 1, "the wire is on the schematic of the sheet");
    assert!(s.shown_selection().is_empty());
    s.history_apply(false).unwrap();
    assert!(on_root(&s, wire.uuid));
}
