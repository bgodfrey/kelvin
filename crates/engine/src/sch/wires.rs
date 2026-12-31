// Port of KiCad 10.0.8 eeschema/junction_helpers.cpp, the connection and merge methods of eeschema/sch_line.cpp
// (GetBoundingBox, GetAngleFrom, GetReverseAngleFrom, IsParallel, MergeOverlap, IsStrokeEquivalent), the
// GetConnectionPoints and doIsConnected methods of eeschema/sch_*.cpp, and from eeschema/sch_screen.cpp
// IsJunction, IsExplicitJunction, IsExplicitJunctionNeeded, IsExplicitJunctionAllowed, GetConnections,
// GetNeededJunctions, GetBusesAndWires and GetBus.

use std::collections::{BTreeMap, BTreeSet};

use crate::geom::V2;
use crate::geom::eda_angle::EdaAngle;
use crate::kiid::Kiid;

use super::common::{LineStyle, Stroke};
use super::connectivity::connection::is_bus_label;
use super::connectivity::items::{is_point_on_segment, test_segment_hit, transform_coordinate};
use super::format::ki_round;
use super::items::{BusEntry, Line, LineLayer};
use super::label::LabelKind;
use super::lib_symbol::{LibItem, LibSymbol, PinType};
use super::screen::SchItem;
use super::symbol::Symbol;

pub const DEFAULT_WIRE_WIDTH: i32 = 6 * 254;
pub const DEFAULT_BUS_WIDTH: i32 = 12 * 254;

pub struct PlacedPin {
    pub position: V2,
    pub kind: PinType,
    pub number: String,
    pub uuid: Kiid,
    pub visible: bool,
    pub name: String,
}

pub fn symbol_pins(symbol: &Symbol, lib: Option<&LibSymbol>) -> Vec<PlacedPin> {
    let Some(lib) = lib else { return Vec::new() };
    let mut pins = Vec::new();
    for pin in &symbol.pins {
        let Some(LibItem::Pin(lib_pin)) = pin.lib_pin.and_then(|index| lib.items.get(index)) else { continue };
        if lib_pin.unit > 0 && lib_pin.unit != symbol.unit {
            continue;
        }
        if lib_pin.body_style > 0 && lib_pin.body_style != symbol.body_style {
            continue;
        }
        let kind = match lib_pin.alternates.get(&pin.alt) {
            Some(alt) if !pin.alt.is_empty() => alt.kind,
            _ => lib_pin.kind,
        };
        pins.push(PlacedPin {
            position: transform_coordinate(&symbol.transform, lib_pin.position) + symbol.position,
            kind,
            number: pin.number.clone(),
            uuid: pin.uuid,
            visible: lib_pin.visible,
            name: if pin.alt.is_empty() { lib_pin.name.clone() } else { pin.alt.clone() },
        });
    }
    pins
}

fn lib_of<'a>(lib_symbols: &'a BTreeMap<String, LibSymbol>, symbol: &Symbol) -> Option<&'a LibSymbol> {
    lib_symbols.get(&symbol.sch_symbol_library_name())
}

pub fn is_connectable(item: &SchItem) -> bool {
    match item {
        SchItem::Line(line) => line.layer != LineLayer::Notes,
        SchItem::Symbol(_)
        | SchItem::Sheet(_)
        | SchItem::Junction(_)
        | SchItem::NoConnect(_)
        | SchItem::BusEntry(_)
        | SchItem::Label(_) => true,
        _ => false,
    }
}

pub fn connection_points(item: &SchItem, lib_symbols: &BTreeMap<String, LibSymbol>) -> Vec<V2> {
    match item {
        SchItem::Symbol(symbol) => symbol_pins(symbol, lib_of(lib_symbols, symbol)).into_iter().map(|pin| pin.position).collect(),
        SchItem::Sheet(sheet) => sheet.pins.iter().map(|pin| pin.text.pos).collect(),
        SchItem::Junction(junction) => vec![junction.position],
        SchItem::NoConnect(no_connect) => vec![no_connect.position],
        SchItem::BusEntry(entry) => vec![entry.position, bus_entry_end(entry)],
        SchItem::Line(line) => vec![line.start, line.end],
        SchItem::Label(label) => vec![label.text.pos],
        _ => Vec::new(),
    }
}

pub fn is_connected(item: &SchItem, lib_symbols: &BTreeMap<String, LibSymbol>, position: V2) -> bool {
    match item {
        SchItem::Symbol(symbol) => symbol_pins(symbol, lib_of(lib_symbols, symbol))
            .iter()
            .any(|pin| pin.kind != PinType::Nc && pin.position == position),
        SchItem::Sheet(sheet) => sheet.pins.iter().any(|pin| pin.text.pos == position),
        SchItem::Junction(junction) => junction.position == position,
        SchItem::NoConnect(no_connect) => no_connect.position == position,
        SchItem::BusEntry(entry) => entry.position == position || bus_entry_end(entry) == position,
        SchItem::Line(line) => line.layer != LineLayer::Notes && (line.start == position || line.end == position),
        SchItem::Label(label) => label.kind != LabelKind::Directive && label.text.pos == position,
        _ => false,
    }
}

pub fn bus_entry_end(entry: &BusEntry) -> V2 {
    entry.position + entry.size
}

pub fn line_pen_width(line: &Line) -> i32 {
    if line.stroke.width > 0 {
        return line.stroke.width;
    }
    match line.layer {
        LineLayer::Wire => DEFAULT_WIRE_WIDTH,
        LineLayer::Bus => DEFAULT_BUS_WIDTH,
        LineLayer::Notes => super::common::default_line_width(),
    }
}

fn line_box_contains(line: &Line, point: V2) -> bool {
    let width = line_pen_width(line) / 2;
    let (xmin, xmax) = (line.start.x.min(line.end.x) - width, line.start.x.max(line.end.x) + width + 1);
    let (ymin, ymax) = (line.start.y.min(line.end.y) - width, line.start.y.max(line.end.y) + width + 1);
    (xmin..=xmax).contains(&point.x) && (ymin..=ymax).contains(&point.y)
}

fn bus_entry_box_contains(entry: &BusEntry, point: V2) -> bool {
    let end = bus_entry_end(entry);
    let width = if entry.stroke.width > 0 { entry.stroke.width } else { DEFAULT_WIRE_WIDTH };
    let inflate = width / 2 + 1;
    let (xmin, xmax) = (entry.position.x.min(end.x) - inflate, entry.position.x.max(end.x) + inflate);
    let (ymin, ymax) = (entry.position.y.min(end.y) - inflate, entry.position.y.max(end.y) + inflate);
    (xmin..=xmax).contains(&point.x) && (ymin..=ymax).contains(&point.y)
}

pub fn line_hit_test(line: &Line, position: V2, accuracy: i32) -> bool {
    if position == line.start || position == line.end {
        return true;
    }
    let accuracy = if accuracy >= 0 { accuracy + line_pen_width(line) / 2 } else { accuracy.abs() };
    test_segment_hit(position, line.start, line.end, accuracy)
}

fn angle_from(start: V2, end: V2, point: V2) -> i32 {
    let vector = if point == start { end - point } else { start - point };
    ki_round(EdaAngle::from_vector(vector).as_degrees())
}

fn reverse_angle_from(start: V2, end: V2, point: V2) -> i32 {
    let vector = if point == end { start - point } else { end - point };
    ki_round(EdaAngle::from_vector(vector).as_degrees())
}

pub fn is_parallel(a: &Line, b: &Line) -> bool {
    let first = a.end - a.start;
    let second = b.end - b.start;
    i64::from(first.x) * i64::from(second.y) - i64::from(first.y) * i64::from(second.x) == 0
}

pub fn is_stroke_equivalent(a: &Stroke, b: &Stroke) -> bool {
    if a.width != b.width || a.color != b.color {
        return false;
    }
    a.style == b.style
        || (a.style == LineStyle::Default && b.style == LineStyle::Solid)
        || (a.style == LineStyle::Solid && b.style == LineStyle::Default)
}

fn less(a: V2, b: V2) -> bool {
    if a.x == b.x { a.y < b.y } else { a.x < b.x }
}

fn min_point(a: V2, b: V2) -> V2 {
    if less(b, a) { b } else { a }
}

pub fn merge_overlap(this: &Line, other: &Line, junction_at: Option<&dyn Fn(V2) -> bool>) -> Option<(V2, V2)> {
    if this.layer != other.layer {
        return None;
    }
    let (mut leftmost_start, mut leftmost_end) = (other.start, other.end);
    let (mut rightmost_start, mut rightmost_end) = (this.start, this.end);
    if leftmost_start != min_point(leftmost_start, leftmost_end) {
        std::mem::swap(&mut leftmost_start, &mut leftmost_end);
    }
    if rightmost_start != min_point(rightmost_start, rightmost_end) {
        std::mem::swap(&mut rightmost_start, &mut rightmost_end);
    }
    if less(rightmost_start, leftmost_start) {
        std::mem::swap(&mut leftmost_start, &mut rightmost_start);
        std::mem::swap(&mut leftmost_end, &mut rightmost_end);
    }
    let (other_start, other_end) = (rightmost_start, rightmost_end);
    if less(rightmost_end, leftmost_end) {
        rightmost_start = leftmost_start;
        rightmost_end = leftmost_end;
    }
    if less(leftmost_end, other_start) {
        return None;
    }
    if leftmost_start == other_start && leftmost_end == other_end {
        return Some((leftmost_start, leftmost_end));
    }
    let colinear = if leftmost_start.y == leftmost_end.y && other_start.y == other_end.y {
        leftmost_start.y == other_start.y
    } else if leftmost_start.x == leftmost_end.x && other_start.x == other_end.x {
        leftmost_start.x == other_start.x
    } else {
        let dx = i64::from(leftmost_end.x) - i64::from(leftmost_start.x);
        let dy = i64::from(leftmost_end.y) - i64::from(leftmost_start.y);
        let along = |p: V2| (i64::from(p.y) - i64::from(leftmost_start.y)) * dx == (i64::from(p.x) - i64::from(leftmost_start.x)) * dy;
        along(other_start) && along(other_end)
    };
    if !colinear {
        return None;
    }
    let touching = leftmost_end == rightmost_start;
    if touching && junction_at.is_some_and(|is_junction| is_junction(leftmost_end)) {
        return None;
    }
    Some((leftmost_start, rightmost_end))
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PointInfo {
    pub has_bus_entry: bool,
    pub has_explicit_junction_dot: bool,
    pub is_junction: bool,
    pub has_bus_entry_to_multiple_wires: bool,
    pub has_bus_entry_to_multiple_buses: bool,
    pub has_bus_at_point: bool,
}

impl PointInfo {
    pub fn allows_explicit_junction(&self) -> bool {
        self.is_junction && (!self.has_bus_entry || self.has_bus_entry_to_multiple_wires || self.has_bus_entry_to_multiple_buses)
    }
}

const WIRES: usize = 0;
const BUSES: usize = 1;

pub fn analyze_point(items: &[SchItem], lib_symbols: &BTreeMap<String, LibSymbol>, position: V2, break_crossings: bool) -> PointInfo {
    let mut info = PointInfo::default();
    let mut break_lines = [false; 2];
    let mut exit_angles: [BTreeSet<i32>; 2] = [BTreeSet::new(), BTreeSet::new()];
    let mut mid_point_lines: [Vec<Line>; 2] = [Vec::new(), Vec::new()];
    let mut bus_entry_bus_angles = 0;
    let mut bus_endpoint_segments = 0;
    let mut filtered: Vec<&SchItem> = Vec::new();
    let mut merged_lines: Vec<Line> = Vec::new();

    for item in items {
        match item {
            SchItem::Line(line) => {
                if line.layer != LineLayer::Notes && line_box_contains(line, position) {
                    merged_lines.push(line.clone());
                }
            }
            SchItem::Junction(junction) => {
                if junction.position == position {
                    info.has_explicit_junction_dot = true;
                    filtered.push(item);
                }
            }
            SchItem::BusEntry(entry) => {
                if bus_entry_box_contains(entry, position) {
                    info.has_bus_entry = true;
                    filtered.push(item);
                }
            }
            SchItem::Sheet(_) | SchItem::Symbol(_) => {
                if is_connected(item, lib_symbols, position) {
                    filtered.push(item);
                }
            }
            SchItem::Label(label) if label.kind != LabelKind::Directive => {
                if is_connected(item, lib_symbols, position) {
                    filtered.push(item);
                }
            }
            _ => {}
        }
    }

    if merged_lines.len() + filtered.len() < 2 {
        return info;
    }

    let mut pre_merge_exits: [BTreeSet<i32>; 2] = [BTreeSet::new(), BTreeSet::new()];
    for line in &merged_lines {
        if line.start == line.end || !(line.start == position || line.end == position) {
            continue;
        }
        let layer = if line.layer == LineLayer::Wire { WIRES } else { BUSES };
        pre_merge_exits[layer].insert(angle_from(line.start, line.end, position));
    }
    let keep_stub_junction = pre_merge_exits[WIRES].len() >= 3 || pre_merge_exits[BUSES].len() >= 3;

    if !(info.has_explicit_junction_dot || break_crossings || keep_stub_junction) {
        loop {
            let mut merged = false;
            'outer: for i in 0..merged_lines.len() {
                for j in i + 1..merged_lines.len() {
                    if let Some((start, end)) = merge_overlap(&merged_lines[i], &merged_lines[j], None) {
                        let mut line = merged_lines[j].clone();
                        line.start = start;
                        line.end = end;
                        merged_lines[i] = line;
                        merged_lines.remove(j);
                        merged = true;
                        break 'outer;
                    }
                }
            }
            if !merged {
                break;
            }
        }
    }

    let mut unique_angle = 10000;
    for item in filtered {
        match item {
            SchItem::BusEntry(entry) => {
                if entry.position == position || bus_entry_end(entry) == position {
                    break_lines[BUSES] = true;
                    exit_angles[BUSES].insert(unique_angle);
                    unique_angle += 1;
                    bus_entry_bus_angles += 1;
                    break_lines[WIRES] = true;
                    exit_angles[WIRES].insert(unique_angle);
                    unique_angle += 1;
                    info.has_bus_entry = true;
                }
            }
            SchItem::Symbol(_) | SchItem::Sheet(_) => {
                break_lines[WIRES] = true;
                exit_angles[WIRES].insert(unique_angle);
                unique_angle += 1;
            }
            SchItem::Label(label) => {
                if label.kind == LabelKind::Local && is_bus_label(&label.text.text) {
                    break_lines[BUSES] = true;
                } else {
                    break_lines[WIRES] = true;
                }
            }
            _ => {}
        }
    }
    for line in &merged_lines {
        if line.start == line.end {
            continue;
        }
        let layer = if line.layer == LineLayer::Wire { WIRES } else { BUSES };
        if line.start == position || line.end == position {
            break_lines[layer] = true;
            exit_angles[layer].insert(angle_from(line.start, line.end, position));
            if layer == BUSES {
                bus_endpoint_segments += 1;
            }
        } else if line_hit_test(line, position, -1) {
            if break_crossings {
                break_lines[layer] = true;
            }
            mid_point_lines[layer].push(line.clone());
        }
        if layer == BUSES && line_hit_test(line, position, -1) {
            info.has_bus_at_point = true;
        }
    }

    for layer in [WIRES, BUSES] {
        if break_lines[layer] {
            for line in &mid_point_lines[layer] {
                exit_angles[layer].insert(angle_from(line.start, line.end, position));
                exit_angles[layer].insert(reverse_angle_from(line.start, line.end, position));
            }
        }
    }

    if info.has_bus_entry {
        info.has_bus_entry_to_multiple_wires = exit_angles[WIRES].len() > 2 && exit_angles[BUSES].len() == 1;
        let real_bus_angles = exit_angles[BUSES].len() as i32 - bus_entry_bus_angles;
        info.has_bus_entry_to_multiple_buses = real_bus_angles >= 3 && bus_endpoint_segments >= 1;
    }
    info.is_junction = exit_angles[WIRES].len() >= 3 || exit_angles[BUSES].len() >= 3;
    info
}

pub fn is_junction(items: &[SchItem], lib_symbols: &BTreeMap<String, LibSymbol>, position: V2) -> bool {
    analyze_point(items, lib_symbols, position, false).is_junction
}

pub fn is_explicit_junction(items: &[SchItem], lib_symbols: &BTreeMap<String, LibSymbol>, position: V2) -> bool {
    analyze_point(items, lib_symbols, position, false).allows_explicit_junction()
}

pub fn is_explicit_junction_needed(items: &[SchItem], lib_symbols: &BTreeMap<String, LibSymbol>, position: V2) -> bool {
    let info = analyze_point(items, lib_symbols, position, false);
    info.allows_explicit_junction() && !info.has_explicit_junction_dot
}

pub fn is_explicit_junction_allowed(items: &[SchItem], lib_symbols: &BTreeMap<String, LibSymbol>, position: V2) -> bool {
    analyze_point(items, lib_symbols, position, true).allows_explicit_junction()
}

fn sort_unique(points: &mut Vec<V2>) {
    points.sort_by(|a, b| a.x.cmp(&b.x).then(a.y.cmp(&b.y)));
    points.dedup();
}

pub fn connections(items: &[SchItem], lib_symbols: &BTreeMap<String, LibSymbol>) -> Vec<V2> {
    let mut points: Vec<V2> = items.iter().flat_map(|item| connection_points(item, lib_symbols)).collect();
    sort_unique(&mut points);
    points
}

fn run_is_blocked(connections: &[V2], a: V2, b: V2) -> bool {
    connections.iter().any(|&point| point != a && point != b && is_point_on_segment(a, b, point))
}

pub fn connection_path(screen: &super::screen::Screen, start: V2, end: V2, horizontal_first: bool) -> Option<Vec<V2>> {
    let connections = connections(&screen.items, &screen.lib_symbols);
    let corners = if start.x == end.x || start.y == end.y {
        vec![None]
    } else if horizontal_first {
        vec![Some(V2::new(end.x, start.y)), Some(V2::new(start.x, end.y))]
    } else {
        vec![Some(V2::new(start.x, end.y)), Some(V2::new(end.x, start.y))]
    };
    corners.into_iter().find_map(|corner| {
        let points = match corner {
            None => vec![start, end],
            Some(corner) => vec![start, corner, end],
        };
        let blocked = points.windows(2).any(|pair| run_is_blocked(&connections, pair[0], pair[1]))
            || corner.is_some_and(|corner| !buses_and_wires(&screen.items, corner, false).is_empty());
        (!blocked).then_some(points)
    })
}

pub fn needed_junctions(items: &[SchItem], lib_symbols: &BTreeMap<String, LibSymbol>, changed: &[&SchItem]) -> Vec<V2> {
    let all = connections(items, lib_symbols);
    let mut points = Vec::new();
    for item in changed {
        if !is_connectable(item) {
            continue;
        }
        points.extend(connection_points(item, lib_symbols));
        if let SchItem::Line(line) = item {
            points.extend(all.iter().copied().filter(|&point| is_point_on_segment(line.start, line.end, point)));
        }
    }
    sort_unique(&mut points);
    points.retain(|&point| is_explicit_junction_needed(items, lib_symbols, point));
    points
}

pub fn buses_and_wires(items: &[SchItem], position: V2, ignore_endpoints: bool) -> Vec<usize> {
    let mut found = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let SchItem::Line(line) = item else { continue };
        if line.layer == LineLayer::Notes || !line_box_contains(line, position) {
            continue;
        }
        if ignore_endpoints && (line.start == position || line.end == position) {
            continue;
        }
        if is_point_on_segment(line.start, line.end, position) {
            found.push(index);
        }
    }
    found
}

#[cfg(test)]
mod tests;
