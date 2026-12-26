// Port of KiCad 10.0.8 eeschema/netlist_exporters/netlist_exporter_pads.cpp.

use std::collections::HashSet;

use super::Netlist;

fn wx_trim(text: &str) -> &str {
    text.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0b' | '\x0c'))
}

impl Netlist<'_> {
    pub fn write_pads(&self) -> String {
        let mut out = String::from("*PADS-PCB*\n*PART*\n");
        let mut references_found = HashSet::new();
        for sheet in self.hierarchy() {
            for s in self.sheet_symbols_by_uuid(sheet) {
                if self.find_next_symbol(&mut references_found, s, sheet).is_none() || s.2.excluded_from_board {
                    continue;
                }
                let mut footprint = wx_trim(&self.footprint(s, sheet)).replace(' ', "_");
                if footprint.is_empty() {
                    footprint = wx_trim(&self.value(s, sheet).replace(' ', "_")).to_string();
                }
                out.push_str(&format!("{:<16} {footprint}\n", self.reference(s, sheet)));
            }
        }
        out.push('\n');
        self.write_list_of_nets_pads(&mut out);
        out
    }

    fn write_list_of_nets_pads(&self, out: &mut String) {
        out.push_str("*NET*\n");
        for (net_name, pins) in self.sorted_net_pins(str::to_string, |_| true, false) {
            let net_conns: Vec<String> =
                pins.iter().filter(|(reference, _)| !reference.starts_with('#')).map(|(reference, pin)| format!("{reference}.{pin}")).collect();
            if net_conns.len() > 1 {
                out.push_str(&format!("*SIGNAL* {net_name}\n"));
                for (cnt, net_conn) in net_conns.iter().enumerate() {
                    out.push_str(net_conn);
                    out.push(if cnt != 0 && cnt % 6 == 0 { '\n' } else { ' ' });
                }
                out.push('\n');
            }
        }
        out.push_str("*END*\n");
    }
}
