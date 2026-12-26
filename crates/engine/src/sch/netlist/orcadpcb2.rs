// Port of KiCad 10.0.8 eeschema/netlist_exporters/netlist_exporter_orcadpcb2.cpp.

use std::collections::HashSet;

use super::Netlist;

const NETLIST_HEAD_STRING: &str = "EESchema Netlist Version 1.1";

impl Netlist<'_> {
    pub fn write_orcadpcb2(&self) -> String {
        let d = self.design;
        let mut out = format!("( {{ {NETLIST_HEAD_STRING} created  {} }}\n", self.date);
        let mut references_found = HashSet::new();
        for sheet in self.hierarchy() {
            for s in self.sheet_symbols_by_uuid(sheet) {
                if self.find_next_symbol(&mut references_found, s, sheet).is_none() || s.2.excluded_from_board {
                    continue;
                }
                let pins = self.create_pin_list(s, sheet);
                let mut footprint = self.footprint(s, sheet).replace(' ', "_");
                if footprint.is_empty() {
                    footprint = "$noname".to_string();
                }
                out.push_str(&format!(" ( {}{} {footprint}", d.path_as_string(sheet), s.2.uuid));
                out.push_str(&format!("  {}", self.reference(s, sheet)));
                out.push_str(&format!(" {}\n", self.value(s, sheet).replace(' ', "_")));
                for pin in pins.iter().filter(|pin| !pin.num.is_empty()) {
                    out.push_str(&format!("  ( {:>4} {} )\n", pin.num, pin.net_name.replace(' ', "_")));
                }
                out.push_str(" )\n");
            }
        }
        out.push_str(")\n*\n");
        out
    }
}
