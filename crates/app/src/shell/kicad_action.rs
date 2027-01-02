use std::collections::HashSet;

use kelvin_engine::core::COMMANDS;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::sch::screen::SchItem;
use serde_json::json;

use super::keymap::Action;
use super::palette;
use super::plan;
use super::tools;
use super::{State, View};
use crate::shell::feedback::Kind;

const NEEDS_SELECTION: [&str; 12] = [
    "kelvin.Edit.rotateByAngle",
    "pcbnew.InteractiveEdit.rotateCcw",
    "pcbnew.InteractiveEdit.rotateCw",
    "pcbnew.InteractiveEdit.flip",
    "pcbnew.EditorControl.toggleLock",
    "pcbnew.InteractiveEdit.deleteFull",
    "pcbnew.InteractiveEdit.packAndMoveFootprints",
    "pcbnew.InteractiveSelection.SelectConnection",
    "pcbnew.InteractiveSelection.unrouteSegment",
    "pcbnew.PointEditor.addCorner",
    "pcbnew.InteractiveEdit.duplicateIncrementPads",
    "pcbnew.InteractiveEdit.swap",
];

fn selected_table(s: &State) -> bool {
    let selected = s.shown_selection();
    s.engine.as_ref().is_some_and(|engine| engine.design().pcb().drawings.iter().any(|drawing| matches!(drawing, Drawing::Table(table) if selected.contains(&table.uuid) || table.cells.iter().any(|cell| selected.contains(&cell.textbox.uuid)))))
}

fn selected_schematic_table(s: &State) -> bool {
    let selected = s.shown_selection();
    let (Some(sheets), Some(schematic)) = (s.sheets.as_ref(), s.schematic()) else { return false };
    sheets.screen(schematic).items.iter().any(|item| matches!(item, SchItem::Table(table) if selected.contains(&table.uuid) || table.cells.iter().any(|cell| selected.contains(&cell.uuid))))
}

fn has_vertices(s: &State) -> bool {
    let selected = s.shown_selection();
    selected.len() == 1 && s.engine.as_ref().is_some_and(|engine| engine.query("board_item.vertices", &json!({ "id": selected[0].to_string() })).is_ok())
}

pub(super) fn disabled(s: &State, id: &str) -> Option<&'static str> {
    if id == crate::embed::COMMENT {
        return None;
    }
    if plan::is_action(id) {
        return plan::disabled(s, id);
    }
    if id.starts_with("kelvin.View.") {
        return (s.ui.view != View::Board).then_some("The board view turns.");
    }
    let footprint_view = s.ui.view == View::Footprint;
    let table_selection = matches!(id, "common.InteractiveSelection.SelectColumns" | "common.InteractiveSelection.Rows" | "common.InteractiveSelection.SelectTable");
    if matches!(s.ui.view, View::Schematic | View::Symbol) && id == "common.Interactive.duplicate" {
        return None;
    }
    if s.ui.view == View::Schematic && id == "pcbnew.TableEditor.editTable" {
        return (!selected_schematic_table(s)).then_some("Select a table first.");
    }
    if s.ui.view == View::Schematic && (table_selection || matches!(id, "eeschema.InteractiveEdit.swapPins" | "eeschema.InteractiveEdit.swapPinLabels")) {
        return None;
    }
    if id == "kelvin.Edit.rotateByAngle" && matches!(s.ui.view, View::Schematic | View::Symbol) {
        return Some("Schematic items turn in steps of 90 degrees. Press R.");
    }
    if id == "kelvin.Board.snapToGrid" {
        if s.ui.view != View::Board {
            return Some("The board editor does this.");
        }
        let footprint = s.board().is_some_and(|board| board.footprints.iter().any(|footprint| s.selected.contains(&footprint.uuid)));
        return (!footprint).then_some("Select a footprint first.");
    }
    if !matches!(s.ui.view, View::Board | View::Footprint) {
        return Some("The board and footprint editors do this.");
    }
    match id {
        "pcbnew.ModuleEditor.newFootprint" | "pcbnew.ModuleEditor.createFootprint" if !footprint_view => Some("The footprint editor makes new footprints."),
        "pcbnew.ZoneFiller.zoneFillAll" | "pcbnew.ZoneFiller.zoneUnfillAll" if footprint_view => Some("The board editor fills zones."),
        "pcbnew.InteractiveEdit.packAndMoveFootprints" | "pcbnew.InteractiveSelection.unrouteSegment" | "pcbnew.InteractiveEdit.swap" if footprint_view => Some("The board editor does this."),
        "pcbnew.InteractiveEdit.duplicateIncrementPads" if !footprint_view => Some("The footprint editor numbers duplicated pads."),
        "pcbnew.EditorControl.EditFpInFpEditor" if footprint_view => Some("The open footprint is in the footprint editor."),
        "pcbnew.EditorControl.EditFpInFpEditor" if s.selected_footprint().is_none() => Some("Select a footprint first."),
        "pcbnew.InteractiveEdit.editVertices" if s.vertex_pane.is_none() && !has_vertices(s) => Some("Select one zone or polygon first."),
        "pcbnew.Multichannel.generatePlacementRuleAreas" if footprint_view => Some("The board editor does this."),
        "pcbnew.Multichannel.generatePlacementRuleAreas" => crate::dialogs::pcb::generate_rule_areas_why_not(s),
        "pcbnew.Multichannel.repeatLayout" if footprint_view => Some("The board editor does this."),
        "pcbnew.Multichannel.repeatLayout" => crate::dialogs::pcb::repeat_layout_why_not(s),
        "pcbnew.TableEditor.editTable" if footprint_view || !selected_table(s) => Some("Select a table first."),
        "pcbnew.InteractiveEdit.swap" if s.shown_selection().len() < 2 => Some("Select two or more items first."),
        _ if NEEDS_SELECTION.contains(&id) && s.shown_selection().is_empty() => Some("Select something first."),
        _ => None,
    }
}

fn family(s: &State) -> &'static str {
    if s.ui.view == View::Footprint { "footprint_item" } else { "board_item" }
}

fn form_command(s: &State, id: &str) -> Option<&'static str> {
    let footprint_view = s.ui.view == View::Footprint;
    let mut found = COMMANDS.iter().filter(|def| def.kicad_actions.contains(&id));
    let of_view = |name: &str| match s.ui.view {
        View::Footprint => name.starts_with("footprint"),
        View::Board => name.starts_with("board"),
        _ => !name.starts_with("board") && !name.starts_with("footprint"),
    };
    let preferred = found.clone().find(|def| of_view(def.name)).or_else(|| found.clone().find(|def| def.name.starts_with("footprint") == footprint_view));
    preferred.or_else(|| found.next()).map(|def| def.name)
}

impl State {
    fn expanded_selection(&mut self) -> Option<Vec<String>> {
        let ids: Vec<String> = self.shown_selection().iter().map(ToString::to_string).collect();
        let args = json!({ "ids": ids, "pixel": tools::per_point(self) });
        match self.engine.as_ref()?.query("board.expand_connection", &args) {
            Ok(result) => Some(result["ids"].as_array()?.iter().filter_map(|id| id.as_str().map(str::to_owned)).collect()),
            Err(error) => {
                self.say(Kind::Refusal { near: None }, "Select Connection", self.refusal_words(&error));
                None
            }
        }
    }

    fn select_connection(&mut self) {
        if let Some(ids) = self.expanded_selection() {
            self.set_selection(ids.iter().filter_map(|id| Kiid::parse(id)).collect::<HashSet<_>>());
        }
    }

    fn swap_pins(&mut self) {
        if !self.ui.eeschema.input_allow_unconstrained_pin_swaps {
            return self.say(Kind::Refusal { near: None }, "Swap Pins", "Allow unconstrained pin swaps is off in the schematic preferences.");
        }
        let pins: Vec<String> = self.shown_selection().iter().map(ToString::to_string).collect();
        self.run_command("pin.swap_pins", json!({ "pins": pins, "allow_unconstrained_pin_swaps": true }));
    }

    fn swap_pin_labels(&mut self) {
        let pins: Vec<String> = self.shown_selection().iter().map(ToString::to_string).collect();
        self.run_command("pin.swap_labels", json!({ "pins": pins }));
    }

    fn delete_full(&mut self) {
        if let Some(ids) = self.expanded_selection() {
            std::sync::Arc::make_mut(&mut self.selected).clear();
            let command = format!("{}.delete", family(self));
            self.run_command(&command, json!({ "ids": ids }));
        }
    }

    fn tables(&self) -> Vec<(Kiid, usize, Vec<Kiid>)> {
        let Some(engine) = self.engine.as_ref() else { return Vec::new() };
        if self.ui.view == View::Schematic {
            let (Some(sheets), Some(schematic)) = (self.sheets.as_ref(), engine.design().schematic.as_ref()) else { return Vec::new() };
            return sheets
                .screen(schematic)
                .items
                .iter()
                .filter_map(|item| match item {
                    SchItem::Table(table) => Some((table.uuid, usize::try_from(table.column_count).unwrap_or(1).max(1), table.cells.iter().map(|cell| cell.uuid).collect())),
                    _ => None,
                })
                .collect();
        }
        engine
            .design()
            .pcb()
            .drawings
            .iter()
            .filter_map(|drawing| match drawing {
                Drawing::Table(table) => Some((table.uuid, usize::try_from(table.col_count).unwrap_or(1).max(1), table.cells.iter().map(|cell| cell.textbox.uuid).collect())),
                _ => None,
            })
            .collect()
    }

    fn select_table_cells(&mut self, id: &str) {
        let selected: HashSet<Kiid> = self.shown_selection().into_iter().collect();
        let mut next = if id == "common.InteractiveSelection.SelectTable" { HashSet::new() } else { selected.clone() };
        let mut found = false;
        for (table, columns, cells) in self.tables() {
            let hit: Vec<usize> = (0..cells.len()).filter(|&k| selected.contains(&cells[k])).collect();
            if hit.is_empty() {
                continue;
            }
            found = true;
            match id {
                "common.InteractiveSelection.SelectTable" => {
                    next.insert(table);
                }
                "common.InteractiveSelection.Rows" => next.extend((0..cells.len()).filter(|k| hit.iter().any(|h| h / columns == k / columns)).map(|k| cells[k])),
                _ => next.extend((0..cells.len()).filter(|k| hit.iter().any(|h| h % columns == k % columns)).map(|k| cells[k])),
            }
        }
        if found {
            self.set_selection(next);
        }
    }

    fn point_editor_corner(&mut self, id: &str) {
        let [selected] = self.shown_selection()[..] else { return };
        let adding = id == "eeschema.PointEditor.addCorner";
        let at = if adding { self.ui.pointer.map(|pointer| tools::world(self, pointer)) } else { tools::corner_under_pointer(self) };
        let Some(at) = at else { return };
        let args = json!({ "id": selected.to_string(), "at": [i64::from(at.x) * 100, i64::from(at.y) * 100] });
        if self.ui.view == View::Symbol {
            self.symbol_call(if adding { "lib_shape.add_corner" } else { "lib_shape.remove_corner" }, args);
            return;
        }
        self.run_command(if adding { "shape.add_corner" } else { "shape.remove_corner" }, args);
    }

    pub fn run_named_action(&mut self, command_id: &str) -> Result<(), ()> {
        let Some(action) = super::keymap::action_named(command_id) else { return Ok(()) };
        if super::modal_open(self) {
            return Err(());
        }
        self.run(action);
        Ok(())
    }

    pub(super) fn run_kicad_action(&mut self, id: &'static str) {
        if id == crate::embed::COMMENT {
            return crate::embed::ask_the_host();
        }
        if plan::is_action(id) {
            return plan::run(self, id);
        }
        if id == "common.Interactive.duplicate" {
            tools::edit_keys::target(self);
        }
        if id == "common.Interactive.duplicate" && self.ui.view == View::Schematic {
            return tools::duplicate(self);
        }
        if id == "common.Interactive.duplicate" && self.ui.view == View::Symbol {
            return self.symbol_duplicate();
        }
        if matches!(self.ui.view, View::Schematic | View::Symbol) && matches!(id, "eeschema.PointEditor.addCorner" | "eeschema.PointEditor.removeCorner") {
            return self.point_editor_corner(id);
        }
        if self.ui.view == View::Schematic {
            match id {
                "eeschema.InteractiveEdit.swapPins" => return self.swap_pins(),
                "eeschema.InteractiveEdit.swapPinLabels" => return self.swap_pin_labels(),
                "pcbnew.TableEditor.editTable" => {
                    if let Some(reason) = disabled(self, id) {
                        self.say(Kind::Refusal { near: None }, reason, "");
                        return;
                    }
                    return crate::dialogs::open(self, &crate::dialogs::sch::TABLE_PROPERTIES);
                }
                _ => {}
            }
        }
        if id == "pcbnew.Multichannel.repeatLayout" && self.ui.view == View::Board && crate::dialogs::pcb::repeat_layout_needs_reference(self) {
            return tools::start_pick_area(self);
        }
        if let Some(reason) = disabled(self, id) {
            self.say(Kind::Refusal { near: None }, reason, "");
            return;
        }
        match id {
            "kelvin.Board.snapToGrid" => return tools::open_snap_grid(self),
            "kelvin.View.rotate" => return tools::view_angle::open(self),
            "kelvin.View.alignToEdge" => return tools::view_angle::align(self),
            "kelvin.View.resetRotation" => return tools::view_angle::reset(self),
            "common.InteractiveSelection.SelectColumns" | "common.InteractiveSelection.Rows" | "common.InteractiveSelection.SelectTable" => return self.select_table_cells(id),
            "pcbnew.InteractiveSelection.SelectConnection" => return self.select_connection(),
            "pcbnew.InteractiveEdit.editVertices" => return self.toggle_vertex_pane(),
            "pcbnew.InteractiveEdit.moveCorner" | "pcbnew.InteractiveEdit.moveMidpoint" => return crate::dialogs::pcb::move_point::open(self, id.ends_with("Midpoint")),
            "pcbnew.InteractiveEdit.deleteFull" => return self.delete_full(),
            "common.Interactive.duplicate" if matches!(self.ui.view, View::Board | View::Footprint | View::Schematic) => return tools::duplicate(self),
            "pcbnew.GlobalEdit.updateFootprint" => return self.run(Action::UpdateFootprints),
            "pcbnew.GlobalEdit.changeFootprint" => return self.run(Action::ChangeFootprints),
            _ => {}
        }
        if let Some(edit) = tools::edit_keys::of_id(id) {
            return tools::edit_keys::run(self, edit);
        }
        if let Some(command) = form_command(self, id) {
            self.ui.palette_open = true;
            palette::open_form(self, command);
        }
    }
}
