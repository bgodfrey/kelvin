// Port of KiCad 10.0.8 pcbnew/tools/pcb_selection_tool.cpp (PCB_SELECTION_TOOL::doSyncSelection), eeschema/tools/sch_selection_tool.cpp (SCH_SELECTION_TOOL::SyncSelection) and the $SELECT: mail of pcbnew/cross-probing.cpp and eeschema/cross-probing.cpp.

use std::collections::HashSet;

use kelvin_engine::font::strings::{EscapeContext, escape_string, unescape_string};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::lib_symbol::LibItem;
use kelvin_engine::sch::screen::SchItem;
use kelvin_engine::sch::wires::symbol_pins;

use super::{State, View};

pub fn footprint_spec(reference: &str) -> String {
    format!("F{}", escape_string(reference, EscapeContext::Ipc))
}

impl State {
    pub fn probe_settings(&self) -> (bool, bool) {
        let params = self.cross_probing();
        (params.cross_probing_center_on_items, params.cross_probing_zoom_to_fit)
    }

    pub fn sync_schematic_selection(&mut self, spec: &str, focus_first: bool) {
        let parts: Vec<&str> = spec.split(',').collect();
        let wanted: HashSet<String> = parts.iter().filter_map(|part| part.strip_prefix('F')).map(unescape_string).collect();
        let mut found: Vec<(Kiid, usize)> = self.doc.components.iter().filter(|component| wanted.contains(&component.reference)).flat_map(|component| component.symbols.iter().map(|symbol| (symbol.id, symbol.sheet))).collect();
        let first_pin = parts.first().and_then(|part| part.strip_prefix('P')).and_then(|data| {
            let (reference, number) = data.split_once('/').unwrap_or((data, ""));
            self.pin_of(&unescape_string(reference), &unescape_string(number))
        });
        for data in parts.iter().filter_map(|part| part.strip_prefix('P')) {
            let (reference, number) = data.split_once('/').unwrap_or((data, ""));
            found.extend(self.pin_of(&unescape_string(reference), &unescape_string(number)));
        }
        let first_symbols: Vec<Kiid> = parts.first().and_then(|part| part.strip_prefix('F')).map(unescape_string).into_iter().flat_map(|reference| self.doc.components.iter().filter(move |component| component.reference == reference)).flat_map(|component| component.symbols.iter().map(|symbol| symbol.id)).collect();
        let Some(current) = self.sheets.as_ref().map(|sheets| sheets.current) else { return };
        let count = |sheet: usize| found.iter().filter(|(_, on)| *on == sheet).count();
        let target = if count(current) > 0 { Some(current) } else { found.iter().map(|(_, sheet)| *sheet).max_by_key(|&sheet| (count(sheet), std::cmp::Reverse(sheet))) };
        let Some(target) = target else {
            self.set_selection(HashSet::new());
            return;
        };
        self.go_to_sheet(target);
        self.set_selection(found.iter().filter(|(_, sheet)| *sheet == target).map(|(id, _)| *id).collect());
        let focus = focus_first.then(|| first_pin.filter(|(_, sheet)| *sheet == target).map(|(id, _)| id).or_else(|| found.iter().find(|(id, sheet)| *sheet == target && first_symbols.contains(id)).map(|(id, _)| *id))).flatten();
        self.frame_probed(View::Schematic, focus);
        if let Some((id, sheet)) = first_pin.filter(|_| self.selected.len() == 1) && sheet == target {
            super::tools::show_pin(self, id);
        }
    }

    pub(super) fn missing_counterpart(&self, other: View) -> Option<(View, Kiid)> {
        self.doc.components.iter().find_map(|component| {
            let picked_symbol = component.symbols.iter().map(|symbol| symbol.id).find(|id| self.selected.contains(id));
            let picked_footprint = component.footprint_id.filter(|id| self.selected.contains(id));
            let missing = match other {
                View::Board if component.footprint_id.is_none() => picked_symbol,
                View::Schematic if component.symbols.is_empty() => picked_footprint,
                _ => None,
            };
            missing.map(|id| (other, id))
        })
    }

    pub(super) fn focus_position(&self, id: Kiid) -> Option<[f64; 2]> {
        let sheets = self.sheets.as_ref()?;
        let schematic = self.schematic()?;
        let screen = sheets.screen(schematic);
        screen.items.iter().find_map(|item| {
            let SchItem::Symbol(symbol) = item else { return None };
            let at = if symbol.uuid == id {
                symbol.position
            } else {
                symbol_pins(symbol, screen.lib_symbols.get(&symbol.sch_symbol_library_name())).into_iter().find(|pin| pin.uuid == id)?.position
            };
            Some([f64::from(at.x), f64::from(at.y)])
        })
    }

    pub fn pin_of(&self, reference: &str, number: &str) -> Option<(Kiid, usize)> {
        let schematic = self.schematic()?;
        self.doc.components.iter().filter(|component| component.reference == reference).flat_map(|component| component.symbols.iter()).find_map(|placed| {
            let screen = &schematic.screens[schematic.hierarchy[placed.sheet].screen].screen;
            screen.items.iter().find_map(|item| match item {
                SchItem::Symbol(symbol) if symbol.uuid == placed.id => {
                    let pin = symbol.pins.iter().find(|pin| pin.number == number)?;
                    let lib = screen.lib_symbols.get(&symbol.sch_symbol_library_name());
                    let unit = match (pin.lib_pin, lib) {
                        (Some(at), Some(lib)) => match lib.items.get(at) {
                            Some(LibItem::Pin(lib_pin)) => lib_pin.unit,
                            _ => 0,
                        },
                        _ => 0,
                    };
                    (unit == 0 || unit == symbol.unit).then_some((pin.uuid, placed.sheet))
                }
                _ => None,
            })
        })
    }

    pub fn probe_symbol_or_pin(&mut self, reference: &str, pin: Option<&str>) {
        let wanted = reference.to_lowercase();
        let named = self.doc.components.iter().find(|component| component.reference.to_lowercase() == wanted).map(|component| component.reference.clone());
        let status = match (&named, pin) {
            (None, _) => format!("{reference} not found"),
            (Some(_), None) => format!("{reference} found"),
            (Some(named), Some(number)) if self.pin_of(named, number).is_some() => format!("{reference} pin {number} found"),
            (Some(_), Some(number)) => format!("{reference} found but pin {number} not found"),
        };
        if let Some(sheets) = self.sheets.as_mut() {
            sheets.status_text = Some(status);
        }
        let named = named.unwrap_or_else(|| reference.to_owned());
        let pin = pin.filter(|number| self.pin_of(&named, number).is_some());
        let spec = match pin {
            Some(number) => format!("P{}/{}", escape_string(&named, EscapeContext::Ipc), escape_string(number, EscapeContext::Ipc)),
            None => footprint_spec(&named),
        };
        self.sync_schematic_selection(&spec, false);
    }

    fn frame_probed(&mut self, view: View, focus: Option<Kiid>) {
        if self.ui.view != view {
            self.probe_other = true;
            return;
        }
        let (center, zoom) = self.probe_settings();
        if center && view == View::Schematic {
            self.focus_on_items(focus.into_iter().collect());
        }
        let focus_at = focus.and_then(|id| self.focus_position(id));
        let pin_at = if self.selection_bounds().is_none() { self.selected.iter().find_map(|id| self.focus_position(*id)) } else { None };
        if center && zoom {
            self.cross_probe(false);
            if let Some(at) = focus_at.or(pin_at) {
                self.start_cross_flash();
                self.focus_on_location(at);
            }
            return;
        }
        self.start_cross_flash();
        if center {
            match focus_at.or(pin_at) {
                Some(at) => self.focus_on_location(at),
                None => self.focus_on_selection(),
            }
        }
    }
}
