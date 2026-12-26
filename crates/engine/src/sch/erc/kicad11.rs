// Port of KiCad 11.0.0-rc1 eeschema/connectivity/conn_engine_erc.cpp (WiredImplicitPowerPins, EmptyPowerValues, EmptyLabels).

use std::collections::HashSet;

use crate::sch::connectivity::items::{ItemId, ItemType};
use crate::sch::label::LabelKind;

use super::Erc;
use super::item::{ErcCode, ErcItem};

impl Erc<'_, '_> {
    pub(super) fn test_kicad11(&mut self) {
        let mut found = Vec::new();
        let table = &self.netlist.graph.table;
        let design = self.netlist.design;
        let wire_ends: HashSet<_> = table.items.iter().filter(|item| item.ty == ItemType::Wire).flat_map(|item| [(item.screen, item.start), (item.screen, item.end)]).collect();
        for &sheet in &self.netlist.loaded.hierarchy {
            let screen = design.sheets[sheet].screen;
            let mut symbols = HashSet::new();
            for (id, item) in table.items.iter().enumerate().filter(|(_, item)| item.screen == screen) {
                let code = match (item.ty, &item.pin) {
                    (ItemType::Label(LabelKind::Local | LabelKind::Global | LabelKind::Hierarchical), _) if item.text.trim().is_empty() => ErcCode::EmptyLabelName,
                    (ItemType::Pin, Some(pin)) if pin.is_power() => {
                        let symbol = design.symbol(screen, item.index);
                        let parent_power = pin.parent_global_power || pin.parent_local_power;
                        if parent_power && design.symbol_value(screen, symbol, sheet).trim().is_empty() {
                            ErcCode::EmptyPowerValue
                        } else if !parent_power && !pin.visible && wire_ends.contains(&(screen, item.start)) {
                            ErcCode::WiredImplicitPower
                        } else {
                            continue;
                        }
                    }
                    _ => continue,
                };
                let once = code != ErcCode::EmptyPowerValue || symbols.insert(item.index);
                if once && self.enabled(code) {
                    found.push((code, id as ItemId, sheet));
                }
            }
        }
        for (code, id, sheet) in found {
            let graph = &self.netlist.graph;
            let item = ErcItem::new(code).items(Some(graph.item_ref(id)), None).sheet_specific(sheet).sheets(sheet, None);
            let position = graph.table.items[id].start;
            self.add_marker(item, position, self.sheet_screen(sheet));
        }
    }
}
