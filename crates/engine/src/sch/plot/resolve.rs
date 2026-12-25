// Port of KiCad 10.0.8 eeschema/sch_symbol.cpp (ResolveTextVar, GetRef, SubReference, GetUnitSelection, GetDNP),
// eeschema/sch_sheet.cpp (ResolveTextVar), eeschema/schematic.cpp (ResolveTextVar, GetOperatingPoint),
// eeschema/sch_label.cpp (ResolveTextVar, getElectricalTypeLabel), eeschema/sch_field.cpp (GetShownText),
// eeschema/sch_item.cpp (ResolveText), eeschema/sch_sheet_path.cpp (PathHumanReadable) and common/title_block.cpp
// (TextVarResolver).

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::drawing_sheet::TitleBlock;
use crate::drawing_sheet::environment_text_var;
use crate::geom::V2;
use crate::font::strings::{ExpandFlags, expand_text_vars, resolve_text_vars, restore_escaped_markers, unescape_string};
use crate::sch::common::KiidPath;
use crate::sch::connectivity::design::unit_sub_reference;
use crate::sch::field::{Field, FieldId, SHEET_MANDATORY_FIELDS};
use crate::sch::label::{Label, LabelKind, LabelShape};
use crate::sch::lib_symbol::LibSymbol;
use crate::sch::netlist::spice::{convert_to_spice_markup, model_pin_numbers};
use crate::sch::operating_point::{SimProject, operating_point_pin, shown_operating_point};
use crate::sch::screen::SchItem;
use crate::sch::sheet::Sheet;
use crate::sch::symbol::Symbol;
use crate::sim::lib_mgr::SymbolModelInput;
use crate::sim::model::SimField;

use super::PlotContext;
use super::xref::Attribute;

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectInfo {
    pub name: String,
    pub text_vars: BTreeMap<String, String>,
    pub root_file: PathBuf,
    pub subpart_id_separator: u32,
    pub subpart_first_id: u32,
    pub top_level_names: Vec<String>,
    pub erc_markers: Vec<(usize, V2, String)>,
}

impl Default for ProjectInfo {
    fn default() -> ProjectInfo {
        ProjectInfo {
            name: String::new(),
            text_vars: BTreeMap::new(),
            root_file: PathBuf::new(),
            subpart_id_separator: 0,
            subpart_first_id: 'A' as u32,
            top_level_names: Vec::new(),
            erc_markers: Vec::new(),
        }
    }
}

#[derive(Clone, Copy)]
pub enum FieldOwner<'a> {
    Symbol(&'a Symbol),
    LibSymbol(&'a LibSymbol),
    Sheet(&'a Sheet),
    Label(&'a Label),
}

const RESOLVE_TEXT_RECURSION_DEPTH: i32 = 6;

use crate::ctext::has_text_vars;

fn operating_point(net_name: &str) -> String {
    let spice_net_name = convert_to_spice_markup(&net_name.to_lowercase());
    if spice_net_name == "gnd" || spice_net_name == "0" { String::new() } else { "--".to_string() }
}

fn electrical_type_label(shape: LabelShape) -> &'static str {
    match shape {
        LabelShape::Input => "Input",
        LabelShape::Output => "Output",
        LabelShape::Bidi => "Bidirectional",
        LabelShape::TriState => "Tri-State",
        LabelShape::Unspecified => "Passive",
        LabelShape::Dot | LabelShape::Round | LabelShape::Diamond | LabelShape::Rectangle => "???",
    }
}

fn title_block_var(title_block: &TitleBlock, token: &mut String, project: &ProjectInfo) -> bool {
    let original = token.clone();
    let value = match token.as_str() {
        "ISSUE_DATE" => title_block.date.clone(),
        "CURRENT_DATE" | "CURRENT_TIME_HH_MM_SS" | "CURRENT_TIME_LOCALE" => return environment_text_var(token, &project.root_file),
        "REVISION" => title_block.revision.clone(),
        "TITLE" => title_block.title.clone(),
        "COMPANY" => title_block.company.clone(),
        t if t.len() == 8 && t.starts_with("COMMENT") && ('1'..='9').contains(&t.as_bytes()[7].into()) => {
            title_block.comments[(t.as_bytes()[7] - b'1') as usize].clone()
        }
        _ => return false,
    };
    let resolver = |token: &mut String| project_var(project, token);
    *token = expand_text_vars(&value, Some(&resolver), ExpandFlags::default(), 0);
    *token != format!("${{{original}}}")
}

pub(super) fn project_var(project: &ProjectInfo, token: &mut String) -> bool {
    if token == "PROJECTNAME" {
        *token = project.name.clone();
        return true;
    }
    if environment_text_var(token, &project.root_file.with_extension("kicad_pro")) {
        return true;
    }
    if let Some(value) = project.text_vars.get(token.as_str()) {
        *token = value.clone();
        return true;
    }
    false
}

impl PlotContext<'_> {
    pub(super) fn prefix_entry(&self, len: usize) -> Option<&crate::sch::hierarchy::SheetPath> {
        let path = &self.sheet().path.0[..len];
        self.schematic.hierarchy.iter().find(|entry| entry.path.0 == path)
    }

    pub(super) fn child_sheet_index(&self, uuid: crate::kiid::Kiid) -> Option<usize> {
        let path = &self.sheet().path.0;
        self.schematic
            .hierarchy
            .iter()
            .position(|entry| entry.path.0.len() == path.len() + 1 && entry.path.0.starts_with(path) && entry.path.0[path.len()] == uuid)
    }

    pub(super) fn child_page_number(&self, uuid: crate::kiid::Kiid) -> String {
        self.child_sheet_index(uuid).map(|index| self.schematic.hierarchy[index].page_number.clone()).unwrap_or_default()
    }

    pub(super) fn prefix_sheet(&self, len: usize) -> Option<&Sheet> {
        if len < 2 {
            return None;
        }
        let parent = self.prefix_entry(len - 1)?;
        let uuid = self.sheet().path.0[len - 1];
        self.schematic.screens[parent.screen].screen.sheets().find(|sheet| sheet.uuid == uuid)
    }

    pub fn path_human_readable(&self) -> String {
        let first = if self.schematic.top_levels.len() > 1 { 1 } else { 2 };
        let mut s = String::from("/");
        for len in first..=self.sheet().path.0.len() {
            s.push_str(&unescape_string(&self.sheet_name(len)));
            s.push('/');
        }
        s
    }

    fn sheet_var(&self, len: usize, token: &mut String, depth: i32) -> bool {
        if token.contains(':') && self.resolve_cross_reference(token, depth + 1) {
            return true;
        }
        if let Some(sheet) = self.prefix_sheet(len) {
            for field in &sheet.fields {
                let name = if field.id.is_mandatory() { field.id.canonical_name().to_uppercase() } else { field.name.clone() };
                if *token == name {
                    *token = self.field_shown_text(field, FieldOwner::Sheet(sheet), false, depth + 1);
                    return true;
                }
            }
        }
        if let Some(entry) = self.prefix_entry(len)
            && title_block_var(&self.schematic.screens[entry.screen].screen.title_block, token, self.project)
        {
            return true;
        }
        match token.as_str() {
            "#" => {
                *token = self.prefix_entry(len).map(|entry| entry.page_number.clone()).unwrap_or_default();
                return true;
            }
            "##" => {
                *token = self.schematic.hierarchy.len().to_string();
                return true;
            }
            "SHEETPATH" => {
                *token = self.path_human_readable();
                return true;
            }
            _ => {}
        }
        if let Some(attribute) = Attribute::of_token(token) {
            *token = attribute.shown(self.sheet_attribute(attribute, len));
            return true;
        }
        if len >= 2 { self.sheet_var(len - 1, token, depth + 1) } else { self.schematic_var(token) }
    }

    fn schematic_var(&self, token: &mut String) -> bool {
        let value = match token.as_str() {
            "#" => self.sheet().page_number.clone(),
            "##" => self.schematic.hierarchy.len().to_string(),
            "SHEETPATH" => self.path_human_readable(),
            "SHEETNAME" => self.sheet_name(self.sheet().path.0.len()),
            "FILENAME" => self.project.root_file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            "FILEPATH" => self.project.root_file.to_string_lossy().into_owned(),
            "PROJECTNAME" => self.project.name.clone(),
            "VARIANTNAME" | "VARIANT" => self.variant().to_string(),
            "VARIANT_DESC" => self.schematic.variants.get_variant_description(self.variant()).to_string(),
            _ => {
                if title_block_var(&self.screen().title_block, token, self.project) {
                    return true;
                }
                return project_var(self.project, token);
            }
        };
        *token = value;
        true
    }

    pub fn sheet_name(&self, len: usize) -> String {
        if let Some(sheet) = self.prefix_sheet(len) {
            return sheet.name().to_string();
        }
        let top = self.sheet().path.0.first().and_then(|uuid| self.schematic.top_levels.iter().position(|top| top.uuid == *uuid));
        top.and_then(|index| self.project.top_level_names.get(index)).cloned().unwrap_or_default()
    }

    pub fn schematic_text_var(&self, token: &str) -> Option<String> {
        let mut token = token.to_string();
        self.schematic_var(&mut token).then_some(token)
    }

    pub fn expand_project_text(&self, text: &str) -> String {
        let resolver = |token: &mut String| project_var(self.project, token);
        expand_text_vars(text, Some(&resolver), ExpandFlags::default(), 0)
    }

    pub fn resolve_sheet_token(&self, token: &mut String, depth: i32) -> bool {
        self.sheet_var(self.sheet().path.0.len(), token, depth)
    }

    pub fn lib_symbol(&self, symbol: &Symbol) -> Option<&LibSymbol> {
        self.screen().lib_symbols.get(&symbol.sch_symbol_library_name())
    }

    fn instance_path(&self) -> &KiidPath {
        &self.sheet().path
    }

    pub fn symbol_unit(&self, symbol: &Symbol) -> i32 {
        symbol.instance(self.instance_path()).map(|instance| instance.unit).unwrap_or(symbol.unit)
    }

    pub fn sub_reference(&self, symbol: &Symbol, unit: i32, add_separator: bool) -> String {
        let separator = if add_separator { self.project.subpart_id_separator } else { 0 };
        unit_sub_reference(self.lib_symbol(symbol).map(|lib| &lib.unit_display_names), unit, separator, self.project.subpart_first_id)
    }

    pub fn symbol_ref(&self, symbol: &Symbol, include_unit: bool) -> String {
        let (mut reference, mut sub) = (String::new(), String::new());
        if let Some(instance) = symbol.instance(self.instance_path()) {
            reference = instance.reference.clone();
            sub = self.sub_reference(symbol, instance.unit, true);
        }
        let field_text = &symbol.fields.iter().find(|f| f.id == FieldId::Reference).map(|f| f.text.text.clone()).unwrap_or_default();
        if reference.is_empty() && !field_text.is_empty() {
            reference = field_text.clone();
        }
        if reference.is_empty() {
            reference = format!("{}?", symbol.prefix);
        }
        if include_unit && self.lib_symbol(symbol).is_some_and(|lib| lib.unit_count > 1) {
            reference.push_str(&sub);
        }
        reference
    }

    fn symbol_variant<'s>(&self, symbol: &'s Symbol) -> Option<&'s crate::sch::symbol::Variant> {
        if self.variant().is_empty() {
            return None;
        }
        symbol.instance(self.instance_path()).and_then(|instance| instance.variants.get(self.variant()))
    }

    pub fn symbol_dnp(&self, symbol: &Symbol) -> bool {
        self.symbol_variant(symbol).map(|variant| variant.dnp).unwrap_or(symbol.dnp)
    }

    fn symbol_operating_point(&self, symbol: &Symbol, pin: &str, depth: i32) -> String {
        let dir = self.project.root_file.parent().filter(|dir| !dir.as_os_str().is_empty());
        let project = SimProject { dir, text_vars: &self.project.text_vars };
        let resolve = |text: &str, depth: i32| {
            let resolver = |token: &mut String| self.resolve_symbol_token(symbol, token, depth + 1);
            self.resolve_text(&unescape_string(text), &resolver, depth)
        };
        shown_operating_point(symbol, pin, || self.symbol_model_input(symbol, depth + 1), Some(&resolve), depth, &project)
    }

    fn symbol_model_input<'s>(&self, symbol: &'s Symbol, depth: i32) -> SymbolModelInput<'s> {
        let fields = symbol
            .ordered_fields()
            .into_iter()
            .filter_map(|field| {
                let name = field.display_name();
                if field.id == FieldId::Reference {
                    Some(SimField::new(&name, &self.symbol_ref(symbol, false)))
                } else if field.id == FieldId::Value || name.starts_with("Sim.") {
                    Some(SimField::new(&name, &self.field_shown_text(field, FieldOwner::Symbol(symbol), false, depth)))
                } else {
                    None
                }
            })
            .collect();
        let (unit_pin_numbers, lib_pin_numbers) = self
            .lib_symbol(symbol)
            .map_or((Vec::new(), Vec::new()), |lib| model_pin_numbers(symbol, lib, self.symbol_unit(symbol)));
        SymbolModelInput { fields, prefix: &symbol.prefix, unit_pin_numbers, lib_pin_numbers }
    }

    pub fn resolve_symbol_token(&self, symbol: &Symbol, token: &mut String, depth: i32) -> bool {
        self.resolve_symbol_token_in_variant(symbol, token, "", depth)
    }

    pub(super) fn resolve_symbol_token_in_variant(&self, symbol: &Symbol, token: &mut String, variant_name: &str, depth: i32) -> bool {
        if let Some(pin) = operating_point_pin(token) {
            *token = self.symbol_operating_point(symbol, pin, depth);
            return true;
        }
        if token.contains(':') && self.resolve_cross_reference(token, depth + 1) {
            return true;
        }
        let field_variant = if variant_name.is_empty() {
            self.symbol_variant(symbol)
        } else {
            symbol.instance(self.instance_path()).and_then(|instance| instance.variants.get(variant_name))
        };
        for field in &symbol.fields {
            let name = if field.id.is_mandatory() { field.id.canonical_name() } else { field.name.clone() };
            let text_token: String = field.text.text.chars().filter(|c| *c != ' ').collect();
            if text_token.eq_ignore_ascii_case(&format!("${{{name}}}")) {
                return true;
            }
            if token.eq_ignore_ascii_case(&name) {
                *token = if field.id == FieldId::Reference {
                    self.symbol_ref(symbol, true)
                } else if let Some(value) = field_variant.and_then(|variant| variant.fields.get(&name)) {
                    value.clone()
                } else {
                    self.field_shown_text(field, FieldOwner::Symbol(symbol), false, depth + 1)
                };
                return true;
            }
        }
        if matches!(token.as_str(), "SIM.DEVICE" | "SIM.TYPE" | "SIM.PINS" | "SIM.PARAMS" | "SIM.LIBRARY" | "SIM.NAME") {
            token.clear();
            return true;
        }
        if self.settings.template_field_names.iter().any(|name| token == name || *token == name.to_uppercase()) {
            token.clear();
            return true;
        }
        let footprint = || {
            symbol.fields.iter().find(|f| f.id == FieldId::Footprint).map(|f| unescape_string(&f.text.text)).unwrap_or_default()
        };
        let value = match token.as_str() {
            "FOOTPRINT_LIBRARY" => footprint().split(':').next().unwrap_or("").to_string(),
            "FOOTPRINT_NAME" => {
                let footprint = footprint();
                let parts: Vec<&str> = footprint.split(':').collect();
                if parts.len() > 1 { parts[1].to_string() } else { String::new() }
            }
            "UNIT" => self.sub_reference(symbol, self.symbol_unit(symbol), true),
            "SHORT_REFERENCE" => self.symbol_ref(symbol, false),
            "SYMBOL_LIBRARY" => symbol.lib_id.lib_nickname.clone(),
            "SYMBOL_NAME" => symbol.lib_id.item_name.clone(),
            "SYMBOL_DESCRIPTION" => self
                .lib_symbol(symbol)
                .and_then(|lib| lib.field(FieldId::Description))
                .map(|f| unescape_string(&f.text.text))
                .unwrap_or_default(),
            "SYMBOL_KEYWORDS" => self.lib_symbol(symbol).map(|lib| lib.keywords.clone()).unwrap_or_default(),
            other => {
                if let Some(attribute) = Attribute::of_token(other) {
                    let variant = if variant_name.is_empty() { self.variant() } else { variant_name };
                    attribute.shown(self.symbol_attribute(symbol, attribute, variant))
                } else if let Some(value) = self.pin_function(symbol, other) {
                    value
                } else {
                    return self.resolve_sheet_token(token, depth + 1);
                }
            }
        };
        *token = value;
        true
    }

    pub fn resolve_label_token(&self, label: &Label, token: &mut String, depth: i32) -> bool {
        if label.kind == LabelKind::Global && token == "INTERSHEET_REFS" {
            *token = self.intersheet_refs(label, depth);
            return true;
        }
        let connection = self.net(label.uuid).filter(|info| info.net.is_some());
        if crate::sch::erc::is_operating_point(token) {
            *token = connection.and_then(|info| info.net.as_deref()).map_or_else(|| "?".to_string(), operating_point);
            return true;
        }
        if token.contains(':') && self.resolve_cross_reference(token, depth + 1) {
            return true;
        }
        if matches!(label.kind, LabelKind::Global | LabelKind::Hierarchical) && token == "CONNECTION_TYPE" {
            *token = electrical_type_label(label.shape).to_string();
            return true;
        }
        let net_value = match token.as_str() {
            "SHORT_NET_NAME" => Some(connection.map(|info| info.local_name.clone())),
            "NET_NAME" => Some(connection.and_then(|info| info.net.clone())),
            "NET_CLASS" => Some(connection.map(|info| info.net_class_name.clone())),
            _ => None,
        };
        if let Some(value) = net_value {
            *token = value.unwrap_or_default();
            return true;
        }
        if label.kind == LabelKind::Directive
            && let Some(attribute) = Attribute::of_token(token)
        {
            *token = attribute.shown(self.directive_attribute(label, attribute));
            return true;
        }
        for field in &label.fields {
            if *token == field.name {
                *token = self.field_shown_text(field, FieldOwner::Label(label), false, depth + 1);
                return true;
            }
        }
        self.resolve_sheet_token(token, depth + 1)
    }

    fn intersheet_refs(&self, label: &Label, depth: i32) -> String {
        let settings = self.settings;
        let pages = if !has_text_vars(&label.text.text) || depth < RESOLVE_TEXT_RECURSION_DEPTH {
            self.page_refs.get(&super::label::label_shown_text_at(label, self, depth))
        } else {
            None
        };
        let refs = match pages {
            None => "?".to_string(),
            Some(pages) => {
                let current = self.current_virtual_page();
                let own_page = settings.intersheet_refs_list_own_page;
                let numbers: Vec<String> =
                    pages.iter().filter(|&&page| own_page || page != current).map(|&page| self.sheet_page(page)).collect();
                if settings.intersheet_refs_format_short && numbers.len() > 2 {
                    format!("{}..{}", numbers[0], numbers[numbers.len() - 1])
                } else {
                    numbers.join(",")
                }
            }
        };
        format!("{}{refs}{}", settings.intersheet_refs_prefix, settings.intersheet_refs_suffix)
    }

    pub fn intersheet_ref_pages(&self, label: &Label) -> Vec<String> {
        let Some(pages) = self.page_refs.get(&super::label::label_shown_text(label, self)) else { return Vec::new() };
        let current = self.sheet().virtual_page_number;
        let own_page = self.settings.intersheet_refs_list_own_page;
        pages.iter().filter(|&&page| own_page || page != current).map(|&page| self.sheet_page(page)).collect()
    }

    fn sheet_page(&self, virtual_page: usize) -> String {
        let sheet = self.schematic.hierarchy.iter().find(|sheet| sheet.virtual_page_number == virtual_page);
        sheet.map(|sheet| sheet.page_number.clone()).unwrap_or_default()
    }

    pub fn resolve_lib_symbol_token(&self, symbol: &LibSymbol, token: &mut String, depth: i32) -> bool {
        for field in &symbol.fields {
            if token.eq_ignore_ascii_case(&field.display_name()) {
                *token = self.field_shown_text(field, FieldOwner::LibSymbol(symbol), false, depth + 1);
                return true;
            }
        }
        false
    }

    pub fn resolve_text(&self, text: &str, resolver: &dyn Fn(&mut String) -> bool, depth: i32) -> String {
        let mut depth = depth;
        resolve_text_vars(text, Some(resolver), &mut depth)
    }

    fn field_unescaped_text(&self, field: &Field, owner: FieldOwner) -> String {
        let text = unescape_string(&field.text.text);
        if let FieldOwner::Symbol(symbol) = owner {
            if field.id == FieldId::Reference {
                return self.symbol_ref(symbol, true);
            }
            if let Some(value) = self.symbol_variant(symbol).and_then(|variant| variant.fields.get(&field.display_name())) {
                return value.clone();
            }
        }
        text
    }

    pub fn field_shown_text(&self, field: &Field, owner: FieldOwner, allow_extra_text: bool, depth: i32) -> String {
        let mut text = self.field_unescaped_text(field, owner);
        if field.show_name && allow_extra_text {
            text = format!("{}: {text}", field.display_name());
        }
        if has_text_vars(&text) {
            let resolver = |token: &mut String| -> bool {
                match owner {
                    FieldOwner::Symbol(symbol) => self.resolve_symbol_token(symbol, token, depth + 1),
                    FieldOwner::LibSymbol(symbol) => self.resolve_lib_symbol_token(symbol, token, depth + 1),
                    FieldOwner::Sheet(_) => self.resolve_sheet_token(token, depth + 1),
                    FieldOwner::Label(label) => self.resolve_label_token(label, token, depth + 1),
                }
            };
            text = self.resolve_text(&text, &resolver, depth);
        }
        if field.id == FieldId::SheetFilename && allow_extra_text && !field.show_name {
            text = format!("File: {text}");
        }
        restore_escaped_markers(&text)
    }

    pub fn text_shown_text(&self, raw: &str, parent: Option<&Symbol>) -> String {
        let mut text = unescape_string(raw);
        if has_text_vars(&text) {
            let resolver = |token: &mut String| -> bool {
                if let Some(symbol) = parent
                    && self.resolve_symbol_token(symbol, token, 1)
                {
                    return true;
                }
                self.resolve_sheet_token(token, 1)
            };
            text = self.resolve_text(&text, &resolver, 0);
        }
        restore_escaped_markers(&text)
    }

    pub fn text_shown_text_while_loading(&self, raw: &str) -> String {
        let mut text = unescape_string(raw);
        if has_text_vars(&text) {
            let resolver = |token: &mut String| -> bool {
                if let Some((reference, _)) = token.split_once(':') {
                    *token = format!("<Unresolved: {reference}>");
                    return true;
                }
                if SHEET_MANDATORY_FIELDS.iter().any(|id| *token == id.canonical_name().to_uppercase()) {
                    token.clear();
                    return true;
                }
                if title_block_var(&TitleBlock::default(), token, self.project) {
                    return true;
                }
                if token == "#" || token == "##" {
                    *token = "1".to_string();
                    return true;
                }
                if token == "FILENAME" {
                    *token = "untitled.kicad_sch".to_string();
                    return true;
                }
                if token == "VARIANTNAME" || token == "VARIANT" {
                    token.clear();
                    return true;
                }
                project_var(self.project, token)
            };
            text = self.resolve_text(&text, &resolver, 0);
        }
        restore_escaped_markers(&text)
    }

    pub fn lib_text_shown_text(&self, raw: &str, lib: &LibSymbol) -> String {
        let mut text = unescape_string(raw);
        if has_text_vars(&text) {
            let resolver = |token: &mut String| -> bool { self.resolve_lib_symbol_token(lib, token, 1) };
            text = self.resolve_text(&text, &resolver, 0);
        }
        restore_escaped_markers(&text)
    }

    pub fn symbols(&self) -> impl Iterator<Item = &Symbol> {
        self.screen().items.iter().filter_map(|item| if let SchItem::Symbol(symbol) = item { Some(symbol) } else { None })
    }
}
