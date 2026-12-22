// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) eeschema/api/api_sch_utils.cpp (PackSymbol), with the
// Serialize methods of eeschema/sch_symbol.cpp, lib_symbol.cpp and sch_pin.cpp.

use std::collections::BTreeSet;

use kelvin_engine::kiid::Kiid;
use kelvin_engine::properties::symbol_view::SymbolView;
use kelvin_engine::sch::common::{KiidPath, LibId};
use kelvin_engine::sch::field::{Field, FieldId};
use kelvin_engine::sch::lib_symbol::{LibItem, LibSymbol, Pin};
use kelvin_engine::sch::symbol::{Symbol, SYM_MIRROR_X, SYM_MIRROR_Y, SYM_ORIENT_180, SYM_ORIENT_270, SYM_ORIENT_90};
use prost_types::Any;

use super::{enums, pack};
use crate::kiapi::schematic::types as st;
use crate::utils::{locked_state, pack_any, pack_kiid};

fn mandatory(fields: &[Field], id: FieldId) -> Option<st::SchematicField> {
    fields.iter().find(|field| field.id == id).map(pack::field)
}

fn pin(pin: &Pin, id: Kiid, alt: &str) -> Any {
    let alternates = pin.alternates.values().map(|alt| st::SchematicPinAlternate {
        name: alt.name.clone(),
        shape: enums::pin_shape(alt.shape),
        electrical_type: enums::pin_type(alt.kind),
    });
    let chosen = pin.alternates.get(alt);
    pack_any(&st::SchematicPin {
        id: pack_kiid(id),
        name: pin.name.clone(),
        number: pin.number.clone(),
        position: pack::vector(pin.position),
        length: pack::distance(pin.length),
        orientation: enums::pin_orientation(pin.orientation),
        electrical_type: enums::pin_type(chosen.map_or(pin.kind, |alt| alt.kind)),
        shape: enums::pin_shape(chosen.map_or(pin.shape, |alt| alt.shape)),
        visible: pin.visible,
        name_text_size: pack::distance(pin.name_text_size),
        number_text_size: pack::distance(pin.number_text_size),
        alternates: alternates.collect(),
        active_alternate: (!alt.is_empty() && alt != pin.name).then(|| alt.to_string()),
    })
}

fn child(item: Any, unit: i32, body_style: i32, is_private: bool) -> st::SchematicSymbolChild {
    st::SchematicSymbolChild {
        item: Some(item),
        unit: Some(st::SchematicSymbolUnit { unit }),
        body_style: Some(st::SchematicSymbolBodyStyle { style: body_style }),
        is_private,
    }
}

fn definition(lib: &LibSymbol) -> st::SchematicSymbol {
    let view = SymbolView::of(lib);
    let graphics = lib.items.iter().filter_map(|item| {
        let (packed, private) = match item {
            LibItem::Shape(shape) => (pack::shape(shape), shape.private),
            LibItem::Text(text) => (pack::text(text), text.private),
            LibItem::TextBox(text_box) => (pack::text_box(text_box), text_box.private),
            LibItem::Pin(_) => return None,
        };
        Some(child(packed, item.unit(), item.body_style(), private))
    });
    let fields = pack::user_fields(&lib.fields).into_iter().map(|field| child(pack_any(&field), 0, 0, field.is_private));
    let groups = lib.jumper_pin_groups.iter().map(|group| st::JumperGroup { pin_numbers: group.iter().cloned().collect() });
    st::SchematicSymbol {
        id: pack::lib_id(&lib.lib_id),
        r#type: enums::symbol_type(lib.power),
        attributes: Some(st::SchematicSymbolAttributes {
            exclude_from_simulation: lib.excluded_from_sim,
            exclude_from_bill_of_materials: lib.excluded_from_bom,
            exclude_from_board: lib.excluded_from_board,
            exclude_from_position_files: lib.excluded_from_pos_files,
            do_not_populate: false,
        }),
        reference_field: mandatory(&lib.fields, FieldId::Reference),
        value_field: mandatory(&lib.fields, FieldId::Value),
        footprint_field: mandatory(&lib.fields, FieldId::Footprint),
        datasheet_field: mandatory(&lib.fields, FieldId::Datasheet),
        description_field: mandatory(&lib.fields, FieldId::Description),
        items: graphics.chain(fields).collect(),
        unit_count: lib.unit_count as u32,
        body_style: (1..=lib.body_style_count()).map(|style| st::SchematicBodyStyle { name: view.body_style_description(style) }).collect(),
        keywords: lib.keywords.clone(),
        footprint_filters: lib.fp_filters.clone(),
        jumpers: Some(st::JumperSettings { duplicate_names_are_jumpered: lib.duplicate_pin_numbers_are_jumpers, groups: groups.collect() }),
        units_locked: lib.units_locked,
        unit_display_names: lib.unit_display_names.iter().map(|(unit, name)| st::SchematicUnitDisplayName { unit: *unit, name: name.clone() }).collect(),
        embedded_fonts: lib.embedded_fonts,
        show_pin_numbers: lib.show_pin_numbers,
        show_pin_names: lib.show_pin_names,
        pin_name_offset: pack::distance(lib.pin_name_offset),
        extends: None,
    }
}

pub(crate) fn library_symbol(lib: &LibSymbol, parent_name: &str) -> Any {
    let mut packed = definition(lib);
    packed.items.extend(lib.items.iter().filter_map(|item| match item {
        LibItem::Pin(lib_pin) => Some(child(pin(lib_pin, lib_pin.uuid, ""), lib_pin.unit, lib_pin.body_style, false)),
        _ => None,
    }));
    if !parent_name.is_empty() {
        packed.extends = pack::lib_id(&LibId { item_name: parent_name.to_string(), ..lib.lib_id.clone() });
    }
    pack_any(&packed)
}

fn pins(symbol: &Symbol, lib: &LibSymbol, unit: i32) -> Vec<st::SchematicSymbolChild> {
    let lib_pin = |index: usize| match &lib.items[index] {
        LibItem::Pin(pin) => Some(pin),
        _ => None,
    };
    let shown = |pin: &Pin| (pin.unit == 0 || unit == 0 || pin.unit == unit) && (pin.body_style == 0 || symbol.body_style == 0 || pin.body_style == symbol.body_style);
    let mut placed: Vec<_> = symbol
        .pins
        .iter()
        .filter_map(|placed| Some((placed, lib_pin(placed.lib_pin?)?)))
        .filter(|(_, pin)| shown(pin))
        .collect();
    placed.sort_by_key(|(placed, _)| placed.uuid);
    let numbers: BTreeSet<&str> = placed.iter().map(|(placed, _)| placed.number.as_str()).collect();
    let others = lib.items.iter().filter_map(|item| match item {
        LibItem::Pin(pin) => Some(pin),
        _ => None,
    });
    let others = others
        .filter(|pin| pin.body_style == 0 || symbol.body_style == 0 || pin.body_style == symbol.body_style)
        .filter(|pin| !numbers.contains(pin.number.as_str()))
        .map(|lib_pin| child(pin(lib_pin, lib_pin.uuid, ""), lib_pin.unit, lib_pin.body_style, false));
    placed.iter().map(|(placed, lib_pin)| child(pin(lib_pin, placed.uuid, &placed.alt), lib_pin.unit, lib_pin.body_style, false)).chain(others).collect()
}

pub(super) fn symbol(symbol: &Symbol, lib: Option<&LibSymbol>, path: &KiidPath, human_readable: String) -> Option<Any> {
    let instance = symbol.instance(path)?;
    let orientation = symbol.transform.orientation();
    let angle = match orientation & !(SYM_MIRROR_X | SYM_MIRROR_Y) {
        SYM_ORIENT_90 => st::SchematicSymbolOrientation::Sso90,
        SYM_ORIENT_180 => st::SchematicSymbolOrientation::Sso180,
        SYM_ORIENT_270 => st::SchematicSymbolOrientation::Sso270,
        _ => st::SchematicSymbolOrientation::Sso0,
    };
    let mut reference_field = mandatory(&symbol.fields, FieldId::Reference)?;
    if let Some(text) = &mut reference_field.text {
        text.text = instance.reference.clone();
    }
    let attributes = st::SchematicSymbolAttributes {
        exclude_from_simulation: symbol.excluded_from_sim,
        exclude_from_bill_of_materials: symbol.excluded_from_bom,
        exclude_from_board: symbol.excluded_from_board,
        exclude_from_position_files: symbol.excluded_from_pos_files,
        do_not_populate: symbol.dnp,
    };
    let variants = instance.variants.values().map(|variant| st::SchematicSymbolVariant {
        name: variant.name.clone(),
        description: None,
        attributes: Some(st::SchematicSymbolAttributes {
            exclude_from_simulation: variant.excluded_from_sim,
            exclude_from_bill_of_materials: variant.excluded_from_bom,
            exclude_from_board: variant.excluded_from_board,
            exclude_from_position_files: variant.excluded_from_pos_files,
            do_not_populate: variant.dnp,
        }),
        fields: variant.fields.clone(),
    });
    let definition = lib.map(|lib| {
        let mut definition = definition(lib);
        definition.id = pack::lib_id(&if symbol.lib_name.is_empty() { symbol.lib_id.clone() } else { LibId::parse(&symbol.lib_name).unwrap_or_default() });
        definition.items.extend(pins(symbol, lib, instance.unit));
        definition
    });
    Some(pack_any(&st::SchematicSymbolInstance {
        id: pack_kiid(symbol.uuid),
        path: Some(pack::sheet_path(path, human_readable)),
        position: pack::vector(symbol.position),
        transform: Some(st::SchematicSymbolTransform {
            orientation: angle as i32,
            mirror_x: orientation & SYM_MIRROR_X != 0,
            mirror_y: orientation & SYM_MIRROR_Y != 0,
        }),
        locked: locked_state(false),
        definition,
        reference_field: Some(reference_field),
        value_field: mandatory(&symbol.fields, FieldId::Value),
        footprint_field: mandatory(&symbol.fields, FieldId::Footprint),
        datasheet_field: mandatory(&symbol.fields, FieldId::Datasheet),
        description_field: mandatory(&symbol.fields, FieldId::Description),
        attributes: Some(attributes),
        unit: Some(st::SchematicSymbolUnit { unit: instance.unit }),
        body_style: lib.filter(|lib| lib.is_multi_body_style()).map(|_| st::SchematicSymbolBodyStyle { style: symbol.body_style }),
        show_pin_names: Some(lib.is_some_and(|lib| lib.show_pin_names)),
        show_pin_numbers: Some(lib.is_some_and(|lib| lib.show_pin_numbers)),
        pin_name_offset: pack::distance(symbol.pin_name_offset),
        variants: Some(st::SchematicSymbolVariants { variants: variants.collect() }),
        user_fields: pack::user_fields(&symbol.fields),
        fields_autoplaced: symbol.fields_autoplaced,
        lib_id: (!symbol.lib_name.is_empty())
            .then(|| LibId::parse(&symbol.lib_name).unwrap_or_default())
            .and_then(|id| pack::lib_id(&id)),
    }))
}
