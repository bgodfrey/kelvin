// Port of KiCad 10.0.8 common/properties/property_mgr.cpp and the PROPERTY_MANAGER registrations of the item classes.

pub mod acc_board;
pub mod acc_eda;
pub mod acc_generator;
pub(crate) mod acc_image;
pub mod acc_padstack;
pub mod acc_pcb;
pub mod acc_sch;
pub mod acc_sch_symbol;
pub mod acc_shape;
pub mod acc_table;
pub mod access;
pub mod core;
pub mod effects;
pub mod enums;
pub mod field_justify;
pub mod item;
pub mod pred;
pub mod single;
pub mod symbol_view;
pub mod tables;
pub mod units;
pub mod value;
pub mod via_validators;
pub mod walk;

pub use core::{Class, Listed, Property};
pub use item::{Cx, ItemMut, ItemRef, Kind, NetStyle};
pub use value::{Choices, CoordType, Display, PropError, Value, ValueKind};

pub(crate) mod prelude {
    pub use super::core::{
        Class, HIDE_DESIGN_EDITORS, HIDE_LIBRARY_EDITORS, HIDE_PROPERTIES_MANAGER, HIDE_RULES_EDITOR, Property,
    };
    pub use super::item::{Cx, ItemRef};
    pub use super::value::{Choices, CoordType, Display, Validator, ValueKind as K};

    pub const D: Property = Property::DEFAULT;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerLimit {
    Enabled,
    EnabledCopper,
}

pub fn layer_limit(owner: &str, name: &str) -> Option<LayerLimit> {
    match (owner, name) {
        ("BOARD_ITEM" | "PCB_SHAPE", "Layer") => Some(LayerLimit::Enabled),
        ("BOARD_CONNECTED_ITEM" | "PCB_TUNING_PATTERN", "Layer")
        | ("PAD" | "PCB_VIA", "Bottom Backdrill Must-Cut" | "Top Backdrill Must-Cut")
        | ("PCB_VIA", "Layer Top" | "Layer Bottom") => Some(LayerLimit::EnabledCopper),
        _ => None,
    }
}

pub fn all_classes() -> &'static [&'static Class] {
    tables::ALL
}

pub fn class_by_name(name: &str) -> Option<&'static Class> {
    all_classes().iter().copied().find(|class| class.name == name)
}

pub fn rules_editor_names() -> std::collections::BTreeSet<String> {
    all_classes()
        .iter()
        .copied()
        .filter(|class| !class.name.starts_with("SCH_") && !matches!(class.name, "LIB_SYMBOL" | "SYMBOL"))
        .flat_map(core::listed_properties)
        .filter(|listed| !listed.prop.is_hidden_from(core::HIDE_RULES_EDITOR))
        .map(|listed| listed.prop.name.replace(' ', "_"))
        .collect()
}

fn class_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Footprint => "FOOTPRINT",
        Kind::Pad => "PAD",
        Kind::PcbShape => "PCB_SHAPE",
        Kind::PcbText => "PCB_TEXT",
        Kind::PcbField => "PCB_FIELD",
        Kind::PcbTextBox => "PCB_TEXTBOX",
        Kind::PcbTableCell => "PCB_TABLECELL",
        Kind::PcbTable => "PCB_TABLE",
        Kind::PcbTrack => "PCB_TRACK",
        Kind::PcbArc => "PCB_ARC",
        Kind::PcbVia => "PCB_VIA",
        Kind::Zone => "ZONE",
        Kind::DimAligned => "PCB_DIM_ALIGNED",
        Kind::DimOrthogonal => "PCB_DIM_ORTHOGONAL",
        Kind::DimRadial => "PCB_DIM_RADIAL",
        Kind::DimLeader => "PCB_DIM_LEADER",
        Kind::DimCenter => "PCB_DIM_CENTER",
        Kind::PcbGroup => "PCB_GROUP",
        Kind::ReferenceImage => "PCB_REFERENCE_IMAGE",
        Kind::Barcode => "PCB_BARCODE",
        Kind::Target => "PCB_TARGET",
        Kind::TuningPattern => "PCB_TUNING_PATTERN",
        Kind::Point => "PCB_POINT",
        Kind::SchSymbol => "SCH_SYMBOL",
        Kind::SchPin | Kind::SchSymbolPin => "SCH_PIN",
        Kind::SchField => "SCH_FIELD",
        Kind::SchLabel => "SCH_LABEL",
        Kind::SchGlobalLabel => "SCH_GLOBALLABEL",
        Kind::SchHierLabel => "SCH_HIERLABEL",
        Kind::SchDirectiveLabel => "SCH_DIRECTIVE_LABEL",
        Kind::SchLine => "SCH_LINE",
        Kind::SchJunction => "SCH_JUNCTION",
        Kind::SchNoConnect => "SCH_NO_CONNECT",
        Kind::SchBusWireEntry => "SCH_BUS_WIRE_ENTRY",
        Kind::SchBusBusEntry => "SCH_BUS_BUS_ENTRY",
        Kind::SchShape => "SCH_SHAPE",
        Kind::SchText => "SCH_TEXT",
        Kind::SchTextBox => "SCH_TEXTBOX",
        Kind::SchTableCell => "SCH_TABLECELL",
        Kind::SchTable => "SCH_TABLE",
        Kind::SchSheet => "SCH_SHEET",
        Kind::SchSheetPin => "SCH_SHEET_PIN",
        Kind::SchBitmap => "SCH_BITMAP",
        Kind::SchRuleArea => "SCH_RULE_AREA",
        Kind::SchGroup => "SCH_GROUP",
        Kind::LibSymbol => "LIB_SYMBOL",
    }
}

pub fn class_of(kind: Kind) -> Option<&'static Class> {
    class_by_name(class_name(kind))
}

pub fn properties(kind: Kind) -> Vec<Listed> {
    class_of(kind).map(core::listed_properties).unwrap_or_default()
}

pub fn groups(kind: Kind) -> Vec<&'static str> {
    class_of(kind).map(core::group_display_order).unwrap_or_default()
}

pub fn find(kind: Kind, name: &str) -> Option<Listed> {
    properties(kind).into_iter().find(|listed| listed.prop.name.eq_ignore_ascii_case(name))
}

pub fn available(cx: &Cx, item: &ItemRef) -> Vec<Listed> {
    let Some(class) = class_of(item.kind()) else { return Vec::new() };
    properties(item.kind()).into_iter().filter(|listed| core::is_available(class, listed, cx, item)).collect()
}

pub fn named(kind: Kind, name: &str) -> Vec<Listed> {
    properties(kind).into_iter().filter(|l| l.prop.name.eq_ignore_ascii_case(name)).collect()
}

pub fn find_for(cx: &Cx, item: &ItemRef, name: &str) -> Option<Listed> {
    find_in(cx, item, &named(item.kind(), name))
}

pub fn find_in(cx: &Cx, item: &ItemRef, named: &[Listed]) -> Option<Listed> {
    let class = class_of(item.kind())?;
    named.iter().copied().find(|l| core::is_available(class, l, cx, item)).or_else(|| named.first().copied())
}

pub fn get(cx: &Cx, item: &ItemRef, name: &str) -> Result<Value, PropError> {
    get_named(cx, item, name, &named(item.kind(), name))
}

pub fn get_named(cx: &Cx, item: &ItemRef, name: &str, named: &[Listed]) -> Result<Value, PropError> {
    let listed = find_in(cx, item, named).ok_or_else(|| PropError::NoSuchProperty(name.to_string()))?;
    let class = class_of(item.kind()).expect("a listed property has a class");
    if !core::is_available(class, &listed, cx, item) {
        return Err(PropError::NotAvailable);
    }
    match core::accessor_of(&listed).map(|a| a.get) {
        Some(get) => get(cx, item),
        None => Err(PropError::SetterIncomplete("the getter is not ported")),
    }
}

pub fn set(cx: &Cx, item: &mut ItemMut, name: &str, value: Value) -> Result<(), PropError> {
    let named = named(item.kind(), name);
    set_named(cx, item, name, &named, value)
}

pub fn set_named(cx: &Cx, item: &mut ItemMut, name: &str, named: &[Listed], value: Value) -> Result<(), PropError> {
    let kind = item.kind();
    let view = item.as_ref();
    let listed = find_in(cx, &view, named).ok_or_else(|| PropError::NoSuchProperty(name.to_string()))?;
    let class = class_of(kind).expect("a listed property has a class");
    let prop = listed.prop;
    if !core::is_available(class, &listed, cx, &view) {
        return Err(PropError::NotAvailable);
    }
    if !core::is_writable(class, &listed, cx, &view) {
        return Err(PropError::ReadOnly);
    }
    if !prop.kind.accepts(&value) {
        return Err(PropError::WrongType { expected: prop.kind });
    }
    if let (ValueKind::Enum(Choices::Fixed(choices)), Value::Enum(v)) = (prop.kind, &value) && !choices.iter().any(|(c, _)| c == v) {
        return Err(PropError::NotAChoice(*v));
    }
    if let Some(validator) = prop.validator {
        validator.check(cx, &view, &value)?;
    }
    let set = core::accessor_of(&listed).and_then(|a| a.set).expect("a writable property has a setter");
    set(cx, item, value)
}

pub(crate) fn net_classes(settings: &crate::project::project_file::NetSettings) -> crate::sch::connectivity::netclass::NetClasses {
    let assignments = settings
        .netclass_assignments
        .iter()
        .map(|(net, names)| (net.clone(), names.iter().cloned().collect::<std::collections::BTreeSet<String>>()))
        .collect();
    crate::sch::connectivity::netclass::NetClasses::new(settings, assignments)
}

pub fn net_class_names(nets: &[String], settings: &crate::project::project_file::NetSettings) -> Vec<String> {
    let classes = net_classes(settings);
    nets.iter().map(|net| classes.effective_name(net)).collect()
}

pub fn incomplete() -> Vec<(&'static str, &'static str, &'static str)> {
    let mut out = Vec::new();
    for class in all_classes() {
        for prop in class.props {
            match access::accessor(class.name, prop.name) {
                None => out.push((class.name, prop.name, "getter and setter not ported")),
                Some(a) if !a.incomplete.is_empty() => out.push((class.name, prop.name, a.incomplete)),
                Some(a) if a.set.is_none() && !prop.read_only => out.push((class.name, prop.name, "setter not ported")),
                Some(_) => {}
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;
