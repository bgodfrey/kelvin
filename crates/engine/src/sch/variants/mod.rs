// Port of KiCad 10.0.8 eeschema/schematic.cpp (the variant list of SCHEMATIC), eeschema/sch_screen.cpp
// (SCH_SCREEN(S)::GetVariantNames, DeleteVariant, RenameVariant, CopyVariant), eeschema/sch_sheet_path.cpp
// (SCH_SHEET_PATH::GetDNP and the exclusions for a variant), eeschema/schematic_settings.cpp ("variants") and
// common/string_utils.cpp (GetDefaultVariantName, SortVariantNames).

mod sheet;
mod symbol;

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use super::common::KiidPath;
use super::hierarchy::Schematic;
use super::lib_symbol::str_num_cmp;
use super::screen::{SchItem, Screen};
use super::sheet::Sheet;
use super::symbol::Variant;

pub const DEFAULT_VARIANT_NAME: &str = "< Default >";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attribute {
    Dnp,
    ExcludedFromBom,
    ExcludedFromSim,
    ExcludedFromBoard,
    ExcludedFromPosFiles,
}

impl Attribute {
    pub const ALL: [Attribute; 5] =
        [Attribute::Dnp, Attribute::ExcludedFromBom, Attribute::ExcludedFromSim, Attribute::ExcludedFromBoard, Attribute::ExcludedFromPosFiles];

    pub fn name(self) -> &'static str {
        match self {
            Attribute::Dnp => "dnp",
            Attribute::ExcludedFromBom => "exclude_from_bom",
            Attribute::ExcludedFromSim => "exclude_from_sim",
            Attribute::ExcludedFromBoard => "exclude_from_board",
            Attribute::ExcludedFromPosFiles => "exclude_from_pos_files",
        }
    }

    pub fn from_name(name: &str) -> Option<Attribute> {
        Attribute::ALL.into_iter().find(|attribute| attribute.name() == name)
    }
}

type Variants = BTreeMap<String, Variant>;

impl Variant {
    pub fn get(&self, attribute: Attribute) -> bool {
        match attribute {
            Attribute::Dnp => self.dnp,
            Attribute::ExcludedFromBom => self.excluded_from_bom,
            Attribute::ExcludedFromSim => self.excluded_from_sim,
            Attribute::ExcludedFromBoard => self.excluded_from_board,
            Attribute::ExcludedFromPosFiles => self.excluded_from_pos_files,
        }
    }

    pub fn set(&mut self, attribute: Attribute, enable: bool) {
        match attribute {
            Attribute::Dnp => self.dnp = enable,
            Attribute::ExcludedFromBom => self.excluded_from_bom = enable,
            Attribute::ExcludedFromSim => self.excluded_from_sim = enable,
            Attribute::ExcludedFromBoard => self.excluded_from_board = enable,
            Attribute::ExcludedFromPosFiles => self.excluded_from_pos_files = enable,
        }
    }
}

pub fn sort_variant_names(a: &str, b: &str) -> Ordering {
    match (a == DEFAULT_VARIANT_NAME, b == DEFAULT_VARIANT_NAME) {
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        _ => str_num_cmp(a, b),
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SchematicVariants {
    pub names: BTreeSet<String>,
    pub descriptions: BTreeMap<String, String>,
    pub current: String,
}

impl SchematicVariants {
    pub fn get_variant_names_for_ui(&self) -> Vec<String> {
        let mut names: Vec<String> = std::iter::once(DEFAULT_VARIANT_NAME.to_string()).chain(self.names.iter().cloned()).collect();
        names.sort_by(|a, b| sort_variant_names(a, b));
        names
    }

    pub fn get_current_variant(&self) -> &str {
        if self.current == DEFAULT_VARIANT_NAME { "" } else { &self.current }
    }

    pub fn set_current_variant(&mut self, name: &str) {
        self.current = if name != DEFAULT_VARIANT_NAME && self.names.contains(name) { name.to_string() } else { String::new() };
    }

    pub fn add_variant(&mut self, name: &str) {
        self.names.insert(name.to_string());
        self.descriptions.entry(name.to_string()).or_default();
    }

    pub fn delete_variant(&mut self, name: &str) {
        self.names.remove(name);
        self.descriptions.remove(name);
    }

    pub fn rename_variant(&mut self, old: &str, new: &str) -> bool {
        if old.is_empty() || new.is_empty() || !self.names.contains(old) {
            return false;
        }
        self.names.remove(old);
        self.names.insert(new.to_string());
        if let Some(description) = self.descriptions.remove(old) {
            self.descriptions.insert(new.to_string(), description);
        }
        if self.current == old {
            self.current = new.to_string();
        }
        true
    }

    pub fn copy_variant(&mut self, source: &str, new: &str) -> bool {
        if source.is_empty() || new.is_empty() || !self.names.contains(source) || self.names.contains(new) {
            return false;
        }
        self.add_variant(new);
        if let Some(description) = self.descriptions.get(source).cloned() {
            self.descriptions.insert(new.to_string(), description);
        }
        true
    }

    pub fn get_variant_description(&self, name: &str) -> &str {
        self.descriptions.get(name).map_or("", String::as_str)
    }

    pub fn set_variant_description(&mut self, name: &str, description: &str) {
        if description.is_empty() {
            self.descriptions.remove(name);
        } else {
            self.descriptions.insert(name.to_string(), description.to_string());
        }
    }

    pub fn descriptions_json(&self) -> Value {
        Value::Array(
            self.descriptions
                .iter()
                .map(|(name, description)| if description.is_empty() { json!({ "name": name }) } else { json!({ "name": name, "description": description }) })
                .collect(),
        )
    }
}

pub fn descriptions_from_json(value: Option<&Value>) -> BTreeMap<String, String> {
    let Some(Value::Array(entries)) = value else { return BTreeMap::new() };
    entries
        .iter()
        .filter_map(|entry| {
            let name = entry.get("name")?.as_str()?.to_string();
            Some((name, entry.get("description").and_then(Value::as_str).unwrap_or_default().to_string()))
        })
        .collect()
}

pub fn screen_variant_names(screen: &Screen) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for item in &screen.items {
        match item {
            SchItem::Symbol(symbol) => names.extend(symbol.instances.iter().flat_map(|i| i.variants.keys().cloned())),
            SchItem::Sheet(sheet) => names.extend(sheet.instances.iter().flat_map(|i| i.variants.keys().cloned())),
            _ => {}
        }
    }
    names
}

fn set_variant_attribute(variants: &mut Variants, base: Variant, attribute: Attribute, enable: bool) {
    if let Some(existing) = variants.get_mut(&base.name) {
        existing.set(attribute, enable);
    } else if enable != base.get(attribute) {
        let mut created = base;
        created.set(attribute, enable);
        variants.insert(created.name.clone(), created);
    }
}

fn set_variant_field_text(variants: &mut Variants, base: Variant, field: &str, text: &str, default_text: &str) {
    if text != default_text {
        variants.entry(base.name.clone()).or_insert(base).fields.insert(field.to_string(), text.to_string());
    } else if let Some(existing) = variants.get_mut(&base.name) {
        existing.fields.remove(field);
    }
}

fn paths_holding<'a>(instances: impl Iterator<Item = (&'a KiidPath, &'a Variants)>, name: &str) -> Vec<KiidPath> {
    instances.filter(|(_, variants)| variants.contains_key(name)).map(|(path, _)| path.clone()).collect()
}

fn change_variants_holding(item: &mut SchItem, name: &str, change: impl Fn(&mut Variants)) -> bool {
    match item {
        SchItem::Symbol(symbol) => {
            let paths = paths_holding(symbol.instances.iter().map(|i| (&i.path, &i.variants)), name);
            paths.iter().for_each(|path| symbol.variants_mut(path).into_iter().for_each(&change));
            !paths.is_empty()
        }
        SchItem::Sheet(sheet) => {
            let paths = paths_holding(sheet.instances.iter().map(|i| (&i.path, &i.variants)), name);
            paths.iter().for_each(|path| sheet.variants_mut(path).into_iter().for_each(&change));
            !paths.is_empty()
        }
        _ => false,
    }
}

fn insert_renamed(variants: &mut Variants, mut variant: Variant, new: &str) {
    variant.name = new.to_string();
    variants.entry(new.to_string()).or_insert(variant);
}

pub fn delete_item_variant(item: &mut SchItem, name: &str) -> bool {
    change_variants_holding(item, name, |variants| {
        variants.remove(name);
    })
}

pub fn rename_item_variant(item: &mut SchItem, old: &str, new: &str) -> bool {
    change_variants_holding(item, old, |variants| {
        if let Some(variant) = variants.remove(old) {
            insert_renamed(variants, variant, new);
        }
    })
}

pub fn copy_item_variant(item: &mut SchItem, source: &str, new: &str) -> bool {
    change_variants_holding(item, source, |variants| {
        if let Some(variant) = variants.get(source).cloned() {
            insert_renamed(variants, variant, new);
        }
    })
}

impl Schematic {
    pub fn screen_variant_names(&self) -> BTreeSet<String> {
        self.screens.iter().flat_map(|loaded| screen_variant_names(&loaded.screen)).collect()
    }

    pub fn load_variants(&mut self, descriptions: BTreeMap<String, String>) {
        let names = self.screen_variant_names();
        self.variants.descriptions = descriptions;
        for name in &names {
            self.variants.descriptions.entry(name.clone()).or_default();
        }
        self.variants.names.extend(names);
        self.variants.names.extend(self.variants.descriptions.keys().cloned());
    }

    pub fn delete_variant(&mut self, name: &str) {
        if name.is_empty() {
            return;
        }
        for loaded in &mut self.screens {
            loaded.screen.items.iter_mut().for_each(|item| {
                delete_item_variant(item, name);
            });
        }
        self.variants.delete_variant(name);
    }

    pub fn rename_variant(&mut self, old: &str, new: &str) {
        if !self.variants.rename_variant(old, new) {
            return;
        }
        for loaded in &mut self.screens {
            loaded.screen.items.iter_mut().for_each(|item| {
                rename_item_variant(item, old, new);
            });
        }
    }

    pub fn copy_variant(&mut self, source: &str, new: &str) {
        if !self.variants.copy_variant(source, new) {
            return;
        }
        for loaded in &mut self.screens {
            loaded.screen.items.iter_mut().for_each(|item| {
                copy_item_variant(item, source, new);
            });
        }
    }

    pub fn path_sheets(&self, path: &KiidPath) -> Vec<(&Sheet, KiidPath)> {
        let Some(top) = path.0.first().and_then(|uuid| self.top_levels.iter().find(|top| top.uuid == *uuid)) else {
            return Vec::new();
        };
        let mut screen = top.screen;
        let mut sheets = Vec::new();
        for level in 1..path.0.len() {
            let found = self.screens[screen].screen.items.iter().filter_map(|item| match item {
                SchItem::Sheet(sheet) => Some(sheet),
                _ => None,
            });
            let Some((k, sheet)) = found.enumerate().find(|(_, sheet)| sheet.uuid == path.0[level]) else { break };
            sheets.push((sheet, KiidPath(path.0[..level].to_vec())));
            screen = self.sheet_screens[screen][k];
        }
        sheets
    }

    pub fn sheet_path_attribute(&self, path: &KiidPath, attribute: Attribute, variant: &str) -> bool {
        if attribute == Attribute::ExcludedFromPosFiles {
            return false;
        }
        self.path_sheets(path).into_iter().any(|(sheet, parent)| {
            if variant.is_empty() { sheet.get_attribute(attribute, None, "") } else { sheet.get_attribute(attribute, Some(&parent), variant) }
        })
    }
}
