// Port of KiCad 10.0.8 eeschema/sch_symbol.cpp (the SCH_SYMBOL constructor from a library symbol),
// eeschema/sch_screen.cpp (SCH_SCREEN::Append of a symbol), eeschema/schematic.cpp (FixupJunctionsAfterImport) and
// common/page_info.cpp (SetWidthMils, SetHeightMils), for the schematic importers.

use crate::drawing_sheet::PageSizeType;
use crate::kiid::Kiid;
use crate::sch::annotate::{ref_des_unannotated, set_ref};
use crate::sch::common::{Color, KiidPath, LibId};
use crate::sch::connectivity::design::ref_des_prefix;
use crate::sch::erc::mismatch;
use crate::sch::field::{Field, FieldId};
use crate::sch::items::Junction;
use crate::sch::lib_symbol::LibSymbol;
use crate::sch::format::IU_PER_MILS;
use crate::sch::screen::{SchItem, Screen};
use crate::sch::symbol::Symbol;
use crate::sch::wires::{buses_and_wires, needed_junctions};

pub fn new_symbol(lib: &LibSymbol, lib_id: LibId, sheet_path: &KiidPath, unit: i32) -> Symbol {
    let mut symbol = Symbol::new();
    symbol.lib_id = lib_id;
    symbol.unit = unit;
    symbol.body_style = 0;
    symbol.update_pins(Some(lib));
    for lib_field in lib.ordered_fields() {
        let index = if lib_field.id.is_mandatory() {
            symbol.fields.iter().position(|field| field.id == lib_field.id)
        } else {
            symbol.field_by_name(&lib_field.display_name())
        };
        let index = match index {
            Some(index) => index,
            None => {
                let ordinal = symbol.next_field_ordinal();
                symbol.fields.push(Field::new(FieldId::User, &lib_field.display_name(), ordinal));
                symbol.fields.len() - 1
            }
        };
        let field = &mut symbol.fields[index];
        let (id, name, ordinal, text) = (field.id, field.name.clone(), field.ordinal, field.text.text.clone());
        *field = lib_field.clone();
        field.id = id;
        field.name = name;
        field.ordinal = ordinal;
        field.text.text = text;
        match id {
            FieldId::Reference => set_ref(&mut symbol, sheet_path, &lib_field.text.text, false),
            FieldId::Value => symbol.fields[index].set_text(&crate::sch::common::unescape_string(&lib_field.text.text)),
            _ => symbol.fields[index].set_text(&lib_field.text.text),
        }
    }
    let reference = lib.field(FieldId::Reference).map(|field| field.text.text.clone()).unwrap_or_default();
    let prefix = ref_des_prefix(&reference);
    symbol.prefix = prefix.to_string();
    let unannotated = ref_des_unannotated(&symbol.prefix);
    set_ref(&mut symbol, sheet_path, &unannotated, false);
    symbol.excluded_from_sim = lib.excluded_from_sim;
    symbol.excluded_from_bom = lib.excluded_from_bom;
    symbol.excluded_from_board = lib.excluded_from_board;
    symbol.excluded_from_pos_files = lib.excluded_from_pos_files;
    symbol
}

pub fn append_symbol(screen: &mut Screen, mut symbol: Symbol, mut lib: LibSymbol) {
    let new_index = lib.sort_items();
    for pin in &mut symbol.pins {
        pin.lib_pin = pin.lib_pin.map(|old| new_index[old]);
    }
    let name = symbol.sch_symbol_library_name();
    match screen.lib_symbols.get(&name) {
        None => {
            screen.lib_symbols.insert(name, lib);
        }
        Some(found) if mismatch::matches(found, &lib) => {}
        Some(_) => {
            let item_name = symbol.lib_id.item_name.clone();
            let prefix = format!("{item_name}_");
            let matches: Vec<String> = std::iter::once(symbol.lib_id.format())
                .filter(|key| screen.lib_symbols.contains_key(key))
                .chain(
                    screen
                        .lib_symbols
                        .keys()
                        .filter(|key| key.strip_prefix(&prefix).is_some_and(|suffix| !suffix.is_empty() && suffix.parse::<i64>().is_ok()))
                        .cloned(),
                )
                .collect();
            let found = matches.into_iter().find(|key| mismatch::matches(&screen.lib_symbols[key], &lib));
            let new_name = match &found {
                Some(key) => key.clone(),
                None => {
                    let mut count = 1;
                    while screen.lib_symbols.contains_key(&format!("{item_name}_{count}")) {
                        count += 1;
                    }
                    format!("{item_name}_{count}")
                }
            };
            symbol.lib_name = new_name.clone();
            if found.is_none() {
                lib.lib_id = LibId { lib_nickname: String::new(), item_name: new_name.clone() };
                lib.name = new_name.clone();
                screen.lib_symbols.insert(new_name, lib);
            }
        }
    }
    screen.items.push(SchItem::Symbol(symbol));
}

pub fn fixup_junctions_after_import(screen: &mut Screen) -> usize {
    let all: Vec<&SchItem> = screen.items.iter().collect();
    let points = needed_junctions(&screen.items, &screen.lib_symbols, &all);
    for &point in &points {
        screen.items.push(SchItem::Junction(Junction { position: point, diameter: 0, color: Color::UNSPECIFIED, uuid: Kiid::random() }));
        for index in buses_and_wires(&screen.items, point, true) {
            let SchItem::Line(wire) = &mut screen.items[index] else { unreachable!("buses_and_wires returns lines") };
            let mut new_segment = wire.clone();
            new_segment.uuid = Kiid::random();
            new_segment.start = point;
            wire.end = point;
            screen.items.push(SchItem::Line(new_segment));
        }
    }
    points.len()
}

pub fn set_page_size(screen: &mut Screen, width: i64, height: i64) -> (f64, f64) {
    let iu_to_mils = |iu: i64| {
        let mils = f64::from(iu as i32) / IU_PER_MILS;
        f64::from((if mils < 0.0 { mils - 0.5 } else { mils + 0.5 }) as i32)
    };
    let page = &mut screen.page;
    let (mut width_mils, mut height_mils) = (11693.0, 8268.0);
    let (new_width, new_height) = (iu_to_mils(width), iu_to_mils(height));
    if new_width != width_mils {
        width_mils = new_width.max(10.0);
        page.page_type = PageSizeType::User;
    }
    if new_height != height_mils {
        height_mils = new_height.max(10.0);
        page.page_type = PageSizeType::User;
    }
    if page.page_type == PageSizeType::User {
        page.width_mils = width_mils;
        page.height_mils = height_mils;
        page.portrait = height_mils > width_mils;
    }
    (width_mils, height_mils)
}
