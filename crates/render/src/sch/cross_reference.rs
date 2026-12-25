// Port of KiCad 10.0.8 eeschema/schematic.cpp (SCHEMATIC::ResolveCrossReference).

use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::annotate::symbol_ref;
use kelvin_engine::sch::screen::SchItem;
use kelvin_engine::sch::sheet::Sheet;
use kelvin_engine::sch::symbol::Symbol;
use kelvin_engine::sch::LibSymbol;

use super::context::SheetContext;

enum Target<'a> {
    Symbol(&'a Symbol, Option<&'a LibSymbol>, usize),
    Sheet(&'a Sheet, usize),
    Other,
}

impl<'a> SheetContext<'a> {
    fn find_by_uuid(&self, id: Kiid) -> Option<Target<'a>> {
        for (index, path) in self.schematic.hierarchy.iter().enumerate() {
            let screen = &self.schematic.screens[path.screen].screen;
            for item in &screen.items {
                match item {
                    SchItem::Symbol(symbol) if symbol.uuid == id => return Some(Target::Symbol(symbol, screen.lib_symbols.get(&symbol.sch_symbol_library_name()), index)),
                    SchItem::Sheet(sheet) if sheet.uuid == id => return Some(Target::Sheet(sheet, index)),
                    _ if item.uuid() == id => return Some(Target::Other),
                    SchItem::Symbol(symbol) if symbol.pins.iter().any(|pin| pin.uuid == id) => return Some(Target::Other),
                    SchItem::Sheet(sheet) if sheet.pins.iter().any(|pin| pin.uuid == id) => return Some(Target::Other),
                    SchItem::Table(table) if table.cells.iter().any(|cell| cell.uuid == id) => return Some(Target::Other),
                    _ => {}
                }
            }
        }
        None
    }

    fn find_by_reference(&self, reference: &str) -> Option<(&'a Symbol, Option<&'a LibSymbol>, usize)> {
        let mut found = None;
        for (index, path) in self.schematic.hierarchy.iter().enumerate() {
            let screen = &self.schematic.screens[path.screen].screen;
            for item in &screen.items {
                let SchItem::Symbol(symbol) = item else { continue };
                let Some(lib) = screen.lib_symbols.get(&symbol.sch_symbol_library_name()) else { continue };
                let shown = symbol_ref(symbol, &path.path);
                if shown == reference {
                    return Some((symbol, Some(lib), index));
                }
                let unit_letter = shown.chars().last().is_some_and(|c| c.is_ascii_uppercase());
                if shown.starts_with(reference) && shown.chars().count() == reference.chars().count() + 1 && unit_letter {
                    found = Some((symbol, Some(lib), index));
                }
            }
        }
        found
    }

    fn resolve_symbol_field(&self, symbol: &Symbol, lib: Option<&LibSymbol>, path_index: usize, field_name: &str, variant_name: &str, token: &mut String, depth: i32) {
        let context = self.at_path(path_index);
        let mut name = field_name.to_owned();
        if context.resolve_symbol_var_in_variant(symbol, lib, &mut name, variant_name, depth + 1) {
            *token = name;
        } else {
            *token = format!("<Unresolved: {}:{}>", context.reference(symbol, lib, false), name);
        }
    }

    pub(super) fn resolve_cross_reference(&self, token: &mut String, depth: i32) -> bool {
        let (reference, remainder) = token.split_once(':').map_or_else(|| (token.clone(), String::new()), |(r, rest)| (r.to_owned(), rest.to_owned()));
        let steps: Vec<Option<Kiid>> = reference.split('/').filter(|step| !step.is_empty()).map(Kiid::parse).collect();
        let hierarchy = &self.schematic.hierarchy;
        let target = steps.last().copied().flatten().and_then(|id| self.find_by_uuid(id));
        let named_path = |target_index: usize| -> usize {
            if steps.len() > 1 {
                let wanted: Option<Vec<Kiid>> = steps[..steps.len() - 1].iter().copied().collect();
                if let Some(index) = wanted.and_then(|wanted| hierarchy.iter().position(|path| path.path.0 == wanted)) {
                    return index;
                }
            }
            target_index
        };
        let (field_name, variant_name) = remainder.split_once(':').unwrap_or((remainder.as_str(), ""));
        match target {
            Some(Target::Symbol(symbol, lib, index)) => {
                self.resolve_symbol_field(symbol, lib, named_path(index), field_name, variant_name, token, depth);
                true
            }
            Some(Target::Sheet(sheet, index)) => {
                let mut child = hierarchy[named_path(index)].path.0.clone();
                child.push(sheet.uuid);
                let child_index = hierarchy.iter().position(|path| path.path.0 == child).unwrap_or(index);
                let mut rest = remainder.clone();
                if self.at_path(child_index).resolve_sheet_var(Some(sheet), &mut rest, depth + 1) {
                    *token = rest;
                }
                !(remainder.contains("${") || remainder.contains("@{"))
            }
            Some(Target::Other) => {
                *token = format!("<Unknown reference: {reference}>");
                true
            }
            None => {
                match self.find_by_reference(&reference) {
                    Some((symbol, lib, index)) => self.resolve_symbol_field(symbol, lib, index, field_name, variant_name, token, depth),
                    None => *token = format!("<Unresolved: {reference}>"),
                }
                true
            }
        }
    }
}
