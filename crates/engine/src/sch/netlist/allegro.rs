// Port of KiCad 10.0.8 eeschema/netlist_exporters/netlist_exporter_allegro.cpp, without the device files that
// WriteNetlist writes next to the netlist.

use std::collections::{BTreeMap, HashSet};

use crate::sch::connectivity::graph::{wx_cmp, wx_less};
use crate::sch::field::FieldId;
use crate::sch::lib_symbol::{LibItem, str_num_cmp_ignore_case};
use crate::sch::std_sort;

use super::Netlist;
use super::base::SymbolRef;

type SymbolSheet<'a> = (SymbolRef<'a>, usize);

impl<'a> Netlist<'a> {
    pub fn write_allegro(&self) -> String {
        let mut out = format!("(NETLIST)\n(Source: {})\n(Date: {})\n", self.source_file(), self.date);
        let (package_properties, ordered_symbols_sheetpath) = self.extract_components_info();
        self.to_allegro_packages(&mut out, ordered_symbols_sheetpath);
        to_allegro_package_properties(&mut out, package_properties);
        self.to_allegro_nets(&mut out);
        out.push_str("$END\n");
        out
    }

    fn extract_components_info(&self) -> (Vec<(String, String)>, Vec<SymbolSheet<'a>>) {
        let mut references_found = HashSet::new();
        let mut package_properties = Vec::new();
        let mut ordered_symbols_sheetpath = Vec::new();
        for sheet in self.hierarchy() {
            let mut ordered_symbols: Vec<(String, SymbolRef<'a>)> = Vec::new();
            for s in self.sheet_symbols(sheet) {
                let reference = self.reference(s, sheet);
                match ordered_symbols.binary_search_by(|(r, _)| str_num_cmp_ignore_case(r, &reference)) {
                    Ok(at) => {
                        if ordered_symbols[at].1.2.uuid > s.2.uuid {
                            ordered_symbols[at] = (reference, s);
                        }
                    }
                    Err(at) => ordered_symbols.insert(at, (reference, s)),
                }
            }
            for (_, s) in ordered_symbols {
                let Some(lib) = self.find_next_symbol(&mut references_found, s, sheet) else { continue };
                let (unit, body_style) = (s.2.unit, s.2.body_style);
                let has_lib_pins = lib.items.iter().any(|item| match item {
                    LibItem::Pin(pin) => {
                        !(unit != 0 && pin.unit != 0 && pin.unit != unit) && !(body_style != 0 && pin.body_style != 0 && pin.body_style != body_style)
                    }
                    _ => false,
                });
                if s.2.excluded_from_board || !has_lib_pins {
                    continue;
                }
                package_properties.push((self.format_room(sheet), self.reference(s, sheet)));
                ordered_symbols_sheetpath.push((s, sheet));
            }
        }
        package_properties.sort_by(|a, b| wx_cmp(&a.0, &b.0));
        (package_properties, ordered_symbols_sheetpath)
    }

    fn to_allegro_packages(&self, out: &mut String, mut ordered_symbols_sheetpath: Vec<SymbolSheet<'a>>) {
        let raw = |(s, sheet): SymbolSheet<'a>, id: FieldId| self.field_in_variant(s.2, id, sheet).to_string();
        let mut component_groups: Vec<Vec<SymbolSheet<'a>>> = Vec::new();
        while !ordered_symbols_sheetpath.is_empty() {
            let first_ele = ordered_symbols_sheetpath.remove(0);
            let mut group = vec![first_ele];
            let (value, footprint) = (raw(first_ele, FieldId::Value), raw(first_ele, FieldId::Footprint));
            let prefix = remove_tail_digits(&self.reference(first_ele.0, first_ele.1)).to_string();
            ordered_symbols_sheetpath.retain(|&entry| {
                if raw(entry, FieldId::Value) != value || raw(entry, FieldId::Footprint) != footprint {
                    return true;
                }
                if remove_tail_digits(&self.reference(entry.0, entry.1)) == prefix {
                    group.push(entry);
                    return false;
                }
                true
            });
            component_groups.push(group);
        }
        let mut comp_package_map: BTreeMap<String, (String, String, Vec<String>)> = BTreeMap::new();
        for group in &component_groups {
            let mut device_type = format!("{}_{}", raw(group[0], FieldId::Value), raw(group[0], FieldId::Footprint));
            while device_type.ends_with('_') {
                device_type.pop();
            }
            let value = self.get_group_field(group, &["Spice_Model", "VALUE"]);
            let tol = self.get_group_field(group, &["TOLERANCE", "TOL"]);
            let mut symbol_sheetpaths: Vec<(String, String)> =
                group.iter().map(|&(s, sheet)| (self.reference(s, sheet), self.design.path_human_readable(sheet, false, false))).collect();
            std_sort::stable_sort_by(&mut symbol_sheetpaths, |a, b| if a.0 == b.0 { wx_less(&a.1, &b.1) } else { compare_symbol_ref(&a.0, &b.0) });
            let refs = symbol_sheetpaths.into_iter().map(|(reference, _)| reference).collect();
            comp_package_map.entry(format_device(&device_type)).or_insert((value, tol, refs));
        }
        out.push_str("$PACKAGES\n");
        for (device_type, (value, tolerance, refs)) in comp_package_map {
            let value = value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')).map_or(value.clone(), str::to_string);
            if value.is_empty() && tolerance.is_empty() {
                out.push_str(&format!("! '{device_type}' ; "));
            } else if tolerance.is_empty() {
                out.push_str(&format!("! '{device_type}' ! '{value}' ; "));
            } else {
                out.push_str(&format!("! '{device_type}' ! '{value}' ! {tolerance} ; "));
            }
            out.push_str(&refs.join(",\n\t"));
            out.push('\n');
        }
    }

    fn get_group_field(&self, group: &[SymbolSheet<'a>], names: &[&str]) -> String {
        for &(s, sheet) in group {
            for name in names {
                if let Some(field) = s.2.fields.iter().find(|f| f.display_name().eq_ignore_ascii_case(name)) {
                    let own = self.text_in_variant(s.2, field, sheet);
                    let text = if field.show_name { format!("{}: {own}", field.display_name()) } else { own.to_string() };
                    let text = self.design.symbol_text(s.0, s.2, &text, sheet, 0);
                    if !text.is_empty() {
                        return format_text(&text);
                    }
                }
            }
        }
        for &(s, _) in group {
            let Some(lib) = self.design.lib_symbol(s.0, s.2) else { continue };
            for name in names {
                if let Some(field) = lib.fields.iter().find(|f| f.display_name().eq_ignore_ascii_case(name)) {
                    let text = self.design.lib_symbol_text(lib, &field.text.text, 0);
                    if !text.is_empty() {
                        return format_text(&text);
                    }
                }
            }
        }
        String::new()
    }

    fn format_room(&self, sheet: usize) -> String {
        let mut path = self.design.path_human_readable(sheet, false, false);
        if path == "/" {
            let file = &self.loaded.schematic.screens[self.design.sheets[sheet].screen].file;
            path = format!("{}/", file.file_stem().map_or(String::new(), |stem| stem.to_string_lossy().into_owned()));
        }
        path.trim_start_matches('/')
            .trim_end_matches('/')
            .chars()
            .map(|c| match c {
                'a'..='z' | 'A'..='Z' | '0'..='9' | '_' | '-' => c,
                '/' => '-',
                _ => '_',
            })
            .collect()
    }

    fn to_allegro_nets(&self, out: &mut String) {
        out.push_str("$NETS\n");
        for (net_name, nodes) in self.sorted_net_pins(str::to_string, |symbol| !symbol.excluded_from_board, true) {
            let mut net_nodes: Vec<(String, String)> = nodes.into_iter().filter(|(reference, _)| !reference.starts_with('#')).collect();
            if net_nodes.is_empty() {
                continue;
            }
            out.push_str(&format!("{}; ", format_text(&net_name).to_ascii_uppercase()));
            std_sort::stable_sort_by(&mut net_nodes, net_node_less);
            let nets: Vec<String> = net_nodes.iter().map(|(reference, pin)| format!("{reference}.{pin}")).collect();
            out.push_str(&nets.join(",\n\t"));
            out.push('\n');
        }
    }
}

fn to_allegro_package_properties(out: &mut String, package_properties: Vec<(String, String)>) {
    out.push_str("$A_PROPERTIES\n");
    let mut rest = package_properties.as_slice();
    while let Some((room_name, _)) = rest.first() {
        let count = rest.iter().take_while(|(room, _)| room == room_name).count();
        let mut ref_texts: Vec<String> = rest[..count].iter().map(|(_, reference)| reference.clone()).collect();
        rest = &rest[count..];
        if room_name.is_empty() {
            continue;
        }
        out.push_str(&format!("'ROOM' '{room_name}' ; "));
        std_sort::stable_sort_by(&mut ref_texts, |a, b| compare_symbol_ref(a, b));
        out.push_str(&ref_texts.join(",\n\t"));
        out.push('\n');
    }
}

fn net_node_less(a: &(String, String), b: &(String, String)) -> bool {
    if a.0 != b.0 {
        return compare_symbol_ref(&a.0, &b.0);
    }
    match (a.1.parse::<u32>(), b.1.parse::<u32>()) {
        (Ok(x), Ok(y)) => x < y,
        _ => wx_less(&a.1, &b.1),
    }
}

fn compare_symbol_ref(a: &str, b: &str) -> bool {
    if remove_tail_digits(a) == remove_tail_digits(b) {
        return extract_tail_number(a) < extract_tail_number(b);
    }
    wx_less(a, b)
}

fn remove_tail_digits(text: &str) -> &str {
    text.trim_end_matches(|c: char| c.is_ascii_digit())
}

fn extract_tail_number(text: &str) -> u32 {
    let digits = &text[remove_tail_digits(text).len()..];
    if digits.is_empty() { 0 } else { digits.parse().unwrap_or(u32::MAX) }
}

fn format_text(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let mut processed = String::new();
    for c in text.replace(['\u{b5}', '\u{3bc}'], "u").chars() {
        match c {
            '!' | '\'' => processed.push('?'),
            ' '..='~' => processed.push(c),
            _ => processed.extend(std::iter::repeat_n('?', c.len_utf8())),
        }
    }
    if processed.chars().any(|c| !(c.is_ascii_alphanumeric() || c == '_' || c == '/')) { format!("'{processed}'") } else { processed }
}

fn format_device(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars().map(|c| c.to_ascii_lowercase()) {
        match c {
            'a'..='z' | '0'..='9' | '_' | '-' => out.push(c),
            _ => out.extend(std::iter::repeat_n('_', c.len_utf8())),
        }
    }
    out
}
