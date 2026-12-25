// Port of KiCad 10.0.8 eeschema/sch_pin.cpp (GetPosition, GetType, IsGlobalPower, IsLocalPower, GetDefaultNetName,
// GetStackedPinNumbers), the connection methods of eeschema/sch_line.cpp, sch_bus_entry.cpp, sch_label.cpp and
// sch_sheet.cpp, ExpandStackedPinNotation from common/string_utils.cpp and TestSegmentHit from
// libs/kimath/src/trigo.cpp.

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::items::LineLayer;
use crate::sch::label::{LabelKind, LabelShape};
use crate::sch::lib_symbol::{LibItem, PinType};
use crate::sch::screen::SchItem;
use crate::sch::symbol::{Symbol, Transform};

use super::connection::{escape_net_name, is_bus_label};
use super::design::Design;

pub type ItemId = usize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemType {
    Wire,
    Bus,
    Notes,
    BusWireEntry,
    Junction,
    NoConnect,
    Label(LabelKind),
    SheetPin,
    Pin,
}

#[derive(Debug, Clone)]
pub struct LibPinData {
    pub name: String,
    pub number: String,
    pub effective_pad_number: String,
}

#[derive(Debug, Clone)]
pub struct PinData {
    pub electrical: PinType,
    pub visible: bool,
    pub unit: i32,
    pub number: String,
    pub shown_name: String,
    pub lib: Option<LibPinData>,
    pub parent_global_power: bool,
    pub parent_local_power: bool,
    pub lib_pin_index: Option<usize>,
}

impl PinData {
    pub fn is_global_power(&self) -> bool {
        if self.electrical != PinType::PowerIn {
            return false;
        }
        if self.parent_global_power {
            return true;
        }
        if self.parent_local_power {
            return false;
        }
        !self.visible
    }

    pub fn is_local_power(&self) -> bool {
        self.electrical == PinType::PowerIn && self.parent_local_power
    }

    pub fn is_power(&self) -> bool {
        self.is_local_power() || self.is_global_power()
    }

    pub fn lib_parent_global_power(&self) -> bool {
        self.lib.is_some() && self.parent_global_power
    }

    pub fn lib_parent_local_power(&self) -> bool {
        self.lib.is_some() && self.parent_local_power
    }

    pub fn stacked_numbers(&self) -> Vec<String> {
        expand_stacked_pin_notation(&self.number).0
    }
}

#[derive(Debug, Clone)]
pub struct GraphItem {
    pub ty: ItemType,
    pub screen: usize,
    pub index: usize,
    pub sub: usize,
    pub start: V2,
    pub end: V2,
    pub pen_width: i32,
    pub bus_junction: bool,
    pub pin: Option<PinData>,
    pub label_shape: LabelShape,
    pub text: String,
}

impl GraphItem {
    pub fn position(&self) -> V2 {
        self.start
    }

    pub fn is_label(&self) -> bool {
        matches!(self.ty, ItemType::Label(_))
    }

    pub fn is_bus_layer(&self) -> bool {
        self.ty == ItemType::Bus
    }

    pub fn is_driver(&self) -> bool {
        matches!(
            self.ty,
            ItemType::Label(LabelKind::Local | LabelKind::Global | LabelKind::Hierarchical) | ItemType::SheetPin | ItemType::Pin
        )
    }

    pub fn connection_points(&self) -> Vec<V2> {
        match self.ty {
            ItemType::Wire | ItemType::Bus | ItemType::BusWireEntry => vec![self.start, self.end],
            ItemType::Notes => Vec::new(),
            _ => vec![self.start],
        }
    }

    pub fn connection_propagates_to(&self, other: &GraphItem) -> bool {
        match self.ty {
            ItemType::Wire | ItemType::Bus => match other.ty {
                ItemType::Wire | ItemType::Bus | ItemType::Notes => self.is_bus_layer() == other.is_bus_layer(),
                _ => true,
            },
            ItemType::BusWireEntry => match other.ty {
                ItemType::Bus => false,
                ItemType::Junction => !other.bus_junction,
                ItemType::Label(LabelKind::Local) => !is_bus_label(&other.text),
                ItemType::BusWireEntry => false,
                _ => true,
            },
            ItemType::Pin => self.pin.as_ref().is_none_or(|pin| pin.electrical != PinType::Nc),
            _ => true,
        }
    }

    pub fn line_hit_test(&self, position: V2, accuracy: i32) -> bool {
        if position == self.start || position == self.end {
            return true;
        }
        let accuracy = if accuracy >= 0 { accuracy + self.pen_width / 2 } else { accuracy.abs() };
        test_segment_hit(position, self.start, self.end, accuracy)
    }

    pub fn is_end_point(&self, point: V2) -> bool {
        point == self.start || point == self.end
    }
}

pub fn test_segment_hit(point: V2, start: V2, end: V2, dist: i32) -> bool {
    let (xmin, xmax) = (start.x.min(end.x), start.x.max(end.x));
    let (ymin, ymax) = (start.y.min(end.y), start.y.max(end.y));
    let dist64 = i64::from(dist);
    if i64::from(ymin) - i64::from(point.y) > dist64 || i64::from(point.y) - i64::from(ymax) > dist64 {
        return false;
    }
    if i64::from(xmin) - i64::from(point.x) > dist64 || i64::from(point.x) - i64::from(xmax) > dist64 {
        return false;
    }
    if start.x == end.x && point.y > ymin && point.y < ymax {
        return (i64::from(start.x) - i64::from(point.x)).abs() <= dist64;
    }
    if start.y == end.y && point.x > xmin && point.x < xmax {
        return (i64::from(start.y) - i64::from(point.y)).abs() <= dist64;
    }
    seg_squared_distance(start, end, point) < (dist64 + 1) * (dist64 + 1)
}

pub fn seg_squared_distance(a: V2, b: V2, p: V2) -> i64 {
    let ab = (i64::from(b.x) - i64::from(a.x), i64::from(b.y) - i64::from(a.y));
    let ap = (i64::from(p.x) - i64::from(a.x), i64::from(p.y) - i64::from(a.y));
    let e = ap.0 * ab.0 + ap.1 * ab.1;
    if e <= 0 {
        return ap.0 * ap.0 + ap.1 * ap.1;
    }
    let f = ab.0 * ab.0 + ab.1 * ab.1;
    if e >= f {
        let bp = (i64::from(p.x) - i64::from(b.x), i64::from(p.y) - i64::from(b.y));
        return bp.0 * bp.0 + bp.1 * bp.1;
    }
    let g = (ap.0 * ap.0 + ap.1 * ap.1) as f64 - (e as f64 * e as f64) / f as f64;
    if g < 0.0 || g > i64::MAX as f64 { 0 } else { g.round() as i64 }
}

pub fn is_point_on_segment(start: V2, end: V2, point: V2) -> bool {
    let (sx, sy) = (i64::from(end.x) - i64::from(start.x), i64::from(end.y) - i64::from(start.y));
    let (cx, cy) = (i64::from(point.x) - i64::from(start.x), i64::from(point.y) - i64::from(start.y));
    sx * cy - sy * cx == 0 && sx * cx + sy * cy >= cx * cx + cy * cy
}

pub fn expand_stacked_pin_notation(pin_name: &str) -> (Vec<String>, bool) {
    let has_brackets = pin_name.contains('[') || pin_name.contains(']');
    let bracketed = pin_name.starts_with('[') && pin_name.ends_with(']');
    if !bracketed {
        return (vec![pin_name.to_string()], !has_brackets);
    }
    let inner = pin_name.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')).unwrap_or("");
    let mut expanded = Vec::new();
    for part in inner.split(',') {
        let part = part.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\r'));
        if part.is_empty() {
            continue;
        }
        if let Some((start_text, end_text)) = part.split_once('-') {
            let (start_prefix, start_value) = parse_alpha_numeric_pin(start_text.trim());
            let (end_prefix, end_value) = parse_alpha_numeric_pin(end_text.trim());
            if start_prefix != end_prefix || start_value == -1 || end_value == -1 || start_value > end_value {
                return (vec![pin_name.to_string()], false);
            }
            for value in start_value..=end_value {
                expanded.push(format!("{start_prefix}{value}"));
            }
        } else {
            expanded.push(part.to_string());
        }
    }
    if expanded.is_empty() {
        return (vec![pin_name.to_string()], false);
    }
    (expanded, true)
}

fn parse_alpha_numeric_pin(number: &str) -> (&str, i64) {
    let prefix = number.trim_end_matches(|c: char| c.is_ascii_digit());
    let digits = number.strip_prefix(prefix).unwrap_or("");
    if digits.is_empty() {
        return ("", -1);
    }
    (prefix, digits.parse::<i32>().map_or(-1, i64::from))
}

pub fn transform_coordinate(t: &Transform, p: V2) -> V2 {
    V2::new(t.x1 * p.x + t.y1 * p.y, t.x2 * p.x + t.y2 * p.y)
}

pub struct ItemTable {
    pub items: Vec<GraphItem>,
    pub first: Vec<Vec<Option<ItemId>>>,
}

pub fn build_items(d: &Design, wire_width: i32, bus_width: i32) -> ItemTable {
    let mut items = Vec::new();
    let mut first = Vec::new();
    for (s, loaded) in d.schematic.screens.iter().enumerate() {
        let screen = &loaded.screen;
        let mut firsts = vec![None; screen.items.len()];
        for (index, item) in screen.items.iter().enumerate() {
            let base = |ty: ItemType, start: V2, end: V2| GraphItem {
                ty,
                screen: s,
                index,
                sub: 0,
                start,
                end,
                pen_width: 0,
                bus_junction: false,
                pin: None,
                label_shape: LabelShape::Input,
                text: String::new(),
            };
            let at = items.len();
            match item {
                SchItem::Line(line) => {
                    let (ty, default_width) = match line.layer {
                        LineLayer::Wire => (ItemType::Wire, wire_width),
                        LineLayer::Bus => (ItemType::Bus, bus_width),
                        LineLayer::Notes => (ItemType::Notes, crate::sch::common::default_line_width()),
                    };
                    let mut g = base(ty, line.start, line.end);
                    g.pen_width = if line.stroke.width > 0 { line.stroke.width } else { default_width };
                    items.push(g);
                }
                SchItem::BusEntry(entry) => items.push(base(ItemType::BusWireEntry, entry.position, entry.position + entry.size)),
                SchItem::Junction(junction) => items.push(base(ItemType::Junction, junction.position, junction.position)),
                SchItem::NoConnect(nc) => items.push(base(ItemType::NoConnect, nc.position, nc.position)),
                SchItem::Label(label) => {
                    let mut g = base(ItemType::Label(label.kind), label.text.pos, label.text.pos);
                    g.label_shape = label.shape;
                    g.text = label.text.text.clone();
                    items.push(g);
                }
                SchItem::Sheet(sheet) => {
                    for (sub, pin) in sheet.pins.iter().enumerate() {
                        let mut g = base(ItemType::SheetPin, pin.text.pos, pin.text.pos);
                        g.sub = sub;
                        g.label_shape = pin.shape;
                        g.text = pin.text.text.clone();
                        items.push(g);
                    }
                }
                SchItem::Symbol(symbol) => {
                    let lib = d.lib_symbol(s, symbol);
                    for (sub, pin) in symbol.pins.iter().enumerate() {
                        let lib_pin = pin.lib_pin.and_then(|i| lib.and_then(|l| l.items.get(i))).and_then(|item| match item {
                            LibItem::Pin(p) => Some(p),
                            _ => None,
                        });
                        let local = lib_pin.map_or(V2::ZERO, |p| p.position);
                        let position = transform_coordinate(&symbol.transform, local) + symbol.position;
                        let electrical = match lib_pin {
                            None => PinType::Unspecified,
                            Some(p) if !pin.alt.is_empty() => p.alternates.get(&pin.alt).map_or(PinType::Unspecified, |alt| alt.kind),
                            Some(p) => p.kind,
                        };
                        let shown_name = if !pin.alt.is_empty() {
                            pin.alt.clone()
                        } else {
                            lib_pin.map(|p| p.name.clone()).unwrap_or_default()
                        };
                        let mut g = base(ItemType::Pin, position, position);
                        g.sub = sub;
                        g.pin = Some(PinData {
                            electrical,
                            visible: lib_pin.is_none_or(|p| p.visible),
                            unit: lib_pin.map_or(symbol.unit, |p| p.unit),
                            number: pin.number.clone(),
                            shown_name,
                            lib: lib_pin.map(|p| LibPinData {
                                name: p.name.clone(),
                                number: p.number.clone(),
                                effective_pad_number: effective_pad_number(&p.number),
                            }),
                            parent_global_power: Design::is_global_power(lib),
                            parent_local_power: Design::is_local_power(lib),
                            lib_pin_index: pin.lib_pin,
                        });
                        items.push(g);
                    }
                }
                _ => {}
            }
            if items.len() > at {
                firsts[index] = Some(at);
            }
        }
        first.push(firsts);
    }
    ItemTable { items, first }
}

pub fn effective_pad_number(number: &str) -> String {
    match expand_stacked_pin_notation(number) {
        (numbers, true) => numbers.into_iter().next().unwrap_or_default(),
        _ => number.to_string(),
    }
}

pub fn symbol_pins(table: &ItemTable, d: &Design, screen: usize, index: usize, symbol: &Symbol, sheet: usize) -> Vec<ItemId> {
    pins_of_unit(table, d, screen, index, symbol, sheet).collect()
}

fn pins_of_unit<'t>(table: &'t ItemTable, d: &Design, screen: usize, index: usize, symbol: &Symbol, sheet: usize) -> impl Iterator<Item = ItemId> + 't {
    let pins = table.first[screen][index].map_or(0..0, |first| first..first + symbol.pins.len());
    let unit = d.unit_selection(symbol, sheet);
    pins.filter(move |&id| {
        let pin_unit = table.items[id].pin.as_ref().map_or(0, |p| p.unit);
        !(unit != 0 && pin_unit != 0 && pin_unit != unit)
    })
}

pub fn default_net_name(table: &ItemTable, d: &Design, pin_id: ItemId, sheet: usize, force_no_connect: bool) -> String {
    let item = &table.items[pin_id];
    let pin = item.pin.as_ref().expect("a pin item has pin data");
    let symbol = d.symbol(item.screen, item.index);
    if pin.is_global_power() || pin.is_local_power() {
        if pin.lib_parent_global_power() || pin.lib_parent_local_power() {
            return escape_net_name(&d.symbol_value(item.screen, symbol, sheet));
        }
        return escape_net_name(pin.lib.as_ref().map_or("??", |lib| lib.name.as_str()));
    }
    let unconnected = force_no_connect || pin.electrical == PinType::Nc;
    let mut name = String::from(if unconnected { "unconnected-(" } else { "Net-(" });
    let has_multiple = pins_of_unit(table, d, item.screen, item.index, symbol, sheet).any(|other| {
        let o = table.items[other].pin.as_ref().expect("a pin item has pin data");
        o.shown_name == pin.shown_name && o.number != pin.number && unconnected == (o.electrical == PinType::Nc)
    });
    let lib_shown_name = pin.lib.as_ref().map_or("??", |lib| lib.name.as_str());
    let lib_shown_number = pin.lib.as_ref().map_or("??", |lib| lib.number.as_str());
    let effective = pin.lib.as_ref().map_or(lib_shown_number, |lib| lib.effective_pad_number.as_str());
    let reference = d.symbol_ref(item.screen, symbol, sheet, false);
    if reference.ends_with('?') {
        let hash = kiid_hash(&symbol.uuid) & u64::from(u32::MAX);
        let lib_number = if effective.is_empty() { lib_shown_number } else { effective };
        name.push_str(&format!("{reference}-{hash:08x}-Pad{lib_number})"));
    } else if !lib_shown_name.is_empty() && lib_shown_name != lib_shown_number {
        name.push_str(&d.symbol_ref(item.screen, symbol, sheet, true));
        name.push('-');
        name.push_str(&escape_net_name(lib_shown_name));
        if unconnected || has_multiple {
            name.push_str("-Pad");
            name.push_str(&escape_net_name(effective));
        }
        name.push(')');
    } else {
        name.push_str(&reference);
        name.push_str("-Pad");
        name.push_str(&escape_net_name(effective));
        name.push(')');
    }
    name
}

pub fn kiid_hash(id: &Kiid) -> u64 {
    let hash_mix_mx = |x: u64| {
        let x = x.wrapping_mul(0xD96A_AA55);
        x ^ (x >> 16)
    };
    let hash_mix_fmx = |x: u64| {
        let x = x.wrapping_mul(0x7DF9_54AB);
        x ^ (x >> 16)
    };
    let r = id.0.as_chunks().0.iter().fold(0u64, |r, &word| hash_mix_mx(r.wrapping_add(u64::from(u32::from_le_bytes(word)))));
    hash_mix_fmx(r)
}
