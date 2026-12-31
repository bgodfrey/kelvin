use super::{Loaded, PartRef, PinRef, Trace, signals};
use crate::sch::{
    connectivity::items::{expand_stacked_pin_notation, symbol_pins},
    netlist::with_netlist,
    pin_type_token,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone)]
pub(crate) struct Pin {
    pub net: String,
    pub function: String,
    pub kind: String,
}

impl Pin {
    pub fn label(&self) -> String {
        let net = signals::name(&self.net);
        if !net.is_empty() {
            return net;
        }
        let function = signals::name(&self.function);
        if function.starts_with("PIN_") || function == "~" || function.chars().all(|c| c.is_ascii_digit()) {
            String::new()
        } else {
            function
        }
    }
}

pub(super) type Pins = BTreeMap<PinRef, Pin>;

pub(crate) fn collect(loaded: &Loaded) -> Pins {
    let mut pins = Pins::new();
    for (board, file) in &loaded.boards {
        let mut missing = false;
        for fp in &file.board.footprints {
            let part = PartRef { board: board.clone(), reference: fp.reference().to_string() };
            for pad in fp.pads.iter().filter(|p| !p.number.is_empty()) {
                missing |= pad.pin_function.is_empty() || pad.pin_type.is_empty();
                pins.insert(
                    PinRef { part: part.clone(), pin: pad.number.clone() },
                    Pin {
                        net: file.board.net_name(pad.net).to_owned(),
                        function: pad.pin_function.clone(),
                        kind: pad.pin_type.clone(),
                    },
                );
            }
        }
        if !missing {
            continue;
        }
        let Some(project) = &file.project else { continue };
        for path in &project.root_schematics {
            let _ = with_netlist(path, |list| {
                for sheet in 0..list.design.sheets.len() {
                    for sym @ (screen, index, symbol) in list.sheet_symbols(sheet) {
                        let part = PartRef { board: board.clone(), reference: list.reference(sym, sheet) };
                        for id in symbol_pins(&list.graph.table, list.design, screen, index, symbol, sheet) {
                            let Some(data) = &list.graph.item(id).pin else { continue };
                            let number = list.pad_name(screen, symbol, sheet, data.number.clone(), true);
                            for pin in expand_stacked_pin_notation(&number).0 {
                                if let Some(p) = pins.get_mut(&PinRef { part: part.clone(), pin }) {
                                    if p.function.is_empty() {
                                        p.function.clone_from(&data.shown_name);
                                    }
                                    if p.kind.is_empty() {
                                        p.kind = pin_type_token(data.electrical).into();
                                    }
                                }
                            }
                        }
                    }
                }
                Ok(())
            });
        }
    }
    pins
}

pub(super) fn components(loaded: &Loaded, pins: &Pins) -> Vec<Trace> {
    let mut nets = BTreeMap::<_, Vec<_>>::new();
    for (id, p) in pins {
        if !p.net.is_empty() {
            nets.entry((&id.part.board, &p.net)).or_default().push(id);
        }
    }
    let mut edges = BTreeMap::<_, Vec<_>>::new();
    for link in &loaded.assembly.links {
        for [a, b] in &link.pins {
            if pins.contains_key(a) && pins.contains_key(b) {
                edges.entry(a).or_default().push((b, &link.id));
                edges.entry(b).or_default().push((a, &link.id));
            }
        }
    }
    let mut visited = BTreeSet::new();
    let mut traces = Vec::new();
    for &start in edges.keys() {
        if visited.contains(start) {
            continue;
        }
        let mut stack = vec![start];
        let mut trace = Trace { nets: vec![], pins: vec![], links: vec![] };
        let mut links = BTreeSet::new();
        while let Some(pin) = stack.pop() {
            if !visited.insert(pin) {
                continue;
            }
            trace.pins.push(pin.clone());
            let key = (&pin.part.board, &pins[pin].net);
            if let Some(group) = nets.remove(&key) {
                trace.nets.push((key.0.clone(), key.1.clone()));
                stack.extend(group);
            }
            if let Some(adjacent) = edges.get(pin) {
                for &(to, link) in adjacent {
                    links.insert(link.clone());
                    stack.push(to);
                }
            }
        }
        trace.pins.sort();
        trace.nets.sort();
        trace.links.extend(links);
        traces.push(trace);
    }
    traces
}
