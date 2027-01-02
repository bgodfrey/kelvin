// Port of KiCad 10.0.8 eeschema/erc/erc.cpp (TestOffGridEndpoints).

use crate::geom::V2;
use crate::sch::items::LineLayer;
use crate::sch::lib_symbol::PinType;
use crate::sch::screen::SchItem;

use super::Erc;
use super::item::{ErcCode, ErcItem, ItemRef, Part};

impl Erc<'_, '_> {
    fn current_sheet_unit(&self, screen: usize, index: usize) -> i32 {
        let design = self.netlist.design;
        let symbol = design.symbol(screen, index);
        let current = (0..design.sheets.len()).find(|&s| design.sheets[s].path.0.len() == 1 && design.sheets[s].top == 0).unwrap_or(0);
        if symbol.instance(&design.sheets[current].path).is_some() {
            return design.unit_selection(symbol, current);
        }
        match (0..design.sheets.len()).rev().find(|&s| design.sheets[s].screen == screen) {
            Some(last) => design.unit_selection(symbol, last),
            None => symbol.unit,
        }
    }

    pub(super) fn test_off_grid_endpoints(&mut self) {
        let grid = self.settings.connection_grid_size;
        let off = |p: V2| p.x % grid != 0 || p.y % grid != 0;
        let design = self.netlist.design;
        let graph = &self.netlist.graph;
        let mut markers = Vec::new();
        let mut seen = vec![false; design.schematic.screens.len()];
        for (screen, sheet) in self.check_screens() {
            if std::mem::replace(&mut seen[screen], true) {
                continue;
            }
            for index in self.screens.items(screen) {
                let item = &design.screen(screen).items[index];
                let whole = ItemRef::whole(screen, index);
                match item {
                    SchItem::Line(line) if line.layer != LineLayer::Notes => {
                        if off(line.start) {
                            markers.push((ErcItem::new(ErcCode::EndpointOffGrid).on_instance(sheet).item(whole), line.start, screen));
                        } else if off(line.end) {
                            markers.push((ErcItem::new(ErcCode::EndpointOffGrid).on_instance(sheet).item(whole), line.end, screen));
                        }
                    }
                    SchItem::BusEntry(entry) => {
                        for point in [entry.position, entry.position + entry.size] {
                            if off(point) {
                                markers.push((ErcItem::new(ErcCode::EndpointOffGrid).on_instance(sheet).item(whole), point, screen));
                            }
                        }
                    }
                    SchItem::Symbol(symbol) => {
                        let Some(first) = graph.table.first[screen][index] else { continue };
                        let unit = sheet.map_or_else(|| self.current_sheet_unit(screen, index), |sheet| design.unit_selection(symbol, sheet));
                        let mut selected = None;
                        for pin in 0..symbol.pins.len() {
                            let data = graph.table.items[first + pin].pin.as_ref().expect("a pin item has pin data");
                            if unit != 0 && data.unit != 0 && data.unit != unit {
                                continue;
                            }
                            if data.electrical == PinType::Nc {
                                continue;
                            }
                            let position = graph.table.items[first + pin].start;
                            if off(position) && selected.is_none_or(|(uuid, _, _)| symbol.pins[pin].uuid < uuid) {
                                selected = Some((symbol.pins[pin].uuid, pin, position));
                                if sheet.is_none() {
                                    break;
                                }
                            }
                        }
                        if let Some((_, pin, position)) = selected {
                            let item = ErcItem::new(ErcCode::EndpointOffGrid).on_instance(sheet).item(ItemRef { screen, index, part: Part::Pin(pin) });
                            markers.push((item, position, screen));
                        }
                    }
                    _ => {}
                }
            }
        }
        for (item, position, screen) in markers {
            self.add_marker(item, position, screen);
        }
    }
}
