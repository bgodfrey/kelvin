use std::collections::{BTreeMap, BTreeSet};

use super::easyeda::Component;
use super::pin_types::{PartClass, electrical_type, is_ground, is_supply, source_type};
use super::stock::{self, StockSymbol};
use super::{LIBRARY_NICKNAME, PartError, file_safe_name};
use crate::geom::V2;
use crate::import::easyeda::sch_parser::SchParser;
use crate::sch::common::{FillType, HAlign, LibId, VAlign};
use crate::sch::field::{Field, FieldId, MANDATORY_FIELDS};
use crate::sch::format::mils_to_iu;
use crate::sch::lib_symbol::{LibItem, LibSymbol, Pin, PinOrientation, PinType, str_num_cmp};
use crate::sch::pin_type_token;
use crate::sch::shape::ShapeKind;
use crate::sch::transform::shape_move;

const SOURCE: &str = "JLCEDA/EasyEDA Official Library, https://easyeda.com";

pub struct SymbolFields<'a> {
    pub number: &'a str,
    pub mpn: &'a str,
    pub manufacturer: &'a str,
    pub package: &'a str,
    pub description: &'a str,
    pub datasheet: &'a str,
    pub category: &'a str,
    pub class: &'a str,
    pub footprint: &'a str,
}

pub fn build(component: &Component, fields: &SymbolFields, notes: &mut Vec<String>) -> Result<LibSymbol, PartError> {
    let name = file_safe_name(if fields.mpn.is_empty() { &component.title } else { fields.mpn }, fields.number);
    let mut symbol: Option<LibSymbol> = None;
    let mut source_codes: BTreeMap<(i32, String), String> = BTreeMap::new();
    let multi = component.units.len() > 1;
    for (index, sheet) in component.units.iter().enumerate() {
        let unit = index as i32 + 1;
        let parsed = SchParser::default()
            .parse_symbol(sheet.origin, &component.params, &sheet.shapes)
            .map_err(|error| PartError::BadResponse { what: format!("the symbol of {}", fields.number), message: error.into() })?;
        for pin in sheet.pins() {
            source_codes.insert((unit, pin.number), pin.code);
        }
        let mut items = parsed.items.clone();
        for item in &mut items {
            let common = !multi && !matches!(item, LibItem::Pin(_));
            item.set_unit(if common { 0 } else { unit });
            item.set_body_style(1);
        }
        match &mut symbol {
            None => {
                let mut first = parsed;
                first.items = items;
                symbol = Some(first);
            }
            Some(whole) => whole.items.extend(items),
        }
    }
    let mut symbol = symbol.ok_or_else(|| PartError::NoDrawing { number: fields.number.to_string(), missing: "symbol with pins" })?;
    symbol.unit_count = component.units.len() as i32;
    symbol.name = name.clone();
    symbol.lib_id = LibId { lib_nickname: LIBRARY_NICKNAME.to_string(), item_name: name };

    let prefix = reference_prefix(component, fields.category);
    let class = part_class(&prefix, component, fields.category, &symbol);
    let stock = stock::symbol_for(fields.mpn);
    assign_pin_types(&mut symbol, class, &source_codes, stock.as_ref(), notes);
    let keep_numbers = class == PartClass::Transistor || pins(&symbol).count() > 2;
    tidy_pins(&mut symbol, keep_numbers);
    if matches!(class, PartClass::Integrated | PartClass::Regulator) || prefix == "J" {
        drop_corner_mark(&mut symbol);
        fill_body(&mut symbol);
    }
    centre_on_grid(&mut symbol, notes);
    let valued = matches!(class, PartClass::Passive) && matches!(prefix.as_str(), "R" | "C" | "L" | "FB");
    let value = valued.then(|| passive_value(&component.params)).flatten().unwrap_or_else(|| symbol.name.clone());
    let corners = matches!(class, PartClass::Integrated | PartClass::Regulator);
    set_fields(&mut symbol, fields, &Dress { prefix: &prefix, value, keywords: &component.tags, corners, source: SOURCE });
    symbol.sort_items();
    Ok(symbol)
}

fn pins(symbol: &LibSymbol) -> impl Iterator<Item = &Pin> {
    symbol.items.iter().filter_map(|item| match item {
        LibItem::Pin(pin) => Some(pin),
        _ => None,
    })
}

fn pins_mut(symbol: &mut LibSymbol) -> impl Iterator<Item = &mut Pin> {
    symbol.items.iter_mut().filter_map(|item| match item {
        LibItem::Pin(pin) => Some(pin),
        _ => None,
    })
}

fn category_text(component: &Component, category: &str) -> String {
    format!("{} {category}", component.tags.join(" ")).to_ascii_lowercase()
}

pub fn reference_prefix(component: &Component, category: &str) -> String {
    let raw: String = component.params.get("pre").map_or("", String::as_str).chars().take_while(|c| c.is_ascii_alphabetic() || *c == '#').collect();
    let category = category_text(component, category);
    let mapped = match raw.to_ascii_uppercase().as_str() {
        "LED" => "D",
        "USBC" | "USB" | "CN" | "H" | "P" | "CON" | "RF" | "HDR" | "FPC" | "SIM" | "CARD" => "J",
        "KEY" | "S" => "SW",
        "RV" | "VR" => "RV",
        "X" | "XTAL" if category.contains("crystal") || category.contains("oscillator") || category.contains("resonator") => "Y",
        "" => "U",
        _ => "",
    };
    if !mapped.is_empty() {
        return mapped.to_string();
    }
    if category.contains("connector") {
        return "J".to_string();
    }
    raw.to_ascii_uppercase()
}

fn part_class(prefix: &str, component: &Component, category: &str, symbol: &LibSymbol) -> PartClass {
    let category = category_text(component, category);
    let powered = pins(symbol).count() > 2 && pins(symbol).any(|pin| electrical_type(PartClass::Integrated, &pin.name, "0") == PinType::PowerIn);
    match prefix {
        "J" => PartClass::Passive,
        "R" | "C" | "L" | "FB" | "F" | "D" | "Y" | "SW" | "TP" | "RN" | "RV" if !(powered && prefix == "D") => PartClass::Passive,
        "Q" => PartClass::Transistor,
        _ if category.contains("regulator") || category.contains("ldo") => PartClass::Regulator,
        _ => PartClass::Integrated,
    }
}

const MOST_DISAGREEING: f64 = 0.3;

fn plain_pin_name(name: &str) -> String {
    name.replace("~{", "").replace(['{', '}', '#', '~', ' '], "").to_ascii_uppercase()
}

fn names_agree(source: &str, stock: &str) -> bool {
    let (a, b) = (plain_pin_name(source), plain_pin_name(stock));
    let tokens = |name: &str| name.split(['/', '_', '-', '(', ')']).filter(|token| token.len() > 1).map(str::to_string).collect::<BTreeSet<_>>();
    a == b
        || (a.len() > 1 && b.contains(&a))
        || (b.len() > 1 && a.contains(&b))
        || !tokens(&a).is_disjoint(&tokens(&b))
        || (is_supply(&a) && is_supply(&b) && is_ground(&a) == is_ground(&b))
        || (matches!(b.as_str(), "+" | "-") && a.contains(b.as_str()))
}

enum StockAnswer {
    Type(PinType),
    Contradicts,
}

fn stock_answer(stock: &StockSymbol, number: &str, name: &str) -> StockAnswer {
    let Some(pin) = stock.pins.get(number) else { return StockAnswer::Contradicts };
    let unnamed = |name: &str| matches!(plain_pin_name(name).as_str(), "" | "~") || plain_pin_name(name) == number;
    if unnamed(&pin.name) || unnamed(name) || names_agree(name, &pin.name) { StockAnswer::Type(pin.kind) } else { StockAnswer::Contradicts }
}

fn same_pinout<'a>(symbol: &LibSymbol, stock: Option<&'a StockSymbol>, notes: &mut Vec<String>) -> Option<&'a StockSymbol> {
    let stock = stock?;
    let total = pins(symbol).count();
    let contradicting = pins(symbol).filter(|pin| matches!(stock_answer(stock, &pin.number, &pin.name), StockAnswer::Contradicts)).count();
    if contradicting as f64 > total as f64 * MOST_DISAGREEING {
        notes.push(format!("KiCad's stock symbol {} has another pinout ({contradicting} of {total} pins differ); its pin types are not used", stock.id));
        return None;
    }
    Some(stock)
}

fn pin_types_are(count: usize) -> String {
    if count == 1 { "1 pin type is".to_string() } else { format!("{count} pin types are") }
}

fn assign_pin_types(symbol: &mut LibSymbol, class: PartClass, codes: &BTreeMap<(i32, String), String>, stock: Option<&StockSymbol>, notes: &mut Vec<String>) {
    let stock = same_pinout(symbol, stock, notes);
    let mut inferred = Vec::new();
    let judged = matches!(class, PartClass::Integrated | PartClass::Regulator);
    let mut taken = 0;
    for pin in pins_mut(symbol) {
        let code = codes.get(&(pin.unit, pin.number.clone())).map_or("0", String::as_str);
        let known = match stock.map(|stock| stock_answer(stock, &pin.number, &pin.name)) {
            Some(StockAnswer::Type(kind)) => Some(kind),
            Some(StockAnswer::Contradicts) | None => None,
        };
        pin.kind = known.unwrap_or_else(|| electrical_type(class, &pin.name, code));
        if pin.kind == PinType::PowerIn && is_ground(&pin.name) && !pin.name.contains(|letter: char| letter.is_ascii_uppercase()) {
            pin.name = pin.name.to_ascii_uppercase();
        }
        if known.is_some() {
            taken += 1;
        } else if stock.is_some() || pin.kind == PinType::Unspecified || (judged && source_type(code) != Some(pin.kind)) {
            inferred.push((pin.number.clone(), format!("{} {} {}", pin.number, pin.name, pin_type_token(pin.kind))));
        }
    }
    if let Some(stock) = stock {
        notes.push(format!("{} taken from KiCad's stock symbol {}", pin_types_are(taken), stock.id));
    }
    if !inferred.is_empty() {
        inferred.sort_by(|a, b| str_num_cmp(&a.0, &b.0));
        let listed: Vec<String> = inferred.into_iter().map(|(_, line)| line).collect();
        notes.push(format!("{} inferred, not stated by the source ({}); check against the datasheet", pin_types_are(listed.len()), listed.join("; ")));
    }
}

fn direction(orientation: PinOrientation) -> V2 {
    match orientation {
        PinOrientation::Right => V2::new(1, 0),
        PinOrientation::Left => V2::new(-1, 0),
        PinOrientation::Up => V2::new(0, -1),
        PinOrientation::Down => V2::new(0, 1),
    }
}

fn tidy_pins(symbol: &mut LibSymbol, keep_numbers: bool) {
    let text_size = mils_to_iu(50.0);
    let hidden = mils_to_iu(1.0);
    let names_hidden = pins(symbol).all(|pin| pin.name_text_size == hidden || pin.name.is_empty() || pin.name == pin.number);
    let numbers_hidden = !keep_numbers && pins(symbol).all(|pin| pin.number_text_size == hidden);
    let longest = pins(symbol).map(|pin| pin.number.chars().count()).max().unwrap_or(1) as i32;
    let step = mils_to_iu(50.0);
    let needed = if numbers_hidden { 0 } else { (longest * mils_to_iu(42.0) + mils_to_iu(30.0) + step - 1) / step * step };
    for pin in pins_mut(symbol) {
        pin.name_text_size = text_size;
        pin.number_text_size = text_size;
        if pin.length < needed && pin.length > 0 {
            let extra = needed - pin.length;
            let along = direction(pin.orientation);
            pin.position = V2::new(pin.position.x - along.x * extra, pin.position.y - along.y * extra);
            pin.length = needed;
        }
    }
    symbol.show_pin_names = !names_hidden;
    symbol.show_pin_numbers = !numbers_hidden;
}

fn drop_corner_mark(symbol: &mut LibSymbol) {
    let (largest_mark, from_corner) = (mils_to_iu(20.0), mils_to_iu(100.0));
    let bodies: Vec<(i32, V2, V2)> = symbol
        .items
        .iter()
        .filter_map(|item| match item {
            LibItem::Shape(shape) if shape.kind == ShapeKind::Rectangle => bounds([shape.start, shape.end].into_iter()).map(|(low, high)| (shape.unit, low, high)),
            _ => None,
        })
        .collect();
    let near = |value: i32, low: i32, high: i32| value - low <= from_corner || high - value <= from_corner;
    let first_pins: Vec<(i32, V2)> = symbol
        .items
        .iter()
        .filter_map(|item| match item {
            LibItem::Pin(pin) if pin.number == "1" || pin.number == "A1" => {
                let along = direction(pin.orientation);
                Some((pin.unit, pin.position + V2::new(along.x * pin.length, along.y * pin.length)))
            }
            _ => None,
        })
        .collect();
    let beside = |a: V2, b: V2| (a.x - b.x).abs() <= from_corner && (a.y - b.y).abs() <= from_corner * 2;
    symbol.items.retain(|item| {
        let LibItem::Shape(shape) = item else { return true };
        if shape.kind != ShapeKind::Circle || shape.radius() > largest_mark {
            return true;
        }
        !bodies.iter().any(|&(unit, low, high)| {
            let inside = shape.start.x > low.x && shape.start.x < high.x && shape.start.y > low.y && shape.start.y < high.y;
            let cornered = near(shape.start.x, low.x, high.x) && near(shape.start.y, low.y, high.y);
            unit == shape.unit && inside && (cornered || first_pins.iter().any(|&(of, end)| (of == unit || unit == 0) && beside(shape.start, end)))
        })
    });
}

fn fill_body(symbol: &mut LibSymbol) {
    let mut largest: BTreeMap<i32, (usize, i64)> = BTreeMap::new();
    for (index, item) in symbol.items.iter().enumerate() {
        let LibItem::Shape(shape) = item else { continue };
        let closed = shape.kind == ShapeKind::Poly && shape.points.len() > 3 && shape.points.first() == shape.points.last();
        if shape.kind != ShapeKind::Rectangle && !closed {
            continue;
        }
        let (low, high) = match shape.kind {
            ShapeKind::Poly => bounds(shape.points.iter().copied()).unwrap_or((V2::ZERO, V2::ZERO)),
            _ => (shape.start, shape.end),
        };
        let area = i64::from((high.x - low.x).abs()) * i64::from((high.y - low.y).abs());
        let entry = largest.entry(shape.unit).or_insert((index, area));
        if area > entry.1 {
            *entry = (index, area);
        }
    }
    for (index, _) in largest.into_values() {
        if let LibItem::Shape(shape) = &mut symbol.items[index] {
            shape.fill.kind = FillType::Background;
        }
    }
}

fn move_item(item: &mut LibItem, delta: V2) {
    match item {
        LibItem::Shape(shape) => shape_move(shape, delta),
        LibItem::Text(text) => text.text.pos += delta,
        LibItem::TextBox(text) => {
            text.start += delta;
            text.end += delta;
        }
        LibItem::Pin(pin) => pin.position += delta,
    }
}

fn bounds(points: impl Iterator<Item = V2>) -> Option<(V2, V2)> {
    points.fold(None, |found, point| {
        Some(match found {
            None => (point, point),
            Some((low, high)) => (V2::new(low.x.min(point.x), low.y.min(point.y)), V2::new(high.x.max(point.x), high.y.max(point.y))),
        })
    })
}

fn snap(value: i32, grid: i32) -> i32 {
    (f64::from(value) / f64::from(grid)).round() as i32 * grid
}

fn centre_on_grid(symbol: &mut LibSymbol, notes: &mut Vec<String>) {
    let Some(first) = pins(symbol).next().map(|pin| pin.position) else { return };
    let Some((low, high)) = bounds(pins(symbol).map(|pin| pin.position)) else { return };
    let grid = mils_to_iu(100.0);
    let centre = V2::new(low.x / 2 + high.x / 2, low.y / 2 + high.y / 2);
    let moved = first - centre;
    let delta = V2::new(snap(moved.x, grid), snap(moved.y, grid)) - first;
    for item in &mut symbol.items {
        move_item(item, delta);
    }
    let half = mils_to_iu(50.0);
    let off = pins(symbol).filter(|pin| pin.position.x % half != 0 || pin.position.y % half != 0).count();
    if off > 0 {
        notes.push(format!("{off} pins are off the 50 mil grid in the source drawing"));
    }
}

pub fn extent(symbol: &LibSymbol) -> (V2, V2) {
    let points = symbol.items.iter().flat_map(|item| match item {
        LibItem::Pin(pin) => {
            let along = direction(pin.orientation);
            vec![pin.position, pin.position + V2::new(along.x * pin.length, along.y * pin.length)]
        }
        LibItem::Shape(shape) => match shape.kind {
            ShapeKind::Poly => shape.points.clone(),
            ShapeKind::Circle => {
                let radius = shape.radius();
                vec![shape.start - V2::new(radius, radius), shape.start + V2::new(radius, radius)]
            }
            _ => vec![shape.start, shape.end],
        },
        LibItem::Text(_) | LibItem::TextBox(_) => Vec::new(),
    });
    bounds(points).unwrap_or((V2::ZERO, V2::ZERO))
}

fn corner_places(symbol: &LibSymbol) -> Option<(V2, V2)> {
    let vertical: Vec<V2> = pins(symbol).filter(|pin| pin.visible && matches!(pin.orientation, PinOrientation::Up | PinOrientation::Down)).map(|pin| pin.position).collect();
    if vertical.is_empty() {
        return None;
    }
    let body = symbol.items.iter().filter_map(|item| match item {
        LibItem::Shape(shape) if shape.kind == ShapeKind::Rectangle => Some(shape),
        _ => None,
    });
    let (low, high) = bounds(body.flat_map(|shape| [shape.start, shape.end]))?;
    let room = low.x + mils_to_iu(250.0);
    if vertical.iter().any(|pin| pin.y < low.y && pin.x <= room) {
        return None;
    }
    let gap = mils_to_iu(50.0);
    let after_bottom_pins = vertical.iter().filter(|pin| pin.y > high.y).map(|pin| pin.x + mils_to_iu(100.0)).max().unwrap_or(low.x);
    Some((V2::new(low.x, low.y - gap), V2::new(after_bottom_pins, high.y + gap)))
}

fn passive_value(params: &BTreeMap<String, String>) -> Option<String> {
    let value = params.get("Value")?.trim().trim_end_matches(['Ω', '\u{2126}']).trim();
    (!value.is_empty()).then(|| value.to_string())
}

fn add_user_field(symbol: &mut LibSymbol, name: &str, value: &str) {
    if value.is_empty() {
        return;
    }
    let ordinal = symbol.next_field_ordinal();
    let mut field = Field::new(FieldId::User, name, ordinal);
    field.set_text(value);
    field.text.visible = false;
    symbol.fields.push(field);
}

fn stack_hidden_fields(symbol: &mut LibSymbol, middle: i32, below: i32) {
    let step = mils_to_iu(100.0);
    for (row, field) in symbol.fields.iter_mut().filter(|field| !field.text.visible).enumerate() {
        field.text.pos = V2::new(middle, below + step * (row as i32 + 1));
        field.text.h_align = HAlign::Center;
    }
}

pub struct Dress<'a> {
    pub prefix: &'a str,
    pub value: String,
    pub keywords: &'a [String],
    pub corners: bool,
    pub source: &'a str,
}

pub fn set_fields(symbol: &mut LibSymbol, fields: &SymbolFields, dress: &Dress) {
    symbol.fields.retain(|field| MANDATORY_FIELDS.contains(&field.id));
    let (low, high) = extent(symbol);
    let gap = mils_to_iu(100.0);
    let middle = snap(low.x / 2 + high.x / 2, mils_to_iu(50.0));
    let top = snap(low.y - gap, mils_to_iu(50.0));
    let bottom = snap(high.y + gap, mils_to_iu(50.0));
    let footprint = fields.footprint.to_string();
    let corners = dress.corners.then(|| corner_places(symbol)).flatten();
    let (reference_at, value_at, justify) = match corners {
        Some((reference, value)) => (reference, value, HAlign::Left),
        None => (V2::new(middle, top), V2::new(middle, bottom), HAlign::Center),
    };
    for (id, text, place) in [
        (FieldId::Reference, dress.prefix.to_string(), Some(reference_at)),
        (FieldId::Value, dress.value.clone(), Some(value_at)),
        (FieldId::Footprint, footprint, None),
        (FieldId::Datasheet, fields.datasheet.to_string(), None),
        (FieldId::Description, fields.description.to_string(), None),
    ] {
        let Some(field) = symbol.field_mut(id) else { continue };
        field.set_text(&text);
        field.text.pos = place.unwrap_or_default();
        field.text.visible = place.is_some();
        field.text.angle = 0.0;
        field.text.h_align = if place.is_some() { justify } else { HAlign::Center };
        field.text.v_align = VAlign::Center;
        field.text.size = V2::new(mils_to_iu(50.0), mils_to_iu(50.0));
        field.text.font = String::new();
    }
    add_user_field(symbol, "LCSC", fields.number);
    add_user_field(symbol, "JLCPCB Class", fields.class);
    add_user_field(symbol, "MPN", fields.mpn);
    add_user_field(symbol, "Manufacturer", fields.manufacturer);
    add_user_field(symbol, "Package", fields.package);
    add_user_field(symbol, "Source", dress.source);
    stack_hidden_fields(symbol, middle, bottom);
    let mut keywords: Vec<String> = dress.keywords.to_vec();
    keywords.extend([fields.number, fields.package, fields.manufacturer].iter().filter(|text| !text.is_empty()).map(|text| text.to_string()));
    symbol.keywords = keywords.join(" ");
    if let Some((_, item)) = fields.footprint.split_once(':') {
        symbol.fp_filters = vec![item.to_string()];
    }
}
