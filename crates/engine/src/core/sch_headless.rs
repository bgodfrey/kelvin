// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) eeschema/eeschema_helpers.cpp (the end of LoadSchematic), with
// SCHEMATIC::FixupJunctionsAfterImport and SCHEMATIC::RecomputeIntersheetRefs (eeschema/schematic.cpp) and
// SCH_SHEET_PATH::UpdateAllScreenReferences (eeschema/sch_sheet_path.cpp).

use std::collections::BTreeSet;

use super::commit::Commit;
use super::design::DocId;
use super::{sch_edit, sch_wire, CommandError, Engine};
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::common::Color;
use crate::sch::field::FieldId;
use crate::sch::hierarchy::LoadedScreen;
use crate::sch::items::Junction;
use crate::sch::label::{Label, LabelKind};
use crate::sch::screen::SchItem;
use crate::sch::wires::{buses_and_wires, needed_junctions};

fn fixup_junctions(loaded: &mut LoadedScreen) {
    let file_name = loaded.file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let sheet_key = format!("{}:{file_name}", loaded.screen.uuid);
    let screen = &mut loaded.screen;
    let all: Vec<&SchItem> = screen.items.iter().collect();
    for point in needed_junctions(&screen.items, &screen.lib_symbols, &all) {
        let point_key = format!("{},{}", point.x, point.y);
        let uuid = Kiid::from_name(&format!("implied-junction:{sheet_key}:{point_key}"));
        screen.items.push(SchItem::Junction(Junction { position: point, diameter: 0, color: Color::UNSPECIFIED, uuid }));
        for index in buses_and_wires(&screen.items, point, true) {
            let SchItem::Line(wire) = &mut screen.items[index] else { unreachable!("buses_and_wires returns lines") };
            let mut segment = wire.clone();
            segment.uuid = Kiid::from_name(&format!("implied-junction-split:{}:{point_key}", wire.uuid));
            segment.start = point;
            wire.end = point;
            screen.items.push(SchItem::Line(segment));
        }
    }
}

fn has_unplaced_refs(label: &Label) -> bool {
    label.fields.iter().any(|field| field.id == FieldId::IntersheetRefs && field.text.pos == V2::ZERO && !field.text.visible)
}

fn show_refs(label: &mut Label, show: bool) {
    for field in label.fields.iter_mut().filter(|field| field.id == FieldId::IntersheetRefs) {
        field.text.visible = show;
    }
}

impl Engine {
    pub fn finish_headless_load(&mut self) -> Result<(), CommandError> {
        let Some(schematic) = self.design.schematic.as_mut() else { return Ok(()) };
        let root = schematic.top_levels[0].screen;
        if schematic.screens[root].screen.version < crate::backplane::SCHEMATIC_FILE_VERSION {
            schematic.screens.iter_mut().for_each(fixup_junctions);
        }
        let sheets: Vec<usize> = schematic.hierarchy.iter().map(|path| path.screen).collect();
        let mut commit = Commit::new(&mut self.design, None);
        for screen in sheets.iter().copied().collect::<BTreeSet<usize>>() {
            if let Err(error) = sch_wire::clean_up(&mut commit, DocId::Screen(screen)) {
                commit.revert();
                return Err(error);
            }
        }
        commit.finish();
        let show = self.design.drawing.intersheets_ref_show;
        for (screen, may_place) in std::iter::once((root, false)).chain(sheets.into_iter().map(|screen| (screen, true))) {
            self.refresh_global_labels(screen, show, may_place);
        }
        Ok(())
    }

    fn refresh_global_labels(&mut self, screen: usize, show: bool, may_place: bool) {
        let mut labels: Vec<(usize, Label)> = self.design.schematic().screens[screen]
            .screen
            .items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| match item {
                SchItem::Label(label) if label.kind == LabelKind::Global => Some((index, label.clone())),
                _ => None,
            })
            .collect();
        for (_, label) in &mut labels {
            if may_place && has_unplaced_refs(label) {
                sch_edit::autoplace_placed_label(&self.design, DocId::Screen(screen), label);
            }
            show_refs(label, show);
        }
        let items = &mut self.design.screen_mut(DocId::Screen(screen)).items;
        for (index, label) in labels {
            items[index] = SchItem::Label(label);
        }
    }
}
