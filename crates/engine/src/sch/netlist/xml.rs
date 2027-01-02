// Port of KiCad 10.0.8 eeschema/netlist_exporters/netlist_exporter_xml.cpp (makeRoot and the parts it builds).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::common::unescape_string;
use crate::sch::connectivity::graph::{ConnectionGraph, wx_cmp};
use crate::sch::connectivity::items::{ItemType, expand_stacked_pin_notation};
use crate::sch::field::{Field, FieldId, FieldParent};
use crate::sch::label::Label;
use crate::sch::lib_symbol::{LibItem, LibSymbol, Pin, str_num_cmp, str_num_cmp_ignore_case};
use crate::sch::lib_write::pin_type_token;
use crate::sch::screen::SchItem;
use crate::sch::std_sort;
use crate::sch::symbol::Variant;
use crate::sch::symbol::Symbol;

use super::{EESCHEMA_TOOL, Netlist};
use super::base::SymbolRef;
use super::xnode::{Syntax, XNode};

pub const GNL_LIBRARIES: u32 = 1 << 0;
pub const GNL_SYMBOLS: u32 = 1 << 1;
pub const GNL_PARTS: u32 = 1 << 2;
pub const GNL_HEADER: u32 = 1 << 3;
pub const GNL_NETS: u32 = 1 << 4;
pub const GNL_OPT_KICAD: u32 = 1 << 5;
pub const GNL_OPT_BOM: u32 = 1 << 6;
pub const GNL_ALL: u32 = GNL_LIBRARIES | GNL_SYMBOLS | GNL_PARTS | GNL_HEADER | GNL_NETS;

pub struct XmlExporter<'n, 'a> {
    n: &'n Netlist<'a>,
    references_found: HashSet<String>,
    lib_parts: BTreeMap<(String, String), (usize, String)>,
    sheet_classes: Vec<(Vec<Kiid>, Vec<String>)>,
    symbols_by_reference: HashMap<String, Vec<(usize, SymbolRef<'a>)>>,
    syntax: Syntax,
    board: bool,
}

impl<'n, 'a> XmlExporter<'n, 'a> {
    pub fn new(n: &'n Netlist<'a>) -> XmlExporter<'n, 'a> {
        let mut symbols_by_reference: HashMap<String, Vec<(usize, SymbolRef<'a>)>> = HashMap::new();
        for sheet in n.hierarchy() {
            for s in n.sheet_symbols(sheet) {
                symbols_by_reference.entry(n.reference(s, sheet).to_ascii_lowercase()).or_default().push((sheet, s));
            }
        }
        let mut exporter =
            XmlExporter { n, references_found: HashSet::new(), lib_parts: BTreeMap::new(), sheet_classes: Vec::new(), symbols_by_reference, syntax: Syntax::Sexpr, board: false };
        exporter.sheet_classes = exporter.sheet_component_classes();
        exporter
    }

    fn same_reference(&self, reference: &str) -> Vec<(usize, SymbolRef<'a>)> {
        self.symbols_by_reference.get(&reference.to_ascii_lowercase()).cloned().unwrap_or_default()
    }

    fn graph(&self) -> &'n ConnectionGraph<'a> {
        &self.n.graph
    }

    pub fn make_root(&mut self, ctl: u32, syntax: Syntax) -> XNode {
        self.board = ctl & GNL_OPT_KICAD != 0;
        self.syntax = syntax;
        let mut root = XNode::new("export", "");
        root.attr("version", "E");
        if ctl & GNL_HEADER != 0 {
            root.add(self.make_design_header());
        }
        if ctl & GNL_SYMBOLS != 0 {
            root.add(self.make_symbols(ctl));
            if ctl & GNL_OPT_KICAD != 0 {
                root.add(self.make_groups());
                root.add(self.make_variants());
            }
        }
        let libraries = if ctl & GNL_PARTS != 0 {
            let (parts, libraries) = self.make_lib_parts();
            root.add(parts);
            libraries
        } else {
            BTreeSet::new()
        };
        if ctl & GNL_LIBRARIES != 0 {
            root.add(self.make_libraries(&libraries));
        }
        if ctl & GNL_NETS != 0 {
            root.add(self.make_list_of_nets(ctl));
        }
        root
    }

    fn find_next_symbol(&mut self, s: SymbolRef<'a>, sheet: usize) -> bool {
        let Some(lib) = self.n.find_next_symbol(&mut self.references_found, s, sheet) else { return false };
        let id = (lib.lib_id.lib_nickname.clone(), lib.lib_id.item_name.clone());
        self.lib_parts.entry(id).or_insert((s.0, s.2.sch_symbol_library_name()));
        true
    }

    fn lib_symbol(&self, (screen, _, symbol): SymbolRef<'a>) -> Option<&'a LibSymbol> {
        self.n.design.lib_symbol(screen, symbol)
    }

    fn shown(&self, (screen, _, symbol): SymbolRef<'a>, text: &str, sheet: usize) -> String {
        self.n.design.symbol_text(screen, symbol, text, sheet, 0)
    }

    fn kicad11(&self) -> bool {
        self.n.design.schematic.screens.iter().any(|loaded| loaded.screen.kicad11.is_some())
    }

    fn text_in_variant(&self, symbol: &'a Symbol, field: &'a Field, sheet: usize) -> &'a str {
        if self.board { &field.text.text } else { self.n.text_in_variant(symbol, field, sheet) }
    }

    fn field_in_variant(&self, symbol: &'a Symbol, id: FieldId, sheet: usize) -> &'a str {
        if self.board { super::base::field_text(symbol, id) } else { self.n.field_in_variant(symbol, id, sheet) }
    }

    fn add_symbol_fields(&self, node: &mut XNode, s: SymbolRef<'a>, sheet: usize) {
        let d = self.n.design;
        let (mut value, mut footprint, mut datasheet, mut description) = (String::new(), String::new(), String::new(), String::new());
        let mut fields: Vec<(String, String)> = Vec::new();
        let set_field = |fields: &mut Vec<(String, String)>, name: &str, text: String| match fields.iter_mut().find(|(n, _)| *n == name) {
            Some(entry) => entry.1 = text,
            None => fields.push((name.to_owned(), text)),
        };
        let user_fields = |symbol: &'a Symbol| symbol.fields.iter().filter(|f| !f.id.is_mandatory() && !f.private).collect::<Vec<&Field>>();
        if self.lib_symbol(s).is_some_and(|lib| lib.unit_count > 1) {
            let reference = self.n.reference(s, sheet);
            let mut min_unit = d.unit_selection(s.2, sheet);
            for (other_sheet, s2) in self.same_reference(&reference) {
                let unit = d.unit_selection(s2.2, sheet);
                let better = |current: &String| unit < min_unit || current.is_empty();
                let candidate = self.shown(s2, self.field_in_variant(s2.2, FieldId::Value, other_sheet), other_sheet);
                if !candidate.is_empty() && better(&value) {
                    value = candidate;
                }
                let candidate = self.shown(s2, self.field_in_variant(s2.2, FieldId::Footprint, other_sheet), other_sheet);
                if !candidate.is_empty() && better(&footprint) {
                    footprint = candidate;
                }
                let candidate = self.shown(s2, self.field_in_variant(s2.2, FieldId::Datasheet, other_sheet), other_sheet);
                if !candidate.is_empty() && better(&datasheet) {
                    datasheet = candidate;
                }
                let candidate = self.shown(s2, self.field_in_variant(s2.2, FieldId::Description, other_sheet), other_sheet);
                if !candidate.is_empty() && better(&description) {
                    description = candidate;
                }
                for field in user_fields(s2.2) {
                    let name = field.display_name();
                    let present = fields.iter().any(|(n, _)| *n == name);
                    if unit < min_unit || !present {
                        set_field(&mut fields, &name, self.shown(s2, self.text_in_variant(s2.2, field, other_sheet), sheet));
                    }
                }
                min_unit = min_unit.min(unit);
            }
        } else {
            let symbol = s.2;
            value = self.shown(s, self.field_in_variant(symbol, FieldId::Value, sheet), sheet);
            footprint = self.shown(s, self.field_in_variant(symbol, FieldId::Footprint, sheet), sheet);
            datasheet = self.shown(s, self.field_in_variant(symbol, FieldId::Datasheet, sheet), sheet);
            description = self.shown(s, self.field_in_variant(symbol, FieldId::Description, sheet), sheet);
            for field in user_fields(symbol) {
                set_field(&mut fields, &field.display_name(), self.shown(s, self.text_in_variant(symbol, field, sheet), sheet));
            }
        }
        set_field(&mut fields, FieldId::Footprint.canonical_name(), footprint.clone());
        set_field(&mut fields, FieldId::Datasheet.canonical_name(), datasheet.clone());
        set_field(&mut fields, FieldId::Description.canonical_name(), description.clone());
        node.add(XNode::new("value", &if value.is_empty() { "~".to_string() } else { unescape_string(&value) }));
        for (name, text) in [("footprint", &footprint), ("datasheet", &datasheet), ("description", &description)] {
            if !text.is_empty() {
                node.add(XNode::new(name, &unescape_string(text)));
            }
        }
        let xfields = node.add(XNode::new("fields", ""));
        for (name, text) in fields {
            xfields.add(XNode::new("field", &unescape_string(&text))).attr("name", &unescape_string(&name));
        }
    }

    fn make_symbols(&mut self, ctl: u32) -> XNode {
        let d = self.n.design;
        let mut components = XNode::new("components", "");
        self.references_found.clear();
        self.lib_parts.clear();
        let variant_names = self.n.variant_names();
        for sheet in self.n.hierarchy() {
            let mut ordered: Vec<(String, SymbolRef<'a>)> = Vec::new();
            let mut extra_units: Vec<(String, SymbolRef<'a>)> = Vec::new();
            for s in self.n.sheet_symbols(sheet) {
                let reference = self.n.reference(s, sheet);
                let found = ordered.binary_search_by(|(r, _)| str_num_cmp_ignore_case(r, &reference));
                match found {
                    Ok(at) => {
                        if ordered[at].1.2.uuid > s.2.uuid {
                            let previous = std::mem::replace(&mut ordered[at], (reference, s));
                            insert_multi(&mut extra_units, previous);
                        } else {
                            insert_multi(&mut extra_units, (reference, s));
                        }
                    }
                    Err(at) => ordered.insert(at, (reference, s)),
                }
            }
            for (reference, s) in ordered {
                if !self.find_next_symbol(s, sheet) {
                    continue;
                }
                let symbol = s.2;
                if ctl & GNL_OPT_BOM != 0 && (d.excluded_from_bom(sheet) || self.n.resolve_excluded_from_bom(s, sheet)) {
                    continue;
                }
                if ctl & GNL_OPT_KICAD != 0 && (d.excluded_from_board(sheet) || self.n.resolve_excluded_from_board(s, sheet)) {
                    continue;
                }
                let lib = self.lib_symbol(s);
                let mut entry = XNode::new("comp", "");
                let comp = &mut entry;
                comp.attr("ref", &d.symbol_ref(s.0, symbol, sheet, false));
                self.add_symbol_fields(comp, s, sheet);
                let (lib_name, part_name) = (symbol.lib_id.lib_nickname.clone(), symbol.lib_id.item_name.clone());
                let (lib_name, part_name) =
                    if symbol.lib_name.is_empty() { (lib_name, part_name) } else { (String::new(), symbol.sch_symbol_library_name()) };
                let libsource = comp.add(XNode::new("libsource", ""));
                libsource.attr("lib", &lib_name).attr("part", &part_name);
                let lib_description = lib.and_then(|l| l.field(FieldId::Description)).map_or(String::new(), |f| d.field_shown_text(&f.text.text, sheet));
                libsource.attr("description", &lib_description);
                for field in symbol.fields.iter().filter(|f| !f.id.is_mandatory() && !f.private) {
                    comp.add(XNode::new("property", ""))
                        .attr("name", field.canonical_name(FieldParent::Symbol))
                        .attr("value", &self.shown(s, self.text_in_variant(s.2, field, sheet), sheet));
                }
                for (name, value) in self.n.sheet_fields(sheet) {
                    comp.add(XNode::new("property", "")).attr("name", &name).attr("value", &d.field_shown_text(&value, sheet));
                }
                let flags = [
                    ("exclude_from_bom", self.n.resolve_excluded_from_bom(s, sheet) || d.excluded_from_bom(sheet)),
                    ("exclude_from_sim", self.kicad11() && (self.n.resolve_excluded_from_sim(s.0, symbol, sheet) || d.excluded_from_sim(sheet))),
                    ("exclude_from_board", self.n.resolve_excluded_from_board(s, sheet) || d.excluded_from_board(sheet)),
                    ("exclude_from_pos_files", symbol.excluded_from_pos_files),
                    ("dnp", self.n.resolve_dnp(s, sheet) || d.dnp(sheet)),
                ];
                for (name, set) in flags {
                    if set {
                        comp.add(XNode::new("property", "")).attr("name", name);
                    }
                }
                if !variant_names.is_empty() && (ctl & GNL_OPT_KICAD != 0 || !self.kicad11()) {
                    self.add_symbol_variants(comp, s, sheet, variant_names);
                }
                if let Some(lib) = lib {
                    if !lib.keywords.is_empty() {
                        comp.add(XNode::new("property", "")).attr("name", "ki_keywords").attr("value", &lib.keywords);
                    }
                    if !lib.fp_filters.is_empty() {
                        let filters: String = lib.fp_filters.iter().map(|f| format!(" {f}")).collect();
                        comp.add(XNode::new("property", "")).attr("name", "ki_fp_filters").attr("value", filters.trim_start());
                    }
                    if lib.duplicate_pin_numbers_are_jumpers {
                        comp.add(XNode::new("duplicate_pin_numbers_are_jumpers", "1"));
                    }
                    if !lib.jumper_pin_groups.is_empty() {
                        let groups = comp.add(XNode::new("jumper_pin_groups", ""));
                        for group in &lib.jumper_pin_groups {
                            let xgroup = groups.add(XNode::new("group", ""));
                            for pin in group {
                                xgroup.add(XNode::new("pin", pin));
                            }
                        }
                    }
                }
                comp.add(XNode::new("sheetpath", ""))
                    .attr("names", &d.path_human_readable(sheet, false, false))
                    .attr("tstamps", &d.path_as_string(sheet));
                let classes = self.component_class_names(s, sheet);
                if !classes.is_empty() {
                    let list = comp.add(XNode::new("component_classes", ""));
                    for class in classes {
                        list.add(XNode::new("class", &unescape_string(&class)));
                    }
                }
                let extra: Vec<SymbolRef<'a>> = extra_units
                    .iter()
                    .filter(|(r, _)| str_num_cmp_ignore_case(r, &reference).is_eq())
                    .map(|(_, s)| *s)
                    .collect();
                let tstamps = comp.add(XNode::new("tstamps", ""));
                for unit in &extra {
                    let mut uuid = unit.2.uuid.to_string();
                    if ctl & GNL_OPT_KICAD == 0 {
                        uuid.push(' ');
                    }
                    tstamps.text(&uuid);
                }
                tstamps.text(&symbol.uuid.to_string());
                let units = comp.add(XNode::new("units", ""));
                if let Some(lib) = lib {
                    let mut by_unit: BTreeMap<i32, SymbolRef<'a>> = BTreeMap::new();
                    for unit_symbol in std::iter::once(s).chain(extra.iter().copied()) {
                        let unit = d.unit_selection(unit_symbol.2, sheet);
                        if unit > 0 {
                            by_unit.entry(unit).or_insert(unit_symbol);
                        }
                    }
                    let defaults = unit_pin_info(lib);
                    for (index, default) in defaults.into_iter().enumerate() {
                        let info = by_unit
                            .get(&(index as i32 + 1))
                            .and_then(|&u| self.lib_symbol(u))
                            .and_then(|l| unit_pin_info(l).into_iter().nth(index))
                            .unwrap_or(default);
                        let xunit = units.add(XNode::new("unit", ""));
                        xunit.attr("name", &info.0);
                        let pins = xunit.add(XNode::new("pins", ""));
                        for number in info.1 {
                            pins.add(XNode::new("pin", "")).attr("num", &number);
                        }
                    }
                }
                components.add_formatted(entry, self.syntax);
            }
        }
        components
    }

    fn add_symbol_variants(&self, comp: &mut XNode, s: SymbolRef<'a>, sheet: usize, variant_names: &BTreeSet<String>) {
        let d = self.n.design;
        let symbol = s.2;
        let instance = symbol.instance(&d.sheets[sheet].path);
        let mut variants: Option<XNode> = None;
        for name in variant_names {
            let mut xvariant = XNode::new("variant", "");
            xvariant.attr("name", name);
            let mut has_data = false;
            let variant = instance.and_then(|i| i.variants.get(name));
            let flags = [
                (
                    "dnp",
                    symbol.dnp,
                    variant.map_or(symbol.dnp, |v| v.dnp) || self.n.rule_area_flag(s, sheet, |a| a.dnp) || self.n.sheet_flag(sheet, name, |v| v.dnp, |s| s.dnp),
                ),
                (
                    "exclude_from_bom",
                    symbol.excluded_from_bom,
                    variant.map_or(symbol.excluded_from_bom, |v| v.excluded_from_bom)
                        || self.n.rule_area_flag(s, sheet, |a| a.excluded_from_bom)
                        || self.n.sheet_flag(sheet, name, |v| v.excluded_from_bom, |s| s.excluded_from_bom),
                ),
                (
                    "exclude_from_sim",
                    symbol.excluded_from_sim,
                    variant.map_or(symbol.excluded_from_sim, |v| v.excluded_from_sim)
                        || self.n.rule_area_flag(s, sheet, |a| a.excluded_from_sim)
                        || self.n.sheet_flag(sheet, name, |v| v.excluded_from_sim, |s| s.excluded_from_sim),
                ),
                (
                    "exclude_from_pos_files",
                    symbol.excluded_from_pos_files,
                    variant.map_or(symbol.excluded_from_pos_files, |v| v.excluded_from_pos_files),
                ),
            ];
            for (flag, base, effective) in flags {
                if effective != base {
                    xvariant.add(XNode::new("property", "")).attr("name", flag).attr("value", if effective { "1" } else { "0" });
                    has_data = true;
                }
            }
            if let Some(replacement) = variant.and_then(|v| v.symbol_override.as_ref()) {
                xvariant.add(XNode::new("property", "")).attr("name", "symbol_override").attr("value", replacement);
                has_data = true;
            }
            if let Some(variant) = variant.filter(|v| !v.fields.is_empty() || !v.inherited.is_empty()) {
                let mut xfields: Option<XNode> = None;
                for (field_name, field_value) in variant_fields(variant, symbol) {
                    let base = symbol
                        .fields
                        .iter()
                        .find(|f| f.display_name() == *field_name)
                        .map_or(String::new(), |f| f.text.text.clone());
                    if *field_value == base {
                        continue;
                    }
                    let resolved = self.shown(s, field_value, sheet);
                    xfields
                        .get_or_insert_with(|| XNode::new("fields", ""))
                        .add(XNode::new("field", &unescape_string(&resolved)))
                        .attr("name", &unescape_string(field_name));
                    has_data = true;
                }
                if let Some(xfields) = xfields {
                    xvariant.add(xfields);
                }
            }
            if has_data {
                variants.get_or_insert_with(|| XNode::new("variants", "")).add(xvariant);
            }
        }
        if let Some(variants) = variants {
            comp.add(variants);
        }
    }

    fn symbol_component_classes(&self, s: SymbolRef<'a>, sheet: usize) -> Vec<String> {
        let mut names: Vec<String> = s
            .2
            .fields
            .iter()
            .filter(|f| f.canonical_name(FieldParent::Symbol) == "Component Class")
            .map(|f| self.shown(s, &f.text.text, sheet))
            .filter(|t| !t.is_empty())
            .collect();
        let (min, max) = self.symbol_box(s, sheet);
        for area in self.n.rule_areas[s.0].iter().filter(|area| area.collides_box(min, max)) {
            names.extend(area.directives.iter().flat_map(|label| self.label_component_classes(label, sheet)));
        }
        names
    }

    fn symbol_box(&self, s: SymbolRef<'a>, sheet: usize) -> (V2, V2) {
        self.n.symbol_box(s, sheet)
    }

    fn label_component_classes(&self, label: &Label, sheet: usize) -> Vec<String> {
        label
            .fields
            .iter()
            .filter(|f| f.canonical_name(FieldParent::Label) == "Component Class")
            .map(|f| self.n.design.field_shown_text(&f.text.text, sheet))
            .filter(|t| !t.is_empty())
            .collect()
    }

    fn sheet_component_classes(&self) -> Vec<(Vec<Kiid>, Vec<String>)> {
        let d = self.n.design;
        let mut classes = Vec::new();
        for sheet in self.n.hierarchy() {
            let screen = d.sheets[sheet].screen;
            for item in &d.screen(screen).items {
                let SchItem::Sheet(sheet_item) = item else { continue };
                let max = V2 { x: sheet_item.position.x + sheet_item.size.x, y: sheet_item.position.y + sheet_item.size.y };
                let names: Vec<String> = self.n.rule_areas[screen]
                    .iter()
                    .filter(|area| area.collides_box(sheet_item.position, max))
                    .flat_map(|area| area.directives.iter().flat_map(|label| self.label_component_classes(label, sheet)))
                    .collect();
                let mut path = d.sheets[sheet].path.0.clone();
                path.push(sheet_item.uuid);
                classes.push((path, names));
            }
        }
        classes
    }

    fn component_class_names(&self, s: SymbolRef<'a>, sheet: usize) -> Vec<String> {
        let d = self.n.design;
        let mut names: Vec<String> = self.symbol_component_classes(s, sheet);
        let mut symbol_sheets = vec![sheet];
        if self.lib_symbol(s).is_some_and(|lib| lib.unit_count > 1) {
            let reference = self.n.reference(s, sheet);
            let primary = d.unit_selection(s.2, sheet);
            for (other_sheet, s2) in self.same_reference(&reference) {
                if d.unit_selection(s2.2, other_sheet) == primary {
                    continue;
                }
                symbol_sheets.push(other_sheet);
                names.extend(self.symbol_component_classes(s2, other_sheet));
            }
        }
        for (path, classes) in &self.sheet_classes {
            if symbol_sheets.iter().any(|&symbol_sheet| d.sheets[symbol_sheet].path.0.starts_with(path)) {
                names.extend(classes.iter().cloned());
            }
        }
        names.sort_by(|a, b| wx_cmp(a, b));
        names.dedup();
        names
    }

    fn make_groups(&self) -> XNode {
        let d = self.n.design;
        let mut groups = XNode::new("groups", "");
        for sheet in self.n.hierarchy() {
            let screen_index = d.sheets[sheet].screen;
            let screen = d.screen(screen_index);
            let prefix = d.path_as_string(sheet);
            let visits = d.sheets.iter().filter(|s| s.screen == screen_index).count();
            for &index in &self.n.graph.item_orders[screen_index] {
                let SchItem::Group(group) = &screen.items[index] else { continue };
                let name =
                    if visits > 1 { format!("{} ({})", group.name, d.path_human_readable(sheet, false, false)) } else { group.name.clone() };
                let xgroup = groups.add(XNode::new("group", ""));
                xgroup
                    .attr("name", &name)
                    .attr("uuid", &format!("{prefix}{}", group.uuid))
                    .attr("lib_id", &group.design_block.as_ref().map_or(String::new(), |id| id.format()));
                let members = xgroup.add(XNode::new("members", ""));
                for uuid in &group.members {
                    let Some((index, member)) = screen.items.iter().enumerate().find(|(_, i)| i.uuid() == *uuid) else { continue };
                    match member {
                        SchItem::Symbol(_) | SchItem::Group(_) => {
                            members.add(XNode::new("member", "")).attr("uuid", &format!("{prefix}{uuid}"));
                        }
                        SchItem::Sheet(_) => {
                            let Some(child) = d.child_sheet(sheet, (screen_index, index)) else { continue };
                            let base = &d.sheets[child].path.0;
                            for descendant in self.n.hierarchy().filter(|&s| d.sheets[s].path.0.starts_with(base)) {
                                for (_, _, symbol) in self.n.sheet_symbols(descendant) {
                                    members
                                        .add(XNode::new("member", ""))
                                        .attr("uuid", &format!("{}{}", d.path_as_string(descendant), symbol.uuid));
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        groups
    }

    fn make_variants(&self) -> XNode {
        let mut variants = XNode::new("variants", "");
        for name in self.n.variant_names() {
            let xvariant = variants.add(XNode::new("variant", ""));
            xvariant.attr("name", name);
            let description = self.n.variant_description(name);
            if !description.is_empty() {
                xvariant.attr("description", description);
            }
        }
        variants
    }

    fn make_design_header(&self) -> XNode {
        let d = self.n.design;
        let mut design = XNode::new("design", "");
        design.add(XNode::new("source", &self.n.source_file()));
        design.add(XNode::new("date", &self.n.date));
        design.add(XNode::new("tool", EESCHEMA_TOOL));
        for (name, value) in &d.text_vars {
            design.add(XNode::new("textvar", value)).attr("name", name);
        }
        for (number, sheet) in self.n.hierarchy().enumerate() {
            let screen_index = d.sheets[sheet].screen;
            let screen = d.screen(screen_index);
            let xsheet = design.add(XNode::new("sheet", ""));
            xsheet
                .attr("number", &(number + 1).to_string())
                .attr("name", &d.path_human_readable(sheet, false, false))
                .attr("tstamps", &d.path_as_string(sheet));
            let tb = &screen.title_block;
            let expand = |text: &str| d.project_text(text);
            let block = xsheet.add(XNode::new("title_block", ""));
            block.add(XNode::new("title", &expand(&tb.title)));
            block.add(XNode::new("company", &expand(&tb.company)));
            block.add(XNode::new("rev", &expand(&tb.revision)));
            block.add(XNode::new("date", &expand(&tb.date)));
            block.add(XNode::new("source", &self.n.screen_file_name(screen_index)));
            for (i, comment) in tb.comments.iter().enumerate() {
                block.add(XNode::new("comment", "")).attr("number", &(i + 1).to_string()).attr("value", &expand(comment));
            }
        }
        design
    }

    fn make_libraries(&self, libraries: &BTreeSet<String>) -> XNode {
        let mut xlibs = XNode::new("libraries", "");
        for nickname in libraries {
            if let Some(uri) = self.n.library_uri(nickname) {
                let library = xlibs.add(XNode::new("library", ""));
                library.attr("logical", nickname);
                library.add(XNode::new("uri", &uri));
            }
        }
        xlibs
    }

    fn make_lib_parts(&self) -> (XNode, BTreeSet<String>) {
        let d = self.n.design;
        let mut parts = XNode::new("libparts", "");
        let mut libraries = BTreeSet::new();
        for ((nickname, _), (screen, key)) in &self.lib_parts {
            let lib = &d.screen(*screen).lib_symbols[key];
            if !nickname.is_empty() {
                libraries.insert(nickname.clone());
            }
            let mut part = XNode::new("libpart", "");
            part.attr("lib", nickname).attr("part", &lib.name);
            let text = |id: FieldId| lib.field(id).map_or(String::new(), |f| f.text.text.clone());
            let description = text(FieldId::Description);
            if !description.is_empty() {
                part.add(XNode::new("description", &description));
            }
            let datasheet = text(FieldId::Datasheet);
            if !datasheet.is_empty() {
                part.add(XNode::new("docs", &datasheet));
            }
            if !lib.fp_filters.is_empty() {
                let footprints = part.add(XNode::new("footprints", ""));
                for filter in lib.fp_filters.iter().filter(|f| !f.is_empty()) {
                    footprints.add(XNode::new("fp", filter));
                }
            }
            let xfields = part.add(XNode::new("fields", ""));
            for field in lib.ordered_fields() {
                xfields.add(XNode::new("field", &field.text.text)).attr("name", field.canonical_name(FieldParent::LibSymbol));
            }
            let mut pins: Vec<&Pin> = lib_pins(lib, 0);
            std_sort::sort_by(&mut pins, |a, b| str_num_cmp_ignore_case(&a.number, &b.number).is_lt());
            pins.dedup_by(|b, a| a.number == b.number);
            if pins.is_empty() {
                parts.add_formatted(part, self.syntax);
                continue;
            }
            let xpins = part.add(XNode::new("pins", ""));
            for pin in pins {
                let (numbers, valid) = expand_stacked_pin_notation(&pin.number);
                let numbers = if valid && !numbers.is_empty() { numbers } else { vec![pin.number.clone()] };
                for number in numbers {
                    xpins.add(XNode::new("pin", "")).attr("num", &number).attr("name", &pin.name).attr("type", pin_type_token(pin.kind));
                }
            }
            parts.add_formatted(part, self.syntax);
        }
        (parts, libraries)
    }

    fn make_list_of_nets(&self, ctl: u32) -> XNode {
        let graph = self.graph();
        let d = self.n.design;
        let mut xnets = XNode::new("nets", "");
        let mut pads = self.kicad11().then(|| super::pin_map::FootprintPads::new(&self.n.loaded.project_dir));
        struct Record {
            name: String,
            class: String,
            has_no_connect: bool,
            nodes: Vec<(usize, usize)>,
        }
        let mut nets: Vec<Record> = Vec::new();
        for ((key_name, _), subgraphs) in graph.net_map.iter() {
            if subgraphs.is_empty() {
                continue;
            }
            let name = if ctl & GNL_OPT_KICAD == 0 { unescape_string(key_name) } else { key_name.clone() };
            let mut record = Record { name, class: unescape_string(&self.n.net_class(key_name)), has_no_connect: false, nodes: Vec::new() };
            for &sg in subgraphs {
                let subgraph = &graph.subgraphs[sg];
                let sheet = subgraph.sheet;
                if subgraph.no_connect.is_some_and(|nc| graph.item(nc).ty == ItemType::NoConnect) {
                    record.has_no_connect = true;
                }
                for &item in &subgraph.items {
                    let g = graph.item(item);
                    if g.ty != ItemType::Pin {
                        continue;
                    }
                    let symbol = d.symbol(g.screen, g.index);
                    let symbol_ref = (g.screen, g.index, symbol);
                    if ctl & GNL_OPT_BOM != 0 && (d.excluded_from_bom(sheet) || self.n.resolve_excluded_from_bom(symbol_ref, sheet)) {
                        continue;
                    }
                    if ctl & GNL_OPT_KICAD != 0 && (d.excluded_from_board(sheet) || self.n.resolve_excluded_from_board(symbol_ref, sheet)) {
                        continue;
                    }
                    record.nodes.push((item, sheet));
                }
            }
            nets.push(record);
        }
        std_sort::sort_by(&mut nets, |a, b| str_num_cmp(&a.name, &b.name).is_lt());
        let pin_ref = |&(item, sheet): &(usize, usize)| {
            let g = graph.item(item);
            d.symbol_ref(g.screen, d.symbol(g.screen, g.index), sheet, false)
        };
        let number = |&(item, _): &(usize, usize)| graph.item(item).pin.as_ref().expect("a pin item has pin data").number.clone();
        for (i, record) in nets.iter_mut().enumerate() {
            std_sort::sort_by(&mut record.nodes, |a, b| {
                let (ra, rb) = (pin_ref(a), pin_ref(b));
                if ra == rb { wx_cmp(&number(a), &number(b)).is_lt() } else { wx_cmp(&ra, &rb).is_lt() }
            });
            record.nodes.dedup_by(|b, a| pin_ref(a) == pin_ref(b) && number(a) == number(b));
            let all_stacked = record.nodes.len() <= 1 || {
                let first = graph.item(record.nodes[0].0);
                record.nodes[1..].iter().all(|&(item, _)| {
                    let g = graph.item(item);
                    (g.screen, g.index) == (first.screen, first.index)
                        && g.start == first.start
                        && g.pin.as_ref().map(|p| &p.shown_name) == first.pin.as_ref().map(|p| &p.shown_name)
                })
            };
            let mut xnet: Option<XNode> = None;
            for node in &record.nodes {
                let reference = pin_ref(node);
                if reference.starts_with('#') {
                    continue;
                }
                let item = graph.item(node.0);
                let pin = item.pin.as_ref().expect("a pin item has pin data");
                let symbol = d.symbol(item.screen, item.index);
                let numbers = match &mut pads {
                    Some(pads) if !crate::backplane::compatible() => {
                        let field = self.field_in_variant(symbol, FieldId::Footprint, node.1);
                        let footprint = d.symbol_text(item.screen, symbol, field, node.1, 0);
                        let mapped = self.n.pin_maps.get(item.screen, &symbol.sch_symbol_library_name(), &footprint)
                            .and_then(|map| map.get(&pin.number));
                        pads.resolve(footprint, &pin.number, mapped)
                    }
                    _ => self.n.pad_numbers((item.screen, item.index, symbol), node.1, &pin.number, self.board),
                };
                if numbers.is_empty() {
                    continue;
                }
                let net = xnet.get_or_insert_with(|| {
                    let mut net = XNode::new("net", "");
                    net.attr("code", &(i + 1).to_string()).attr("name", &record.name).attr("class", &record.class);
                    net
                });
                let mut pin_type = pin_type_token(pin.electrical).to_string();
                if record.has_no_connect && (record.nodes.len() == 1 || all_stacked) {
                    pin_type.push_str("+no_connect");
                }
                for num in &numbers {
                    let xnode = net.add(XNode::new("node", ""));
                    xnode.attr("ref", &reference).attr("pin", num);
                    if !pin.shown_name.is_empty() || numbers.len() > 1 {
                        let full = if pin.shown_name.is_empty() { num.clone() } else { format!("{}_{num}", pin.shown_name) };
                        xnode.attr("pinfunction", &full);
                    }
                    xnode.attr("pintype", &pin_type);
                }
            }
            if let Some(net) = xnet {
                xnets.add_formatted(net, self.syntax);
            }
        }
        xnets
    }
}

fn variant_fields<'v>(variant: &'v Variant, symbol: &Symbol) -> Vec<(&'v String, &'v String)> {
    let inherited = |name: &str| variant.inherited.get_key_value(name).filter(|(name, _)| !variant.fields.contains_key(*name));
    let of_symbol: Vec<_> = symbol.fields.iter().filter_map(|field| inherited(&field.display_name())).collect();
    let others: Vec<_> = variant.inherited.iter().filter(|(name, _)| !variant.fields.contains_key(*name) && !of_symbol.iter().any(|(own, _)| own == name)).collect();
    variant.fields.iter().chain(of_symbol).chain(others).collect()
}

fn insert_multi<'a>(list: &mut Vec<(String, SymbolRef<'a>)>, entry: (String, SymbolRef<'a>)) {
    let at = list.partition_point(|(r, _)| str_num_cmp_ignore_case(r, &entry.0).is_le());
    list.insert(at, entry);
}

pub fn lib_pins(lib: &LibSymbol, unit: i32) -> Vec<&Pin> {
    lib.items
        .iter()
        .filter_map(|item| match item {
            LibItem::Pin(pin) if unit == 0 || pin.unit == 0 || pin.unit == unit => Some(pin),
            _ => None,
        })
        .collect()
}

pub fn unit_pin_info(lib: &LibSymbol) -> Vec<(String, Vec<String>)> {
    (1..=lib.unit_count.max(1))
        .map(|unit| {
            let name = lib.unit_display_names.get(&unit).cloned().unwrap_or_else(|| crate::sch::connectivity::design::letter_sub_reference(unit, 'A' as u32));
            let mut pins = lib_pins(lib, unit);
            std_sort::sort_by(&mut pins, |a, b| if a.position.x != b.position.x { a.position.x < b.position.x } else { a.position.y < b.position.y });
            let mut seen = HashSet::new();
            let mut numbers = Vec::new();
            for pin in pins {
                let (expanded, valid) = expand_stacked_pin_notation(&pin.number);
                if valid && !expanded.is_empty() {
                    numbers.extend(expanded.into_iter().filter(|n| seen.insert(n.clone())));
                } else if !pin.number.is_empty() && seen.insert(pin.number.clone()) {
                    numbers.push(pin.number.clone());
                }
            }
            (name, numbers)
        })
        .collect()
}
