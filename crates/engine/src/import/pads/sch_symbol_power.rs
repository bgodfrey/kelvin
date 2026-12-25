// Port of KiCad 10.0.8 eeschema/sch_io/pads/pads_sch_symbol_builder.cpp: the power symbols that stand for PADS power and
// ground decals.

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::common::{FillType, LibId, LineStyle, Stroke};
use crate::sch::field::FieldId;
use crate::sch::format::{ki_round, IU_PER_MM};
use crate::sch::lib_symbol::{LibItem, LibSymbol, Pin, PinOrientation, PinType, PowerKind};
use crate::sch::shape::{Shape, ShapeKind};

use super::pcb_io_pads::from_utf8;

fn mm(value: f64) -> i32 {
    ki_round(value * IU_PER_MM)
}

fn poly(points: &[(f64, f64)], filled: bool) -> LibItem {
    let mut shape = Shape::new(ShapeKind::Poly, Kiid::random());
    shape.points = points.iter().map(|(x, y)| V2::new(mm(*x), mm(*y))).collect();
    shape.stroke = Stroke::new(0, LineStyle::Solid);
    if filled {
        shape.fill.kind = FillType::Outline;
    }
    LibItem::Shape(shape)
}

fn bar(start: (f64, f64), end: (f64, f64)) -> LibItem {
    let mut shape = Shape::new(ShapeKind::Rectangle, Kiid::random());
    shape.start = V2::new(mm(start.0), mm(start.1));
    shape.end = V2::new(mm(end.0), mm(end.1));
    shape.stroke = Stroke::new(mm(0.254), LineStyle::Solid);
    shape.fill.kind = FillType::Outline;
    LibItem::Shape(shape)
}

pub fn build_kicad_power_symbol(kicad_name: &str) -> LibSymbol {
    let mut sym = LibSymbol::new(&from_utf8(kicad_name));
    sym.power = PowerKind::Global;
    sym.show_pin_numbers = false;
    sym.show_pin_names = false;

    let upper = kicad_name.to_ascii_uppercase();
    let is_ground = matches!(upper.as_str(), "GND" | "GNDA" | "GNDPWR");
    let is_gndd = upper == "GNDD";
    let is_pwr_bar = upper == "PWR_BAR";
    let is_pwr_triangle = upper == "PWR_TRIANGLE";
    let is_vee = matches!(upper.as_str(), "VEE" | "VSS");
    let is_earth = matches!(upper.as_str(), "EARTH" | "CHASSIS");

    let orientation = if is_ground {
        sym.items.push(poly(&[(0.0, 0.0), (0.0, -1.27), (1.27, -1.27), (0.0, -2.54), (-1.27, -1.27), (0.0, -1.27)], false));
        PinOrientation::Down
    } else if is_gndd || is_pwr_bar {
        sym.items.push(bar((-1.27, -1.524), (1.27, -2.032)));
        sym.items.push(poly(&[(0.0, 0.0), (0.0, -1.524)], false));
        PinOrientation::Down
    } else if is_pwr_triangle {
        sym.items.push(poly(&[(0.762, 1.27), (-0.762, 1.27), (0.0, 2.54), (0.762, 1.27)], true));
        sym.items.push(poly(&[(0.0, 0.0), (0.0, 1.27)], false));
        PinOrientation::Up
    } else if is_vee {
        sym.items.push(poly(&[(-0.762, -1.27), (0.0, -2.54)], false));
        sym.items.push(poly(&[(0.0, -2.54), (0.762, -1.27)], false));
        sym.items.push(poly(&[(0.0, 0.0), (0.0, -2.54)], false));
        PinOrientation::Down
    } else if is_earth {
        sym.items.push(poly(&[(-1.27, -1.27), (1.27, -1.27)], false));
        sym.items.push(poly(&[(-0.762, -1.778), (0.762, -1.778)], false));
        sym.items.push(poly(&[(-0.254, -2.286), (0.254, -2.286)], false));
        sym.items.push(poly(&[(0.0, 0.0), (0.0, -1.27)], false));
        PinOrientation::Down
    } else {
        sym.items.push(poly(&[(-0.762, 1.27), (0.0, 2.54)], false));
        sym.items.push(poly(&[(0.0, 2.54), (0.762, 1.27)], false));
        sym.items.push(poly(&[(0.0, 0.0), (0.0, 2.54)], false));
        PinOrientation::Up
    };
    sym.sort_items();

    let mut pin = Pin::new();
    pin.set_number("1");
    pin.set_name(&from_utf8(kicad_name));
    pin.kind = PinType::PowerIn;
    pin.visible = false;
    pin.length = 0;
    pin.position = V2::ZERO;
    pin.orientation = orientation;
    sym.items.push(LibItem::Pin(pin));
    sym.sort_items();

    if let Some(reference) = sym.field_mut(FieldId::Reference) {
        reference.text.text = "#PWR".to_string();
        reference.text.visible = false;
    }
    sym
}

pub fn get_power_style_from_variant(decal_name: &str, pin_type: &str) -> &'static str {
    let upper = decal_name.to_ascii_uppercase();
    let is_positive = upper.starts_with('+');
    let is_ground = pin_type == "G";

    if upper.contains("RAIL") {
        return if is_positive { "PWR_BAR" } else { "GNDD" };
    }
    if upper.contains("ARROW") {
        return if is_positive { "PWR_TRIANGLE" } else { "VEE" };
    }
    if upper.contains("BUBBLE") {
        return if is_positive { "VCC" } else { "VEE" };
    }
    if is_ground {
        if upper.contains("CH") {
            return "Chassis";
        }
        return "GND";
    }
    if is_positive {
        "VCC"
    } else {
        "VEE"
    }
}

pub fn is_power_symbol(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    if matches!(upper.as_str(), "GND" | "AGND" | "DGND" | "PGND" | "EARTH" | "CHASSIS" | "VSS" | "0V") {
        return true;
    }
    if matches!(upper.as_str(), "VCC" | "VDD" | "VEE" | "VPP" | "VBAT" | "VBUS" | "V+" | "V-") {
        return true;
    }
    upper.len() >= 2 && (upper.starts_with('+') || upper.starts_with('-'))
}

pub fn get_kicad_power_symbol_id(pads_name: &str) -> Option<LibId> {
    const MAPPINGS: &[(&str, &str)] = &[
        ("GND", "GND"),
        ("AGND", "GND"),
        ("DGND", "GNDD"),
        ("PGND", "GNDPWR"),
        ("EARTH", "Earth"),
        ("CHASSIS", "Chassis"),
        ("VSS", "VSS"),
        ("0V", "GND"),
        ("VCC", "VCC"),
        ("VDD", "VDD"),
        ("VEE", "VEE"),
        ("VPP", "VPP"),
        ("VBAT", "VBAT"),
        ("VBUS", "VBUS"),
        ("V+", "VCC"),
        ("V-", "VEE"),
        ("+5V", "+5V"),
        ("-5V", "-5V"),
        ("+3V3", "+3V3"),
        ("+3.3V", "+3V3"),
        ("+12V", "+12V"),
        ("-12V", "-12V"),
        ("+15V", "+15V"),
        ("-15V", "-15V"),
        ("+1V8", "+1V8"),
        ("+2V5", "+2V5"),
        ("+9V", "+9V"),
        ("+24V", "+24V"),
    ];
    let upper = pads_name.to_ascii_uppercase();
    let id = |item: &str| LibId { lib_nickname: "power".to_string(), item_name: item.to_string() };
    if let Some((_, symbol)) = MAPPINGS.iter().find(|(pads, _)| *pads == upper) {
        return Some(id(symbol));
    }
    if upper.len() >= 2 && upper.starts_with('+') {
        return Some(id("VCC"));
    }
    if upper.len() >= 2 && upper.starts_with('-') {
        return Some(id("VEE"));
    }
    None
}
