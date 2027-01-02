use std::collections::HashSet;

use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_engine::sch::hierarchy::Schematic;
use kelvin_engine::sch::screen::{SchItem, Screen};
use rune::Tx;

use super::super::{State, View};

fn tracks(board: &Board) -> impl Iterator<Item = (Kiid, i32)> + '_ {
    board.tracks.iter().filter_map(|t| match t {
        BoardTrack::Track(t) => Some((t.uuid, t.width)),
        BoardTrack::Via(_) => None,
    })
}

fn via(board: &Board) -> Option<Kiid> {
    board.tracks.iter().find_map(|t| match t {
        BoardTrack::Via(v) => Some(v.uuid),
        BoardTrack::Track(_) => None,
    })
}

fn drawing(board: &Board, wanted: fn(&Drawing) -> bool) -> Option<Kiid> {
    board.drawings.iter().find(|d| wanted(d)).map(Drawing::uuid)
}

pub fn lone_footprint(board: &Board, schematic: Option<&Schematic>) -> Option<Kiid> {
    let on_sheets: HashSet<Kiid> = schematic.into_iter().flat_map(|s| &s.screens).flat_map(|s| &s.screen.items).map(SchItem::uuid).collect();
    board.footprints.iter().map(|f| f.uuid).find(|id| !on_sheets.contains(id))
}

fn on_board(board: &Board, schematic: Option<&Schematic>, kind: &str) -> Vec<Kiid> {
    let first = tracks(board).next();
    match kind {
        "track" => first.map(|t| t.0).into_iter().collect(),
        "via" => via(board).into_iter().collect(),
        "footprint" => lone_footprint(board, schematic).into_iter().collect(),
        "pad" => board.footprints.iter().find_map(|f| f.pads.first()).map(|p| p.uuid).into_iter().collect(),
        "zone" | "error" => board.zones.first().map(|z| z.uuid).into_iter().collect(),
        "dimension" => drawing(board, |d| matches!(d, Drawing::Dimension(_))).into_iter().collect(),
        "text" => drawing(board, |d| matches!(d, Drawing::Text(_))).into_iter().collect(),
        "mixed" => {
            let other = first.and_then(|(_, w)| tracks(board).find(|t| t.1 != w));
            first.into_iter().chain(other).map(|t| t.0).collect()
        }
        _ => Vec::new(),
    }
}

fn on_screen(screen: &Screen, kind: &str) -> Vec<Kiid> {
    let found = screen.items.iter().find(|item| match (kind, item) {
        ("symbol" | "symbol-field", SchItem::Symbol(s)) => !s.prefix.starts_with('#'),
        ("label", SchItem::Label(_)) => true,
        ("sheet", SchItem::Sheet(_)) => true,
        ("note", SchItem::Text(_)) => true,
        _ => false,
    });
    found.map(SchItem::uuid).into_iter().collect()
}

fn edited(kind: &str) -> Option<(&'static str, Option<&'static str>)> {
    Some(match kind {
        "track" | "mixed" => ("Width", None),
        "error" => ("Clearance", Some("-1")),
        "via" => ("Net", None),
        "footprint" => ("Reference", None),
        "zone" => ("Fill Mode", None),
        "dimension" => ("Units", None),
        "text" => ("Text", None),
        "symbol" => ("Value", None),
        "symbol-field" => ("Footprint", None),
        "label" => ("Color", None),
        "sheet" => ("Background Color", None),
        _ => return None,
    })
}

pub fn scene(s: &mut State, kind: &str, edit: bool) {
    let schematic = matches!(kind, "symbol" | "symbol-field" | "label" | "sheet" | "note");
    s.set_view(if schematic { View::Schematic } else { View::Board });
    if kind == "dimension" {
        s.run_command("board.add_dimension_aligned", serde_json::json!({ "layer": "F.Silkscreen", "start": [100_000_000, 60_000_000], "end": [112_000_000, 60_000_000], "height": 2_800_000 }));
    }
    let ids = match (&s.engine, &s.sheets) {
        (Some(engine), Some(sheets)) if schematic => engine.design().schematic.as_ref().map(|sch| on_screen(sheets.screen(sch), kind)),
        (Some(engine), _) => engine.design().board.as_ref().map(|(_, board)| on_board(board, engine.design().schematic.as_ref(), kind)),
        _ => None,
    };
    s.set_selection(ids.unwrap_or_default().into_iter().collect::<HashSet<_>>());
    if kind != "pad" {
        s.zoom_to_selection(false);
    }
    let Some((name, typed)) = edit.then(|| edited(kind)).flatten() else { return };
    let mut tx = Tx::default();
    s.begin_edit(name, &mut tx);
    if let Some(typed) = typed {
        s.ui.inspect.field = rune::TextEdit::new(typed);
        s.ui.inspect.field.focused = true;
        s.commit_edit(&mut tx);
    }
}

pub fn typed_place(s: &mut State, kind: &str, name: &str, added: &str) {
    scene(s, kind, false);
    s.begin_edit(name, &mut Tx::default());
    s.ui.inspect.field = rune::TextEdit::new(format!("{}{added}", s.ui.inspect.original));
    s.ui.inspect.field.focused = true;
}

pub fn long_sheet_path(s: &mut State) {
    scene(s, "sheet", false);
    s.item_action(super::super::model::ItemAction::FieldProperties);
    s.fill_form(|form| {
        form.choose("field", "Sheetname");
        if let Some(dialog) = form.dialog {
            (dialog.changed)(form, "field");
        }
        form.fill("text", "A sheet name that is too long for the column of the inspector");
    });
    super::super::palette::form::apply(s);
}
