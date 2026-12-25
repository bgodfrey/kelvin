// Port of KiCad 10.0.8 pcbnew/board.cpp (SetCurrentVariant, HasVariant, AddVariant, DeleteVariant, RenameVariant,
// CopyVariant, Get/SetVariantDescription, GetVariantNamesForUI) and pcbnew/footprint.cpp, footprint.h
// (FOOTPRINT::SetVariant, DeleteVariant, RenameVariant, HasVariant; FOOTPRINT_VARIANT field values).

use std::cmp::Ordering;

use super::board::{Board, BoardVariant};
use super::footprint::Footprint;
use super::footprint_variant::{FootprintVariant, cmp_no_case};
use crate::sch::variants::{DEFAULT_VARIANT_NAME, sort_variant_names};

fn same_name(a: &str, b: &str) -> bool {
    cmp_no_case(a, b) == Ordering::Equal
}

pub(crate) fn is_default(name: &str) -> bool {
    name.is_empty() || same_name(name, DEFAULT_VARIANT_NAME)
}

impl Board {
    fn find_variant_name(&self, name: &str) -> Option<usize> {
        self.variants.iter().position(|variant| same_name(&variant.name, name))
    }

    pub fn get_current_variant(&self) -> &str {
        &self.current_variant
    }

    pub fn set_current_variant(&mut self, name: &str) {
        self.current_variant =
            if is_default(name) { String::new() } else { self.find_variant_name(name).map(|at| self.variants[at].name.clone()).unwrap_or_default() };
    }

    pub fn has_variant(&self, name: &str) -> bool {
        self.find_variant_name(name).is_some()
    }

    pub fn add_variant(&mut self, name: &str) {
        if is_default(name) || self.has_variant(name) {
            return;
        }
        self.variants.push(BoardVariant { name: name.to_string(), description: String::new() });
    }

    pub fn delete_variant(&mut self, name: &str) {
        if is_default(name) {
            return;
        }
        let Some(at) = self.find_variant_name(name) else { return };
        let actual = self.variants.remove(at).name;
        if same_name(&self.current_variant, name) {
            self.current_variant.clear();
        }
        self.footprints.iter_mut().for_each(|fp| fp.delete_variant(&actual));
    }

    pub fn rename_variant(&mut self, old: &str, new: &str) {
        if is_default(new) {
            return;
        }
        let Some(at) = self.find_variant_name(old) else { return };
        let actual_old = self.variants[at].name.clone();
        if self.find_variant_name(new).is_some_and(|existing| !same_name(&self.variants[existing].name, &actual_old)) {
            return;
        }
        if actual_old == new {
            return;
        }
        self.variants[at].name = new.to_string();
        if same_name(&self.current_variant, old) {
            self.current_variant = new.to_string();
        }
        self.footprints.iter_mut().for_each(|fp| fp.rename_variant(&actual_old, new));
    }

    pub fn copy_variant(&mut self, old: &str, new: &str, description: &str) {
        if old.is_empty() || new.is_empty() || same_name(new, DEFAULT_VARIANT_NAME) {
            return;
        }
        let Some(at) = self.find_variant_name(old) else { return };
        let actual_old = self.variants[at].name.clone();
        if self.has_variant(new) {
            return;
        }
        self.add_variant(new);
        let description = if description.is_empty() { self.get_variant_description(&actual_old).to_string() } else { description.to_string() };
        self.set_variant_description(new, &description);
        for fp in &mut self.footprints {
            if let Some(mut copied) = fp.variant(&actual_old).cloned() {
                copied.name = new.to_string();
                fp.set_variant(copied);
            }
        }
    }

    pub fn get_variant_description(&self, name: &str) -> &str {
        if is_default(name) {
            return "";
        }
        self.find_variant_name(name).map_or("", |at| self.variants[at].description.as_str())
    }

    pub fn set_variant_description(&mut self, name: &str, description: &str) {
        if is_default(name) {
            return;
        }
        if let Some(at) = self.find_variant_name(name) {
            self.variants[at].description = description.to_string();
        }
    }

    pub fn get_variant_names_for_ui(&self) -> Vec<String> {
        let mut names: Vec<String> =
            std::iter::once(DEFAULT_VARIANT_NAME.to_string()).chain(self.variants.iter().map(|variant| variant.name.clone())).collect();
        names.sort_by(|a, b| sort_variant_names(a, b));
        names
    }
}

impl Footprint {
    fn variant_index(&self, name: &str) -> Result<usize, usize> {
        self.variants.binary_search_by(|variant| cmp_no_case(&variant.name, name))
    }

    pub fn set_variant(&mut self, mut variant: FootprintVariant) {
        if is_default(&variant.name) {
            return;
        }
        match self.variant_index(&variant.name) {
            Ok(at) => {
                variant.name = self.variants[at].name.clone();
                self.variants[at] = variant;
            }
            Err(at) => self.variants.insert(at, variant),
        }
    }

    pub fn delete_variant(&mut self, name: &str) {
        if let Ok(at) = self.variant_index(name) {
            self.variants.remove(at);
        }
    }

    pub fn rename_variant(&mut self, old: &str, new: &str) {
        if is_default(new) {
            return;
        }
        let Ok(at) = self.variant_index(old) else { return };
        if self.variant_index(new).is_ok_and(|existing| existing != at) {
            return;
        }
        if self.variants[at].name == new {
            return;
        }
        let mut variant = self.variants.remove(at);
        variant.name = new.to_string();
        let to = self.variant_index(new).unwrap_or_else(|to| to);
        self.variants.insert(to, variant);
    }

    pub fn has_variant(&self, name: &str) -> bool {
        self.variant_index(name).is_ok()
    }
}

impl FootprintVariant {
    pub fn get_field_value(&self, name: &str) -> &str {
        self.fields.get(name).map_or("", String::as_str)
    }

    pub fn set_field_value(&mut self, name: &str, value: &str) {
        self.fields.insert(name.to_string(), value.to_string());
    }
}
