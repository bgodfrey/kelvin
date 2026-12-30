use std::collections::HashSet;

use kelvin_engine::core::pcb_item::{self, BoardRef};
use kelvin_engine::core::{DocId, sch_item};
use kelvin_engine::kiid::Kiid;

use super::{State, View};

impl State {
    pub(crate) fn reselect_existing(&mut self) {
        let mut ids = std::sync::Arc::unwrap_or_clone(std::mem::take(&mut self.selected));
        self.drop_deleted(&mut ids);
        let shown = self.doc.selection.take();
        self.set_selection(ids);
        if self.board_awaits_rebuild() && !self.selected.is_empty() && self.doc.selection.is_none() {
            self.doc.selection = shown;
        }
    }

    pub(super) fn board_awaits_rebuild(&self) -> bool {
        self.pcb.is_none() && matches!(self.ui.view, View::Board | View::Board3d)
    }

    fn drop_deleted(&self, ids: &mut HashSet<Kiid>) {
        let Some(design) = self.engine.as_ref().map(|engine| engine.design()) else { return };
        let mut missing: HashSet<Kiid> = ids.iter().copied().filter(|&id| design.find(id).is_empty()).collect();
        if missing.is_empty() {
            return;
        }
        for id in self.sheets.iter().flat_map(|sheets| sheets.items.iter().map(|item| item.uuid).chain(sheets.subs.iter().map(|sub| sub.id))).chain(self.symbol_editor.parts.iter().map(|part| part.id)) {
            missing.remove(&id);
        }
        let board = design.board.iter().flat_map(|_| design.board_items().map(|(_, item)| item));
        let edited = self.footprint_editor.board.iter().flat_map(|board| board.footprints.iter().map(|footprint| BoardRef::Footprint(footprint)));
        for item in board.chain(edited) {
            missing.remove(&item.uuid());
            pcb_item::each_child_id(item, |id| {
                missing.remove(&id);
            });
        }
        for doc in design.documents() {
            if matches!(doc, DocId::Screen(_)) {
                for id in design.screen(doc).items.iter().flat_map(sch_item::reader_ids) {
                    missing.remove(&id);
                }
            }
        }
        ids.retain(|id| !missing.contains(id));
    }
}
