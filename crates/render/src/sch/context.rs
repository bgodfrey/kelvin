// Port of KiCad 10.0.8 eeschema/schematic.cpp, eeschema/sch_sheet.cpp, eeschema/sch_label.cpp and
// eeschema/sch_symbol.cpp (ResolveTextVar, GetRef, GetUnitSelection, SubReference), eeschema/sch_field.cpp and
// eeschema/sch_text.cpp (GetShownText): the text a sheet shows on one sheet path.

use kelvin_engine::drawing_sheet::{Clock, PageInfo, ProjectVars};
use kelvin_engine::geom::V2;
use kelvin_engine::sch::format::mils_to_iu;
use kelvin_engine::font::strings::{expand_text_vars, unescape_string, ExpandFlags};
use kelvin_engine::project::drawing_sheet::DrawingSheet;
use kelvin_engine::sch::field::{Field, FieldId};
use kelvin_engine::sch::label::{Label, LabelKind, LabelShape};
use kelvin_engine::sch::erc::is_operating_point;
use kelvin_engine::sch::hierarchy::{Schematic, SheetPath};
use kelvin_engine::sch::screen::{SchItem, Screen};
use kelvin_engine::sch::sheet::Sheet;
use kelvin_engine::sch::symbol::Symbol;
use kelvin_engine::sch::plot::{directive_in_rule_area, Attribute};
use kelvin_engine::sch::variants::Attribute as VariantAttribute;
use kelvin_engine::sch::LibSymbol;

use super::inputs::LabelNet;

pub struct SheetContext<'a> {
    pub schematic: &'a Schematic,
    pub path: &'a SheetPath,
    pub screen: &'a Screen,
    pub sheet: Option<&'a Sheet>,
    pub sheet_names: Vec<String>,
    pub project: ProjectVars,
    pub clock: Clock,
    pub drawing_sheet: DrawingSheet,
}

const MAX_DEPTH: i32 = 10;

impl<'a> SheetContext<'a> {
    pub fn new(schematic: &'a Schematic, path_index: usize, text_vars: &[(String, String)]) -> SheetContext<'a> {
        let project = ProjectVars {
            name: schematic.project_name.clone(),
            text_vars: text_vars.iter().cloned().collect(),
            ..ProjectVars::default()
        };
        Self::build(schematic, path_index, project, Clock::now(), DrawingSheet::default_sheet())
    }

    pub(super) fn at_path(&self, path_index: usize) -> SheetContext<'a> {
        Self::build(self.schematic, path_index, self.project.clone(), self.clock.clone(), self.drawing_sheet.clone())
    }

    fn build(schematic: &'a Schematic, path_index: usize, project: ProjectVars, clock: Clock, drawing_sheet: DrawingSheet) -> SheetContext<'a> {
        let path = &schematic.hierarchy[path_index];
        let screen = &schematic.screens[path.screen].screen;
        let mut sheet = None;
        let mut sheet_names = Vec::new();
        if let Some(top) = schematic.top_levels.iter().find(|top| path.path.0.first() == Some(&top.uuid)) {
            let mut current = top.screen;
            for uuid in &path.path.0[1..] {
                let screen = &schematic.screens[current].screen;
                let Some((k, found)) = screen.sheets().enumerate().find(|(_, s)| s.uuid == *uuid) else { break };
                sheet_names.push(found.name().to_string());
                sheet = Some(found);
                current = schematic.sheet_screens[current][k];
            }
        }
        SheetContext { schematic, path, screen, sheet, sheet_names, project, clock, drawing_sheet }
    }

    pub fn page_info(&self) -> PageInfo {
        let page = &self.screen.page;
        PageInfo::new(page.page_type, page.portrait, (page.width_mils, page.height_mils))
    }

    pub fn page_size(&self) -> V2 {
        let page = self.page_info();
        V2::new(mils_to_iu(page.width_mils), mils_to_iu(page.height_mils))
    }

    pub fn page_number(&self) -> &str {
        &self.path.page_number
    }

    pub fn sheet_count(&self) -> usize {
        self.schematic.hierarchy.len()
    }

    pub fn path_human_readable(&self) -> String {
        let mut out = String::from("/");
        for name in &self.sheet_names {
            out.push_str(name);
            out.push('/');
        }
        out
    }

    pub fn file_name(&self) -> String {
        let file = &self.schematic.screens[self.path.screen].file;
        file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    fn resolve_schematic_var(&self, token: &mut String) -> bool {
        let value = match token.as_str() {
            "#" => Some(self.page_number().to_string()),
            "##" => Some(self.sheet_count().to_string()),
            "SHEETPATH" => Some(self.path_human_readable()),
            "SHEETNAME" => Some(self.sheet_names.last().cloned().unwrap_or_default()),
            "FILENAME" => {
                let first = self.schematic.top_levels.first().map(|top| &self.schematic.screens[top.screen].file);
                Some(first.and_then(|f| f.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
            }
            "PROJECTNAME" => Some(self.schematic.project_name.clone()),
            "VARIANTNAME" | "VARIANT" | "VARIANT_DESC" => Some(String::new()),
            _ => None,
        };
        if let Some(value) = value {
            *token = value;
            return true;
        }
        if self.screen.title_block.text_var_resolver(token, &self.project, &self.clock, ExpandFlags::default()) {
            return true;
        }
        self.project.text_var_resolver(token, &self.clock)
    }

    pub(super) fn resolve_sheet_var(&self, sheet: Option<&Sheet>, token: &mut String, depth: i32) -> bool {
        if token.contains(':') && self.resolve_cross_reference(token, depth) {
            return true;
        }
        if let Some(sheet) = sheet {
            for field in &sheet.fields {
                let name = if field.id.is_mandatory() { field.id.canonical_name().to_uppercase() } else { field.name.clone() };
                if *token == name {
                    *token = self.field_text(field, Owner::Sheet(sheet), false, depth + 1);
                    return true;
                }
            }
        }
        self.resolve_schematic_var(token)
    }

    fn resolve_label_var(&self, label: &Label, vars: LabelVars, token: &mut String, depth: i32) -> bool {
        if token.contains(':') && self.resolve_cross_reference(token, depth) {
            return true;
        }
        let net = vars.net;
        let value = match token.as_str() {
            "INTERSHEET_REFS" if label.kind == LabelKind::Global => Some(vars.intersheet_refs.unwrap_or("?").to_string()),
            t if is_operating_point(t) => Some(match net {
                None => "?".to_string(),
                Some(net) if matches!(net.name.to_lowercase().as_str(), "gnd" | "0") => String::new(),
                Some(_) => "--".to_string(),
            }),
            "CONNECTION_TYPE" if matches!(label.kind, LabelKind::Global | LabelKind::Hierarchical) => Some(electrical_type_label(label.shape)),
            "SHORT_NET_NAME" => Some(net.map(|n| n.short_name.clone()).unwrap_or_default()),
            "NET_NAME" => Some(net.map(|n| n.name.clone()).unwrap_or_default()),
            "NET_CLASS" => Some(net.map(|n| n.class.clone()).unwrap_or_default()),
            _ => None,
        };
        if let Some(value) = value {
            *token = value;
            return true;
        }
        if label.kind == LabelKind::Directive
            && let Some(attribute) = Attribute::of_token(token)
        {
            *token = attribute.shown(directive_in_rule_area(&self.screen.items, label, attribute));
            return true;
        }
        for field in &label.fields {
            if *token == field.name {
                *token = self.field_text(field, Owner::Label(label, vars), false, depth + 1);
                return true;
            }
        }
        self.resolve_sheet_var(self.sheet, token, depth)
    }

    pub(super) fn resolve_symbol_var(&self, symbol: &Symbol, lib: Option<&LibSymbol>, token: &mut String, depth: i32) -> bool {
        self.resolve_symbol_var_in_variant(symbol, lib, token, "", depth)
    }

    pub(super) fn resolve_symbol_var_in_variant(&self, symbol: &Symbol, lib: Option<&LibSymbol>, token: &mut String, variant_name: &str, depth: i32) -> bool {
        if token.contains(':') && self.resolve_cross_reference(token, depth) {
            return true;
        }
        for field in &symbol.fields {
            let name = if field.id.is_mandatory() { field.id.canonical_name() } else { field.name.clone() };
            let text_token: String = field.text.text.replace(' ', "");
            if text_token.eq_ignore_ascii_case(&format!("${{{name}}}")) {
                return true;
            }
            if token.eq_ignore_ascii_case(&name) {
                *token = if field.id == FieldId::Reference {
                    self.reference(symbol, lib, true)
                } else if let Some(value) = symbol.instance(&self.path.path).and_then(|instance| instance.variants.get(variant_name)).and_then(|variant| variant.fields.get(&name)).filter(|_| !variant_name.is_empty()) {
                    value.clone()
                } else {
                    self.field_text(field, Owner::Symbol(symbol, lib), false, depth + 1)
                };
                return true;
            }
        }
        let footprint = || symbol.fields.iter().find(|f| f.id == FieldId::Footprint).map(|f| f.text.text.clone()).unwrap_or_default();
        let value = match token.as_str() {
            "SIM.DEVICE" | "SIM.TYPE" | "SIM.PINS" | "SIM.PARAMS" | "SIM.LIBRARY" | "SIM.NAME" => Some(String::new()),
            "FOOTPRINT_LIBRARY" => Some(footprint().split(':').next().unwrap_or("").to_string()),
            "FOOTPRINT_NAME" => Some(footprint().split(':').nth(1).unwrap_or("").to_string()),
            "UNIT" => Some(sub_reference(self.unit_selection(symbol))),
            "SHORT_REFERENCE" => Some(self.reference(symbol, lib, false)),
            "SYMBOL_LIBRARY" => Some(symbol.lib_id.lib_nickname.clone()),
            "SYMBOL_NAME" => Some(symbol.lib_id.item_name.clone()),
            "DNP" => Some(if self.symbol_attribute(symbol, VariantAttribute::Dnp, variant_name) { "DNP".to_string() } else { String::new() }),
            "EXCLUDE_FROM_BOM" => Some(if self.symbol_attribute(symbol, VariantAttribute::ExcludedFromBom, variant_name) { "Excluded from BOM".to_string() } else { String::new() }),
            "EXCLUDE_FROM_BOARD" => Some(if self.symbol_attribute(symbol, VariantAttribute::ExcludedFromBoard, variant_name) { "Excluded from board".to_string() } else { String::new() }),
            "EXCLUDE_FROM_SIM" => Some(if self.symbol_attribute(symbol, VariantAttribute::ExcludedFromSim, variant_name) { "Excluded from simulation".to_string() } else { String::new() }),
            _ => None,
        };
        if let Some(value) = value {
            *token = value;
            return true;
        }
        self.resolve_sheet_var(self.sheet, token, depth)
    }

    fn symbol_attribute(&self, symbol: &Symbol, attribute: VariantAttribute, variant_name: &str) -> bool {
        symbol.get_attribute(attribute, Some(&self.path.path), variant_name)
    }

    pub fn expand(&self, text: &str, owner: Owner, depth: i32) -> String {
        if !text.contains("${") || depth > MAX_DEPTH {
            return text.to_string();
        }
        let resolver = |token: &mut String| -> bool {
            match owner {
                Owner::Page => self.resolve_sheet_var(self.sheet, token, depth),
                Owner::Symbol(symbol, lib) => self.resolve_symbol_var(symbol, lib, token, depth),
                Owner::Sheet(sheet) => self.resolve_sheet_var(Some(sheet), token, depth),
                Owner::Label(label, vars) => self.resolve_label_var(label, vars, token, depth),
            }
        };
        let expanded = expand_text_vars(text, Some(&resolver), ExpandFlags::default(), depth);
        expanded.replace("<<<ESC_DOLLAR:", "${").replace("<<<ESC_AT:", "@{")
    }

    pub fn unit_selection(&self, symbol: &Symbol) -> i32 {
        symbol.instance(&self.path.path).map_or(symbol.unit, |instance| instance.unit)
    }

    pub fn reference(&self, symbol: &Symbol, lib: Option<&LibSymbol>, include_unit: bool) -> String {
        let mut reference = match symbol.instance(&self.path.path) {
            Some(instance) if !instance.reference.is_empty() => instance.reference.clone(),
            _ => symbol.fields.iter().find(|f| f.id == FieldId::Reference).map(|f| f.text.text.clone()).unwrap_or_default(),
        };
        if reference.is_empty() {
            reference = format!("{}?", symbol.prefix);
        }
        if include_unit && lib.is_some_and(|l| l.unit_count > 1) {
            reference.push_str(&sub_reference(self.unit_selection(symbol)));
        }
        reference
    }

    pub fn field_text(&self, field: &Field, owner: Owner, allow_extra_text: bool, depth: i32) -> String {
        self.shown_field_text(field, owner, allow_extra_text, depth, true)
    }

    pub fn library_field_text(&self, field: &Field, owner: Owner, allow_extra_text: bool, depth: i32) -> String {
        self.shown_field_text(field, owner, allow_extra_text, depth, false)
    }

    fn shown_field_text(&self, field: &Field, owner: Owner, allow_extra_text: bool, depth: i32, symbol_parent: bool) -> String {
        let mut text = unescape_string(&field.text.text);
        if let (true, Owner::Symbol(symbol, lib), FieldId::Reference) = (symbol_parent, owner, field.id) {
            text = self.reference(symbol, lib, true);
        }
        if field.show_name && allow_extra_text {
            text = format!("{}: {}", field.display_name(), text);
        }
        if text.contains("${") {
            text = self.expand(&text, owner, depth);
        }
        if field.id == FieldId::SheetFilename && allow_extra_text && !field.show_name {
            text = format!("File: {text}");
        }
        text.replace("<<<ESC_DOLLAR:", "${").replace("<<<ESC_AT:", "@{")
    }

    pub fn text_shown(&self, text: &str, owner: Owner) -> String {
        let shown = unescape_string(text);
        if shown.contains("${") { self.expand(&shown, owner, 0) } else { shown }
    }

    pub fn items(&self) -> &'a [SchItem] {
        &self.screen.items
    }
}

pub fn sub_reference(unit: i32) -> String {
    letter_sub_reference(unit, 'A')
}

pub fn letter_sub_reference(unit: i32, first_id: char) -> String {
    let mut suffix = String::new();
    let base = 26;
    let mut unit = unit - 1;
    loop {
        let digit = (unit % base) as u8;
        suffix.insert(0, (first_id as u8 + digit) as char);
        unit = unit / base - 1;
        if unit < 0 {
            break;
        }
    }
    suffix
}

#[derive(Clone, Copy)]
pub enum Owner<'s> {
    Page,
    Symbol(&'s Symbol, Option<&'s LibSymbol>),
    Sheet(&'s Sheet),
    Label(&'s Label, LabelVars<'s>),
}

#[derive(Clone, Copy, Default)]
pub struct LabelVars<'s> {
    pub net: Option<&'s LabelNet>,
    pub intersheet_refs: Option<&'s str>,
}

fn electrical_type_label(shape: LabelShape) -> String {
    match shape {
        LabelShape::Input => "Input",
        LabelShape::Output => "Output",
        LabelShape::Bidi => "Bidirectional",
        LabelShape::TriState => "Tri-State",
        LabelShape::Unspecified => "Passive",
        _ => "???",
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::symbol_schematic;

    #[test]
    fn a_library_symbols_reference_shows_without_the_unit_letter_that_a_placed_symbol_gets() {
        let mut lib = LibSymbol::new("X");
        lib.set_unit_count(2, false);
        for field in lib.fields.iter_mut().filter(|f| f.id == FieldId::Reference) {
            field.text.text = "U".to_owned();
        }
        let schematic = symbol_schematic(&lib, 1, 1);
        let context = SheetContext::new(&schematic, 0, &[]);
        let SchItem::Symbol(symbol) = &context.items()[0] else { panic!("the scene holds one symbol") };
        let field = symbol.fields.iter().find(|f| f.id == FieldId::Reference).expect("the reference field");
        let owner = Owner::Symbol(symbol, Some(&lib));
        assert_eq!(context.library_field_text(field, owner, true, 0), "U");
        assert_eq!(context.field_text(field, owner, true, 0), "UA");
    }

    #[test]
    fn a_directive_label_inside_a_rule_area_shows_the_attributes_of_the_area() {
        let directory = crate::model3d::synth::tests::scratch("a_directive_label_inside_a_rule_area");
        let file = directory.join("area.kicad_sch");
        std::fs::write(&file, include_str!("rule_area_tokens.kicad_sch")).unwrap();
        let loaded = kelvin_engine::sch::eeschema_helpers::load_schematic(&file).unwrap();
        let context = SheetContext::new(&loaded.schematic, 0, &[]);
        let label = context.items().iter().find_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Directive => Some(label),
            _ => None,
        });
        let label = label.expect("the sheet holds a directive label");
        let shown = |name: &str| {
            let field = label.fields.iter().find(|f| f.name == name).expect("the field exists");
            context.field_text(field, Owner::Label(label, LabelVars::default()), false, 0)
        };
        assert_eq!(shown("Netclass"), "DNP");
        assert_eq!(shown("Component Class"), "Excluded from BOM|");
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn a_cross_reference_shows_the_field_of_the_symbol_that_a_reference_or_an_id_names() {
        let directory = crate::model3d::synth::tests::scratch("a_cross_reference_shows_the_field");
        let file = directory.join("cross_reference.kicad_sch");
        std::fs::write(&file, include_str!("../../../../xtask/fixtures/sch-scene/cross_reference/cross_reference.kicad_sch")).unwrap();
        let loaded = kelvin_engine::sch::eeschema_helpers::load_schematic(&file).unwrap();
        let context = SheetContext::new(&loaded.schematic, 0, &[]);
        let text = context.items().iter().find_map(|item| match item {
            SchItem::Text(text) => Some(text),
            _ => None,
        });
        let text = text.expect("the sheet holds a text item");
        assert_eq!(
            context.text_shown(&text.text.text, Owner::Page),
            "X:10K|R1|24Cxx|<Unresolved: NOPE>|Resistor_THT:R_Axial_DIN0207|<Unresolved: R1:NOFIELD>|24Cxx|<Unknown reference: aaaaaaaa-0000-4000-8000-000000000003>"
        );
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn a_cross_reference_with_a_variant_name_shows_the_value_and_the_attribute_of_that_variant() {
        let directory = crate::model3d::synth::tests::scratch("a_cross_reference_with_a_variant");
        let file = directory.join("variant_reference.kicad_sch");
        std::fs::write(&file, include_str!("../../../../xtask/fixtures/sch-scene/variant_reference/variant_reference.kicad_sch")).unwrap();
        let loaded = kelvin_engine::sch::eeschema_helpers::load_schematic(&file).unwrap();
        let context = SheetContext::new(&loaded.schematic, 0, &[]);
        let text = context.items().iter().find_map(|item| match item {
            SchItem::Text(text) => Some(text),
            _ => None,
        });
        let text = text.expect("the sheet holds a text item");
        assert_eq!(context.text_shown(&text.text.text, Owner::Page), "V:47K|1M|10K|10K|DNP|||24Cxx|47K");
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
