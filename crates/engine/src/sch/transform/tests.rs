// Port of KiCad 10.0.8 qa/tests/eeschema/test_ee_item.cpp (Rotate, RotateTextRoundTrip, MirrorHorizontally,
// MirrorVertically) with qa/qa_utils/eda_item_test_utils.h.

use super::*;
use crate::core::sch_item::{move_item, position};
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::sch::bounding_box::{self as bbox, DrawingSettings};
use crate::sch::common::unescape_string;
use crate::sch::field::Field;
use crate::sch::items::{Junction, LineLayer, NoConnect, RuleArea};
use crate::sch::screen::SchItem;
use crate::sch::text::{Text, TextBoxLayer};

const XSTEP: i32 = 1_000_000;
const YSTEP: i32 = 500_000;

fn settings() -> DrawingSettings {
    DrawingSettings::default()
}

fn shown(field: &Field) -> String {
    bbox::field_shown_text(field, &field.text.text)
}

fn item_bbox(item: &SchItem) -> Box2I {
    let settings = settings();
    match item {
        SchItem::Symbol(symbol) => bbox::symbol_bbox(symbol, None, settings.max_error, &shown),
        SchItem::Sheet(sheet) => bbox::sheet_bbox(sheet, &settings, &shown),
        SchItem::Junction(junction) => bbox::junction_bbox(junction, &settings),
        SchItem::NoConnect(no_connect) => bbox::no_connect_bbox(no_connect, &settings),
        SchItem::BusEntry(entry) => bbox::bus_entry_bbox(entry, &settings),
        SchItem::Line(line) => bbox::line_bbox(line, &settings),
        SchItem::Shape(shape) => bbox::shape_bbox(shape, settings.max_error),
        SchItem::RuleArea(area) => bbox::shape_bbox(&area.polyline, settings.max_error),
        SchItem::Text(text) => bbox::text_bbox(&text.text, &unescape_string(&text.text.text)),
        SchItem::Label(label) => bbox::label_bbox(label, &unescape_string(&label.text.text), &settings, &shown),
        SchItem::TextBox(text_box) => bbox::text_box_bbox(text_box, settings.max_error),
        SchItem::Table(table) => bbox::table_bbox(table, settings.max_error),
        SchItem::Bitmap(_) | SchItem::Group(_) => unreachable!("the test does not instantiate it"),
    }
}

fn rotate_item(item: &mut SchItem, centre: V2, ccw: bool) {
    let settings = settings();
    match item {
        SchItem::Symbol(symbol) => symbol_rotate(symbol, centre, ccw),
        SchItem::Sheet(sheet) => sheet_rotate(sheet, centre, ccw, &settings),
        SchItem::Junction(junction) => point_rotate(&mut junction.position, centre, ccw),
        SchItem::NoConnect(no_connect) => point_rotate(&mut no_connect.position, centre, ccw),
        SchItem::BusEntry(entry) => bus_entry_rotate(entry, centre, ccw),
        SchItem::Line(line) => line_rotate(line, centre, ccw, true, true),
        SchItem::Shape(shape) => shape_rotate(shape, centre, ccw),
        SchItem::RuleArea(area) => shape_rotate(&mut area.polyline, centre, ccw),
        SchItem::Text(text) => text_rotate(&mut text.text, centre, ccw),
        SchItem::Label(label) => {
            let shown = unescape_string(&label.text.text);
            label_rotate(label, centre, ccw, &shown, &settings);
        }
        SchItem::TextBox(text_box) => text_box_rotate(text_box, centre, ccw),
        SchItem::Table(table) => table_rotate(table, centre, ccw),
        SchItem::Bitmap(_) | SchItem::Group(_) => unreachable!("the test does not instantiate it"),
    }
}

fn mirror_item(item: &mut SchItem, centre: i32, direction: FlipDirection) {
    match item {
        SchItem::Symbol(symbol) => symbol_mirror(symbol, centre, direction),
        SchItem::Sheet(sheet) => sheet_mirror(sheet, centre, direction),
        SchItem::Junction(junction) => point_mirror(&mut junction.position, centre, direction),
        SchItem::NoConnect(no_connect) => point_mirror(&mut no_connect.position, centre, direction),
        SchItem::BusEntry(entry) => bus_entry_mirror(entry, centre, direction),
        SchItem::Line(line) => line_mirror(line, centre, direction, true, true),
        SchItem::Shape(shape) => shape_mirror(shape, centre, direction),
        SchItem::RuleArea(area) => shape_mirror(&mut area.polyline, centre, direction),
        SchItem::Text(text) => text_mirror(&mut text.text, centre, direction),
        SchItem::Label(label) => label_mirror(label, centre, direction),
        SchItem::TextBox(text_box) => text_box_mirror(text_box, centre, direction),
        SchItem::Table(_) => {}
        SchItem::Bitmap(_) | SchItem::Group(_) => unreachable!("the test does not instantiate it"),
    }
}

fn instances() -> Vec<SchItem> {
    let mut rule_area = Shape::new(ShapeKind::Poly, Kiid::random());
    rule_area.points = vec![V2::new(20000, 20000), V2::new(22000, 20000), V2::new(22000, 22000), V2::new(20000, 22000)];
    let mut text = Text::new(Kiid::random());
    text.text.text = "test text".to_string();
    let mut text_box = TextBox::new(TextBoxLayer::Notes, Kiid::random());
    text_box.text.text = "test textbox".to_string();
    let mut table = Table::new(1000);
    table.column_count = 2;
    table.cells = (0..4).map(|_| TextBox::new_cell(Kiid::random())).collect();
    let mut local = Label::new(LabelKind::Local);
    local.text.text = "test label".to_string();
    let mut sheet = Sheet::new();
    sheet.size = V2::new(crate::sch::format::mils_to_iu(500.0), crate::sch::format::mils_to_iu(150.0));
    sheet_autoplace_fields(&mut sheet, &settings());
    vec![
        SchItem::Junction(Junction { position: V2::ZERO, diameter: 0, color: Default::default(), uuid: Kiid::random() }),
        SchItem::NoConnect(NoConnect { position: V2::ZERO, uuid: Kiid::random() }),
        SchItem::BusEntry(BusEntry::new()),
        SchItem::Line(Line { layer: LineLayer::Notes, start: V2::ZERO, end: V2::ZERO, stroke: crate::sch::common::Stroke::new(0, crate::sch::common::LineStyle::Default), uuid: Kiid::random() }),
        SchItem::RuleArea(RuleArea { polyline: rule_area, excluded_from_sim: false, excluded_from_bom: false, excluded_from_board: false, dnp: false }),
        SchItem::Shape(Shape::new(ShapeKind::Arc, Kiid::random())),
        SchItem::Text(text),
        SchItem::TextBox(text_box),
        SchItem::TextBox(TextBox::new_cell(Kiid::random())),
        SchItem::Table(table),
        SchItem::Label(local),
        SchItem::Label(Label::new(LabelKind::Directive)),
        SchItem::Label(Label::new(LabelKind::Global)),
        SchItem::Label(Label::new(LabelKind::Hierarchical)),
        SchItem::Symbol(Symbol::new()),
        SchItem::Sheet(sheet),
    ]
}

fn without_autoplace(item: &mut SchItem) {
    match item {
        SchItem::Symbol(symbol) => symbol.fields_autoplaced = false,
        SchItem::Sheet(sheet) => sheet.fields_autoplaced = false,
        SchItem::Label(label) => label.fields_autoplaced = false,
        _ => {}
    }
}

fn compare_items(item: &SchItem, original: &SchItem, context: &str) {
    assert_eq!(position(item), position(original), "{context}: position");
    let (a, b) = (item_bbox(item), item_bbox(original));
    assert_eq!((a.top(), a.left(), a.bottom(), a.right()), (b.top(), b.left(), b.bottom(), b.right()), "{context}: bounding box");
}

fn iterate(item: &SchItem, callback: impl Fn(&SchItem, V2, &str)) {
    for pos_x in (-XSTEP..=XSTEP).step_by(XSTEP as usize) {
        for pos_y in (-YSTEP..=YSTEP).step_by(YSTEP as usize) {
            for ref_x in (-XSTEP..=XSTEP).step_by(XSTEP as usize) {
                for ref_y in (-YSTEP..=YSTEP).step_by(YSTEP as usize) {
                    let mut placed = item.clone();
                    let at = position(&placed).unwrap_or(V2::ZERO);
                    move_item(&mut placed, V2::new(pos_x, pos_y) - at);
                    let context = format!("{} at {pos_x} {pos_y}, reference {ref_x} {ref_y}", crate::core::sch_item::kind(item));
                    callback(&placed, V2::new(ref_x, ref_y), &context);
                }
            }
        }
    }
}

#[test]
fn rotate() {
    for item in instances() {
        iterate(&item, |original, reference, context| {
            let mut item = original.clone();
            without_autoplace(&mut item);
            for _ in 0..4 {
                rotate_item(&mut item, reference, false);
            }
            compare_items(&item, original, context);
        });
    }
}

#[test]
fn rotate_sheet_pin() {
    let mut sheet = Sheet::new();
    sheet.position = V2::new(50_000, 100_000);
    sheet.size = V2::new(500_000, 1_000_000);
    let mut pin = sheet.new_pin("test aPin");
    sheet.constrain_on_edge(&mut pin, V2::new(sheet.position.x, sheet.position.y + 400_000));
    let original = pin.clone();
    let centre = bbox::sheet_body_bbox(&sheet, &settings()).center();
    for _ in 0..4 {
        sheet_pin_rotate(&sheet, &mut pin, centre, false);
    }
    assert_eq!(pin.text.pos, original.text.pos);
    let (a, b) = (bbox::sheet_pin_bbox(&pin, &settings()), bbox::sheet_pin_bbox(&original, &settings()));
    assert_eq!((a.top(), a.left(), a.bottom(), a.right()), (b.top(), b.left(), b.bottom(), b.right()));
}

#[test]
fn rotate_text_round_trip() {
    let text_pos = V2::new(1000, 2000);
    let reference = V2::new(5000, 7000);
    for h_justify in [HAlign::Left, HAlign::Right] {
        let mut text = EdaText::new("test text");
        text.pos = text_pos;
        text.angle = 0.0;
        text.h_align = h_justify;
        text_rotate(&mut text, reference, false);
        text_rotate(&mut text, reference, true);
        assert_eq!(text.angle, 0.0);
        assert_eq!(text.h_align, h_justify);
        assert_eq!(text.pos, text_pos);
    }
}

fn mirror_twice(direction: FlipDirection) {
    for item in instances() {
        iterate(&item, |original, reference, context| {
            let mut item = original.clone();
            without_autoplace(&mut item);
            let centre = match direction {
                FlipDirection::LeftRight => reference.x,
                FlipDirection::TopBottom => reference.y,
            };
            mirror_item(&mut item, centre, direction);
            mirror_item(&mut item, centre, direction);
            compare_items(&item, original, context);
        });
    }
}

#[test]
fn transform_mirror_twice_cases() {
    let cases: [(&str, fn()); 2] = [
        ("mirror_horizontally", || {
            mirror_twice(FlipDirection::LeftRight);
        }),
        ("mirror_vertically", || {
            mirror_twice(FlipDirection::TopBottom);
        }),
    ];
    crate::test_ref::run_cases(&cases);
}

