// Port of KiCad 10.0.8 eeschema/erc/erc.cpp (TestSameLocalGlobalLabel, TestSimilarLabels).

use std::collections::HashMap;

use crate::geom::stl_unordered_map::{StlUnorderedMap, hash_wstring};
use crate::kiid::Kiid;
use crate::sch::connectivity::design::Design;
use crate::sch::connectivity::graph::wx_cmp;
use crate::sch::connectivity::items::{ItemId, ItemType};
use crate::sch::label::LabelKind;

use crate::sch::field::FieldParent;
use crate::sch::screen::SchItem;

use super::Erc;
use super::describe::{item_position, shown_text};
use super::item::{ErcCode, ErcItem, ItemRef};
use super::report::item_uuid;

fn wx_string_hash(text: &String) -> u64 {
    hash_wstring(text)
}

#[derive(Clone)]
struct Entry {
    text: String,
    item: ItemId,
    sheet: usize,
    uuid: Kiid,
}

impl Erc<'_, '_> {
    fn entry(&self, item: ItemId, text: String, sheet: usize) -> Entry {
        let uuid = item_uuid(self.netlist, self.netlist.graph.item_ref(item));
        Entry { text, item, sheet, uuid }
    }

    fn is_pin(&self, item: ItemId) -> bool {
        self.netlist.graph.table.items[item].ty == ItemType::Pin
    }

    pub(super) fn test_same_local_global_label(&mut self) {
        let graph = &self.netlist.graph;
        let design = self.netlist.design;
        let mut globals: StlUnorderedMap<String, Entry> = StlUnorderedMap::new(wx_string_hash);
        let mut locals: StlUnorderedMap<String, Entry> = StlUnorderedMap::new(wx_string_hash);
        for (_, subgraphs) in graph.net_map.iter() {
            for &sg in subgraphs {
                let sheet = graph.subgraphs[sg].sheet;
                for &id in &graph.subgraphs[sg].items {
                    let item = &graph.table.items[id];
                    let (text, global) = match item.ty {
                        ItemType::Label(kind @ (LabelKind::Local | LabelKind::Global)) => {
                            (shown_text(design, &item.text, sheet), kind == LabelKind::Global)
                        }
                        ItemType::Pin => {
                            let pin = item.pin.as_ref().expect("a pin item has pin data");
                            if !pin.is_power() {
                                continue;
                            }
                            let symbol = design.symbol(item.screen, item.index);
                            let symbol_global = Design::is_global_power(design.lib_symbol(item.screen, symbol));
                            let text = if pin.is_global_power() && !symbol_global {
                                pin.shown_name.clone()
                            } else {
                                design.symbol_value(item.screen, symbol, sheet)
                            };
                            (text, pin.is_global_power())
                        }
                        _ => continue,
                    };
                    let entry = self.entry(id, text.clone(), sheet);
                    let map = if global { &mut globals } else { &mut locals };
                    if map.get(&text).is_none_or(|existing| entry.uuid < existing.uuid) {
                        let slot = map.entry(text, || entry.clone());
                        *slot = entry;
                    }
                }
            }
        }
        let mut markers = Vec::new();
        for (text, global) in globals.iter() {
            let Some(local) = locals.get(text) else { continue };
            let code = if self.is_pin(global.item) && self.is_pin(local.item) {
                ErcCode::SameLocalGlobalPower
            } else {
                ErcCode::SameLocalGlobalLabel
            };
            if !self.settings.is_test_enabled(code) {
                continue;
            }
            let item = ErcItem::new(code)
                .items(Some(graph.item_ref(global.item)), Some(graph.item_ref(local.item)))
                .sheet_specific(global.sheet)
                .sheets(global.sheet, Some(local.sheet));
            markers.push((item, graph.table.items[global.item].start, design.sheets[global.sheet].screen));
        }
        for (item, position, screen) in markers {
            self.add_marker(item, position, screen);
        }
    }

    pub(super) fn test_missing_netclasses(&mut self) {
        let design = self.netlist.design;
        let settings = self.netlist.loaded.project.as_ref().map(|p| p.net_settings()).unwrap_or_default();
        let defined = |name: &str| name == "Default" || settings.classes.iter().any(|class| class.name == name);
        for &sheet in &self.netlist.loaded.hierarchy {
            let screen = design.sheets[sheet].screen;
            self.for_each_item(screen, |erc, index| {
                let netclasses: Vec<String> = match &design.screen(screen).items[index] {
                    SchItem::Symbol(symbol) => symbol
                        .fields
                        .iter()
                        .filter(|f| f.canonical_name(FieldParent::Symbol) == "Netclass")
                        .map(|f| design.symbol_field_text(screen, symbol, f, sheet))
                        .collect(),
                    SchItem::Sheet(sheet_item) => sheet_item
                        .fields
                        .iter()
                        .filter(|f| f.canonical_name(FieldParent::Sheet) == "Netclass")
                        .map(|f| shown_text(design, &f.text.text, sheet))
                        .collect(),
                    SchItem::Label(label) => label
                        .fields
                        .iter()
                        .filter(|f| f.canonical_name(FieldParent::Label) == "Netclass")
                        .map(|f| shown_text(design, &f.text.text, sheet))
                        .collect(),
                    _ => return,
                };
                for netclass in netclasses {
                    if !netclass.is_empty() && !defined(&netclass) {
                        let item_ref = ItemRef::whole(screen, index);
                        let item = ErcItem::new(ErcCode::UndefinedNetclass).item(item_ref).message(format!("Netclass {netclass} is not defined"));
                        let position = item_position(&erc.netlist.graph, item_ref);
                        erc.add_marker(item, position, screen);
                    }
                }
            });
        }
    }

    pub(super) fn test_similar_labels(&mut self) {
        let kicad11 = self.netlist.design.schematic.kicad11_rules_note().is_some();
        let graph = &self.netlist.graph;
        let design = self.netlist.design;
        let mut general: HashMap<String, Vec<Entry>> = HashMap::new();
        for (_, subgraphs) in graph.net_map.iter() {
            for &sg in subgraphs {
                let sheet = graph.subgraphs[sg].sheet;
                for &id in &graph.subgraphs[sg].items {
                    let item = &graph.table.items[id];
                    let text = match item.ty {
                        ItemType::Label(LabelKind::Local | LabelKind::Hierarchical | LabelKind::Global) => shown_text(design, &item.text, sheet),
                        ItemType::Pin if item.pin.as_ref().is_some_and(|p| p.is_power()) => {
                            let pin = graph.pin_data(id);
                            if kicad11 && pin.is_global_power() && !pin.parent_global_power {
                                pin.shown_name.clone()
                            } else {
                                design.symbol_value(item.screen, design.symbol(item.screen, item.index), sheet)
                            }
                        }
                        _ => continue,
                    };
                    let key = if kicad11 {
                        let (prefix, value, units) = crate::jobs::bom_strings::split_string(text.trim());
                        let prefix = if prefix == "+" { "" } else { &prefix };
                        format!("{prefix}{value}{}", units.replace(['µ', 'μ'], "u")).to_lowercase()
                    } else {
                        text.to_lowercase()
                    };
                    general.entry(key).or_default().push(self.entry(id, text, sheet));
                }
            }
        }
        let mut keys: Vec<&String> = general.keys().collect();
        keys.sort_by(|a, b| wx_cmp(a, b));
        let is_local = |id: ItemId| graph.table.items[id].ty == ItemType::Label(LabelKind::Local);
        let sheet_paths: Vec<String> = design.sheets.iter().map(|sheet| sheet.path.as_string()).collect();
        let mut markers = Vec::new();
        for key in keys {
            let mut entries = general[key].clone();
            entries.sort_by(|a, b| wx_cmp(&sheet_paths[a.sheet], &sheet_paths[b.sheet]).then(a.uuid.cmp(&b.uuid)));
            for i in 0..entries.len() {
                for j in i + 1..entries.len() {
                    let (a, b) = (&entries[i], &entries[j]);
                    if a.text == b.text || (is_local(a.item) && is_local(b.item) && a.sheet != b.sheet) {
                        continue;
                    }
                    let code = match (self.is_pin(a.item), self.is_pin(b.item)) {
                        (true, true) => ErcCode::SimilarPower,
                        (true, false) | (false, true) => ErcCode::SimilarLabelAndPower,
                        (false, false) => ErcCode::SimilarLabels,
                    };
                    if kicad11 && !self.enabled(code) {
                        continue;
                    }
                    let mut item = ErcItem::new(code)
                        .items(Some(graph.item_ref(a.item)), Some(graph.item_ref(b.item)))
                        .sheet_specific(a.sheet)
                        .sheets(a.sheet, Some(b.sheet));
                    if kicad11 {
                        item = item.message(match code {
                            ErcCode::SimilarPower => "Power pins are similar",
                            ErcCode::SimilarLabelAndPower => "Power pin and label are similar",
                            _ => "Labels are similar",
                        }.to_owned());
                    }
                    markers.push((item, graph.table.items[a.item].start, design.sheets[a.sheet].screen));
                }
            }
        }
        for (item, position, screen) in markers {
            self.add_marker(item, position, screen);
        }
    }
}
