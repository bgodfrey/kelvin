// Port of KiCad 10.0.8 common/eda_item.cpp, common/eda_text.cpp, common/eda_shape.cpp: the getters and setters of EDA_ITEM, EDA_TEXT and EDA_SHAPE.

use crate::font::{HAlign, VAlign};
use crate::pcb::trigo::EdaAngle;

use super::access::*;
use super::core::Accessor;
use super::item::{ItemMut, ItemRef};
use super::value::Value;

pub fn accessor(class: &str, name: &str) -> Option<Accessor> {
    match class {
        "EDA_ITEM" => eda_item(name),
        "EDA_TEXT" => eda_text(name),
        "EDA_SHAPE" => super::acc_shape::accessor(name),
        _ => None,
    }
}

fn eda_item(name: &str) -> Option<Accessor> {
    match name {
        "Type" => read_only(|_, i| Ok(Value::Enum(kicad_t(i)))),
        _ => None,
    }
}

pub fn kicad_t(item: &ItemRef) -> i32 {
    use super::item::Kind::*;
    match item.kind() {
        Footprint => 3,
        Pad => 4,
        PcbShape => 5,
        ReferenceImage => 6,
        PcbField => 7,
        TuningPattern => 8,
        PcbText => 9,
        PcbTextBox => 10,
        PcbTable => 11,
        PcbTableCell => 12,
        PcbTrack => 13,
        PcbVia => 14,
        PcbArc => 15,
        Barcode => 18,
        DimAligned => 19,
        DimLeader => 20,
        DimCenter => 21,
        DimRadial => 22,
        DimOrthogonal => 23,
        Target => 24,
        Zone => 25,
        PcbGroup => 28,
        Point => 30,
        LibSymbol => 50,
        SchShape => 51,
        SchField => 52,
        SchText => 53,
        SchTextBox => 54,
        SchPin | SchSymbolPin => 55,
        SchJunction => 57,
        SchNoConnect => 58,
        SchBusWireEntry => 59,
        SchBusBusEntry => 60,
        SchLine => 61,
        SchBitmap => 62,
        SchTable => 63,
        SchTableCell => 64,
        SchLabel => 65,
        SchGlobalLabel => 66,
        SchHierLabel => 67,
        SchRuleArea => 68,
        SchDirectiveLabel => 69,
        SchSymbol => 70,
        SchGroup => 71,
        SchSheetPin => 72,
        SchSheet => 73,
    }
}

fn edit_text(item: &mut ItemMut, pcb: impl FnOnce(&mut crate::pcb::text::EdaText), sch: impl FnOnce(&mut crate::sch::common::EdaText)) -> Done {
    match text_mut(item) {
        TextMut::Pcb(t) => {
            pcb(t);
            t.render_cache = None;
        }
        TextMut::Sch(t) => sch(t),
    }
    Ok(())
}

fn eda_text(name: &str) -> Option<Accessor> {
    match name {
        "Orientation" => read_write(
            |_, i| {
                Ok(Value::Double(match text_ref(i) {
                    TextRef::Pcb(t) => t.angle.degrees(),
                    TextRef::Sch(t) => t.angle,
                }))
            },
            |_, i, v| {
                let degrees = double(v);
                match text_mut(i) {
                    TextMut::Pcb(t) => t.set_text_angle(EdaAngle(degrees)),
                    TextMut::Sch(t) => t.angle = degrees,
                }
                Ok(())
            },
        ),
        "Text" => read_write(
            |_, i| {
                Ok(Value::Str(match text_ref(i) {
                    TextRef::Pcb(t) => t.text.clone(),
                    TextRef::Sch(t) => t.text.clone(),
                }))
            },
            |_, i, v| {
                let text = string(v);
                match text_mut(i) {
                    TextMut::Pcb(t) => {
                        if t.text != text {
                            t.text = text;
                            t.render_cache = None;
                        }
                    }
                    TextMut::Sch(t) => t.text = text,
                }
                Ok(())
            },
        ),
        "Font" => read_write(
            |_, i| {
                Ok(Value::Str(match text_ref(i) {
                    TextRef::Pcb(t) if t.font_name.is_empty() => "KiCad Font".to_string(),
                    TextRef::Pcb(t) => t.font_name.clone(),
                    TextRef::Sch(t) if t.font.is_empty() => "Default Font".to_string(),
                    TextRef::Sch(t) => t.font.clone(),
                }))
            },
            |_, i, v| {
                let font = string(v);
                match text_mut(i) {
                    TextMut::Pcb(t) => {
                        t.font_name = if font == "KiCad Font" { String::new() } else { crate::font::resolved_font_name(&font, t.bold, t.italic) };
                        t.render_cache = None;
                    }
                    TextMut::Sch(t) => {
                        t.font = if font == "Default Font" { String::new() } else { crate::font::resolved_font_name(&font, t.bold, t.italic) };
                    }
                }
                Ok(())
            },
        ),
        "Auto Thickness" => read_write(
            |_, i| {
                Ok(Value::Bool(match text_ref(i) {
                    TextRef::Pcb(t) => t.stroke_width == 0,
                    TextRef::Sch(t) => t.thickness == 0,
                }))
            },
            |_, i, v| {
                let auto = boolean(v);
                match text_mut(i) {
                    TextMut::Pcb(t) => {
                        if (t.stroke_width == 0) != auto {
                            t.stroke_width = if auto { 0 } else { t.effective_pen_width() };
                            t.render_cache = None;
                        }
                    }
                    TextMut::Sch(t) => {
                        if (t.thickness == 0) != auto {
                            t.thickness = if auto { 0 } else { crate::sch::plot::eda_text::effective_text_pen_width(t, 0) };
                        }
                    }
                }
                Ok(())
            },
        ),
        "Thickness" => read_write(
            |_, i| {
                Ok(Value::Int(match text_ref(i) {
                    TextRef::Pcb(t) if t.stroke_width == 0 => t.effective_pen_width(),
                    TextRef::Pcb(t) => t.stroke_width,
                    TextRef::Sch(t) => t.thickness,
                }))
            },
            |_, i, v| {
                let value = int(v);
                edit_text(i, |t| t.stroke_width = value, |t| t.thickness = value)
            },
        ),
        "Italic" => read_write(
            |_, i| Ok(Value::Bool(match text_ref(i) {
                TextRef::Pcb(t) => t.italic,
                TextRef::Sch(t) => t.italic,
            })),
            |_, i, v| {
                let value = boolean(v);
                edit_text(i, |t| t.italic = value, |t| t.italic = value)
            },
        ),
        "Bold" => read_write(
            |_, i| Ok(Value::Bool(match text_ref(i) {
                TextRef::Pcb(t) => t.bold,
                TextRef::Sch(t) => t.bold,
            })),
            |_, i, v| {
                let value = boolean(v);
                edit_text(i, |t| t.bold = value, |t| t.bold = value)
            },
        ),
        "Mirrored" => read_write(
            |_, i| Ok(Value::Bool(match text_ref(i) {
                TextRef::Pcb(t) => t.mirrored,
                TextRef::Sch(t) => t.mirrored,
            })),
            |_, i, v| {
                let value = boolean(v);
                edit_text(i, |t| t.mirrored = value, |t| t.mirrored = value)
            },
        ),
        "Visible" => read_write(
            |_, i| Ok(Value::Bool(match text_ref(i) {
                TextRef::Pcb(t) => t.visible,
                TextRef::Sch(t) => t.visible,
            })),
            |_, i, v| {
                let value = boolean(v);
                edit_text(i, |t| t.visible = value, |t| t.visible = value)
            },
        ),
        "Width" => read_write(
            |_, i| Ok(Value::Int(match text_ref(i) {
                TextRef::Pcb(t) => t.size.x,
                TextRef::Sch(t) => t.size.x,
            })),
            |_, i, v| {
                let value = int(v);
                edit_text(i, |t| t.size.x = crate::pcb::text::clamp_text_size(value), |t| t.size.x = clamp_sch_text_size(value))
            },
        ),
        "Height" => read_write(
            |_, i| Ok(Value::Int(match text_ref(i) {
                TextRef::Pcb(t) => t.size.y,
                TextRef::Sch(t) => t.size.y,
            })),
            |_, i, v| {
                let value = int(v);
                edit_text(i, |t| t.size.y = crate::pcb::text::clamp_text_size(value), |t| t.size.y = clamp_sch_text_size(value))
            },
        ),
        "Horizontal Justification" => read_write(
            |_, i| Ok(Value::Enum(match text_ref(i) {
                TextRef::Pcb(t) => t.h_align as i32,
                TextRef::Sch(t) => t.h_align as i32,
            })),
            |_, i, v| {
                let value = int(v);
                edit_text(i, |t| t.h_align = HAlign::from_value(value), |t| t.h_align = HAlign::from_value(value))
            },
        ),
        "Vertical Justification" => read_write(
            |_, i| Ok(Value::Enum(match text_ref(i) {
                TextRef::Pcb(t) => t.v_align as i32,
                TextRef::Sch(t) => t.v_align as i32,
            })),
            |_, i, v| {
                let value = int(v);
                edit_text(i, |t| t.v_align = VAlign::from_value(value), |t| t.v_align = VAlign::from_value(value))
            },
        ),
        "Color" => read_write(
            |_, i| {
                let color = match text_ref(i) {
                    TextRef::Sch(t) => t.color,
                    TextRef::Pcb(t) => t.color,
                };
                Ok(Value::Color(color))
            },
            |_, i, v| {
                let Value::Color(color) = v else { wrong_item() };
                match text_mut(i) {
                    TextMut::Sch(t) => t.color = color,
                    TextMut::Pcb(t) => t.color = color,
                }
                Ok(())
            },
        ),
        "Hyperlink" => read_write(
            |_, i| {
                Ok(Value::Str(match text_ref(i) {
                    TextRef::Sch(t) => t.hyperlink.clone(),
                    TextRef::Pcb(t) => t.hyperlink.clone(),
                }))
            },
            |_, i, v| {
                let link = string(v);
                match text_mut(i) {
                    TextMut::Sch(t) => t.hyperlink = link,
                    TextMut::Pcb(t) => t.hyperlink = link,
                }
                Ok(())
            },
        ),
        _ => None,
    }
}
