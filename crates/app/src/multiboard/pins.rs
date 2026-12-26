// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) kicad/multiboard/dialog_mb_connection_manager.cpp
// (DIALOG_MB_CONNECTION_MANAGER): the table of the mapped pins, as a panel under the system schematic.

use kelvin_engine::multiboard::erc::Violation;
use kelvin_engine::multiboard::schematic::{Connection, PinMapping, Schematic};
use rune::{Cursor, El, col, row, text};
use rune_kit::Checkbox;

use super::form;
use super::open_window;
use super::system::{Picked, System};
use super::view::{button, severity};
use crate::shell::State;
use crate::shell::chrome::Cut;
use crate::shell::chrome::scrolled;
use crate::theme::{Colors, radius, space, text as ty};

const PIN_W: f32 = 44.0;
const STATUS_W: f32 = 148.0;
const HEAD_H: f32 = 24.0;

pub(super) fn rule_name(violation: &Violation) -> &'static str {
    match violation.code {
        "PIN_COUNT_MISMATCH" => "Pin count mismatch",
        "NET_NAME_CONFLICT" if violation.severity == "info" => "Automatic net name",
        "NET_NAME_CONFLICT" => "Net conflict",
        "POWER_GROUND_SHORT" => "Power to ground short",
        "UNCONNECTED_MATING_PIN" => "Unconnected pin",
        "STALE_CHILD_BOARD" => "Board changed on disk",
        "REVERSED_PINOUT" => "Reversed pinout",
        other => other,
    }
}

fn finding<'a>(system: &'a System, connection: &Connection, map: &PinMapping) -> Option<&'a Violation> {
    system.violations.iter().find(|violation| violation.connection == connection.id && violation.from[2] == map.from_pin && violation.to[2] == map.to_pin && !map.from_pin.is_empty())
}

fn shown_rows(system: &System, model: &Schematic) -> Vec<(usize, usize)> {
    let only = match &system.picked {
        Some(Picked::Connection(id)) => Some(id),
        _ => None,
    };
    let mut rows = Vec::new();
    for (at, connection) in model.connections.iter().enumerate().filter(|(_, connection)| only.is_none_or(|id| connection.id == *id)) {
        let wanted = |map: &PinMapping| !system.only_problems || finding(system, connection, map).is_some_and(|violation| violation.severity != "info");
        rows.extend(connection.pin_mappings.iter().enumerate().filter(|(_, map)| wanted(map)).map(|(row, _)| (at, row)));
    }
    rows
}

pub(super) fn tools(s: &State, system: &System) -> El {
    let picked = system.picked_connection().map(|connection| connection.id.clone());
    let (reverse, order) = (picked.clone().unwrap_or_default(), picked.clone().unwrap_or_default());
    let differs = system.model().is_some_and(|model| {
        system.rows.iter().any(|(id, row)| {
            let connection = model.connections.iter().find(|connection| connection.id == *id);
            connection.is_some_and(|connection| connection.pin_mappings.get(*row).is_some_and(|map| finding(system, connection, map).is_some_and(|violation| violation.code == "NET_NAME_CONFLICT")))
        })
    });
    let only = Checkbox::new(system.only_problems).label("Only problems").on_toggle(|s: &mut State| {
        let system = s.system();
        system.only_problems = !system.only_problems;
    }).build(&s.theme.kit).key("mb-only-problems");
    row().gap(space::BUTTON_GAP)
        .items_center()
        .child(only)
        .child(button(s, "swap", "Swap pins", system.rows.len() == 2, |s, _| s.system_swap_pins()).help("Swaps the destination pins of the two selected rows"))
        .child(button(s, "accept", "Accept names", differs, |s, _| s.system_accept_names()).help("The two names mean the same net"))
        .child(button(s, "reverse", "Reverse", picked.is_some(), move |s, _| s.system_reverse(&reverse)).help("Reverses the destination pins of this connection"))
        .child(button(s, "in-order", "Pin 1 to pin 1", picked.is_some(), move |s, _| s.system_match_in_order(&order)).help("Maps the pins of this connection in their order again"))
}

fn heading(c: &Colors, wide: f32) -> El {
    let label = |words: &str| text(words.to_owned()).font(ty::MICRO).color(c.ink_muted);
    row().h(HEAD_H)
        .px(space::EDGE)
        .gap(space::ROW_PAD)
        .items_center()
        .border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
        .child(label("From").w(wide))
        .child(label("Pin").w(PIN_W))
        .child(label("Net").w(wide))
        .child(label("To").w(wide))
        .child(label("Pin").w(PIN_W))
        .child(label("Net").w(wide))
        .child(label("System net").w(wide))
        .child(label("Status").w(STATUS_W))
}

fn pin_row(system: &System, connection: &Connection, index: usize, w: f32, c: &Colors) -> El {
    let map = &connection.pin_mappings[index];
    let own = (connection.id.clone(), index);
    let on = system.rows.contains(&own);
    let found = finding(system, connection, map);
    let (status, color) = match found {
        Some(violation) => (rule_name(violation), severity(c, violation.severity)),
        None if map.is_accepted() => ("Names accepted", c.ink_muted),
        None => ("OK", c.ink_muted),
    };
    let wide = |words: &str, color: rune::Color| Cut::Middle.text(words).font(ty::FIGURE).color(color).min_w(0.0).w(w);
    let net = |name: &str| if name.is_empty() { wide("not connected", c.ink_muted) } else { wide(name, c.ink) };
    row().key(format!("mb-pin-{}-{index}", connection.id))
        .h(space::ROW_H)
        .px(space::EDGE)
        .gap(space::ROW_PAD)
        .items_center()
        .radius(radius::ROW)
        .cursor(Cursor::Pointer)
        .hover(c.hover)
        .press(c.pressed)
        .role("row")
        .focusable(true)
        .checked(on)
        .label(format!("{} pin {} to {} pin {}: {status}", connection.from_entry, map.from_pin, connection.to_entry, map.to_pin))
        .fill(if on { c.active } else { rune::Color::TRANSPARENT })
        .on_press_tx(move |s: &mut State, tx| {
            let more = tx.mods().ctrl || tx.mods().cmd || tx.mods().shift;
            let system = s.system();
            match system.rows.iter().position(|row| *row == own) {
                Some(at) if more => drop(system.rows.remove(at)),
                _ if more => system.rows.push(own.clone()),
                _ => system.rows = vec![own.clone()],
            }
            if !more {
                system.picked = Some(Picked::Connection(own.0.clone()));
            }
        })
        .child(wide(&format!("{} {}", connection.from_module, connection.from_entry), c.ink_muted))
        .child(text(map.from_pin.clone()).font(ty::FIGURE).color(c.ink).w(PIN_W))
        .child(net(&map.from_net))
        .child(wide(&format!("{} {}", connection.to_module, connection.to_entry), c.ink_muted))
        .child(text(format!("{}{}", map.to_pin, if map.swapped { " \u{21c4}" } else { "" })).font(ty::FIGURE).color(c.ink).w(PIN_W))
        .child(net(&map.to_net))
        .child(if map.is_accepted() && map.from_net != map.to_net { wide(&map.system_net, c.ink_muted) } else { wide(&map.system_net, c.ink) })
        .child(text(status).font(ty::LABEL).color(color).w(STATUS_W))
}

fn commit_pin(s: &mut State) {
    let open = open_window(s);
    let [(id, row)] = open.system.rows.as_slice() else { return };
    let (id, row, pin, net) = (id.clone(), *row, open.form.text(3).to_owned(), open.form.text(4).to_owned());
    if let Err(problem) = s.system_set_pin(&id, row, &pin, &net) {
        open_window(s).form.problem = Some(problem);
    }
}

fn editor(s: &State, system: &System, c: &Colors) -> Option<El> {
    let [(id, index)] = system.rows.as_slice() else { return None };
    let connection = system.model()?.connections.iter().find(|connection| connection.id == *id)?;
    let map = connection.pin_mappings.get(*index)?;
    let words = finding(system, connection, map).map(|violation| violation.message.clone()).unwrap_or_default();
    let label = |words: String| text(words).font(ty::LABEL).color(c.ink_muted);
    Some(
        row().h(space::CONTROL)
            .px(space::EDGE)
            .gap(space::ROW_PAD)
            .items_center()
            .border_sides([0.5, 0.0, 0.0, 0.0], c.rule)
            .child(label(format!("{} pin {} goes to {} pin", connection.from_entry, map.from_pin, connection.to_entry)))
            .child(form::field(s, 3, "Destination pin", Some(64.0), commit_pin))
            .child(label("System net".to_owned()))
            .child(form::field(s, 4, "System net", Some(200.0), commit_pin))
            .child(form::apply(s, 3..5, commit_pin))
            .child(Cut::Tail.text(words).font(ty::LABEL).color(c.ink_muted).min_w(0.0).grow(1.0)),
    )
}

pub(super) fn view(s: &State, system: &System, w: f32, h: f32) -> El {
    let c = &s.theme.c;
    let Some(model) = system.model() else { return col() };
    let wide = ((w - 2.0 * space::EDGE - 2.0 * PIN_W - STATUS_W - 7.0 * space::ROW_PAD) / 5.0).max(48.0);
    let rows = shown_rows(system, model);
    let editor = editor(s, system, c);
    let room = (h - HEAD_H - if editor.is_some() { space::CONTROL } else { 0.0 }).max(0.0);
    let content = if rows.is_empty() {
        let words = match (model.connections.is_empty(), system.only_problems) {
            (true, _) => "Connect two boards to see which pin meets which.",
            (false, true) => "No pin has a problem.",
            (false, false) => "This connection maps no pins.",
        };
        col().h(room).center().child(text(words).font(ty::LABEL).color(c.ink_muted))
    } else {
        let count = rows.len();
        let keys: Vec<String> = rows.iter().map(|(connection, row)| format!("mb-pins-{}-{row}", model.connections[*connection].id)).collect();
        let list = col().key("mb-pin-rows").growth(rune::GrowthSpec::default()).virtual_rows(
            count,
            space::ROW_H,
            move |_: &State, index| keys.get(index).cloned().unwrap_or_default().into(),
            move |s: &State, index| {
                let system = s.multiboard.as_ref().map(|open| &open.system);
                let found = system.and_then(|system| Some((system, system.model()?.connections.get(rows[index].0)?)));
                match found.filter(|(_, connection)| rows[index].1 < connection.pin_mappings.len()) {
                    Some((system, connection)) => pin_row(system, connection, rows[index].1, wide, &s.theme.c),
                    None => row(),
                }
            },
        );
        scrolled(col().key("mb-pins").h(room).min_h(0.0)).child(list)
    };
    col().h(h).child(heading(c, wide)).child(content).children(editor)
}
