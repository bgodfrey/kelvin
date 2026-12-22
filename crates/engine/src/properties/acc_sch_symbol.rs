// Port of KiCad 10.0.8 unit, body style, private, locked: the getters and setters of SCH_ITEM, SCH_SYMBOL, SYMBOL, LIB_SYMBOL and SCH_PIN (eeschema/sch_item.cpp, sch_symbol.cpp, symbol.cpp, lib_symbol.cpp, sch_pin.cpp).

use crate::sch::common::KiidPath;
use crate::sch::connectivity::design::ref_des_prefix;
use crate::sch::field::FieldId;
use crate::sch::format::mils_to_iu;
use crate::sch::lib_symbol::{LibItem, LibSymbol, Pin, PinOrientation, PinShape, PinType, PowerKind};
use crate::sch::plot::{inverse_transform, transform_coordinate};
use crate::sch::symbol::{SYM_MIRROR_X, SYM_MIRROR_Y, SYM_ORIENT_0, SYM_ORIENT_90, SYM_ORIENT_180, SYM_ORIENT_270, Symbol, SymbolInstance, SymbolPin};

use crate::geom::V2;

use super::access::*;
use super::core::Accessor;
use super::effects::Effect;
use super::item::{Cx, ItemMut, ItemRef};
use super::value::{PropError, Value};

const ALL_UNITS: &str = "All units";
const ALL_BODY_STYLES: &str = "All body styles";

fn item_unit(item: &ItemRef) -> i32 {
    match item {
        ItemRef::SchText(t) => t.unit,
        ItemRef::SchTextBox(t) => t.unit,
        ItemRef::SchShape(s) => s.unit,
        ItemRef::SchPin(p) => p.unit,
        ItemRef::SchSymbolPin(_) => 0,
        _ => 0,
    }
}

fn item_body_style(item: &ItemRef) -> i32 {
    match item {
        ItemRef::SchText(t) => t.body_style,
        ItemRef::SchTextBox(t) => t.body_style,
        ItemRef::SchShape(s) => s.body_style,
        ItemRef::SchPin(p) => p.body_style,
        _ => 0,
    }
}

const NO_UNIT: &str = "the unit and body style of a placed pin, which the model does not keep";

fn set_item_unit(item: &mut ItemMut, unit: i32) -> Done {
    match item {
        ItemMut::SchText(t) => t.unit = unit,
        ItemMut::SchTextBox(t) => t.unit = unit,
        ItemMut::SchShape(s) => s.unit = unit,
        ItemMut::SchPin(p) => p.unit = unit,
        _ if unit != 0 => return unported(NO_UNIT),
        _ => {}
    }
    Ok(())
}

fn set_item_body_style(item: &mut ItemMut, body_style: i32) -> Done {
    match item {
        ItemMut::SchText(t) => t.body_style = body_style,
        ItemMut::SchTextBox(t) => t.body_style = body_style,
        ItemMut::SchShape(s) => s.body_style = body_style,
        ItemMut::SchPin(p) => p.body_style = body_style,
        _ if body_style != 0 => return unported(NO_UNIT),
        _ => {}
    }
    Ok(())
}

fn item_private(item: &ItemRef) -> bool {
    match item {
        ItemRef::SchText(t) => t.private,
        ItemRef::SchTextBox(t) => t.private,
        ItemRef::SchField(f) => f.private,
        ItemRef::SchShape(s) => s.private,
        _ => false,
    }
}

fn set_item_private(item: &mut ItemMut, private: bool) -> Done {
    match item {
        ItemMut::SchText(t) => t.private = private,
        ItemMut::SchTextBox(t) => t.private = private,
        ItemMut::SchField(f) => f.private = private,
        ItemMut::SchShape(s) => s.private = private,
        _ if private => return unported("the private flag of an item that no file stores"),
        _ => {}
    }
    Ok(())
}

pub fn sch_item(name: &str) -> Option<Accessor> {
    match name {
        "Locked" => read_write(|_, _| Ok(Value::Bool(false)), |_, _, _| Ok(())),
        "Unit" => read_write(
            |cx, i| {
                let unit = item_unit(i);
                Ok(Value::Str(if unit == 0 { ALL_UNITS.to_string() } else { cx.symbol.map(|s| s.unit_display_name(unit)).unwrap_or_default() }))
            },
            |cx, i, v| {
                let name = string(v);
                if name == ALL_UNITS {
                    return set_item_unit(i, 0);
                }
                let Some(symbol) = cx.symbol else { return Ok(()) };
                match (1..=symbol.unit_count).find(|&unit| symbol.unit_display_name(unit) == name) {
                    Some(unit) => set_item_unit(i, unit),
                    None => Ok(()),
                }
            },
        ),
        "Body Style" => read_write(
            |cx, i| {
                let style = item_body_style(i);
                Ok(Value::Str(if style == 0 {
                    ALL_BODY_STYLES.to_string()
                } else {
                    cx.symbol.map(|s| s.body_style_description(style)).unwrap_or_default()
                }))
            },
            |cx, i, v| {
                let name = string(v);
                if name == ALL_BODY_STYLES {
                    return set_item_body_style(i, 0);
                }
                let Some(symbol) = cx.symbol else { return Ok(()) };
                match [1, 2].into_iter().find(|&style| symbol.body_style_description(style) == name) {
                    Some(style) => set_item_body_style(i, style),
                    None => Ok(()),
                }
            },
        ),
        "Private" => read_write(|_, i| Ok(Value::Bool(item_private(i))), |_, i, v| set_item_private(i, boolean(v))),
        _ => None,
    }
}

fn symbol_of<'a>(item: &'a ItemRef) -> &'a Symbol {
    match item {
        ItemRef::SchSymbol(s) => s,
        _ => wrong_item(),
    }
}

fn symbol_mut<'a>(item: &'a mut ItemMut) -> &'a mut Symbol {
    match item {
        ItemMut::SchSymbol(s) => s,
        _ => wrong_item(),
    }
}

fn current_path(cx: &Cx) -> KiidPath {
    cx.sheet_path.cloned().unwrap_or_default()
}

fn reference_of(cx: &Cx, symbol: &Symbol) -> String {
    let path = current_path(cx);
    let mut reference = symbol.instances.iter().find(|i| i.path == path).map(|i| i.reference.clone()).unwrap_or_default();
    if reference.is_empty() {
        let text = symbol.fields.iter().find(|f| f.id == FieldId::Reference).map(|f| f.text.text.as_str()).unwrap_or_default();
        reference = text.to_string();
    }
    if reference.is_empty() {
        reference = format!("{}?", ref_des_prefix(&symbol.prefix));
    }
    reference
}

fn reference_error(reference: &str) -> Option<String> {
    if reference.is_empty() {
        return Some("The value of the field cannot be empty.".to_string());
    }
    let mut found = Vec::new();
    for (c, name) in [('\r', "carriage return"), ('\n', "line feed"), ('\t', "tab"), (' ', "space")] {
        if reference.contains(c) {
            found.push(name);
        }
    }
    if !found.is_empty() {
        let joined = match found.len() {
            1 => found[0].to_string(),
            2 => format!("{} or {}", found[0], found[1]),
            n => format!("{}, or {}", found[..n - 1].join(", "), found[n - 1]),
        };
        return Some(format!("The reference designator cannot contain {joined} character(s)."));
    }
    if reference.contains("${") {
        return Some("The reference designator cannot contain text variable references.".to_string());
    }
    if ref_des_prefix(reference).is_empty() {
        return Some("References must start with a letter.".to_string());
    }
    None
}

fn add_instance(symbol: &mut Symbol, path: KiidPath, reference: String, unit: i32) {
    let mut instance = SymbolInstance::new(path);
    instance.reference = reference;
    instance.unit = unit;
    symbol.add_hierarchical_reference(instance);
}

fn set_reference(cx: &Cx, symbol: &mut Symbol, reference: String) {
    let path = current_path(cx);
    match symbol.instances.iter_mut().find(|i| i.path == path) {
        Some(instance) => instance.reference = reference.clone(),
        None => {
            let unit = symbol.unit;
            add_instance(symbol, path, reference.clone(), unit);
        }
    }
    symbol.field_mut(FieldId::Reference).set_text(&reference);
    let prefix = ref_des_prefix(&reference);
    symbol.prefix = if prefix.is_empty() { "U".to_string() } else { prefix.to_string() };
}

fn unit_selection(cx: &Cx, symbol: &Symbol) -> i32 {
    let path = current_path(cx);
    symbol.instances.iter().find(|i| i.path == path).map_or(symbol.unit, |i| i.unit)
}

fn set_unit_selection(cx: &Cx, symbol: &mut Symbol, unit: i32) {
    let path = current_path(cx);
    match symbol.instances.iter_mut().find(|i| i.path == path) {
        Some(instance) => instance.unit = unit,
        None => {
            let reference = format!("{}?", ref_des_prefix(&symbol.prefix));
            add_instance(symbol, path, reference, unit);
        }
    }
}

pub(crate) fn set_transform_orientation(symbol: &mut Symbol, orientation: i32) {
    let before = symbol.transform;
    symbol.transform.set_orientation(orientation);
    let after = symbol.transform;
    for field in &mut symbol.fields {
        let relative = transform_coordinate(&inverse_transform(&before), field.text.pos - symbol.position);
        field.text.pos = transform_coordinate(&after, relative) + symbol.position;
    }
}

fn orientation_prop(symbol: &Symbol) -> i32 {
    match symbol.transform.orientation() & !(SYM_MIRROR_X | SYM_MIRROR_Y) {
        SYM_ORIENT_90 => 1,
        SYM_ORIENT_180 => 2,
        SYM_ORIENT_270 => 3,
        _ => 0,
    }
}

fn mirror(symbol: &Symbol, bit: i32) -> bool {
    symbol.transform.orientation() & bit != 0
}

fn set_mirror(symbol: &mut Symbol, bit: i32, on: bool) {
    let mut orientation = symbol.transform.orientation();
    if on {
        orientation |= bit;
    } else {
        orientation &= !bit;
    }
    set_transform_orientation(symbol, orientation);
}

fn part_description(cx: &Cx) -> String {
    cx.part.and_then(|p| p.field(FieldId::Description)).map(|f| f.text.text.clone()).unwrap_or_default()
}

pub fn sch_symbol(name: &str) -> Option<Accessor> {
    macro_rules! flag {
        ($field:ident) => {
            read_write(|_, i| Ok(Value::Bool(symbol_of(i).$field)), |_, i, v| {
                symbol_mut(i).$field = boolean(v);
                Ok(())
            })
        };
    }
    match name {
        "Position X" => read_write(|_, i| Ok(Value::Int(symbol_of(i).position.x)), |_, i, v| {
            let symbol = symbol_mut(i);
            symbol.move_by(V2::new(int(v) - symbol.position.x, 0));
            Ok(())
        }),
        "Position Y" => read_write(|_, i| Ok(Value::Int(symbol_of(i).position.y)), |_, i, v| {
            let symbol = symbol_mut(i);
            symbol.move_by(V2::new(0, int(v) - symbol.position.y));
            Ok(())
        }),
        "Orientation" => read_write(|_, i| Ok(Value::Enum(orientation_prop(symbol_of(i)))), |_, i, v| {
            let symbol = symbol_mut(i);
            let angle = match int(v) {
                1 => SYM_ORIENT_90,
                2 => SYM_ORIENT_180,
                3 => SYM_ORIENT_270,
                _ => SYM_ORIENT_0,
            };
            let mirroring = symbol.transform.orientation() & (SYM_MIRROR_X | SYM_MIRROR_Y);
            set_transform_orientation(symbol, angle | mirroring);
            Ok(())
        }),
        "Mirror X" => read_write(|_, i| Ok(Value::Bool(mirror(symbol_of(i), SYM_MIRROR_X))), |_, i, v| {
            set_mirror(symbol_mut(i), SYM_MIRROR_X, boolean(v));
            Ok(())
        }),
        "Mirror Y" => read_write(|_, i| Ok(Value::Bool(mirror(symbol_of(i), SYM_MIRROR_Y))), |_, i, v| {
            set_mirror(symbol_mut(i), SYM_MIRROR_Y, boolean(v));
            Ok(())
        }),
        "Reference" => read_write(
            |cx, i| Ok(Value::Str(reference_of(cx, symbol_of(i)))),
            |cx, i, v| {
                let reference = string(v);
                if let Some(message) = reference_error(&reference) {
                    return Err(PropError::Invalid(message));
                }
                set_reference(cx, symbol_mut(i), reference);
                Ok(())
            },
        ),
        "Value" => read_write(
            |_, i| Ok(Value::Str(symbol_of(i).fields.iter().find(|f| f.id == FieldId::Value).map(|f| f.text.text.clone()).unwrap_or_default())),
            |_, i, v| {
                if let Some(f) = symbol_mut(i).fields.iter_mut().find(|f| f.id == FieldId::Value) {
                    f.text.text = string(v);
                }
                Ok(())
            },
        ),
        "Library Link" => read_only(|_, i| Ok(Value::Str(symbol_of(i).lib_id.format()))),
        "Library Description" => read_only(|cx, _| Ok(Value::Str(part_description(cx)))),
        "Keywords" => read_only(|cx, _| Ok(Value::Str(cx.part.map(|p| p.keywords.clone()).unwrap_or_default()))),
        "Unit" => read_write(|cx, i| Ok(Value::Int(unit_selection(cx, symbol_of(i)))), |cx, i, v| {
            let unit = int(v);
            let symbol = symbol_mut(i);
            set_unit_selection(cx, symbol, unit);
            symbol.unit = unit;
            Ok(())
        }),
        "Body Style" => read_write(
            |cx, i| {
                let style = symbol_of(i).body_style;
                Ok(Value::Str(cx.symbol.map_or_else(|| "?".to_string(), |s| s.body_style_description(style))))
            },
            |cx, i, v| {
                let name = string(v);
                let Some(view) = cx.symbol else { return Ok(()) };
                let symbol = symbol_mut(i);
                if let Some(style) = (1..=view.body_style_count).find(|&style| view.body_style_description(style) == name) {
                    if style != symbol.body_style {
                        symbol.body_style = style;
                        symbol.update_pins(cx.part);
                    }
                }
                Ok(())
            },
        ),
        "Exclude From Simulation" => flag!(excluded_from_sim),
        "Exclude From Bill of Materials" => flag!(excluded_from_bom),
        "Exclude From Board" => flag!(excluded_from_board),
        "Exclude From Position Files" => flag!(excluded_from_pos_files),
        "Do not Populate" => flag!(dnp),
        _ => None,
    }
}

fn show_pin_numbers(cx: &Cx, item: &ItemRef) -> bool {
    match item {
        ItemRef::LibSymbol(s) => s.show_pin_numbers,
        ItemRef::SchSymbol(_) => cx.part.is_some_and(|p| p.show_pin_numbers),
        _ => wrong_item(),
    }
}

fn show_pin_names(cx: &Cx, item: &ItemRef) -> bool {
    match item {
        ItemRef::LibSymbol(s) => s.show_pin_names,
        ItemRef::SchSymbol(_) => cx.part.is_some_and(|p| p.show_pin_names),
        _ => wrong_item(),
    }
}

pub fn symbol_class(name: &str) -> Option<Accessor> {
    match name {
        "Show Pin Number" | "Pin numbers" => read_write(
            |cx, i| Ok(Value::Bool(show_pin_numbers(cx, i))),
            |cx, i, v| match i {
                ItemMut::LibSymbol(s) => {
                    s.show_pin_numbers = boolean(v);
                    Ok(())
                }
                ItemMut::SchSymbol(symbol) if cx.part.is_some() => cx.emit(Effect::PartShowPinNumbers { lib_name: symbol.sch_symbol_library_name(), show: boolean(v) }),
                _ => Ok(()),
            },
        ),
        "Show Pin Name" | "Pin names" => read_write(
            |cx, i| Ok(Value::Bool(show_pin_names(cx, i))),
            |cx, i, v| match i {
                ItemMut::LibSymbol(s) => {
                    s.show_pin_names = boolean(v);
                    Ok(())
                }
                ItemMut::SchSymbol(symbol) if cx.part.is_some() => cx.emit(Effect::PartShowPinNames { lib_name: symbol.sch_symbol_library_name(), show: boolean(v) }),
                _ => Ok(()),
            },
        ),
        "Pin Name Position Offset" => read_write(
            |_, i| match i {
                ItemRef::LibSymbol(s) => Ok(Value::Int(s.pin_name_offset)),
                ItemRef::SchSymbol(s) => Ok(Value::Int(s.pin_name_offset)),
                _ => wrong_item(),
            },
            |_, i, v| {
                match i {
                    ItemMut::LibSymbol(s) => s.pin_name_offset = int(v),
                    ItemMut::SchSymbol(s) => s.pin_name_offset = int(v),
                    _ => wrong_item(),
                }
                Ok(())
            },
        ),
        _ => None,
    }
}

fn lib_of<'a>(item: &'a ItemRef) -> &'a LibSymbol {
    match item {
        ItemRef::LibSymbol(s) => s,
        _ => wrong_item(),
    }
}

fn lib_mut<'a>(item: &'a mut ItemMut) -> &'a mut LibSymbol {
    match item {
        ItemMut::LibSymbol(s) => s,
        _ => wrong_item(),
    }
}

fn lib_field(id: FieldId) -> Option<Accessor> {
    macro_rules! field {
        ($id:expr) => {
            read_write(
                |_, i| Ok(Value::Str(lib_of(i).field($id).map(|f| f.text.text.clone()).unwrap_or_default())),
                |_, i, v| {
                    lib_mut(i).field_mut($id).map(|f| f.set_text(&string(v)));
                    Ok(())
                },
            )
        };
    }
    match id {
        FieldId::Reference => field!(FieldId::Reference),
        FieldId::Value => field!(FieldId::Value),
        FieldId::Footprint => field!(FieldId::Footprint),
        _ => field!(FieldId::Datasheet),
    }
}

pub fn lib_symbol(name: &str) -> Option<Accessor> {
    macro_rules! flag {
        ($field:ident) => {
            read_write(|_, i| Ok(Value::Bool(lib_of(i).$field)), |_, i, v| {
                lib_mut(i).$field = boolean(v);
                Ok(())
            })
        };
    }
    match name {
        "Reference" => lib_field(FieldId::Reference),
        "Value" => lib_field(FieldId::Value),
        "Footprint" => lib_field(FieldId::Footprint),
        "Datasheet" => lib_field(FieldId::Datasheet),
        "Keywords" => read_write(|_, i| Ok(Value::Str(lib_of(i).keywords.clone())), |_, i, v| {
            lib_mut(i).keywords = string(v);
            Ok(())
        }),
        "Define as Power Symbol" => read_write(|_, i| Ok(Value::Bool(lib_of(i).power != PowerKind::Normal)), |_, i, v| {
            lib_mut(i).power = if boolean(v) { PowerKind::Global } else { PowerKind::Normal };
            Ok(())
        }),
        "Define as Local Power Symbol" => read_write(|_, i| Ok(Value::Bool(lib_of(i).power == PowerKind::Local)), |_, i, v| {
            let symbol = lib_mut(i);
            symbol.power = if boolean(v) {
                PowerKind::Local
            } else if symbol.power != PowerKind::Normal {
                PowerKind::Global
            } else {
                PowerKind::Normal
            };
            Ok(())
        }),
        "Place Pin Names Inside" => read_write(|_, i| Ok(Value::Bool(lib_of(i).pin_name_offset != 0)), |_, i, v| {
            let symbol = lib_mut(i);
            let inside = boolean(v);
            if inside && symbol.pin_name_offset == 0 {
                symbol.pin_name_offset = mils_to_iu(crate::sch::common::DEFAULT_PIN_NAME_OFFSET_MILS);
            } else if !inside {
                symbol.pin_name_offset = 0;
            }
            Ok(())
        }),
        "Exclude from Simulation" => flag!(excluded_from_sim),
        "Exclude from Board" => flag!(excluded_from_board),
        "Exclude from Bill of Materials" => flag!(excluded_from_bom),
        "Exclude from Position Files" => flag!(excluded_from_pos_files),
        "Number of Symbol Units" => read_write(|_, i| Ok(Value::Int(lib_of(i).unit_count)), |_, i, v| {
            let count = int(v);
            if count < 1 {
                return Err(PropError::TooSmall { actual: count.to_string(), minimum: "1".to_string() });
            }
            lib_mut(i).set_unit_count(count, true);
            Ok(())
        }),
        "Units are Interchangeable" => read_write(|_, i| Ok(Value::Bool(!lib_of(i).units_locked)), |_, i, v| {
            lib_mut(i).units_locked = !boolean(v);
            Ok(())
        }),
        "Body Styles" => read_write(
            |_, i| {
                let symbol = lib_of(i);
                Ok(Value::Str(super::symbol_view::SymbolView::of(symbol).body_style_description(1)))
            },
            |_, _, _| Ok(()),
        ),
        _ => None,
    }
}

const PIN_TYPES: [PinType; 12] = [
    PinType::Input,
    PinType::Output,
    PinType::Bidi,
    PinType::TriState,
    PinType::Passive,
    PinType::Nic,
    PinType::Unspecified,
    PinType::PowerIn,
    PinType::PowerOut,
    PinType::OpenCollector,
    PinType::OpenEmitter,
    PinType::Nc,
];

const PIN_SHAPES: [PinShape; 9] = [
    PinShape::Line,
    PinShape::Inverted,
    PinShape::Clock,
    PinShape::InvertedClock,
    PinShape::InputLow,
    PinShape::ClockLow,
    PinShape::OutputLow,
    PinShape::FallingEdgeClock,
    PinShape::NonLogic,
];

const PIN_ORIENTATIONS: [PinOrientation; 4] = [PinOrientation::Right, PinOrientation::Left, PinOrientation::Up, PinOrientation::Down];

fn pin_of<'a>(item: &'a ItemRef) -> &'a Pin {
    match item {
        ItemRef::SchPin(p) => p,
        _ => wrong_item(),
    }
}

fn pin_mut<'a>(item: &'a mut ItemMut) -> &'a mut Pin {
    match item {
        ItemMut::SchPin(p) => p,
        _ => wrong_item(),
    }
}

fn library_pin<'a>(cx: &Cx<'a>, pin: &SymbolPin) -> Option<&'a Pin> {
    match cx.part?.items.get(pin.lib_pin?)? {
        LibItem::Pin(p) => Some(p),
        _ => None,
    }
}

fn alternate<'a>(cx: &Cx<'a>, pin: &SymbolPin) -> Option<&'a crate::sch::lib_symbol::PinAlt> {
    if pin.alt.is_empty() {
        return None;
    }
    library_pin(cx, pin)?.alternates.get(&pin.alt)
}

fn pin_type(cx: &Cx, item: &ItemRef) -> i32 {
    match item {
        ItemRef::SchPin(p) => p.kind as i32,
        ItemRef::SchSymbolPin(sp) if !sp.alt.is_empty() => alternate(cx, sp).map_or(PinType::Unspecified as i32, |a| a.kind as i32),
        ItemRef::SchSymbolPin(sp) => library_pin(cx, sp).map_or(PinType::Unspecified as i32, |p| p.kind as i32),
        _ => wrong_item(),
    }
}

fn pin_shape(cx: &Cx, item: &ItemRef) -> i32 {
    match item {
        ItemRef::SchPin(p) => p.shape as i32,
        ItemRef::SchSymbolPin(sp) if !sp.alt.is_empty() => alternate(cx, sp).map_or(PinShape::Line as i32, |a| a.shape as i32),
        ItemRef::SchSymbolPin(sp) => library_pin(cx, sp).map_or(PinShape::Line as i32, |p| p.shape as i32),
        _ => wrong_item(),
    }
}

fn pin_orientation(cx: &Cx, item: &ItemRef) -> i32 {
    match item {
        ItemRef::SchPin(p) => p.orientation as i32,
        ItemRef::SchSymbolPin(sp) => library_pin(cx, sp).map_or(PinOrientation::Right as i32, |p| p.orientation as i32),
        _ => wrong_item(),
    }
}

fn pin_length(cx: &Cx, item: &ItemRef) -> i32 {
    match item {
        ItemRef::SchPin(p) => p.length,
        ItemRef::SchSymbolPin(sp) => library_pin(cx, sp).map_or(0, |p| p.length),
        _ => wrong_item(),
    }
}

pub fn sch_pin(name: &str) -> Option<Accessor> {
    match name {
        "Pin Name" => read_write(
            |_, i| match i {
                ItemRef::SchPin(p) => Ok(Value::Str(p.name.clone())),
                ItemRef::SchSymbolPin(p) => Ok(Value::Str(p.base_name.clone())),
                _ => wrong_item(),
            },
            |_, i, v| {
                match i {
                    ItemMut::SchPin(p) => p.name = string(v),
                    ItemMut::SchSymbolPin(p) => p.base_name = string(v),
                    _ => {}
                }
                Ok(())
            },
        ),
        "Pin Number" => read_write(
            |_, i| match i {
                ItemRef::SchPin(p) => Ok(Value::Str(p.number.clone())),
                ItemRef::SchSymbolPin(p) => Ok(Value::Str(p.number.clone())),
                _ => wrong_item(),
            },
            |_, i, v| {
                match i {
                    ItemMut::SchPin(p) => p.number = string(v),
                    ItemMut::SchSymbolPin(p) => p.number = string(v),
                    _ => {}
                }
                Ok(())
            },
        ),
        "Electrical Type" => read_write(|cx, i| Ok(Value::Enum(pin_type(cx, i))), |_, i, v| {
            pin_mut(i).kind = PIN_TYPES[int(v) as usize];
            Ok(())
        }),
        "Graphic Style" => read_write(|cx, i| Ok(Value::Enum(pin_shape(cx, i))), |_, i, v| {
            pin_mut(i).shape = PIN_SHAPES[int(v) as usize];
            Ok(())
        }),
        "Position X" => read_write(|_, i| Ok(Value::Int(pin_of(i).position.x)), |_, i, v| {
            pin_mut(i).position.x = int(v);
            Ok(())
        }),
        "Position Y" => read_write(|_, i| Ok(Value::Int(pin_of(i).position.y)), |_, i, v| {
            pin_mut(i).position.y = int(v);
            Ok(())
        }),
        "Orientation" => read_write(|cx, i| Ok(Value::Enum(pin_orientation(cx, i))), |_, i, v| {
            pin_mut(i).orientation = PIN_ORIENTATIONS[int(v) as usize];
            Ok(())
        }),
        "Length" => read_write(|cx, i| Ok(Value::Int(pin_length(cx, i))), |_, i, v| {
            let pin = pin_mut(i);
            let length = int(v);
            let change = pin.length - length;
            let (dx, dy) = match pin.orientation {
                PinOrientation::Right => (change, 0),
                PinOrientation::Left => (-change, 0),
                PinOrientation::Up => (0, -change),
                PinOrientation::Down => (0, change),
            };
            pin.position.x += dx;
            pin.position.y += dy;
            pin.length = length;
            Ok(())
        }),
        "Name Text Size" => read_write(|_, i| Ok(Value::Int(pin_of(i).name_text_size)), |_, i, v| {
            pin_mut(i).name_text_size = int(v);
            Ok(())
        }),
        "Number Text Size" => read_write(|_, i| Ok(Value::Int(pin_of(i).number_text_size)), |_, i, v| {
            pin_mut(i).number_text_size = int(v);
            Ok(())
        }),
        "Visible" => read_write(|_, i| Ok(Value::Bool(pin_of(i).visible)), |_, i, v| {
            pin_mut(i).visible = boolean(v);
            Ok(())
        }),
        _ => None,
    }
}
