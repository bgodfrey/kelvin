use serde_json::json;

use super::super::State;
use super::super::model::ItemAction;

impl State {
    pub fn item_action(&mut self, action: ItemAction) {
        match action {
            ItemAction::UpdateFromLibrary => {
                let ids: Vec<String> = self.shown_selection().iter().map(ToString::to_string).collect();
                self.run_command("symbol.update", json!({ "ids": ids }));
            }
            ItemAction::Change => {
                crate::dialogs::open(self, &crate::dialogs::sch::CHANGE_SYMBOLS);
            }
            ItemAction::EditSymbol => self.edit_schematic_symbol(),
            ItemAction::EditLibrarySymbol => self.edit_library_symbol(),
            ItemAction::SimulationModel => self.open_sim_model_dialog(),
            ItemAction::FieldProperties => crate::dialogs::sch::field_properties::open(self),
            ItemAction::PageNumber => crate::shell::palette::open_form(self, "sheet.set_page_number"),
            ItemAction::SyntaxHelp => self.open_syntax_help(crate::syntax_help::Document::SchText),
            ItemAction::PinAlternates => crate::dialogs::sch::pin_alternates::open(self),
            ItemAction::RuleAreaProperties => crate::dialogs::open(self, &crate::dialogs::pcb::RULE_AREA_PROPERTIES),
            ItemAction::ZoneProperties => crate::dialogs::pcb::open_zone_properties(self),
            ItemAction::FootprintProperties => crate::dialogs::open(self, &crate::dialogs::pcb::BOARD_FOOTPRINT_PROPERTIES),
            ItemAction::PadProperties if self.ui.view == super::super::View::Footprint => {
                crate::dialogs::open(self, &crate::dialogs::pcb::FOOTPRINT_PAD_PROPERTIES);
            }
            ItemAction::PadProperties => crate::dialogs::open(self, &crate::dialogs::pcb::BOARD_PAD_PROPERTIES),
            ItemAction::ChangeFootprints => self.run(crate::shell::keymap::Action::ChangeFootprints),
            ItemAction::TrackViaProperties => crate::dialogs::open(self, &crate::dialogs::pcb::TRACK_VIA_PROPERTIES),
            ItemAction::TableProperties if self.ui.view == super::super::View::Schematic => crate::dialogs::open(self, &crate::dialogs::sch::TABLE_PROPERTIES),
            ItemAction::TableProperties => crate::dialogs::open(self, &crate::dialogs::pcb::TABLE_PROPERTIES),
            ItemAction::ImageProperties => crate::dialogs::open(self, &crate::dialogs::sch::IMAGE_PROPERTIES),
        }
    }
}
