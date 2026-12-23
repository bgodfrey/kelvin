use std::path::Path;

use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::screen::SchItem;

use crate::shell::{SHEET, State, View, open};

use crate::test_ref::pic_project as pic_path;

fn opened() -> State {
    let path = Path::new(pic_path());
    let mut s = State::blank();
    s.install(open::open(path, s.look(), None).unwrap());
    s.set_view(View::Schematic);
    s.canvases[SHEET].points_per_nm = 0.01;
    s
}

fn lines(s: &State) -> Vec<(V2, V2)> {
    let screen = s.sheets.as_ref().unwrap().screen(s.engine.as_ref().unwrap().design().schematic());
    screen.items.iter().filter_map(|item| match item { SchItem::Line(line) => Some((line.start, line.end)), _ => None }).collect()
}

fn unconnected_pin(s: &mut State) -> Option<(Kiid, V2)> {
    let count = s.engine.as_ref()?.design().schematic().hierarchy.len();
    (0..count).find_map(|index| {
        s.go_to_sheet(index);
        let screen = s.sheets.as_ref()?.screen(s.engine.as_ref()?.design().schematic());
        screen.items.iter().find_map(|item| {
            let SchItem::Symbol(symbol) = item else { return None };
            let lib = screen.lib_symbols.get(&symbol.sch_symbol_library_name())?;
            kelvin_engine::sch::wires::symbol_pins(symbol, Some(lib)).into_iter().find_map(|pin| {
                let touched = screen.items.iter().any(|item| match item {
                    SchItem::Line(line) => line.start == pin.position || line.end == pin.position,
                    SchItem::NoConnect(flag) => flag.position == pin.position,
                    SchItem::Label(label) => label.text.pos == pin.position,
                    SchItem::Junction(junction) => junction.position == pin.position,
                    _ => false,
                });
                (!touched).then_some((pin.uuid, pin.position))
            })
        })
    })
}

fn pin_wire(s: &mut State, pin: Kiid) {
    s.set_selection(std::iter::once(pin).collect());
    crate::shell::palette::menu::pick(s, &crate::shell::palette::menu::Pick::PinHelper("wire"), &mut rune::Tx::default());
}

#[test]
    fn pin_wire_drag_place_and_cancel() {
        let label = "pin_wire_starts_the_drag_of_the_new_wire_end_and_a_click_ends_it_in_one_undo_step";
    let mut s = opened();
    let (pin, at) = unconnected_pin(&mut s).expect("a symbol pin with nothing on it");
    s.canvases[SHEET].set_viewport([1200.0, 800.0]);
    let before = lines(&s);
    pin_wire(&mut s, pin);
    let stub = lines(&s).into_iter().find(|line| !before.contains(line)).expect("the wire stub is added");
    assert_eq!(stub.0, at, "{label}: the stub starts on the pin");
    assert!(matches!(&s.tools.active, Some(super::Active::Move(m)) if m.pin_wiring() && m.keeps_connections()), "{label}: the drag tool runs on the new wire");
    assert_eq!(s.shown_selection().len(), 1, "{label}: the new wire is the selection");

    let target = stub.1 + V2::new(0, 25_400) + V2::new(25_400, 0);
    let point = super::screen(&s, target);
    super::edit::moved(&mut s, point, rune::Mods::default());
    super::edit::commit(&mut s);
    assert!(s.tools.active.is_none(), "{label}");
    let after = lines(&s);
    assert!(after.iter().any(|line| line.0 == at || line.1 == at), "{label}: the start stays on the pin");
    assert!(after.iter().any(|line| line.0 == target || line.1 == target), "{label}: the end of the wire is where the click was: {after:?}");
    assert!(s.history_apply(false).is_ok(), "{label}");
    assert_eq!(lines(&s), before, "{label}: one undo takes the wires away");
        let label = "escape_during_pin_wire_removes_the_new_wires";
    let mut s = opened();
    let (pin, _) = unconnected_pin(&mut s).expect("a symbol pin with nothing on it");
    s.canvases[SHEET].set_viewport([1200.0, 800.0]);
    let before = lines(&s);
    pin_wire(&mut s, pin);
    assert_eq!(lines(&s).len(), before.len() + 1, "{label}");
    super::cancel(&mut s);
    assert!(s.tools.active.is_none(), "{label}");
    assert_eq!(lines(&s), before, "{label}: cancel removes the wire stub");
    }
