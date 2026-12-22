// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) SCH_SYMBOL::Deserialize (eeschema/sch_symbol.cpp),
// LIB_SYMBOL::Deserialize (eeschema/lib_symbol.cpp), SCH_PIN::Deserialize (eeschema/sch_pin.cpp), UnpackSymbol and ApplySymbolInstance
// (eeschema/api/api_sch_utils.cpp), and MapMandatoryUserFields, CopyLibraryFieldDefault and MergeLibraryFieldDefault
// (eeschema/api/api_handler_sch.cpp).

use std::collections::BTreeSet;

use kelvin_engine::core::sch_typed::canonical_definition;
use kelvin_engine::core::CommandError;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::annotate::{set_ref, set_unit_selection};
use kelvin_engine::sch::common::KiidPath;
use kelvin_engine::sch::field::{Field, FieldId};
use kelvin_engine::sch::lib_symbol::{LibItem, LibSymbol, Pin, PinAlt};
use kelvin_engine::sch::symbol::{Symbol, SymbolInstance, SymbolPin, SYM_MIRROR_X, SYM_MIRROR_Y, SYM_ORIENT_0, SYM_ORIENT_180, SYM_ORIENT_270, SYM_ORIENT_90};
use kelvin_engine::sch::text::TextBoxLayer;
use prost_types::Any;

use super::{enums, pack, unpack};
use crate::kiapi::common::types as ct;
use crate::kiapi::schematic::types as st;
use crate::utils::{kiid_or_random, unpack_any};

const DE_MORGAN_NAMES: [&str; 2] = ["Standard", "Alternate"];

pub(super) fn orientation(value: st::SchematicSymbolOrientation) -> i32 {
    match value {
        st::SchematicSymbolOrientation::Sso90 => SYM_ORIENT_90,
        st::SchematicSymbolOrientation::Sso180 => SYM_ORIENT_180,
        st::SchematicSymbolOrientation::Sso270 => SYM_ORIENT_270,
        _ => SYM_ORIENT_0,
    }
}

pub(super) fn map_mandatory_user_fields(symbol: &mut st::SchematicSymbolInstance) {
    for field in std::mem::take(&mut symbol.user_fields) {
        let slot = match field.name.to_lowercase().as_str() {
            "reference" => &mut symbol.reference_field,
            "value" => &mut symbol.value_field,
            "footprint" => &mut symbol.footprint_field,
            "datasheet" => &mut symbol.datasheet_field,
            "description" => &mut symbol.description_field,
            _ => {
                symbol.user_fields.push(field);
                continue;
            }
        };
        match slot {
            Some(sent) => sent.text.get_or_insert_default().text = field.text.unwrap_or_default().text,
            None => *slot = Some(field),
        }
    }
}

fn library_default(slot: &mut Option<st::SchematicField>, library: Option<&Field>, at: Option<&ct::Vector2>) {
    if slot.as_ref().is_some_and(|sent| sent.text.as_ref().is_some_and(|text| text.position.is_some())) {
        return;
    }
    let mut placed = library.map(pack::field).unwrap_or_default();
    let position = placed.text.get_or_insert_default().position.get_or_insert_default();
    position.x_nm += at.map_or(0, |at| at.x_nm);
    position.y_nm += at.map_or(0, |at| at.y_nm);
    if let Some(sent) = slot.take() {
        let (text, sent_text) = (placed.text.get_or_insert_default(), sent.text.unwrap_or_default());
        text.text = sent_text.text;
        if !sent_text.hyperlink.is_empty() {
            text.hyperlink = sent_text.hyperlink;
        }
        placed.visible |= sent.visible;
        placed.show_name |= sent.show_name;
        placed.allow_auto_place |= sent.allow_auto_place;
    }
    *slot = Some(placed);
}

pub(super) fn library_defaults(symbol: &mut st::SchematicSymbolInstance, lib: &LibSymbol) {
    let at = symbol.position;
    library_default(&mut symbol.reference_field, lib.field(FieldId::Reference), at.as_ref());
    library_default(&mut symbol.value_field, lib.field(FieldId::Value), at.as_ref());
    library_default(&mut symbol.footprint_field, lib.field(FieldId::Footprint), at.as_ref());
    library_default(&mut symbol.datasheet_field, lib.field(FieldId::Datasheet), at.as_ref());
    library_default(&mut symbol.description_field, lib.field(FieldId::Description), at.as_ref());
}

fn pin(input: &st::SchematicPin) -> Pin {
    let mut pin = Pin::new();
    pin.uuid = kiid_or_random(input.id.as_ref());
    pin.name = input.name.clone();
    pin.number = input.number.clone();
    pin.position = unpack::vector(input.position.as_ref());
    pin.length = unpack::distance(input.length.as_ref());
    pin.orientation = enums::to_pin_orientation(input.orientation);
    pin.kind = enums::to_pin_type(input.electrical_type);
    pin.shape = enums::to_pin_shape(input.shape);
    pin.visible = input.visible;
    pin.name_text_size = unpack::distance(input.name_text_size.as_ref());
    pin.number_text_size = unpack::distance(input.number_text_size.as_ref());
    for alt in &input.alternates {
        let made = PinAlt { name: alt.name.clone(), shape: enums::to_pin_shape(alt.shape), kind: enums::to_pin_type(alt.electrical_type) };
        pin.alternates.entry(alt.name.clone()).or_insert(made);
    }
    pin
}

fn child_item(any: &Any) -> Option<LibItem> {
    if let Some(input) = unpack_any::<st::SchematicPin>(any) {
        return Some(LibItem::Pin(pin(&input)));
    }
    if let Some(input) = unpack_any::<st::SchematicGraphicShape>(any) {
        return unpack::shape(&input).map(LibItem::Shape);
    }
    if let Some(input) = unpack_any::<st::SchematicText>(any) {
        return Some(LibItem::Text(unpack::text(&input)));
    }
    unpack_any::<st::SchematicTextBox>(any).map(|input| LibItem::TextBox(unpack::text_box(&input, TextBoxLayer::Device)))
}

pub(super) struct Definition {
    pub lib: LibSymbol,
    pub pins: Vec<SymbolPin>,
}

fn placed_pins(lib: &LibSymbol, alternates: &[(Kiid, String)]) -> Vec<SymbolPin> {
    let pins = lib.items.iter().filter_map(|item| match item {
        LibItem::Pin(pin) => Some(pin),
        _ => None,
    });
    pins.map(|pin| SymbolPin {
        number: pin.number.clone(),
        alt: alternates.iter().find(|(id, _)| *id == pin.uuid && pin.uuid != Kiid::NIL).map(|(_, alt)| alt.clone()).unwrap_or_default(),
        uuid: pin.uuid,
        base_name: pin.name.clone(),
        lib_pin: None,
    })
    .collect()
}

pub(super) fn library_definition(lib: LibSymbol) -> Definition {
    Definition { pins: placed_pins(&lib, &[]), lib }
}

pub(super) fn definition(input: &st::SchematicSymbol, library_name: &str) -> Result<Definition, CommandError> {
    let id = unpack::lib_id(input.id.as_ref());
    let mut lib = LibSymbol::new(&id.item_name);
    lib.lib_id = id;
    lib.power = enums::to_symbol_type(input.r#type);
    if let Some(attributes) = &input.attributes {
        lib.excluded_from_sim = attributes.exclude_from_simulation;
        lib.excluded_from_bom = attributes.exclude_from_bill_of_materials;
        lib.excluded_from_board = attributes.exclude_from_board;
        lib.excluded_from_pos_files = attributes.exclude_from_position_files;
    }
    let mandatory = [
        (FieldId::Reference, &input.reference_field),
        (FieldId::Value, &input.value_field),
        (FieldId::Footprint, &input.footprint_field),
        (FieldId::Datasheet, &input.datasheet_field),
        (FieldId::Description, &input.description_field),
    ];
    for (id, given) in mandatory {
        if let Some(field) = lib.field_mut(id) {
            unpack::field(field, given.as_ref());
        }
    }
    let mut alternates = Vec::new();
    for child in &input.items {
        let Some(any) = &child.item else { continue };
        if let Some(given) = unpack_any::<st::SchematicField>(any) {
            let mut field = unpack::new_field(FieldId::User, &given, lib.next_field_ordinal());
            field.private = child.is_private;
            lib.fields.push(field);
            continue;
        }
        let Some(mut item) = child_item(any) else { continue };
        item.set_unit(child.unit.as_ref().map_or(0, |unit| unit.unit));
        item.set_body_style(child.body_style.as_ref().map_or(0, |style| style.style));
        match &mut item {
            LibItem::Shape(shape) => shape.private = child.is_private,
            LibItem::Text(text) => text.private = child.is_private,
            LibItem::TextBox(text_box) => text_box.private = child.is_private,
            LibItem::Pin(pin) => {
                alternates.extend(unpack_any::<st::SchematicPin>(any).and_then(|given| given.active_alternate).map(|alt| (pin.uuid, alt)));
            }
        }
        lib.items.push(item);
    }
    lib.sort_items();
    if input.unit_count > 0 {
        lib.set_unit_count(input.unit_count as i32, false);
    }
    if !input.body_style.is_empty() {
        let names: Vec<String> = input.body_style.iter().map(|style| style.name.clone()).collect();
        let count = names.len() as i32;
        lib.demorgan = names == DE_MORGAN_NAMES;
        if !lib.demorgan && count > 1 {
            lib.body_style_names = names;
        }
        lib.set_body_style_count(count, false, false);
    }
    lib.keywords = input.keywords.clone();
    lib.fp_filters = input.footprint_filters.clone();
    if let Some(jumpers) = &input.jumpers {
        lib.duplicate_pin_numbers_are_jumpers = jumpers.duplicate_names_are_jumpered;
        lib.jumper_pin_groups = jumpers.groups.iter().map(|group| group.pin_numbers.iter().cloned().collect()).collect();
    }
    lib.units_locked = input.units_locked;
    lib.embedded_fonts = input.embedded_fonts;
    lib.unit_display_names = input.unit_display_names.iter().map(|name| (name.unit, name.name.clone())).collect();
    lib.show_pin_numbers = input.show_pin_numbers;
    lib.show_pin_names = input.show_pin_names;
    if input.pin_name_offset.is_some() {
        lib.pin_name_offset = unpack::distance(input.pin_name_offset.as_ref());
    }
    let pins = placed_pins(&lib, &alternates);
    Ok(Definition { lib: canonical_definition(library_name, lib)?, pins })
}

pub(super) fn show_pins(definition: &mut Definition, input: &st::SchematicSymbolInstance) {
    if let Some(show) = input.show_pin_names {
        definition.lib.show_pin_names = show;
    }
    if let Some(show) = input.show_pin_numbers {
        definition.lib.show_pin_numbers = show;
    }
}

pub(super) fn symbol(input: &st::SchematicSymbolInstance) -> Symbol {
    let mut symbol = Symbol::new();
    symbol.uuid = kiid_or_random(input.id.as_ref());
    symbol.position = unpack::vector(input.position.as_ref());
    symbol.fields_autoplaced = input.fields_autoplaced;
    if input.lib_id.is_some() {
        symbol.lib_name = unpack::lib_id(input.lib_id.as_ref()).format();
    }
    let transform = input.transform.unwrap_or_default();
    symbol.transform.set_orientation(orientation(transform.orientation()));
    for (bit, on) in [(SYM_MIRROR_X, transform.mirror_x), (SYM_MIRROR_Y, transform.mirror_y)] {
        if on {
            let mirrored = symbol.transform.orientation() | bit;
            symbol.transform.set_orientation(mirrored);
        }
    }
    if let Some(definition) = &input.definition {
        symbol.lib_id = unpack::lib_id(definition.id.as_ref());
    }
    if let Some(style) = &input.body_style {
        symbol.body_style = style.style;
    }
    let mandatory = [
        (FieldId::Reference, &input.reference_field),
        (FieldId::Value, &input.value_field),
        (FieldId::Footprint, &input.footprint_field),
        (FieldId::Datasheet, &input.datasheet_field),
        (FieldId::Description, &input.description_field),
    ];
    for (id, given) in mandatory {
        if given.is_some() {
            unpack::field(symbol.field_mut(id), given.as_ref());
        }
    }
    let mut seen = BTreeSet::new();
    for given in &input.user_fields {
        if seen.insert(given.name.clone()) {
            let ordinal = symbol.next_field_ordinal();
            symbol.fields.push(unpack::new_field(FieldId::User, given, ordinal));
        } else if let Some(at) = symbol.field_by_name(&given.name) {
            unpack::field(&mut symbol.fields[at], Some(given));
        }
    }
    symbol.pin_name_offset = unpack::distance(input.pin_name_offset.as_ref());
    if let Some(attributes) = &input.attributes {
        symbol.excluded_from_sim = attributes.exclude_from_simulation;
        symbol.excluded_from_bom = attributes.exclude_from_bill_of_materials;
        symbol.excluded_from_board = attributes.exclude_from_board;
        symbol.excluded_from_pos_files = attributes.exclude_from_position_files;
        symbol.dnp = attributes.do_not_populate;
    }
    symbol
}

pub(super) fn apply_instance(symbol: &mut Symbol, input: &st::SchematicSymbolInstance, path: &KiidPath, project_name: &str) {
    let reference = input.reference_field.as_ref().and_then(|field| field.text.as_ref()).map_or("", |text| text.text.as_str());
    let unit = input.unit.as_ref().map_or(1, |unit| unit.unit);
    if symbol.instance(path).is_some() {
        if !reference.is_empty() {
            set_ref(symbol, path, reference, true);
        }
        set_unit_selection(symbol, path, unit);
    } else {
        let mut instance = SymbolInstance::new(path.clone());
        instance.reference = reference.to_string();
        instance.unit = unit;
        instance.project_name = project_name.to_string();
        symbol.add_hierarchical_reference(instance);
        symbol.update_prefix();
    }
    symbol.unit = unit;
}

pub(super) fn keep_pin_ids(pins: &mut [SymbolPin], existing: &Symbol) {
    let used: BTreeSet<Kiid> = pins.iter().map(|pin| pin.uuid).collect();
    let mut free: Vec<&SymbolPin> = existing.pins.iter().filter(|pin| !used.contains(&pin.uuid)).collect();
    for pin in pins.iter_mut().filter(|pin| pin.uuid == Kiid::NIL) {
        if let Some(at) = free.iter().position(|old| old.number == pin.number) {
            let old = free.remove(at);
            pin.uuid = old.uuid;
            pin.alt.clone_from(&old.alt);
        }
    }
}
