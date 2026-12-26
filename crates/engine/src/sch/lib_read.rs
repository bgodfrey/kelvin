// Port of KiCad 10.0.8 eeschema/sch_io/kicad_sexpr/sch_io_kicad_sexpr_parser.cpp (ParseLib, parseLibSymbol and the
// symbol draw items) and eeschema/sch_io/kicad_sexpr/sch_io_kicad_sexpr_lib_cache.cpp (Load, updateParentSymbolLinks).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sexpr::{self, List, Node};

use super::line_ending::parse_line_ending;
use super::common::{EdaText, LibId, Stroke, unescape_string};
use super::embedded::parse_embedded;
use super::field::{Field, FieldId, MANDATORY_FIELDS};
use super::lib_symbol::{LibItem, LibSymbol, Pin, PinAlt, PinOrientation, PinShape, PinType, PowerKind, SymbolLib};
use super::read::{
    R, Reader, bool_arg, child_lists, lists_named, convert_to_new_overbar_notation, expect_list, f64_arg, int_arg, iu_arg,
    maybe_absent_bool, parse_err, parse_fill, parse_header, parse_stroke, raw_arg, string_arg, token, xy_arg,
};
use super::shape::{Shape, ShapeKind, calc_arc_center_angle, to_i};
use super::text::{Text, TextBox, TextBoxLayer};
use super::{SchError, write_symbol_lib};
use crate::kicad11::{Kind, View, header_version};
use std::sync::Arc;

pub fn parse_symbol_lib(source: &str) -> Result<SymbolLib, SchError> {
    let Some(view) = View::of(source, Kind::SymbolLib).map_err(|error| parse_err(0, error.to_string()))? else { return parse_lib_text(source) };
    let mut lib = parse_lib_text(&view.text)?;
    lib.version = header_version(source).unwrap_or(lib.version);
    crate::kicad11::mark_pad_maps(source, lib.symbols.iter_mut());
    let base = write_symbol_lib(&lib);
    lib.kicad11 = Some(Arc::new(view.origin(source, base)));
    Ok(lib)
}

fn parse_lib_text(source: &str) -> Result<SymbolLib, SchError> {
    let root = sexpr::parse(source).map_err(SchError::Syntax)?;
    if root.name() != "kicad_symbol_lib" {
        return Err(parse_err(root.span.start, format!("Cannot parse '{}' as a header.", root.name())));
    }
    let (version, items) = parse_header(&root, crate::backplane::symbol_lib_file_version())?;
    let mut r = Reader::new(version);
    let mut version_checked = false;
    let mut check_version = |r: &Reader| {
        if !version_checked && r.version > crate::backplane::symbol_lib_file_version() {
            return Err(SchError::FutureFormat { version: r.version, generator_version: r.generator_version.clone() });
        }
        version_checked = true;
        Ok(())
    };
    let mut lib = SymbolLib { version, generator_version: String::new(), symbols: Vec::new(), kicad11: None };
    let mut slots: HashMap<String, usize> = HashMap::new();
    for node in items {
        let item = expect_list(node)?;
        match item.name() {
            "generator" | "host" => {
                string_arg(item, 0)?;
            }
            "generator_version" => {
                r.generator_version = string_arg(item, 0)?;
                check_version(&r)?;
            }
            "symbol" => {
                check_version(&r)?;
                let symbol = parse_lib_symbol(&mut r, item)?;
                insert_symbol(&mut lib.symbols, &mut slots, symbol);
            }
            _ => return Err(parse_err(item.span.start, "Expecting symbol, generator, or generator_version")),
        }
    }
    lib.generator_version = r.generator_version;
    update_parent_symbol_links(&mut lib.symbols, root.span.start)?;
    Ok(lib)
}

pub fn insert_symbol(symbols: &mut Vec<LibSymbol>, slots: &mut HashMap<String, usize>, symbol: LibSymbol) {
    match slots.get(&symbol.name) {
        Some(&slot) => symbols[slot] = symbol,
        None => {
            slots.insert(symbol.name.clone(), symbols.len());
            symbols.push(symbol);
        }
    }
}

fn update_parent_symbol_links(symbols: &mut [LibSymbol], offset: usize) -> R<()> {
    let slots: BTreeMap<String, usize> = symbols.iter().enumerate().map(|(index, symbol)| (symbol.name.clone(), index)).collect();
    for &index in slots.values() {
        if symbols[index].parent_name.is_empty() {
            continue;
        }
        let Some(&parent) = slots.get(&symbols[index].parent_name) else {
            return Err(parse_err(offset, format!("No parent for extended symbol {} found in library", symbols[index].name)));
        };
        let mut visited = BTreeSet::from([index]);
        let mut ancestor = Some(parent);
        while let Some(at) = ancestor.filter(|&at| visited.insert(at)) {
            ancestor = symbols[at].is_derived.then(|| slots[&symbols[at].parent_name]);
        }
        symbols[index].is_derived = ancestor.is_none();
    }
    Ok(())
}

enum DrawItem {
    Item(LibItem),
    Field(Field),
}

pub fn parse_lib_symbol(r: &mut Reader, list: &List<'_>) -> R<LibSymbol> {
    let name = string_arg(list, 0)?.replace("{slash}", "/");
    let id = LibId::parse(&name)
        .map_err(|_| parse_err(list.span.start, format!("Symbol {name} contains an invalid character")))?;
    let mut symbol = LibSymbol::new(&id.item_name);
    symbol.lib_id = id;
    let symbol_name = symbol.name.clone();
    for node in &list.args()[1..] {
        let item = expect_list(node)?;
        match item.name() {
            "power" => {
                symbol.power = match item.args().first() {
                    None => PowerKind::Global,
                    Some(node) => match token(node) {
                        Some("global") => PowerKind::Global,
                        Some("local") => PowerKind::Local,
                        _ => return Err(parse_err(node.span().start, "Expecting global or local")),
                    },
                }
            }
            "body_styles" => parse_body_styles(item, &mut symbol)?,
            "pin_names" => parse_pin_names(item, &mut symbol)?,
            "pin_numbers" => parse_pin_numbers(item, &mut symbol)?,
            "exclude_from_sim" => symbol.excluded_from_sim = bool_arg(item, 0)?,
            "in_bom" => symbol.excluded_from_bom = !bool_arg(item, 0)?,
            "on_board" => symbol.excluded_from_board = !bool_arg(item, 0)?,
            "in_pos_files" => symbol.excluded_from_pos_files = !bool_arg(item, 0)?,
            "duplicate_pin_numbers_are_jumpers" => symbol.duplicate_pin_numbers_are_jumpers = bool_arg(item, 0)?,
            "jumper_pin_groups" => {
                for group in child_lists(item) {
                    let mut pins = BTreeSet::new();
                    for pin in &group?.items {
                        match pin {
                            Node::Atom(atom) if atom.quoted => {
                                pins.insert(atom.text().into_owned());
                            }
                            _ => return Err(parse_err(pin.span().start, "Expecting list of pin names")),
                        }
                    }
                    symbol.jumper_pin_groups.push(pins);
                }
            }
            "property" => parse_lib_property(r, item, &mut symbol)?,
            "extends" => symbol.parent_name = string_arg(item, 0)?.replace("{slash}", "/"),
            "symbol" => parse_unit(r, item, &mut symbol, &symbol_name)?,
            "arc" | "bezier" | "circle" | "ellipse" | "ellipse_arc" | "pin" | "polyline" | "rectangle" | "text" | "text_box" => {
                let draw_item = parse_symbol_draw_item(r, item, 1, 1)?;
                add_draw_item(&mut symbol, draw_item);
            }
            "embedded_fonts" => symbol.embedded_fonts = bool_arg(item, 0)?,
            "embedded_files" => parse_embedded(item, &mut symbol.embedded_files)?,
            _ => {
                return Err(parse_err(
                    item.span.start,
                    "Expecting pin_names, pin_numbers, arc, bezier, circle, pin, polyline, rectangle, or text",
                ));
            }
        }
    }
    symbol.sort_items();
    if r.version < 20250827 && !symbol.is_multi_body_style() {
        symbol.demorgan = symbol.has_legacy_alternate_body_style();
    }
    let body_style_count = symbol.body_style_count();
    symbol.items.retain(|item| item.body_style() <= body_style_count);
    Ok(symbol)
}

fn add_draw_item(symbol: &mut LibSymbol, item: DrawItem) {
    match item {
        DrawItem::Item(item) => symbol.items.push(item),
        DrawItem::Field(field) => symbol.fields.push(field),
    }
}

fn parse_body_styles(list: &List<'_>, symbol: &mut LibSymbol) -> R<()> {
    let mut names = Vec::new();
    for node in list.args() {
        if token(node) == Some("demorgan") {
            symbol.demorgan = true;
            continue;
        }
        let Some(atom) = node.as_atom() else { return Err(parse_err(node.span().start, "Invalid property value")) };
        names.push(atom.text().into_owned());
    }
    if !names.is_empty() {
        symbol.body_style_names = names;
    }
    Ok(())
}

fn parse_pin_names(list: &List<'_>, symbol: &mut LibSymbol) -> R<()> {
    for node in list.args() {
        if token(node) == Some("hide") {
            symbol.show_pin_names = false;
            continue;
        }
        let item = expect_list(node)?;
        match item.name() {
            "offset" => symbol.pin_name_offset = iu_arg(item, 0)?,
            "hide" => symbol.show_pin_names = !bool_arg(item, 0)?,
            _ => return Err(parse_err(item.span.start, "Expecting offset or hide")),
        }
    }
    Ok(())
}

fn parse_pin_numbers(list: &List<'_>, symbol: &mut LibSymbol) -> R<()> {
    for node in list.args() {
        if token(node) == Some("hide") {
            symbol.show_pin_numbers = false;
            continue;
        }
        let item = expect_list(node)?;
        match item.name() {
            "hide" => symbol.show_pin_numbers = !bool_arg(item, 0)?,
            _ => return Err(parse_err(item.span.start, "Expecting hide")),
        }
    }
    Ok(())
}

fn private_prefix<'b, 'a>(args: &'b [Node<'a>], private: &mut bool) -> &'b [Node<'a>] {
    match args.first() {
        Some(node) if token(node) == Some("private") => {
            *private = true;
            &args[1..]
        }
        _ => args,
    }
}

fn parse_lib_property(r: &Reader, list: &List<'_>, symbol: &mut LibSymbol) -> R<()> {
    let mut private = false;
    let args = private_prefix(list.args(), &mut private);
    let name_node = args.first().ok_or_else(|| parse_err(list.span.start, "Invalid property name"))?;
    let name = name_node.as_atom().ok_or_else(|| parse_err(name_node.span().start, "Invalid property name"))?.text();
    if name.is_empty() {
        return Err(parse_err(name_node.span().start, "Empty property name"));
    }
    let id = MANDATORY_FIELDS
        .iter()
        .copied()
        .find(|id| id.canonical_name().to_lowercase() == name.to_lowercase())
        .unwrap_or(FieldId::User);
    let ordinal = if id == FieldId::User { symbol.next_field_ordinal() } else { 0 };
    let mut field = Field::new(id, &name, ordinal);
    field.private = private;
    let value_node = args.get(1).ok_or_else(|| parse_err(list.span.end, "Invalid property value"))?;
    let value_atom = value_node.as_atom().ok_or_else(|| parse_err(value_node.span().start, "Invalid property value"))?;
    let value = if r.version < 20250318 && value_atom.raw == "~" { String::new() } else { value_atom.text().into_owned() };
    field.set_text(&value);
    for node in &args[2..] {
        let item = expect_list(node)?;
        match item.name() {
            "id" => {
                int_arg(item, 0)?;
            }
            "at" => {
                field.text.pos = xy_inv(item, 0)?;
                field.text.angle = f64_arg(item, 2)?;
            }
            "hide" => field.text.visible = !bool_arg(item, 0)?,
            "effects" => r.parse_eda_text(item, &mut field.text, field.id == FieldId::Value, true)?,
            "show_name" => field.show_name = maybe_absent_bool(node, true)?,
            "do_not_autoplace" => field.can_autoplace = !maybe_absent_bool(node, true)?,
            _ => return Err(parse_err(item.span.start, "Expecting id, at, hide, show_name, do_not_autoplace, or effects")),
        }
    }
    if field.id.is_mandatory() {
        let existing = symbol.field_mut(field.id).expect("a library symbol has every mandatory field");
        *existing = field;
        return Ok(());
    }
    match name.as_ref() {
        "ki_keywords" => symbol.keywords = value,
        "ki_description" => symbol.field_mut(FieldId::Description).expect("mandatory").set_text(&value),
        "ki_fp_filters" => {
            symbol.fp_filters = value.split([' ', '\t', '\r', '\n']).filter(|s| !s.is_empty()).map(unescape_string).collect();
        }
        "ki_locked" => symbol.units_locked = true,
        _ => {
            let base_name = field.name.clone();
            let mut taken = symbol.field_by_name(&base_name).is_some();
            let mut attempt = 1;
            while attempt < 10 && taken {
                let new_name = format!("{base_name}_{attempt}");
                taken = symbol.field_by_name(&new_name).is_some();
                if !taken {
                    field.set_name(&new_name);
                }
                attempt += 1;
            }
            if !taken {
                symbol.fields.push(field);
            }
        }
    }
    Ok(())
}

fn parse_unit(r: &mut Reader, list: &List<'_>, symbol: &mut LibSymbol, symbol_name: &str) -> R<()> {
    let name = string_arg(list, 0)?.replace("{slash}", "/");
    if !name.starts_with(symbol_name) {
        return Err(parse_err(list.span.start, format!("Invalid symbol unit name prefix {name}")));
    }
    let suffix: String = name.chars().skip(symbol_name.chars().count() + 1).collect();
    let mut tokens: Vec<&str> = suffix.split('_').collect();
    if tokens.last() == Some(&"") {
        tokens.pop();
    }
    if tokens.len() != 2 {
        return Err(parse_err(list.span.start, format!("Invalid symbol unit name suffix {suffix}")));
    }
    let unit: i32 = tokens[0].parse().map_err(|_| parse_err(list.span.start, format!("Invalid symbol unit number {suffix}")))?;
    let body_style: i32 =
        tokens[1].parse().map_err(|_| parse_err(list.span.start, format!("Invalid symbol body style number {suffix}")))?;
    if unit > symbol.unit_count {
        symbol.unit_count = unit;
    }
    for node in &list.args()[1..] {
        let item = expect_list(node)?;
        match item.name() {
            "unit_name" => {
                let Some(atom) = item.atom(0) else { return Err(parse_err(item.span.start, "Expecting )")) };
                symbol.unit_display_names.insert(unit, atom.text().into_owned());
            }
            "arc" | "bezier" | "circle" | "ellipse" | "ellipse_arc" | "pin" | "polyline" | "rectangle" | "text" | "text_box" => {
                let draw_item = parse_symbol_draw_item(r, item, unit, body_style)?;
                add_draw_item(symbol, draw_item);
            }
            _ => return Err(parse_err(item.span.start, "Expecting arc, bezier, circle, pin, polyline, rectangle, or text")),
        }
    }
    Ok(())
}

fn parse_symbol_draw_item(r: &Reader, list: &List<'_>, unit: i32, body_style: i32) -> R<DrawItem> {
    let item = match list.name() {
        "arc" => LibItem::Shape(parse_symbol_arc(r, list)?),
        "bezier" => LibItem::Shape(parse_symbol_bezier(list)?),
        "circle" => LibItem::Shape(parse_symbol_circle(list)?),
        "ellipse" => LibItem::Shape(parse_symbol_ellipse(list, ShapeKind::Ellipse)?),
        "ellipse_arc" => LibItem::Shape(parse_symbol_ellipse(list, ShapeKind::EllipseArc)?),
        "pin" => LibItem::Pin(parse_symbol_pin(r, list)?),
        "polyline" => LibItem::Shape(parse_symbol_poly_line(list)?),
        "rectangle" => LibItem::Shape(parse_symbol_rectangle(list)?),
        "text" => match parse_symbol_text(r, list)? {
            Some(text) => LibItem::Text(text),
            None => return Ok(DrawItem::Field(Field::new(FieldId::User, "", 0))),
        },
        "text_box" => LibItem::TextBox(parse_symbol_text_box(r, list)?),
        _ => return Err(parse_err(list.span.start, "Expecting arc, bezier, circle, pin, polyline, rectangle, or text")),
    };
    let mut item = item;
    match &mut item {
        LibItem::Shape(s) => (s.unit, s.body_style) = (unit, body_style),
        LibItem::Text(t) => (t.unit, t.body_style) = (unit, body_style),
        LibItem::TextBox(t) => (t.unit, t.body_style) = (unit, body_style),
        LibItem::Pin(p) => (p.unit, p.body_style) = (unit, body_style),
    }
    Ok(DrawItem::Item(item))
}

pub fn xy_inv(list: &List<'_>, index: usize) -> R<V2> {
    let point = xy_arg(list, index)?;
    Ok(V2::new(point.x, -point.y))
}

fn parse_shape_style(child: &List<'_>, shape: &mut Shape, stroke: &mut Stroke) -> R<bool> {
    match child.name() {
        "stroke" => {
            parse_stroke(child, stroke)?;
            shape.stroke = *stroke;
        }
        "fill" => shape.fill = parse_fill(child)?,
        "start_shape" | "end_shape" if matches!(shape.kind, ShapeKind::Arc | ShapeKind::Bezier | ShapeKind::Poly | ShapeKind::EllipseArc) => {
            return parse_line_ending(child, &mut shape.endings);
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn parse_symbol_arc(r: &Reader, list: &List<'_>) -> R<Shape> {
    let mut arc = Shape::new(ShapeKind::Arc, Kiid::NIL);
    let mut start_point = V2::new(1, 0);
    let mut mid_point = V2::new(1, 1);
    let mut end_point = V2::new(0, 1);
    let mut has_mid_point = false;
    let mut stroke = Stroke::default_line();
    let mut center = V2::ZERO;
    let mut has_angles = false;
    for node in private_prefix(list.args(), &mut arc.private) {
        let child = expect_list(node)?;
        match child.name() {
            "start" => start_point = xy_inv(child, 0)?,
            "mid" => {
                mid_point = xy_inv(child, 0)?;
                has_mid_point = true;
            }
            "end" => end_point = xy_inv(child, 0)?,
            "radius" => {
                for sub in child_lists(child) {
                    let sub = sub?;
                    match sub.name() {
                        "at" => center = xy_inv(sub, 0)?,
                        "length" => {
                            iu_arg(sub, 0)?;
                        }
                        "angles" => {
                            f64_arg(sub, 0)?;
                            f64_arg(sub, 1)?;
                            has_angles = true;
                        }
                        _ => return Err(parse_err(sub.span.start, "Expecting at, length, or angles")),
                    }
                }
            }
            _ => {
                if !parse_shape_style(child, &mut arc, &mut stroke)? {
                    return Err(parse_err(child.span.start, "Expecting start, mid, end, radius, stroke, or fill"));
                }
            }
        }
    }
    if has_mid_point {
        arc.set_arc_geometry(start_point, mid_point, end_point);
        if r.version <= 20230121 {
            let arc_angle = arc.arc_angle();
            if arc_angle > 180.0 {
                arc.start = end_point;
                arc.end = start_point;
                arc.arc_center = to_i(calc_arc_center_angle(arc.start, arc.end, 360.0 - arc_angle));
            } else if arc_angle == 180.0 {
                arc.arc_center = to_i(calc_arc_center_angle(arc.start, arc.end, 179.5));
            }
        }
    } else if has_angles {
        arc.arc_center = center;
        arc.start = end_point;
        arc.end = start_point;
        if arc.arc_angle() > 180.0 {
            arc.start = start_point;
            arc.end = end_point;
        }
    }
    Ok(arc)
}

fn parse_symbol_ellipse(list: &List<'_>, kind: ShapeKind) -> R<Shape> {
    let mut shape = Shape::new(kind, Kiid::NIL);
    let mut stroke = Stroke::default_line();
    shape.ellipse.end = 360.0;
    for node in private_prefix(list.args(), &mut shape.private) {
        let child = expect_list(node)?;
        match child.name() {
            "center" => shape.ellipse.center = xy_inv(child, 0)?,
            "major_radius" => shape.ellipse.major = iu_arg(child, 0)?,
            "minor_radius" => shape.ellipse.minor = iu_arg(child, 0)?,
            "rotation_angle" => shape.ellipse.rotation = f64_arg(child, 0)?,
            "start_angle" if kind == ShapeKind::EllipseArc => shape.ellipse.start = f64_arg(child, 0)?,
            "end_angle" if kind == ShapeKind::EllipseArc => shape.ellipse.end = f64_arg(child, 0)?,
            _ => {
                if !parse_shape_style(child, &mut shape, &mut stroke)? {
                    return Err(parse_err(child.span.start, "Expecting center, major_radius, minor_radius, rotation_angle, start_angle, end_angle, stroke, or fill"));
                }
            }
        }
    }
    shape.update_ellipse_ends();
    Ok(shape)
}

fn parse_symbol_bezier(list: &List<'_>) -> R<Shape> {
    let mut bezier = Shape::new(ShapeKind::Bezier, Kiid::NIL);
    let mut stroke = Stroke::default_line();
    for node in private_prefix(list.args(), &mut bezier.private) {
        let child = expect_list(node)?;
        if child.name() == "pts" {
            for (index, pt) in child_lists(child).enumerate() {
                let pt = pt?;
                if pt.name() != "xy" {
                    return Err(parse_err(pt.span.start, "Expecting xy"));
                }
                let point = xy_inv(pt, 0)?;
                match index {
                    0 => bezier.start = point,
                    1 => bezier.bezier_c1 = point,
                    2 => bezier.bezier_c2 = point,
                    3 => bezier.end = point,
                    _ => return Err(parse_err(pt.span.start, "Unexpected control point")),
                }
            }
        } else if !parse_shape_style(child, &mut bezier, &mut stroke)? {
            return Err(parse_err(child.span.start, "Expecting pts, stroke, or fill"));
        }
    }
    Ok(bezier)
}

fn parse_symbol_circle(list: &List<'_>) -> R<Shape> {
    let mut circle = Shape::new(ShapeKind::Circle, Kiid::NIL);
    let mut stroke = Stroke::default_line();
    let mut center = V2::ZERO;
    let mut radius = 1;
    for node in private_prefix(list.args(), &mut circle.private) {
        let child = expect_list(node)?;
        match child.name() {
            "center" => center = xy_inv(child, 0)?,
            "radius" => radius = iu_arg(child, 0)?,
            _ => {
                if !parse_shape_style(child, &mut circle, &mut stroke)? {
                    return Err(parse_err(child.span.start, "Expecting center, radius, stroke, or fill"));
                }
            }
        }
    }
    circle.start = center;
    circle.end = V2::new(center.x + radius, center.y);
    Ok(circle)
}

fn parse_symbol_poly_line(list: &List<'_>) -> R<Shape> {
    let mut poly = Shape::new(ShapeKind::Poly, Kiid::NIL);
    let mut stroke = Stroke::default_line();
    for node in private_prefix(list.args(), &mut poly.private) {
        let child = expect_list(node)?;
        if child.name() == "pts" {
            for pt in lists_named(child, 0, "xy") {
                let pt = pt?;
                poly.points.push(xy_inv(pt, 0)?);
            }
        } else if !parse_shape_style(child, &mut poly, &mut stroke)? {
            return Err(parse_err(child.span.start, "Expecting pts, stroke, or fill"));
        }
    }
    crate::backplane::close_filled_polyline(&mut poly);
    Ok(poly)
}

pub fn move_rectangle_to(shape: &mut Shape, position: V2) {
    let delta = position - shape.start;
    shape.start = position;
    shape.end += delta;
}

fn parse_symbol_rectangle(list: &List<'_>) -> R<Shape> {
    let mut rectangle = Shape::new(ShapeKind::Rectangle, Kiid::NIL);
    let mut stroke = Stroke::default_line();
    for node in private_prefix(list.args(), &mut rectangle.private) {
        let child = expect_list(node)?;
        match child.name() {
            "start" => move_rectangle_to(&mut rectangle, xy_inv(child, 0)?),
            "end" => rectangle.end = xy_inv(child, 0)?,
            "radius" => rectangle.set_corner_radius((f64_arg(child, 0)? * super::format::IU_PER_MM) as i32),
            _ => {
                if !parse_shape_style(child, &mut rectangle, &mut stroke)? {
                    return Err(parse_err(child.span.start, "Expecting start, end, stroke, or fill"));
                }
            }
        }
    }
    Ok(rectangle)
}

fn pin_type(node: Option<&Node<'_>>, offset: usize) -> R<PinType> {
    Ok(match node.and_then(token) {
        Some("input") => PinType::Input,
        Some("output") => PinType::Output,
        Some("bidirectional") => PinType::Bidi,
        Some("tri_state") => PinType::TriState,
        Some("passive") => PinType::Passive,
        Some("unspecified") => PinType::Unspecified,
        Some("power_in") => PinType::PowerIn,
        Some("power_out") => PinType::PowerOut,
        Some("open_collector") => PinType::OpenCollector,
        Some("open_emitter") => PinType::OpenEmitter,
        Some("unconnected" | "no_connect") => PinType::Nc,
        Some("free") => PinType::Nic,
        _ => {
            return Err(parse_err(
                offset,
                "Expecting input, output, bidirectional, tri_state, passive, unspecified, power_in, power_out, \
                 open_collector, open_emitter, free or no_connect",
            ));
        }
    })
}

fn pin_shape(node: Option<&Node<'_>>, offset: usize) -> R<PinShape> {
    Ok(match node.and_then(token) {
        Some("line") => PinShape::Line,
        Some("inverted") => PinShape::Inverted,
        Some("clock") => PinShape::Clock,
        Some("inverted_clock") => PinShape::InvertedClock,
        Some("input_low") => PinShape::InputLow,
        Some("clock_low") => PinShape::ClockLow,
        Some("output_low") => PinShape::OutputLow,
        Some("edge_clock_high") => PinShape::FallingEdgeClock,
        Some("non_logic") => PinShape::NonLogic,
        _ => {
            return Err(parse_err(
                offset,
                "Expecting line, inverted, clock, inverted_clock, input_low, clock_low, output_low, edge_clock_high, \
                 non_logic",
            ));
        }
    })
}

fn pin_text(r: &Reader, list: &List<'_>) -> R<String> {
    if r.version < 20250318 && raw_arg(list, 0)? == "~" {
        Ok(String::new())
    } else if r.version < 20210606 {
        Ok(convert_to_new_overbar_notation(&string_arg(list, 0)?))
    } else {
        string_arg(list, 0)
    }
}

fn pin_text_size(r: &Reader, list: &List<'_>, convert_overbar: bool) -> R<Option<i32>> {
    let Some(node) = list.args().get(1) else { return Ok(None) };
    let effects = expect_list(node)?;
    if effects.name() != "effects" {
        return Err(parse_err(effects.span.start, "Expecting effects"));
    }
    let mut text = EdaText::new("");
    r.parse_eda_text(effects, &mut text, convert_overbar, false)?;
    Ok(Some(text.size.y))
}

fn parse_symbol_pin(r: &Reader, list: &List<'_>) -> R<Pin> {
    let mut pin = Pin::new();
    let args = list.args();
    pin.kind = pin_type(args.first(), list.span.start)?;
    pin.shape = pin_shape(args.get(1), list.span.start)?;
    for node in args.iter().skip(2) {
        if token(node) == Some("hide") {
            pin.visible = false;
            continue;
        }
        let child = expect_list(node)?;
        match child.name() {
            "at" => {
                pin.position = xy_inv(child, 0)?;
                pin.orientation = match int_arg(child, 2)? {
                    0 => PinOrientation::Right,
                    90 => PinOrientation::Up,
                    180 => PinOrientation::Left,
                    270 => PinOrientation::Down,
                    _ => return Err(parse_err(child.span.start, "Expecting 0, 90, 180, or 270")),
                };
            }
            "length" => pin.length = iu_arg(child, 0)?,
            "hide" => pin.visible = !bool_arg(child, 0)?,
            "name" => {
                pin.set_name(&pin_text(r, child)?);
                if let Some(size) = pin_text_size(r, child, true)? {
                    pin.name_text_size = size;
                }
            }
            "number" => {
                pin.set_number(&pin_text(r, child)?);
                if let Some(size) = pin_text_size(r, child, false)? {
                    pin.number_text_size = size;
                }
            }
            "alternate" => {
                let name = string_arg(child, 0)?;
                let kind = pin_type(child.args().get(1), child.span.start)?;
                let shape = pin_shape(child.args().get(2), child.span.start)?;
                pin.alternates.insert(name.clone(), PinAlt { name, kind, shape });
            }
            _ => return Err(parse_err(child.span.start, "Expecting at, name, number, hide, length, or alternate")),
        }
    }
    Ok(pin)
}

fn parse_symbol_text(r: &Reader, list: &List<'_>) -> R<Option<Text>> {
    let mut text = Text::new(Kiid::NIL);
    let args = private_prefix(list.args(), &mut text.private);
    let value = args.first().and_then(Node::as_atom).ok_or_else(|| parse_err(list.span.start, "Invalid text string"))?;
    text.text.text = value.text().into_owned();
    for node in &args[1..] {
        let child = expect_list(node)?;
        match child.name() {
            "at" => {
                text.text.pos = xy_inv(child, 0)?;
                text.text.angle = f64_arg(child, 2)? / 10.0;
            }
            "effects" => r.parse_eda_text(child, &mut text.text, true, true)?,
            _ => return Err(parse_err(child.span.start, "Expecting at or effects")),
        }
    }
    Ok(text.text.visible.then_some(text))
}

fn parse_symbol_text_box(r: &Reader, list: &List<'_>) -> R<TextBox> {
    let mut text_box = TextBox::new(TextBoxLayer::Device, Kiid::NIL);
    let args = private_prefix(list.args(), &mut text_box.private);
    let value = args.first().and_then(Node::as_atom).ok_or_else(|| parse_err(list.span.start, "Invalid text string"))?;
    text_box.text.text = value.text().into_owned();
    let mut pos = V2::ZERO;
    let mut end = None;
    let mut size = None;
    let mut found_margins = false;
    let mut stroke = Stroke::default_line();
    for node in &args[1..] {
        let child = expect_list(node)?;
        match child.name() {
            "start" => pos = xy_inv(child, 0)?,
            "end" => end = Some(xy_inv(child, 0)?),
            "at" => {
                pos = xy_inv(child, 0)?;
                text_box.text.angle = f64_arg(child, 2)?;
            }
            "size" => size = Some(xy_inv(child, 0)?),
            "stroke" => {
                parse_stroke(child, &mut stroke)?;
                text_box.stroke = stroke;
            }
            "fill" => text_box.fill = parse_fill(child)?,
            "margins" => {
                text_box.margins = [iu_arg(child, 0)?, iu_arg(child, 1)?, iu_arg(child, 2)?, iu_arg(child, 3)?];
                found_margins = true;
            }
            "effects" => r.parse_eda_text(child, &mut text_box.text, false, true)?,
            _ => return Err(parse_err(child.span.start, "Expecting at, size, stroke, fill or effects")),
        }
    }
    place_text_box(list, &mut text_box, pos, end, size, found_margins)?;
    Ok(text_box)
}

pub(super) fn place_text_box(list: &List<'_>, text_box: &mut TextBox, pos: V2, end: Option<V2>, size: Option<V2>, found_margins: bool) -> R<()> {
    text_box.start = pos;
    text_box.end = end.or_else(|| size.map(|size| pos + size)).ok_or_else(|| parse_err(list.span.start, "Expecting size"))?;
    if !found_margins {
        text_box.margins = [text_box.legacy_text_margin(); 4];
    }
    Ok(())
}
