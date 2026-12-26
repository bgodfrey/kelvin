// Port of KiCad 10.0.8 eeschema/netlist_exporters/netlist_exporter_cadstar.cpp.

use std::collections::HashSet;

use super::{EESCHEMA_TOOL, Netlist};

impl Netlist<'_> {
    pub fn write_cadstar(&self) -> String {
        let mut out = format!(".HEA\n.TIM {}\n.APP \"{EESCHEMA_TOOL}\"\n.TYP FULL\n\n", self.date);
        let mut references_found = HashSet::new();
        for sheet in self.hierarchy() {
            for s in self.sheet_symbols_by_uuid(sheet) {
                if self.find_next_symbol(&mut references_found, s, sheet).is_none() || s.2.excluded_from_board {
                    continue;
                }
                let mut footprint = self.footprint(s, sheet);
                if footprint.is_empty() {
                    footprint = "$noname".to_string();
                }
                let value = self.value(s, sheet).replace(' ', "_");
                out.push_str(&format!(".ADD_COM     {}     \"{value}\"     \"{footprint}\"\n", self.reference(s, sheet)));
            }
        }
        out.push('\n');
        self.write_list_of_nets_cadstar(&mut out);
        out.push_str("\n.END\n");
        out
    }

    fn write_list_of_nets_cadstar(&self, out: &mut String) {
        let mut init_net_desc_line = String::new();
        for (net_name, pins) in self.sorted_net_pins(|name| format!("\"{name}\""), |_| true, false) {
            let mut print_ter = 0;
            for (reference, pin) in pins.iter().filter(|(reference, _)| !reference.starts_with('#')) {
                match print_ter {
                    0 => {
                        init_net_desc_line = format!("\n.ADD_TER   {reference}   {pin}     {net_name}");
                        print_ter += 1;
                    }
                    1 => {
                        out.push_str(&format!("{init_net_desc_line}\n.TER       {reference}   {pin}\n"));
                        print_ter += 1;
                    }
                    _ => out.push_str(&format!("            {reference}   {pin}\n")),
                }
            }
        }
    }
}
