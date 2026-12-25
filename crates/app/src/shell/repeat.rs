// Port of KiCad 10.0.8 eeschema/sch_edit_frame.cpp (SCH_EDIT_FRAME::SaveCopyForRepeatItem) and eeschema/tools/sch_edit_tool.cpp (SCH_EDIT_TOOL::RepeatDrawItem).

use kelvin_engine::core::{Call, Diff};
use serde_json::json;

use super::palette::form::sheet_of;
use super::{State, View};
use crate::shell::feedback::Kind;

const SAVED_BY: &[&str] = &[
    "symbol.place",
    "symbol.place_unit",
    "label.add",
    "text.add",
    "text_box.add",
    "sheet.add",
    "image.add",
    "bus_entry.add",
    "bus.unfold",
    "wire.add",
    "bus.add",
    "line.add",
    "shape.add",
    "table.add",
    "junction.add",
    "no_connect.add",
    "clipboard.paste",
];

pub fn remember(s: &mut State, calls: &[Call], diff: &Diff) {
    let Some(call) = calls.last().filter(|call| SAVED_BY.contains(&call.command.as_str())) else { return };
    if s.ui.view != View::Schematic || (call.command == "clipboard.paste" && diff.added.len() != 1) {
        return;
    }
    let main = diff.added.iter().find(|change| change.kind != "junction" || call.command == "junction.add").or(diff.added.first());
    if let Some(change) = main
        && let Some(engine) = s.engine.as_mut()
    {
        let _ = engine.apply_appending(&[Call { command: "item.save_repeat".into(), args: json!({ "ids": [change.id] }) }]);
    }
}

pub fn has_items(s: &State) -> bool {
    s.engine.as_ref().is_some_and(|engine| !engine.design().repeat_items.is_empty())
}

pub fn repeat(s: &mut State) {
    if !has_items(s) {
        return;
    }
    let Some(document) = sheet_of(s).0 else { return };
    let settings = &s.ui.eeschema;
    let mils = |value: i32| i64::from(value) * 25_400;
    let args = json!({
        "document": document,
        "dx": mils(settings.drawing_default_repeat_offset_x),
        "dy": mils(settings.drawing_default_repeat_offset_y),
        "increment": settings.drawing_repeat_label_increment,
    });
    match s.engine_apply(Call { command: "item.repeat".into(), args }) {
        Ok(Some(_)) => {
            let copies = s.last_added.iter().copied().collect();
            s.set_selection(copies);
        }
        Ok(None) => {}
        Err(error) => s.say(Kind::Refusal { near: None }, "Not done", error),
    }
}
