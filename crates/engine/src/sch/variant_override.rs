// Port of KiCad 11.0.0-rc1 eeschema/variant_symbol_utils.cpp (ValidateVariantSymbolCompatibility).

use std::collections::BTreeMap;

use crate::sch::field::FieldId;
use crate::sch::hierarchy::Schematic;
use crate::sch::lib_symbol::{LibItem, LibSymbol};
use crate::sch::screen::{SchItem, Screen};
use crate::sexpr::{self, List};

fn pins(symbol: &LibSymbol) -> Vec<(&str, i32, i32, i32, i32, u8)> {
    let mut pins: Vec<_> = symbol
        .items
        .iter()
        .filter_map(|item| match item {
            LibItem::Pin(pin) => Some((pin.number.as_str(), pin.unit, pin.body_style, pin.position.x, pin.position.y, pin.kind as u8)),
            _ => None,
        })
        .collect();
    pins.sort_unstable();
    pins
}

fn compatible(base: &LibSymbol, other: &LibSymbol) -> bool {
    other.unit_count.max(1) >= base.unit_count.max(1) && pins(base) == pins(other)
}

fn text(list: &List, name: &str) -> String {
    list.child(name).and_then(|child| child.atom(0)).map(|atom| atom.text().into_owned()).unwrap_or_default()
}

fn named<'a, 'b>(list: &'b List<'a>, name: &'b str) -> impl Iterator<Item = &'b List<'a>> {
    list.children().filter(move |child| child.name() == name)
}

pub fn apply(screen: &mut Screen, source: &str) {
    if !source.contains("(symbol_override") {
        return;
    }
    let Ok(root) = sexpr::parse(source) else { return };
    for item in named(&root, "symbol") {
        let uuid = text(item, "uuid");
        let variants = item.child("instances").into_iter().flat_map(|instances| named(instances, "project")).flat_map(|project| named(project, "path"));
        for path in variants {
            let at = path.atom(0).map(|atom| atom.text().into_owned()).unwrap_or_default();
            for variant in named(path, "variant") {
                let replacement = text(variant, "symbol_override");
                if !replacement.is_empty() {
                    replace(screen, &uuid, &at, &text(variant, "name"), replacement);
                }
            }
        }
    }
}

fn replace(screen: &mut Screen, uuid: &str, path: &str, name: &str, replacement: String) {
    let Some(SchItem::Symbol(symbol)) = screen.items.iter_mut().find(|item| matches!(item, SchItem::Symbol(symbol) if symbol.uuid.to_string() == uuid)) else { return };
    let other = screen.lib_symbols.get(&replacement);
    let accepted = other.zip(screen.lib_symbols.get(&symbol.sch_symbol_library_name())).filter(|(other, base)| compatible(base, other)).map(|(other, _)| other);
    let inherited: BTreeMap<String, String> = accepted
        .into_iter()
        .flat_map(|other| &other.fields)
        .filter(|field| field.id != FieldId::Reference && !field.text.text.is_empty())
        .map(|field| (field.display_name().into_owned(), field.text.text.clone()))
        .collect();
    for instance in symbol.instances.iter_mut().filter(|instance| instance.path.as_string() == path) {
        if let Some(variant) = instance.variants.get_mut(name) {
            variant.symbol_override = Some(replacement.clone());
            variant.inherited.clone_from(&inherited);
        }
    }
}

pub fn missing(schematic: &Schematic) -> Option<String> {
    schematic.screens.iter().find_map(|loaded| {
        let symbols = loaded.screen.items.iter().filter_map(|item| match item {
            SchItem::Symbol(symbol) => Some(symbol),
            _ => None,
        });
        let name = symbols.flat_map(|symbol| &symbol.instances).flat_map(|instance| instance.variants.values()).filter_map(|variant| variant.symbol_override.as_ref()).find(|name| !loaded.screen.lib_symbols.contains_key(name.as_str()))?;
        Some(format!("Kelvin cannot make this output: a variant replaces a symbol with {name}, and the schematic holds no copy of it. Nothing was written. Save the schematic in KiCad 11 and try again."))
    })
}
