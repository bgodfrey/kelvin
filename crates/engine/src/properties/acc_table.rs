// Port of KiCad 10.0.8 pcbnew/pcb_table.cpp, pcbnew/pcb_tablecell.cpp, eeschema/sch_table.cpp, eeschema/sch_tablecell.cpp: the getters and setters of PCB_TABLE, PCB_TABLECELL, SCH_TABLE and SCH_TABLECELL.

use crate::geom::V2;
use crate::pcb::shape::{LineStyle, StrokeColor};
use crate::sch::common::{Color, FillType};

use super::access::*;
use super::core::Accessor;
use super::effects::Effect;
use super::item::{ItemMut, ItemRef};
use super::value::Value;

fn pcb_color(color: StrokeColor) -> Value {
    Value::Color(Color { r: f64::from(color.r) / 255.0, g: f64::from(color.g) / 255.0, b: f64::from(color.b) / 255.0, a: color.a })
}

fn to_pcb_color(value: Value) -> StrokeColor {
    let Value::Color(c) = value else { wrong_item() };
    StrokeColor { r: (c.r * 255.0).round() as i32, g: (c.g * 255.0).round() as i32, b: (c.b * 255.0).round() as i32, a: c.a }
}

fn sch_color(value: Value) -> Color {
    let Value::Color(color) = value else { wrong_item() };
    color
}

fn pcb_table<'a>(item: &'a ItemRef) -> &'a crate::pcb::table::Table {
    match item {
        ItemRef::PcbTable(t) => t,
        _ => wrong_item(),
    }
}

fn pcb_table_mut<'a>(item: &'a mut ItemMut) -> &'a mut crate::pcb::table::Table {
    match item {
        ItemMut::PcbTable(t) => t,
        _ => wrong_item(),
    }
}

fn sch_table<'a>(item: &'a ItemRef) -> &'a crate::sch::items::Table {
    match item {
        ItemRef::SchTable(t) => t,
        _ => wrong_item(),
    }
}

fn sch_table_mut<'a>(item: &'a mut ItemMut) -> &'a mut crate::sch::items::Table {
    match item {
        ItemMut::SchTable(t) => t,
        _ => wrong_item(),
    }
}

fn pcb_position(table: &crate::pcb::table::Table) -> V2 {
    table.cells.first().map_or(V2::default(), |cell| cell.textbox.shape.start)
}

fn set_pcb_position(table: &mut crate::pcb::table::Table, pos: V2) {
    let delta = pos - pcb_position(table);
    for cell in &mut table.cells {
        crate::core::pcb_item::move_text_box(&mut cell.textbox, delta);
    }
}

fn sch_position(table: &crate::sch::items::Table) -> V2 {
    table.cells.first().map_or(V2::ZERO, |cell| cell.start)
}

fn set_sch_position(table: &mut crate::sch::items::Table, pos: V2) {
    let delta = pos - sch_position(table);
    for cell in &mut table.cells {
        crate::core::sch_item::move_text_box(cell, delta);
    }
}

macro_rules! table_accessors {
    ($name:expr, $of:ident, $mut:ident, $position:ident, $set_position:ident, $color:path, $to_color:ident) => {
        match $name {
            "Start X" => read_write(|_, i| Ok(Value::Int($position($of(i)).x)), |_, i, v| {
                let table = $mut(i);
                let y = $position(table).y;
                $set_position(table, V2 { x: int(v), y });
                Ok(())
            }),
            "Start Y" => read_write(|_, i| Ok(Value::Int($position($of(i)).y)), |_, i, v| {
                let table = $mut(i);
                let x = $position(table).x;
                $set_position(table, V2 { x, y: int(v) });
                Ok(())
            }),
            "External Border" => read_write(|_, i| Ok(Value::Bool($of(i).stroke_external)), |_, i, v| {
                $mut(i).stroke_external = boolean(v);
                Ok(())
            }),
            "Header Border" => read_write(|_, i| Ok(Value::Bool($of(i).stroke_header_separator)), |_, i, v| {
                $mut(i).stroke_header_separator = boolean(v);
                Ok(())
            }),
            "Border Width" => read_write(|_, i| Ok(Value::Int($of(i).border_stroke.width)), |_, i, v| {
                $mut(i).border_stroke.width = int(v);
                Ok(())
            }),
            "Border Style" => read_write(|_, i| Ok(Value::Enum($of(i).border_stroke.style.or_solid() as i32)), |_, i, v| {
                $mut(i).border_stroke.style = LineStyle::from_value(int(v).into()).or_solid();
                Ok(())
            }),
            "Border Color" => read_write(|_, i| Ok($color($of(i).border_stroke.color)), |_, i, v| {
                $mut(i).border_stroke.color = $to_color(v);
                Ok(())
            }),
            "Row Separators" => read_write(|_, i| Ok(Value::Bool($of(i).stroke_rows)), |_, i, v| {
                $mut(i).stroke_rows = boolean(v);
                Ok(())
            }),
            "Cell Separators" => read_write(|_, i| Ok(Value::Bool($of(i).stroke_columns)), |_, i, v| {
                $mut(i).stroke_columns = boolean(v);
                Ok(())
            }),
            "Separators Width" => read_write(|_, i| Ok(Value::Int($of(i).separators_stroke.width)), |_, i, v| {
                $mut(i).separators_stroke.width = int(v);
                Ok(())
            }),
            "Separators Style" => read_write(|_, i| Ok(Value::Enum($of(i).separators_stroke.style.or_solid() as i32)), |_, i, v| {
                $mut(i).separators_stroke.style = LineStyle::from_value(int(v).into()).or_solid();
                Ok(())
            }),
            "Separators Color" => read_write(|_, i| Ok($color($of(i).separators_stroke.color)), |_, i, v| {
                $mut(i).separators_stroke.color = $to_color(v);
                Ok(())
            }),
            _ => None,
        }
    };
}

pub fn pcb_table_class(name: &str) -> Option<Accessor> {
    table_accessors!(name, pcb_table, pcb_table_mut, pcb_position, set_pcb_position, pcb_color, to_pcb_color)
}

pub fn sch_table_class(name: &str) -> Option<Accessor> {
    table_accessors!(name, sch_table, sch_table_mut, sch_position, set_sch_position, Value::Color, sch_color)
}

pub fn table_cell(name: &str) -> Option<Accessor> {
    match name {
        "Column Width" => read_write(|cx, _| Ok(Value::Int(cx.cell_column_width)), |cx, _, v| cx.emit(Effect::ColumnWidth(int(v)))),
        "Row Height" => read_write(|cx, _| Ok(Value::Int(cx.cell_row_height)), |cx, _, v| cx.emit(Effect::RowHeight(int(v)))),
        _ => None,
    }
}

pub fn sch_table_cell(name: &str) -> Option<Accessor> {
    fn cell<'a>(item: &'a ItemRef) -> &'a crate::sch::text::TextBox {
        match item {
            ItemRef::SchTextBox(t) => t,
            _ => wrong_item(),
        }
    }
    fn cell_mut<'a>(item: &'a mut ItemMut) -> &'a mut crate::sch::text::TextBox {
        match item {
            ItemMut::SchTextBox(t) => t,
            _ => wrong_item(),
        }
    }
    match name {
        "Background Fill" => read_write(
            |_, i| Ok(Value::Bool(matches!(cell(i).fill.kind, FillType::Outline | FillType::Color | FillType::Background))),
            |cx, i, v| {
                cell_mut(i).fill.kind = match (boolean(v), cx.in_symbol) {
                    (false, _) => FillType::None,
                    (true, true) => FillType::Outline,
                    (true, false) => FillType::Color,
                };
                Ok(())
            },
        ),
        "Background Fill Color" => read_write(|_, i| Ok(Value::Color(cell(i).fill.color)), |_, i, v| {
            cell_mut(i).fill.color = sch_color(v);
            Ok(())
        }),
        _ => table_cell(name),
    }
}
