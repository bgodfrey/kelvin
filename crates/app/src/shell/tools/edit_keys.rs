use kelvin_engine::core::Call;
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::settings::footprint_editor_settings::new_footprint_editor_settings;
use serde_json::{Value, json};

use super::super::{State, View, model::ItemAction, props};
use super::{Modifiers, editor, select, world};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Edit {
    RotateCcw,
    RotateCw,
    RotateByAngle,
    Flip,
    Pack,
    Swap,
    ToggleLock,
    ZoneFillAll,
    ZoneUnfillAll,
    Unroute,
    AddCorner,
    EditInFootprintEditor,
    AutoplaceFields,
    EditReference,
    EditValue,
    EditFootprint,
}

pub(in crate::shell) fn target(s: &mut State) -> bool {
    if s.shown_selection().is_empty()
        && matches!(s.ui.view, View::Board | View::Footprint | View::Schematic | View::Symbol)
        && let Some(point) = s.ui.pointer
    {
        select::select_point(s, point, Modifiers::default());
    }
    !s.shown_selection().is_empty()
}

pub(super) fn ids(s: &mut State) -> Vec<String> {
    target(s);
    s.shown_selection().iter().map(Kiid::to_string).collect()
}

pub(super) fn center(s: &State, count: usize) -> Option<Value> {
    let (lo, hi) = s.selection_bounds().filter(|_| count > 1)?;
    Some(json!([(i64::from(lo.x) + i64::from(hi.x)) / 2, (i64::from(lo.y) + i64::from(hi.y)) / 2]))
}

fn run_schematic(s: &mut State, edit: Edit) {
    let ids = ids(s);
    if ids.is_empty() {
        return;
    }
    match edit {
        Edit::AutoplaceFields => {
            let settings = &s.ui.eeschema;
            let args = json!({ "ids": ids, "allow_rejustify": settings.autoplace_fields_allow_rejustify, "align_to_grid": settings.autoplace_fields_align_to_grid });
            s.run_command("item.autoplace_fields", args);
        }
        Edit::EditReference => crate::dialogs::sch::field_properties::open_field(s, "Reference"),
        Edit::EditValue => crate::dialogs::sch::field_properties::open_field(s, "Value"),
        Edit::EditFootprint => crate::dialogs::sch::field_properties::open_field(s, "Footprint"),
        _ => {}
    }
}

pub fn of_id(id: &str) -> Option<Edit> {
    Some(match id {
        "pcbnew.InteractiveEdit.rotateCcw" => Edit::RotateCcw,
        "pcbnew.InteractiveEdit.rotateCw" => Edit::RotateCw,
        "kelvin.Edit.rotateByAngle" => Edit::RotateByAngle,
        "pcbnew.InteractiveEdit.flip" => Edit::Flip,
        "pcbnew.InteractiveEdit.packAndMoveFootprints" => Edit::Pack,
        "pcbnew.InteractiveEdit.swap" => Edit::Swap,
        "pcbnew.EditorControl.toggleLock" => Edit::ToggleLock,
        "pcbnew.ZoneFiller.zoneFillAll" => Edit::ZoneFillAll,
        "pcbnew.ZoneFiller.zoneUnfillAll" => Edit::ZoneUnfillAll,
        "pcbnew.InteractiveSelection.unrouteSegment" => Edit::Unroute,
        "pcbnew.PointEditor.addCorner" => Edit::AddCorner,
        "pcbnew.EditorControl.EditFpInFpEditor" => Edit::EditInFootprintEditor,
        _ => return None,
    })
}

pub fn run(s: &mut State, edit: Edit) {
    if s.ui.view == View::Schematic {
        return run_schematic(s, edit);
    }
    let footprint_view = s.ui.view == View::Footprint;
    if !matches!(s.ui.view, View::Board | View::Footprint) {
        return;
    }
    match edit {
        Edit::ZoneFillAll if !footprint_view => return s.fill_all_zones(),
        Edit::ZoneUnfillAll if !footprint_view => return s.run_command("zone.unfill", json!({})),
        _ => {}
    }
    if edit == Edit::RotateByAngle {
        return super::rotate_card::open(s);
    }
    let ids = ids(s);
    if ids.is_empty() {
        return;
    }
    let prefix = if footprint_view { "footprint_item" } else { "board_item" };
    let call = |name: &str, args: Value| Call { command: format!("{prefix}.{name}"), args };
    let mut args = json!({ "ids": ids });
    if let Some(center) = center(s, ids.len()) {
        args["center"] = center;
    }
    match edit {
        Edit::RotateCcw | Edit::RotateCw => {
            let decidegrees = if footprint_view { crate::dialogs::app_settings(new_footprint_editor_settings).editing_rotation_angle } else { s.ui.pcbnew.editing_rotation_angle };
            let degrees = f64::from(decidegrees) / 10.0;
            let angle = json!(if edit == Edit::RotateCw { -degrees } else { degrees });
            if !super::turn(s, &format!("{prefix}.rotate"), json!({ "angle": angle })) {
                args["angle"] = angle;
                s.engine_call(call("rotate", args));
            }
        }
        Edit::Flip => {
            let direction = json!(if s.ui.pcbnew.editing_flip_left_right { "left_right" } else { "top_bottom" });
            if !super::turn(s, &format!("{prefix}.flip"), json!({ "direction": direction })) {
                args["direction"] = direction;
                s.engine_call(call("flip", args));
            }
        }
        Edit::Pack if !footprint_view => s.engine_call(call("pack_footprints", json!({ "ids": ids }))),
        Edit::Swap if !footprint_view => s.engine_call(call("swap", json!({ "ids": ids }))),
        Edit::ToggleLock if !footprint_view => s.engine_call(call("lock", json!({ "ids": ids, "mode": "toggle" }))),
        Edit::Unroute if !footprint_view => unroute(s, ids),
        Edit::AddCorner if ids.len() == 1 => {
            let Some(point) = s.ui.pointer else { return };
            let at: V2 = editor(s).mirror(s, world(s, point));
            s.run_command("board_item.add_corner", json!({ "id": ids[0], "at": [at.x, at.y] }));
        }
        Edit::EditInFootprintEditor if !footprint_view => edit_selection(s, &ids),
        _ => {}
    }
}

fn unroute(s: &mut State, ids: Vec<String>) {
    let remainder = s.engine.as_ref().and_then(|engine| engine.query("board.unroute_segment_remainder", &json!({ "ids": ids })).ok());
    s.run_command("board.unroute_segment", json!({ "ids": ids }));
    if let Some(remainder) = remainder {
        let kept = remainder["ids"].as_array().into_iter().flatten().filter_map(|id| Kiid::parse(id.as_str()?)).collect();
        s.set_selection(kept);
    }
}

fn edit_selection(s: &mut State, ids: &[String]) {
    let actions = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref().map(|(_, board)| props::item_actions(&props::board_items(board, &s.selected))));
    match actions.as_deref() {
        Some([ItemAction::TableProperties]) => s.item_action(ItemAction::TableProperties),
        Some([ItemAction::FootprintProperties]) => {
            let name = s.engine.as_ref().and_then(|engine| {
                let id = Kiid::parse(&ids[0])?;
                let footprint = engine.design().pcb().footprints.iter().find(|footprint| footprint.uuid == id)?;
                Some(format!("{}:{}", footprint.fpid.library, footprint.fpid.item))
            });
            let Some(name) = name else { return };
            s.run_command("footprint.load_from_board", json!({ "footprint": ids[0] }));
            s.show_footprint_editor();
            s.open_library_footprint(name, true);
        }
        _ => {}
    }
}
