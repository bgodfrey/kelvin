// Port of KiCad 10.0.8 eeschema/sch_shape.cpp (the property registrations).

use crate::properties::prelude::*;
use crate::sch::common::FillType;
use crate::sch::shape::ShapeKind;

pub static SCH_SHAPE: Class = Class {
    name: "SCH_SHAPE",
    bases: &["SCH_ITEM", "EDA_SHAPE"],
    props: &[
        Property { name: "Fill Mode", group: "Shape Properties", kind: K::Enum(Choices::Fixed(crate::properties::enums::FILL_T)), avail: Some(is_symbol_item), ..D },
    ],
    replaced: &[],
    masked: &[],
    avail_overrides: &[("EDA_SHAPE", "Start X", has_start_end), ("EDA_SHAPE", "Start Y", has_start_end), ("EDA_SHAPE", "End X", has_start_end), ("EDA_SHAPE", "End Y", has_start_end), ("EDA_SHAPE", "Filled", is_schematic_item), ("SCH_ITEM", "Position X", is_polygon), ("SCH_ITEM", "Position Y", is_polygon)],
    write_overrides: &[("EDA_SHAPE", "Fill Color", is_fill_color_editable)],
};

fn is_fill_color_editable(cx: &Cx, item: &ItemRef) -> bool {
    match item {
        ItemRef::SchShape(s) if cx.in_symbol => s.fill.kind == FillType::Color,
        ItemRef::SchShape(s) => matches!(s.fill.kind, FillType::Outline | FillType::Background | FillType::Color),
        _ => true,
    }
}

fn is_polygon(_: &Cx, item: &ItemRef) -> bool {
    matches!(item, ItemRef::SchShape(s) if s.kind == ShapeKind::Poly || s.is_ellipse())
}

fn has_start_end(_: &Cx, item: &ItemRef) -> bool {
    !matches!(item, ItemRef::SchShape(s) if matches!(s.kind, ShapeKind::Poly | ShapeKind::Circle) || s.is_ellipse())
}

fn is_schematic_item(cx: &Cx, item: &ItemRef) -> bool {
    matches!(item, ItemRef::SchShape(_)) && !cx.in_symbol
}

fn is_symbol_item(cx: &Cx, item: &ItemRef) -> bool {
    matches!(item, ItemRef::SchShape(_)) && cx.in_symbol
}

