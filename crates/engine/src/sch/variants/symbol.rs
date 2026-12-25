// Port of KiCad 10.0.8 eeschema/sch_symbol.cpp (Get/SetDNP, Get/SetExcludedFromBOM, …Sim, …Board, …PosFiles,
// GetFieldText, SetFieldText, SetValueFieldText, GetVariant, AddVariant)
// and eeschema/sch_sheet_path.cpp (SCH_SYMBOL_VARIANT::InitializeAttributes, HasDifferentials).

use super::{Attribute, Variants, set_variant_attribute, set_variant_field_text};
use crate::sch::common::KiidPath;
use crate::sch::field::FieldId;
use crate::sch::symbol::{Symbol, Variant};

impl Symbol {
    fn base_attribute(&self, attribute: Attribute) -> bool {
        match attribute {
            Attribute::Dnp => self.dnp,
            Attribute::ExcludedFromBom => self.excluded_from_bom,
            Attribute::ExcludedFromSim => self.excluded_from_sim,
            Attribute::ExcludedFromBoard => self.excluded_from_board,
            Attribute::ExcludedFromPosFiles => self.excluded_from_pos_files,
        }
    }

    fn set_base_attribute(&mut self, attribute: Attribute, enable: bool) {
        match attribute {
            Attribute::Dnp => self.dnp = enable,
            Attribute::ExcludedFromBom => self.excluded_from_bom = enable,
            Attribute::ExcludedFromSim => self.excluded_from_sim = enable,
            Attribute::ExcludedFromBoard => self.excluded_from_board = enable,
            Attribute::ExcludedFromPosFiles => self.excluded_from_pos_files = enable,
        }
    }

    pub(super) fn variants_mut(&mut self, path: &KiidPath) -> Option<&mut Variants> {
        self.instances.iter_mut().find(|instance| &instance.path == path).map(|instance| &mut instance.variants)
    }

    pub fn new_variant(&self, name: &str) -> Variant {
        let mut variant = Variant { name: name.to_string(), ..Variant::default() };
        Attribute::ALL.into_iter().for_each(|attribute| variant.set(attribute, self.base_attribute(attribute)));
        variant
    }

    pub fn get_attribute(&self, attribute: Attribute, path: Option<&KiidPath>, variant: &str) -> bool {
        let Some(path) = path.filter(|_| !variant.is_empty()) else { return self.base_attribute(attribute) };
        match self.instance(path).and_then(|instance| instance.variants.get(variant)) {
            Some(found) => found.get(attribute),
            None => self.base_attribute(attribute),
        }
    }

    pub fn set_attribute(&mut self, attribute: Attribute, enable: bool, path: Option<&KiidPath>, variant: &str) -> bool {
        let Some(path) = path.filter(|_| !variant.is_empty()) else {
            self.set_base_attribute(attribute, enable);
            return true;
        };
        let base = self.new_variant(variant);
        let Some(variants) = self.variants_mut(path) else { return false };
        set_variant_attribute(variants, base, attribute, enable);
        true
    }

    pub fn get_field_text(&self, name: &str, path: Option<&KiidPath>, variant: &str) -> Option<String> {
        let field = &self.fields[self.field_by_name(name)?];
        if !variant.is_empty()
            && let Some(value) = path.and_then(|path| self.instance(path)).and_then(|instance| instance.variants.get(variant)?.fields.get(name))
        {
            return Some(value.clone());
        }
        Some(field.text.text.clone())
    }

    pub fn set_field_text(&mut self, name: &str, text: &str, path: Option<&KiidPath>, variant: &str) -> bool {
        let Some(at) = self.field_by_name(name) else { return false };
        if self.fields[at].id == FieldId::Reference {
            return false;
        }
        let default_text = self.fields[at].text.text.clone();
        if variant.is_empty() {
            if text != default_text {
                self.fields[at].set_text(text);
            }
            return true;
        }
        let base = self.new_variant(variant);
        let Some(variants) = path.and_then(|path| self.variants_mut(path)) else { return false };
        set_variant_field_text(variants, base, name, text, &default_text);
        true
    }

    pub fn get_variant(&self, path: &KiidPath, name: &str) -> Option<&Variant> {
        self.instance(path)?.variants.get(name)
    }

    pub fn add_variant(&mut self, path: &KiidPath, variant: Variant) {
        if let Some(variants) = self.variants_mut(path) {
            variants.entry(variant.name.clone()).or_insert(variant);
        }
    }
}
