use serde::Deserialize;

use super::super::PartError;
use super::super::pin_types::{is_exposed_pad, is_ground};
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::common::{FillType, LineStyle, Stroke};
use crate::sch::field::FieldId;
use crate::sch::format::mils_to_iu;
use crate::sch::lib_symbol::{LibItem, LibSymbol, Pin, PinOrientation, PinType};
use crate::sch::shape::{Shape, ShapeKind};
use crate::sch::parse_symbol_lib;

const PITCH_MILS: i32 = 100;
const CHARACTER_MILS: usize = 45;
const BODY_WIDTH_MILS: i32 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    pub number: String,
    pub name: String,
    pub kind: PinType,
    pub side: Option<Side>,
    pub group: String,
    pub unit: i32,
    pub visible: Option<bool>,
}

pub struct Drawing {
    pub symbol: LibSymbol,
    pub standard: bool,
}

fn drives(kind: PinType) -> bool {
    matches!(kind, PinType::Output | PinType::PowerOut | PinType::OpenCollector | PinType::OpenEmitter)
}

type Slots<'a> = Vec<Option<&'a Draft>>;

fn arrange<'a>(pins: &[&'a Draft]) -> [Slots<'a>; 4] {
    let rank = |pin: &Draft| {
        if pin.kind == PinType::Nc && pin.side.is_none() {
            usize::MAX
        } else {
            pins.iter().position(|other| other.group == pin.group).unwrap_or(0)
        }
    };
    let mut placed: Vec<(Side, usize)> = Vec::new();
    let mut grouped: Vec<(String, Vec<usize>)> = Vec::new();
    let mut loose: Vec<usize> = Vec::new();
    let mut unconnected: Vec<usize> = Vec::new();
    for (index, pin) in pins.iter().enumerate() {
        if let Some(side) = pin.side {
            placed.push((side, index));
        } else if pin.kind == PinType::PowerIn {
            placed.push((if is_ground(&pin.name) { Side::Bottom } else { Side::Top }, index));
        } else if pin.kind == PinType::Nc {
            unconnected.push(index);
        } else if pin.kind == PinType::Passive && is_exposed_pad(&pin.name) {
            placed.push((Side::Bottom, index));
        } else if !pin.group.is_empty() {
            match grouped.iter_mut().find(|(name, _)| *name == pin.group) {
                Some((_, members)) => members.push(index),
                None => grouped.push((pin.group.clone(), vec![index])),
            }
        } else if drives(pin.kind) {
            placed.push((Side::Right, index));
        } else if pin.kind == PinType::Input {
            placed.push((Side::Left, index));
        } else {
            loose.push(index);
        }
    }
    let rows = |placed: &[(Side, usize)], side: Side| placed.iter().filter(|(other, _)| *other == side).count();
    let mut mixed = Vec::new();
    for (_, members) in grouped {
        let side = if members.iter().all(|&index| pins[index].kind == PinType::Input) {
            Some(Side::Left)
        } else if members.iter().all(|&index| drives(pins[index].kind)) {
            Some(Side::Right)
        } else {
            None
        };
        match side {
            Some(side) => placed.extend(members.into_iter().map(|index| (side, index))),
            None => mixed.push(members),
        }
    }
    for members in mixed {
        let side = if rows(&placed, Side::Left) <= rows(&placed, Side::Right) { Side::Left } else { Side::Right };
        placed.extend(members.into_iter().map(|index| (side, index)));
    }
    let (left, right) = (rows(&placed, Side::Left), rows(&placed, Side::Right));
    let first_half = (right + loose.len() + 1).saturating_sub(left) / 2;
    for (order, index) in loose.into_iter().enumerate() {
        placed.push((if order < first_half { Side::Left } else { Side::Right }, index));
    }
    placed.extend(unconnected.into_iter().map(|index| (Side::Left, index)));
    [Side::Left, Side::Right, Side::Top, Side::Bottom].map(|side| {
        let mut here: Vec<(usize, usize)> = placed.iter().filter(|(other, _)| *other == side).map(|&(_, index)| (rank(pins[index]), index)).collect();
        here.sort_unstable();
        let mut slots = Slots::new();
        let mut previous = None;
        for (group, index) in here {
            if previous.is_some_and(|previous| previous != group) {
                slots.push(None);
            }
            previous = Some(group);
            slots.push(Some(pins[index]));
        }
        slots
    })
}

fn shown_length(name: &str) -> usize {
    if name == "~" { 0 } else { name.replace("~{", "").replace(['{', '}'], "").chars().count() }
}

fn longest(slots: &Slots) -> usize {
    slots.iter().flatten().map(|pin| shown_length(&pin.name)).max().unwrap_or(0)
}

fn round_up(value: i32, step: i32) -> i32 {
    (value + step - 1) / step * step
}

fn pin_length(pins: &[Draft]) -> i32 {
    let digits = pins.iter().map(|pin| pin.number.chars().count()).max().unwrap_or(1) as i32;
    round_up(digits * 42 + 30, 50).max(PITCH_MILS)
}

fn item(pin: &Draft, at: (i32, i32), orientation: PinOrientation, length: i32, unit: i32) -> LibItem {
    let mut drawn = Pin::new();
    drawn.set_number(&pin.number);
    drawn.set_name(&pin.name);
    drawn.kind = pin.kind;
    drawn.visible = pin.visible.unwrap_or(pin.kind != PinType::Nc);
    drawn.position = V2::new(mils_to_iu(f64::from(at.0)), mils_to_iu(f64::from(at.1)));
    drawn.orientation = orientation;
    drawn.length = mils_to_iu(f64::from(length));
    drawn.unit = unit;
    drawn.body_style = 1;
    drawn.uuid = Kiid::random();
    LibItem::Pin(drawn)
}

fn unit_items(pins: &[&Draft], unit: i32, units: i32, length: i32) -> Vec<LibItem> {
    let [left, right, top, bottom] = arrange(pins);
    let depth = |slots: &Slots| if slots.is_empty() { 0 } else { (longest(slots) * CHARACTER_MILS) as i32 + 40 };
    let span = |slots: &Slots| slots.len() as i32 * PITCH_MILS;
    let sides = ((longest(&left) + longest(&right)) * CHARACTER_MILS) as i32;
    let between = span(&top).max(span(&bottom));
    let width = (sides + between + 150).max(400);
    let rows = left.len().max(right.len()) as i32;
    let height = (rows * PITCH_MILS + PITCH_MILS).max(depth(&top) + depth(&bottom) + PITCH_MILS).max(2 * PITCH_MILS);
    let half_width = round_up((width + 1) / 2, PITCH_MILS);
    let half_height = round_up((height + 1) / 2, PITCH_MILS);
    let mut body = Shape::new(ShapeKind::Rectangle, Kiid::random());
    body.start = V2::new(mils_to_iu(f64::from(-half_width)), mils_to_iu(f64::from(-half_height)));
    body.end = V2::new(mils_to_iu(f64::from(half_width)), mils_to_iu(f64::from(half_height)));
    body.stroke = Stroke::new(mils_to_iu(f64::from(BODY_WIDTH_MILS)), LineStyle::Default);
    body.fill.kind = FillType::Background;
    body.unit = if units > 1 { unit } else { 0 };
    body.body_style = 1;
    let mut items = vec![LibItem::Shape(body)];
    let row_y = |row: usize| -half_height + (row as i32 + 1) * PITCH_MILS;
    let column_x = |slots: &Slots, column: usize| (column as i32 - (slots.len() as i32 - 1) / 2) * PITCH_MILS;
    for (row, pin) in left.iter().enumerate().filter_map(|(row, pin)| pin.map(|pin| (row, pin))) {
        items.push(item(pin, (-half_width - length, row_y(row)), PinOrientation::Right, length, unit));
    }
    for (row, pin) in right.iter().enumerate().filter_map(|(row, pin)| pin.map(|pin| (row, pin))) {
        items.push(item(pin, (half_width + length, row_y(row)), PinOrientation::Left, length, unit));
    }
    for (column, pin) in top.iter().enumerate().filter_map(|(column, pin)| pin.map(|pin| (column, pin))) {
        items.push(item(pin, (column_x(&top, column), -half_height - length), PinOrientation::Down, length, unit));
    }
    for (column, pin) in bottom.iter().enumerate().filter_map(|(column, pin)| pin.map(|pin| (column, pin))) {
        items.push(item(pin, (column_x(&bottom, column), half_height + length), PinOrientation::Up, length, unit));
    }
    items
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Standard {
    Resistor,
    Capacitor,
    Inductor,
    Diode,
    Led,
}

fn cathode_name(name: &str) -> bool {
    matches!(name.to_ascii_uppercase().as_str(), "K" | "C" | "CATHODE")
}

fn anode_name(name: &str) -> bool {
    matches!(name.to_ascii_uppercase().as_str(), "A" | "ANODE")
}

fn standard_for(reference: &str, about: &str, pins: &[Draft]) -> Option<Standard> {
    let [first, second] = pins else { return None };
    if pins.iter().any(|pin| pin.side.is_some() || !pin.group.is_empty() || pin.unit != 1 || pin.kind != PinType::Passive) {
        return None;
    }
    let unnamed = |pin: &Draft| pin.name.is_empty() || pin.name == "~" || pin.name == pin.number;
    let plain = unnamed(first) && unnamed(second);
    let polar = |a: &Draft, b: &Draft| cathode_name(&a.name) && anode_name(&b.name);
    match reference {
        "R" if plain => Some(Standard::Resistor),
        "C" if plain => Some(Standard::Capacitor),
        "L" if plain => Some(Standard::Inductor),
        "D" if plain || polar(first, second) || polar(second, first) => {
            Some(if about.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphanumeric()).any(|word| word == "LED") { Standard::Led } else { Standard::Diode })
        }
        _ => None,
    }
}

fn line(points: &[(f64, f64)], width: f64) -> String {
    let points: String = points.iter().map(|(x, y)| format!("(xy {x} {y})")).collect();
    format!("(polyline (pts {points}) (stroke (width {width}) (type default)) (fill (type none)))")
}

fn template(standard: Standard) -> String {
    let diode = || {
        line(&[(-1.27, 1.27), (-1.27, -1.27)], 0.254) + &line(&[(1.27, 1.27), (1.27, -1.27), (-1.27, 0.0), (1.27, 1.27)], 0.254) + &line(&[(1.27, 0.0), (-1.27, 0.0)], 0.0)
    };
    let arrow = |x: f64| line(&[(x, -1.778), (x - 1.524, -3.302), (x - 0.762, -3.302)], 0.0) + &line(&[(x - 1.524, -3.302), (x - 1.524, -2.54)], 0.0);
    let (graphics, ends, upright, length) = match standard {
        Standard::Resistor => ("(rectangle (start -1.016 -2.54) (end 1.016 2.54) (stroke (width 0.254) (type default)) (fill (type none)))".to_string(), 3.81, true, 1.27),
        Standard::Capacitor => (line(&[(-2.032, 0.762), (2.032, 0.762)], 0.508) + &line(&[(-2.032, -0.762), (2.032, -0.762)], 0.508), 3.81, true, 2.794),
        Standard::Inductor => (
            [-2.54, -1.27, 0.0, 1.27]
                .iter()
                .map(|y| format!("(arc (start 0 {y}) (mid 0.635 {}) (end 0 {}) (stroke (width 0) (type default)) (fill (type none)))", y + 0.635, y + 1.27))
                .collect(),
            3.81,
            true,
            1.27,
        ),
        Standard::Diode => (diode(), 3.81, false, 2.54),
        Standard::Led => (diode() + &arrow(-1.524) + &arrow(0.0), 3.81, false, 2.54),
    };
    let places = if upright { [(0.0, ends, 270), (0.0, -ends, 90)] } else { [(-ends, 0.0, 0), (ends, 0.0, 180)] };
    let pins: String = places
        .iter()
        .enumerate()
        .map(|(index, (x, y, angle))| {
            format!("(pin passive line (at {x} {y} {angle}) (length {length}) (name \"\" (effects (font (size 1.27 1.27)))) (number \"{}\" (effects (font (size 1.27 1.27)))))", index + 1)
        })
        .collect();
    let (reference, value, justify) = if upright { ("2.54 1.27", "2.54 -1.27", " (justify left)") } else { ("0 2.54", "0 -5.08", "") };
    let property = |name: &str, at: &str| format!("(property \"{name}\" \"\" (at {at} 0) (effects (font (size 1.27 1.27)){justify}))");
    let symbol_lib_file_version = crate::backplane::symbol_lib_file_version();
    format!(
        "(kicad_symbol_lib (version {symbol_lib_file_version}) (generator \"kelvin\") (symbol \"T\" (pin_numbers (hide yes)) (pin_names (offset 0) (hide yes)) {} {} (symbol \"T_0_1\" {graphics}) (symbol \"T_1_1\" {pins})))",
        property("Reference", reference),
        property("Value", value)
    )
}

fn standard_symbol(standard: Standard, pins: &[Draft]) -> LibSymbol {
    let library = parse_symbol_lib(&template(standard)).expect("the template is a symbol library");
    let mut symbol = library.symbols.into_iter().next().expect("the template holds one symbol");
    let diode = matches!(standard, Standard::Diode | Standard::Led);
    let swapped = diode && (cathode_name(&pins[1].name) || (pins[0].name.is_empty() && pins[1].number == "1"));
    let mut order = [&pins[0], &pins[1]];
    if swapped || (!diode && pins[1].number == "1") {
        order.swap(0, 1);
    }
    for item in &mut symbol.items {
        if let LibItem::Pin(pin) = item {
            let draft = order[usize::from(pin.number == "2")];
            pin.set_name(&draft.name);
            pin.set_number(&draft.number);
            pin.uuid = Kiid::random();
        }
    }
    symbol
}

pub fn keep_standard_places(symbol: &mut LibSymbol, template: &LibSymbol) {
    for id in [FieldId::Reference, FieldId::Value] {
        let Some(place) = template.field(id).map(|field| (field.text.pos, field.text.h_align)) else { continue };
        if let Some(field) = symbol.field_mut(id) {
            (field.text.pos, field.text.h_align) = place;
        }
    }
}

pub fn draw(name: &str, reference: &str, about: &str, pins: &[Draft]) -> Result<Drawing, PartError> {
    if let Some(standard) = standard_for(reference, about, pins) {
        let mut symbol = standard_symbol(standard, pins);
        symbol.name = name.to_string();
        symbol.lib_id.item_name = name.to_string();
        return Ok(Drawing { symbol, standard: true });
    }
    let units = pins.iter().map(|pin| pin.unit).max().unwrap_or(1);
    let length = pin_length(pins);
    let mut symbol = LibSymbol::new(name);
    symbol.unit_count = units;
    for unit in 1..=units {
        let here: Vec<&Draft> = pins.iter().filter(|pin| pin.unit == unit).collect();
        if here.is_empty() {
            return Err(PartError::Spec(format!("unit {unit} has no pins; number the units from 1 without gaps")));
        }
        symbol.items.extend(unit_items(&here, unit, units, length));
    }
    symbol.sort_items();
    Ok(Drawing { symbol, standard: false })
}
