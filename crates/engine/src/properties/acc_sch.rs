// Port of KiCad 10.0.8 eeschema/sch_item.cpp, sch_symbol.cpp, sch_field.cpp, sch_line.cpp, sch_junction.cpp, sch_sheet.cpp, sch_text.cpp, sch_textbox.cpp, sch_bitmap.cpp, sch_group.cpp, sch_pin.cpp and the library symbol: the getters and setters of the schematic classes.

use crate::geom::V2;
use crate::sch::common::Color;
use crate::sch::common::{FillType, HAlign, LineStyle, VAlign};
use crate::geom::util::ki_round;
use crate::sch::field::FieldId;
use crate::sch::format::mils_to_iu;
use crate::sch::items::{BusEntry, Line, LineLayer, RuleArea};
use crate::sch::label::{Label, LabelKind, LabelShape};

use super::access::*;
use super::field_justify;
use super::core::Accessor;
use super::effects::{Effect, LabelOrigin};
use super::acc_sch_symbol::{lib_symbol, sch_item, sch_pin, sch_symbol, symbol_class};
use super::item::{ItemMut, ItemRef};
use super::value::Value;

pub fn accessor(class: &str, name: &str) -> Option<Accessor> {
    match class {
        "SCH_ITEM" => sch_item(name),
        "SCH_SYMBOL" => sch_symbol(name),
        "SCH_FIELD" => sch_field(name),
        "SCH_TEXT" | "SCH_TEXTBOX" if name == "Text Size" => text_size(),
        "SCH_TEXTBOX" => sch_textbox(name),
        "SCH_TABLE" => super::acc_table::sch_table_class(name),
        "SCH_TABLECELL" => super::acc_table::sch_table_cell(name),
        "SCH_LINE" => sch_line(name),
        "SCH_JUNCTION" => sch_junction(name),
        "SCH_SHEET" => sch_sheet(name),
        "SCH_BITMAP" => sch_bitmap(name).or_else(|| super::acc_image::image(name)),
        "SCH_BUS_ENTRY_BASE" => bus_entry(name),
        "SCH_LABEL_BASE" => label_base(name),
        "SCH_DIRECTIVE_LABEL" => directive_label(name),
        "SCH_SHAPE" => sch_shape(name),
        "SCH_RULE_AREA" => rule_area(name),
        "SCH_GROUP" | "EDA_GROUP" if name == "Name" => sch_group_name(),
        "SCH_PIN" => sch_pin(name),
        "LIB_SYMBOL" => lib_symbol(name),
        "SYMBOL" => symbol_class(name),
        _ => None,
    }
}

fn rgba(color: Color) -> Value {
    Value::Color(color)
}

fn color(value: Value) -> Color {
    match value {
        Value::Color(color) => color,
        _ => panic!("the property value is not a colour"),
    }
}

fn text_size() -> Option<Accessor> {
    read_write(
        |_, i| match text_ref(i) {
            TextRef::Sch(t) => Ok(Value::Int(t.size.x)),
            TextRef::Pcb(_) => wrong_item(),
        },
        |_, i, v| {
            if let TextMut::Sch(t) = text_mut(i) {
                let size = clamp_sch_text_size(int(v));
                t.size = V2 { x: size, y: size };
            }
            Ok(())
        },
    )
}

fn sch_field(name: &str) -> Option<Accessor> {
    match name {
        "Show Field Name" => read_write(
            |_, i| match i {
                ItemRef::SchField(f) => Ok(Value::Bool(f.show_name)),
                _ => wrong_item(),
            },
            |_, i, v| {
                if let ItemMut::SchField(f) = i {
                    f.show_name = boolean(v);
                }
                Ok(())
            },
        ),
        "Allow Autoplacement" => read_write(
            |_, i| match i {
                ItemRef::SchField(f) => Ok(Value::Bool(f.can_autoplace)),
                _ => wrong_item(),
            },
            |_, i, v| {
                if let ItemMut::SchField(f) = i {
                    f.can_autoplace = boolean(v);
                }
                Ok(())
            },
        ),
        "Text Size" => text_size(),
        "Horizontal Justification" => read_write(
            |cx, i| match i {
                ItemRef::SchField(f) => Ok(Value::Enum(field_justify::effective_horiz(f, &cx.owner) as i32)),
                _ => wrong_item(),
            },
            |cx, i, v| {
                if let ItemMut::SchField(f) = i {
                    let align = HAlign::from_value(int(v));
                    field_justify::set_effective_horiz(f, &cx.owner, align);
                }
                Ok(())
            },
        ),
        "Vertical Justification" => read_write(
            |cx, i| match i {
                ItemRef::SchField(f) => Ok(Value::Enum(field_justify::effective_vert(f, &cx.owner) as i32)),
                _ => wrong_item(),
            },
            |cx, i, v| {
                if let ItemMut::SchField(f) = i {
                    let align = VAlign::from_value(int(v));
                    field_justify::set_effective_vert(f, &cx.owner, align);
                }
                Ok(())
            },
        ),
        _ => None,
    }
}

fn sch_textbox(name: &str) -> Option<Accessor> {
    match name {
        "Margin Left" => textbox_margin(0),
        "Margin Top" => textbox_margin(1),
        "Margin Right" => textbox_margin(2),
        "Margin Bottom" => textbox_margin(3),
        "Text Size" => text_size(),
        _ => None,
    }
}

fn textbox_margin(side: usize) -> Option<Accessor> {
    match side {
        0 => read_write(|_, i| margin_of(i, 0), |_, i, v| set_margin(i, 0, int(v))),
        1 => read_write(|_, i| margin_of(i, 1), |_, i, v| set_margin(i, 1, int(v))),
        2 => read_write(|_, i| margin_of(i, 2), |_, i, v| set_margin(i, 2, int(v))),
        _ => read_write(|_, i| margin_of(i, 3), |_, i, v| set_margin(i, 3, int(v))),
    }
}

fn margin_of(item: &ItemRef, side: usize) -> Result<Value, super::value::PropError> {
    match item {
        ItemRef::SchTextBox(t) => Ok(Value::Int(t.margins[side])),
        _ => wrong_item(),
    }
}

fn set_margin(item: &mut ItemMut, side: usize, value: i32) -> Done {
    if let ItemMut::SchTextBox(t) = item {
        t.margins[side] = value;
    }
    Ok(())
}

fn line_of<'a>(item: &'a ItemRef) -> &'a Line {
    match item {
        ItemRef::SchLine(l) => l,
        _ => wrong_item(),
    }
}

fn line_mut<'a>(item: &'a mut ItemMut) -> &'a mut Line {
    match item {
        ItemMut::SchLine(l) => l,
        _ => wrong_item(),
    }
}

fn sch_line(name: &str) -> Option<Accessor> {
    match name {
        "Start X" => read_write(|_, i| Ok(Value::Int(line_of(i).start.x)), |_, i, v| {
            line_mut(i).start.x = int(v);
            Ok(())
        }),
        "Start Y" => read_write(|_, i| Ok(Value::Int(line_of(i).start.y)), |_, i, v| {
            line_mut(i).start.y = int(v);
            Ok(())
        }),
        "End X" => read_write(|_, i| Ok(Value::Int(line_of(i).end.x)), |_, i, v| {
            line_mut(i).end.x = int(v);
            Ok(())
        }),
        "End Y" => read_write(|_, i| Ok(Value::Int(line_of(i).end.y)), |_, i, v| {
            line_mut(i).end.y = int(v);
            Ok(())
        }),
        "Length" => read_write(
            |_, i| {
                let l = line_of(i);
                let (dx, dy) = (f64::from(l.end.x) - f64::from(l.start.x), f64::from(l.end.y) - f64::from(l.start.y));
                Ok(Value::Double(dx.hypot(dy)))
            },
            |_, i, v| {
                let line = line_mut(i);
                let length = double(v).max(0.0);
                let (dx, dy) = (f64::from(line.end.x) - f64::from(line.start.x), f64::from(line.end.y) - f64::from(line.start.y));
                let current = dx.hypot(dy);
                line.end = if current <= 0.0 {
                    V2 { x: line.start.x + ki_round(length), y: line.start.y }
                } else {
                    let scale = length / current;
                    V2 { x: line.start.x + ki_round(dx * scale), y: line.start.y + ki_round(dy * scale) }
                };
                Ok(())
            },
        ),
        "Line Style" => read_write(
            |_, i| {
                let l = line_of(i);
                let style = if l.layer == LineLayer::Notes && l.stroke.style == LineStyle::Default { LineStyle::Solid } else { l.stroke.style };
                Ok(Value::Enum(style as i32))
            },
            |_, i, v| {
                line_mut(i).stroke.style = LineStyle::from_value(int(v).into());
                Ok(())
            },
        ),
        "Wire Style" => read_write(|_, i| Ok(Value::Enum(line_of(i).stroke.style as i32)), |_, i, v| {
            line_mut(i).stroke.style = LineStyle::from_value(int(v).into());
            Ok(())
        }),
        "Line Width" => read_write(|_, i| Ok(Value::Int(line_of(i).stroke.width)), |_, i, v| {
            line_mut(i).stroke.width = int(v);
            Ok(())
        }),
        "Color" => read_write(|_, i| Ok(rgba(line_of(i).stroke.color)), |_, i, v| {
            line_mut(i).stroke.color = color(v);
            Ok(())
        }),
        _ => None,
    }
}

fn sch_junction(name: &str) -> Option<Accessor> {
    match name {
        "Diameter" => read_write(
            |_, i| match i {
                ItemRef::SchJunction(j) => Ok(Value::Int(j.diameter)),
                _ => wrong_item(),
            },
            |_, i, v| {
                if let ItemMut::SchJunction(j) = i {
                    j.diameter = int(v);
                }
                Ok(())
            },
        ),
        "Color" => read_write(
            |_, i| match i {
                ItemRef::SchJunction(j) => Ok(rgba(j.color)),
                _ => wrong_item(),
            },
            |_, i, v| {
                if let ItemMut::SchJunction(j) = i {
                    j.color = color(v);
                }
                Ok(())
            },
        ),
        _ => None,
    }
}

fn sch_sheet(name: &str) -> Option<Accessor> {
    macro_rules! flag {
        ($field:ident) => {
            read_write(
                |_, i| match i {
                    ItemRef::SchSheet(s) => Ok(Value::Bool(s.$field)),
                    ItemRef::SchRuleArea(s) => Ok(Value::Bool(s.$field)),
                    _ => wrong_item(),
                },
                |_, i, v| {
                    match i {
                        ItemMut::SchSheet(s) => s.$field = boolean(v),
                        ItemMut::SchRuleArea(s) => s.$field = boolean(v),
                        _ => {}
                    }
                    Ok(())
                },
            )
        };
    }
    match name {
        "Sheet Name" => read_write(
            |_, i| match i {
                ItemRef::SchSheet(s) => Ok(Value::Str(s.fields.iter().find(|f| f.id == FieldId::SheetName).map(|f| f.text.text.clone()).unwrap_or_default())),
                _ => wrong_item(),
            },
            |_, i, v| {
                if let ItemMut::SchSheet(s) = i && let Some(f) = s.fields.iter_mut().find(|f| f.id == FieldId::SheetName) {
                    f.text.text = string(v);
                }
                Ok(())
            },
        ),
        "Border Width" => read_write(
            |_, i| match i {
                ItemRef::SchSheet(s) => Ok(Value::Int(s.border_width)),
                _ => wrong_item(),
            },
            |_, i, v| {
                if let ItemMut::SchSheet(s) = i {
                    s.border_width = int(v);
                }
                Ok(())
            },
        ),
        "Border Color" => read_write(
            |_, i| match i {
                ItemRef::SchSheet(s) => Ok(rgba(s.border_color)),
                _ => wrong_item(),
            },
            |_, i, v| {
                if let ItemMut::SchSheet(s) = i {
                    s.border_color = color(v);
                }
                Ok(())
            },
        ),
        "Background Color" => read_write(
            |_, i| match i {
                ItemRef::SchSheet(s) => Ok(rgba(s.background_color)),
                _ => wrong_item(),
            },
            |_, i, v| {
                if let ItemMut::SchSheet(s) = i {
                    s.background_color = color(v);
                }
                Ok(())
            },
        ),
        "Exclude From Board" => flag!(excluded_from_board),
        "Exclude From Simulation" => flag!(excluded_from_sim),
        "Exclude From Bill of Materials" => flag!(excluded_from_bom),
        "Do not Populate" => flag!(dnp),
        _ => None,
    }
}

fn sch_bitmap(name: &str) -> Option<Accessor> {
    match name {
        "Position X" => read_write(
            |_, i| match i {
                ItemRef::SchBitmap(b) => Ok(Value::Int(b.position.x)),
                _ => wrong_item(),
            },
            |_, i, v| {
                if let ItemMut::SchBitmap(b) = i {
                    b.position.x = int(v);
                }
                Ok(())
            },
        ),
        "Position Y" => read_write(
            |_, i| match i {
                ItemRef::SchBitmap(b) => Ok(Value::Int(b.position.y)),
                _ => wrong_item(),
            },
            |_, i, v| {
                if let ItemMut::SchBitmap(b) = i {
                    b.position.y = int(v);
                }
                Ok(())
            },
        ),
        _ => None,
    }
}

fn sch_group_name() -> Option<Accessor> {
    read_write(
        |_, i| match i {
            ItemRef::SchGroup(g) => Ok(Value::Str(g.name.clone())),
            ItemRef::PcbGroup(g) => Ok(Value::Str(g.name.clone())),
            _ => wrong_item(),
        },
        |_, i, v| {
            match i {
                ItemMut::SchGroup(g) => g.name = string(v),
                ItemMut::PcbGroup(g) => g.name = string(v),
                _ => {}
            }
            Ok(())
        },
    )
}

fn bus_entry_of<'a>(item: &'a ItemRef) -> &'a BusEntry {
    match item {
        ItemRef::SchBusEntry(e) => e,
        _ => wrong_item(),
    }
}

fn bus_entry_mut<'a>(item: &'a mut ItemMut) -> &'a mut BusEntry {
    match item {
        ItemMut::SchBusEntry(e) => e,
        _ => wrong_item(),
    }
}

const DEFAULT_WIRE_WIDTH_MILS: f64 = 6.0;

fn bus_entry(name: &str) -> Option<Accessor> {
    match name {
        "Wire Style" => read_write(|_, i| Ok(Value::Enum(bus_entry_of(i).stroke.style as i32)), |_, i, v| {
            bus_entry_mut(i).stroke.style = LineStyle::from_value(int(v).into());
            Ok(())
        }),
        "Line Width" => read_write(
            |cx, i| {
                let width = bus_entry_of(i).stroke.width;
                Ok(Value::Int(match cx.net_style {
                    _ if width > 0 => width,
                    Some(style) => style.wire_width,
                    None => mils_to_iu(DEFAULT_WIRE_WIDTH_MILS),
                }))
            },
            |_, i, v| {
                bus_entry_mut(i).stroke.width = int(v);
                Ok(())
            },
        ),
        "Color" => read_write(
            |cx, i| {
                let stroke = bus_entry_of(i).stroke.color;
                Ok(match cx.net_style {
                    Some(style) if stroke == Color::UNSPECIFIED => Value::Color(style.schematic_color),
                    _ => rgba(stroke),
                })
            },
            |_, i, v| {
                bus_entry_mut(i).stroke.color = color(v);
                Ok(())
            },
        ),
        _ => None,
    }
}

fn label_shape_value(shape: LabelShape) -> i32 {
    match shape {
        LabelShape::Input => 0,
        LabelShape::Output => 1,
        LabelShape::Bidi => 2,
        LabelShape::TriState => 3,
        LabelShape::Unspecified => 4,
        LabelShape::Dot => 5,
        LabelShape::Round => 6,
        LabelShape::Diamond => 7,
        LabelShape::Rectangle => 8,
    }
}

fn label_shape_from(value: i32) -> LabelShape {
    match value {
        0 => LabelShape::Input,
        1 => LabelShape::Output,
        2 => LabelShape::Bidi,
        3 => LabelShape::TriState,
        4 => LabelShape::Unspecified,
        5 => LabelShape::Dot,
        6 => LabelShape::Round,
        7 => LabelShape::Diamond,
        _ => LabelShape::Rectangle,
    }
}

fn label_of<'a>(item: &'a ItemRef) -> &'a Label {
    match item {
        ItemRef::SchLabel(l) => l,
        _ => wrong_item(),
    }
}

fn label_mut<'a>(item: &'a mut ItemMut) -> &'a mut Label {
    match item {
        ItemMut::SchLabel(l) => l,
        _ => wrong_item(),
    }
}

fn label_base(name: &str) -> Option<Accessor> {
    match name {
        "Shape" => read_write(
            |_, i| match i {
                ItemRef::SchLabel(l) => Ok(Value::Enum(label_shape_value(l.shape))),
                ItemRef::SchSheetPin(p) => Ok(Value::Enum(label_shape_value(p.shape))),
                _ => wrong_item(),
            },
            |cx, i, v| {
                let shape = label_shape_from(int(v));
                match i {
                    ItemMut::SchLabel(l) => {
                        l.shape = shape;
                        if l.kind == LabelKind::Hierarchical {
                            cx.emit(Effect::LabelShape { text: l.text.text.clone(), shape, origin: LabelOrigin::HierLabel })?;
                        }
                    }
                    ItemMut::SchSheetPin(p) => {
                        p.shape = shape;
                        cx.emit(Effect::LabelShape { text: p.text.text.clone(), shape, origin: LabelOrigin::SheetPin(None) })?;
                    }
                    _ => wrong_item(),
                }
                Ok(())
            },
        ),
        _ => None,
    }
}

fn directive_label(name: &str) -> Option<Accessor> {
    match name {
        "Shape" => read_write(|_, i| Ok(Value::Enum(label_shape_value(label_of(i).shape))), |_, i, v| {
            label_mut(i).shape = label_shape_from(int(v));
            Ok(())
        }),
        "Pin length" => read_write(|_, i| Ok(Value::Int(label_of(i).pin_length)), |_, i, v| {
            label_mut(i).pin_length = int(v);
            Ok(())
        }),
        _ => None,
    }
}

fn fill_mode_value(kind: FillType) -> i32 {
    match kind {
        FillType::None => 1,
        FillType::Outline => 2,
        FillType::Background => 3,
        FillType::Color => 4,
        FillType::Hatch => 5,
        FillType::ReverseHatch => 6,
        FillType::CrossHatch => 7,
    }
}

fn fill_mode_from(value: i32) -> FillType {
    match value {
        2 => FillType::Outline,
        3 => FillType::Background,
        4 => FillType::Color,
        5 => FillType::Hatch,
        6 => FillType::ReverseHatch,
        7 => FillType::CrossHatch,
        _ => FillType::None,
    }
}

fn sch_shape(name: &str) -> Option<Accessor> {
    match name {
        "Fill Mode" => read_write(
            |_, i| match i {
                ItemRef::SchShape(s) => Ok(Value::Enum(fill_mode_value(s.fill.kind))),
                _ => wrong_item(),
            },
            |_, i, v| {
                match i {
                    ItemMut::SchShape(s) => s.fill.kind = fill_mode_from(int(v)),
                    _ => wrong_item(),
                }
                Ok(())
            },
        ),
        _ => None,
    }
}

fn rule_area_of<'a>(item: &'a ItemRef) -> &'a RuleArea {
    match item {
        ItemRef::SchRuleArea(a) => a,
        _ => wrong_item(),
    }
}

fn rule_area_mut<'a>(item: &'a mut ItemMut) -> &'a mut RuleArea {
    match item {
        ItemMut::SchRuleArea(a) => a,
        _ => wrong_item(),
    }
}

fn rule_area(name: &str) -> Option<Accessor> {
    macro_rules! flag {
        ($field:ident) => {
            read_write(|_, i| Ok(Value::Bool(rule_area_of(i).$field)), |_, i, v| {
                rule_area_mut(i).$field = boolean(v);
                Ok(())
            })
        };
    }
    match name {
        "Exclude From Board" => flag!(excluded_from_board),
        "Exclude From Simulation" => flag!(excluded_from_sim),
        "Exclude From Bill of Materials" => flag!(excluded_from_bom),
        "Do not Populate" => flag!(dnp),
        _ => None,
    }
}
