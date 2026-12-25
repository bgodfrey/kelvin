// Port of KiCad 10.0.8 eeschema/symbol_checker.cpp.

use std::cmp::Ordering;

use crate::libeval::units::{EdaDataType, EdaUnits, SCH_IU_SCALE};
use crate::properties::symbol_view::SymbolView;
use crate::properties::units::message_text_from_value;
use crate::sch::connectivity::items::expand_stacked_pin_notation;
use crate::sch::field::FieldId;
use crate::sch::format::mils_to_iu;
use crate::sch::lib_symbol::{LibItem, LibSymbol, Pin, PinType, PowerKind};
use crate::sch::shape::ShapeKind;
use crate::sch::std_sort::sort_by;

struct Checker<'s> {
    symbol: &'s LibSymbol,
    view: SymbolView,
    units: EdaUnits,
}

impl Checker<'_> {
    fn text(&self, value: i32) -> String {
        message_text_from_value(&SCH_IU_SCALE, self.units, f64::from(value), true, EdaDataType::Distance)
    }

    fn at(&self, x: i32, y: i32) -> (String, String) {
        (self.text(x), self.text(-y))
    }

    fn body_style(&self, body_style: i32) -> String {
        self.view.body_style_description(body_style).to_lowercase()
    }
}

fn graphical_pins(symbol: &LibSymbol) -> Vec<&Pin> {
    symbol
        .items
        .iter()
        .filter_map(|item| match item {
            LibItem::Pin(pin) => Some(pin),
            _ => None,
        })
        .collect()
}

fn check_duplicate_pins(checker: &Checker, messages: &mut Vec<String>) {
    let pins = graphical_pins(checker.symbol);
    let mut logical: Vec<(usize, String)> = Vec::with_capacity(pins.len());
    for (index, pin) in pins.iter().enumerate() {
        let (numbers, valid) = expand_stacked_pin_notation(&pin.number);
        if !valid || numbers.is_empty() {
            logical.push((index, pin.number.clone()));
        } else {
            logical.extend(numbers.into_iter().map(|number| (index, number)));
        }
    }
    sort_by(&mut logical, |(lhs, lhs_number), (rhs, rhs_number)| {
        let order = lhs_number
            .cmp(rhs_number)
            .then(pins[*lhs].body_style.cmp(&pins[*rhs].body_style))
            .then(pins[*lhs].unit.cmp(&pins[*rhs].unit));
        if order == Ordering::Equal && lhs != rhs {
            return lhs < rhs;
        }
        order == Ordering::Less
    });
    for [(prev_index, prev_number), (next_index, next_number)] in logical.array_windows() {
        if prev_number != next_number || prev_index == next_index {
            continue;
        }
        let (prev, next) = (pins[*prev_index], pins[*next_index]);
        if prev.body_style != 0 && next.body_style != 0 && prev.body_style != next.body_style {
            continue;
        }
        let quoted = |pin: &Pin| if pin.name.is_empty() { String::new() } else { format!(" '{}'", pin.name) };
        let (pin_name, next_name) = (quoted(prev), quoted(next));
        let shown = |pin: &Pin, logical_number: &str| {
            if pin.number == logical_number { logical_number.to_string() } else { format!("{logical_number} ({})", pin.number) }
        };
        let (prev_shown, next_shown) = (shown(prev, prev_number), shown(next, next_number));
        let (next_x, next_y) = checker.at(next.position.x, next.position.y);
        let (prev_x, prev_y) = checker.at(prev.position.x, prev.position.y);
        let head = format!("<b>Duplicate pin {next_shown}</b> {next_name} at location <b>({next_x}, {next_y})</b>");
        let mut msg = if checker.view.is_multi_body_style() && next.body_style != 0 {
            let body = checker.body_style(prev.body_style);
            if prev.unit == 0 || next.unit == 0 {
                format!(
                    "{head} conflicts with pin {prev_shown}{} at location <b>({prev_x}, {prev_y})</b> in {body} body style.",
                    prev.name
                )
            } else {
                format!(
                    "{head} conflicts with pin {prev_shown}{pin_name} at location <b>({prev_x}, {prev_y})</b> in units {} and {} of {body} body style.",
                    checker.view.unit_display_name(next.unit),
                    checker.view.unit_display_name(prev.unit)
                )
            }
        } else if prev.unit == 0 || next.unit == 0 {
            format!("{head} conflicts with pin {prev_shown}{pin_name} at location <b>({prev_x}, {prev_y})</b>.")
        } else {
            format!(
                "{head} conflicts with pin {prev_shown}{pin_name} at location <b>({prev_x}, {prev_y})</b> in units {} and {}.",
                checker.view.unit_display_name(next.unit),
                checker.view.unit_display_name(prev.unit)
            )
        };
        msg.push_str("<br><br>");
        messages.push(msg);
    }
}

fn unit_letter(unit: i32) -> char {
    char::from_u32(u32::from(b'A') + (unit - 1) as u32).unwrap_or('?')
}

pub fn check_lib_symbol(symbol: &LibSymbol, grid_for_pins: i32, units: EdaUnits) -> Vec<String> {
    let checker = Checker { symbol, view: SymbolView::of(symbol), units };
    let mut messages = Vec::new();
    let reference_base = symbol.field(FieldId::Reference).map(|field| field.text.text.as_str()).unwrap_or_default();
    match reference_base.chars().last() {
        None => messages.push("<b>Warning: reference is empty</b><br><br>".to_string()),
        Some(last) if "0123456789?".contains(last) => messages.push(
            "<b>Warning: reference prefix</b><br>prefix ending by '0123456789?' can create issues if saved in a symbol library<br><br>"
                .to_string(),
        ),
        Some(_) => {}
    }
    check_duplicate_pins(&checker, &mut messages);

    let mut pin_list = graphical_pins(symbol);
    sort_by(&mut pin_list, |a, b| a.number.cmp(&b.number).then(a.body_style.cmp(&b.body_style)).then(a.unit.cmp(&b.unit)) == Ordering::Less);
    let min_grid_size = mils_to_iu(25.0);
    let clamped_grid_size = grid_for_pins.max(min_grid_size);

    if symbol.power != PowerKind::Normal {
        if symbol.unit_count != 1 {
            messages.push("<b>A Power Symbol should have only one unit</b><br><br>".to_string());
        }
        if pin_list.len() != 1 {
            messages.push("<b>A Power Symbol should have only one pin</b><br><br>".to_string());
        }
        if let Some(pin) = pin_list.first() {
            if pin.kind != PinType::PowerIn && pin.kind != PinType::PowerOut {
                messages.push("<b>Suspicious Power Symbol</b><br>Only an input or output power pin has meaning<br><br>".to_string());
            }
            if pin.kind == PinType::PowerIn && !pin.visible {
                messages.push("<b>Suspicious Power Symbol</b><br>Invisible input power pins are no longer required<br><br>".to_string());
            }
        }
    }

    let multi_body = checker.view.is_multi_body_style();
    let single_unit = symbol.unit_count <= 1;
    for pin in &pin_list {
        let pin_name = if pin.name.is_empty() || pin.name == "~" { String::new() } else { format!("'{}'", pin.name) };
        let number = &pin.number;
        let (x, y) = checker.at(pin.position.x, pin.position.y);
        let place = |body: Option<String>| match (body, single_unit) {
            (Some(body), true) => format!(" in {body} body style."),
            (Some(body), false) => format!(" in unit {} of {body} body style.", unit_letter(pin.unit)),
            (None, true) => ".".to_string(),
            (None, false) => format!(" in unit {}.", unit_letter(pin.unit)),
        };
        let body = (multi_body && pin.body_style != 0).then(|| checker.body_style(pin.body_style));
        if symbol.power != PowerKind::Global && pin.kind == PinType::PowerIn && !pin.visible {
            let mut msg = format!("Info: <b>Hidden power pin {number}</b> {pin_name} at location <b>({x}, {y})</b>{}", place(body.clone()));
            msg.push_str("<br>(Hidden power pins will drive their pin names on to any connected nets.)<br><br>");
            messages.push(msg);
        }
        if pin.position.x % clamped_grid_size != 0 || pin.position.y % clamped_grid_size != 0 {
            let tail = match (&body, single_unit) {
                (Some(body), true) => format!(" of {body} body style."),
                _ => place(body.clone()),
            };
            messages.push(format!("<b>Off grid pin {number}</b> {pin_name} at location <b>({x}, {y})</b>{tail}<br><br>"));
        }
    }

    check_lib_symbol_graphics(&checker, &mut messages);
    messages
}

fn check_lib_symbol_graphics(checker: &Checker, messages: &mut Vec<String>) {
    for item in &checker.symbol.items {
        let LibItem::Shape(shape) = item else { continue };
        let (x, y) = checker.at(shape.start.x, shape.start.y);
        match shape.kind {
            ShapeKind::Circle if shape.radius() <= 0 => {
                messages.push(format!("<b>Graphic circle has radius = 0</b> at location <b>({x}, {y})</b>.<br>"));
            }
            ShapeKind::Rectangle if shape.start == shape.end => {
                messages.push(format!("<b>Graphic rectangle has size 0</b> at location <b>({x}, {y})</b>.<br>"));
            }
            _ => {}
        }
    }
}
