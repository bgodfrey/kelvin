// Port of KiCad 10.0.8 qa/tests/eeschema/test_junction_helpers.cpp.

use std::collections::BTreeMap;

use super::*;
use crate::kiid::Kiid;
use crate::sch::common::{LineStyle, Stroke};
use crate::sch::items::{BusEntry, Line, LineLayer};
use crate::sch::screen::SchItem;
use crate::sch::sheet::{Sheet, SheetSide};

const BE_SIZE: i32 = 25400;

fn line(layer: LineLayer, start: (i32, i32), end: (i32, i32)) -> SchItem {
    let (start, end) = (V2::new(start.0, start.1), V2::new(end.0, end.1));
    SchItem::Line(Line { endings: Default::default(), layer, start, end, stroke: Stroke::new(0, LineStyle::Default), uuid: Kiid::random() })
}

fn make_wire(start: (i32, i32), end: (i32, i32)) -> SchItem {
    line(LineLayer::Wire, start, end)
}

fn make_bus(start: (i32, i32), end: (i32, i32)) -> SchItem {
    line(LineLayer::Bus, start, end)
}

fn bus_entry_at_origin() -> SchItem {
    let entry = BusEntry::new();
    assert_eq!((entry.position, entry.position + entry.size), (V2::ZERO, V2::new(BE_SIZE, BE_SIZE)));
    SchItem::BusEntry(entry)
}

fn sheet_with_right_pin_at_origin() -> SchItem {
    let mut sheet = Sheet::new();
    sheet.position = V2::new(-10 * BE_SIZE, -10 * BE_SIZE);
    sheet.size = V2::new(10 * BE_SIZE, 20 * BE_SIZE);
    let mut pin = sheet.new_pin("Pin Name");
    pin.text.pos = V2::ZERO;
    sheet.set_side(&mut pin, SheetSide::Right);
    sheet.pins.push(pin);
    let item = SchItem::Sheet(sheet);
    assert!(is_connected(&item, &BTreeMap::new(), V2::ZERO));
    item
}

fn analyze(items: &[SchItem], point: (i32, i32)) -> PointInfo {
    analyze_point(items, &BTreeMap::new(), V2::new(point.0, point.1), false)
}

#[test]
fn wires_junction_analyze_cases() {
    let cases: [(&str, fn()); 16] = [
        ("empty", || {
            assert!(!analyze(&[], (0, 0)).is_junction);
        }),
        ("single_wire_end", || {
            assert!(!analyze(&[make_wire((0, 0), (0, 100))], (0, 0)).is_junction);
        }),
        ("wire_corner", || {
            assert!(!analyze(&[make_wire((0, 0), (100, 0)), make_wire((0, 0), (0, 100))], (0, 0)).is_junction);
        }),
        ("wire_tee", || {
            let info = analyze(&[make_wire((0, 0), (100, 0)), make_wire((0, 0), (-100, 0)), make_wire((0, 0), (0, 100))], (0, 0));
            assert!(info.is_junction);
            assert!(!info.has_bus_entry);
            assert!(!info.has_bus_entry_to_multiple_wires);
        }),
        ("wire_four_way_stub_cross", || {
            let items = [make_wire((0, 0), (100, 0)), make_wire((0, 0), (-100, 0)), make_wire((0, 0), (0, 100)), make_wire((0, 0), (0, -100))];
            assert!(analyze(&items, (0, 0)).is_junction);
        }),
        ("wire_midsegment_cross", || {
            assert!(!analyze(&[make_wire((-100, 0), (100, 0)), make_wire((0, -100), (0, 100))], (0, 0)).is_junction);
        }),
        ("bus_entry_on_bus", || {
            let items = [make_bus((0, 0), (0, BE_SIZE)), bus_entry_at_origin()];
            let start = analyze(&items, (0, 0));
            assert!(!start.is_junction);
            assert!(start.has_bus_entry);
            let end = analyze(&items, (BE_SIZE, BE_SIZE));
            assert!(!end.is_junction);
            assert!(end.has_bus_entry);
            assert!(!end.has_bus_entry_to_multiple_wires);
        }),
        ("bus_entry_to_wire", || {
            let items = [bus_entry_at_origin(), make_wire((BE_SIZE, BE_SIZE), (2 * BE_SIZE, BE_SIZE))];
            let info = analyze(&items, (BE_SIZE, BE_SIZE));
            assert!(!info.is_junction);
            assert!(info.has_bus_entry);
            assert!(!info.has_bus_entry_to_multiple_wires);
        }),
        ("wire_direct_to_bus", || {
            let info = analyze(&[make_bus((0, 0), (0, BE_SIZE)), make_wire((0, 0), (BE_SIZE, 0))], (0, 0));
            assert!(!info.is_junction);
            assert!(!info.has_bus_entry);
            assert!(!info.has_bus_entry_to_multiple_wires);
        }),
        ("wire_crossing_bus", || {
            let items = [
                make_bus((0, 0), (0, -BE_SIZE)),
                make_bus((0, 0), (0, BE_SIZE)),
                make_wire((0, 0), (BE_SIZE, 0)),
                make_wire((0, 0), (-BE_SIZE, 0)),
            ];
            let info = analyze(&items, (0, 0));
            assert!(!info.is_junction);
            assert!(!info.has_bus_entry);
            assert!(!info.has_bus_entry_to_multiple_wires);
        }),
        ("wire_to_bus_entry_root", || {
            let items = [make_bus((0, 0), (0, BE_SIZE)), make_wire((0, 0), (BE_SIZE, 0)), bus_entry_at_origin()];
            let info = analyze(&items, (0, 0));
            assert!(!info.is_junction);
            assert!(info.has_bus_entry);
            assert!(!info.has_bus_entry_to_multiple_wires);
        }),
        ("wire_crossing_bus_entry_root", || {
            let items = [
                make_bus((0, 0), (0, -BE_SIZE)),
                make_bus((0, 0), (0, BE_SIZE)),
                make_wire((0, 0), (BE_SIZE, 0)),
                make_wire((0, 0), (-BE_SIZE, 0)),
                bus_entry_at_origin(),
            ];
            let info = analyze(&items, (0, 0));
            assert!(info.is_junction);
            assert!(info.has_bus_entry);
            assert!(!info.has_bus_entry_to_multiple_wires);
        }),
        ("wire_corner_to_bus_entry", || {
            let items = [
                make_bus((0, 0), (0, BE_SIZE)),
                make_wire((BE_SIZE, BE_SIZE), (2 * BE_SIZE, BE_SIZE)),
                make_wire((BE_SIZE, BE_SIZE), (BE_SIZE, 2 * BE_SIZE)),
                bus_entry_at_origin(),
            ];
            let info = analyze(&items, (BE_SIZE, BE_SIZE));
            assert!(info.is_junction);
            assert!(info.has_bus_entry);
            assert!(info.has_bus_entry_to_multiple_wires);
        }),
        ("wire_tee_to_bus_entry", || {
            let items = [
                make_bus((0, 0), (0, BE_SIZE)),
                make_wire((BE_SIZE, BE_SIZE), (2 * BE_SIZE, BE_SIZE)),
                make_wire((BE_SIZE, BE_SIZE), (BE_SIZE, 0)),
                make_wire((BE_SIZE, BE_SIZE), (BE_SIZE, 2 * BE_SIZE)),
                bus_entry_at_origin(),
            ];
            let info = analyze(&items, (BE_SIZE, BE_SIZE));
            assert!(info.is_junction);
            assert!(info.has_bus_entry);
            assert!(info.has_bus_entry_to_multiple_wires);
        }),
        ("sheet_pin_to_one_wire", || {
            let info = analyze(&[make_wire((0, 0), (BE_SIZE, 0)), sheet_with_right_pin_at_origin()], (0, 0));
            assert!(!info.is_junction);
            assert!(!info.has_bus_entry);
        }),
        ("sheet_pin_to_two_wires", || {
            let items = [make_wire((0, 0), (BE_SIZE, 0)), make_wire((0, 0), (BE_SIZE, BE_SIZE)), sheet_with_right_pin_at_origin()];
            let info = analyze(&items, (0, 0));
            assert!(info.is_junction);
            assert!(!info.has_bus_entry);
        }),
    ];
    crate::test_ref::run_cases(&cases);
}

