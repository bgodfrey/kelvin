// Port of KiCad 10.0.8 eeschema/lib_symbol.cpp (LIB_SYMBOL::Flatten, LIB_SYMBOL::Compare with the EQUALITY and ERC
// flags) and eeschema/symbol_checker.cpp (CheckDuplicatePins, as far as whether it reports anything).

use std::borrow::Cow;
use std::cmp::Ordering;

use crate::sch::connectivity::items::expand_stacked_pin_notation;
use crate::sch::field::{Field, FieldId, MANDATORY_FIELDS};
use crate::sch::lib_symbol::{LibItem, LibSymbol, Pin, SymbolLib};
use crate::sch::shape::{Shape, ShapeKind};

pub fn flatten(lib: &SymbolLib, symbol: &LibSymbol) -> LibSymbol {
    if !symbol.is_derived {
        return symbol.clone();
    }
    let mut chain: Vec<&LibSymbol> = Vec::new();
    let mut visited = vec![symbol.name.as_str()];
    let mut parent = lib.symbol(&symbol.parent_name);
    while let Some(current) = parent {
        if visited.contains(&current.name.as_str()) {
            break;
        }
        visited.push(&current.name);
        chain.push(current);
        parent = if current.is_derived { lib.symbol(&current.parent_name) } else { None };
    }
    let Some((root, between)) = chain.split_last() else {
        let mut copy = symbol.clone();
        copy.is_derived = false;
        copy.parent_name.clear();
        return copy;
    };
    let mut out = (*root).clone();
    for derived in between.iter().rev() {
        inherit(&mut out, derived);
    }
    out.name = symbol.name.clone();
    out.lib_id = symbol.lib_id.clone();
    inherit(&mut out, symbol);
    let immediate = chain[0];
    out.excluded_from_sim = immediate.excluded_from_sim;
    out.excluded_from_bom = immediate.excluded_from_bom;
    out.excluded_from_board = immediate.excluded_from_board;
    out.excluded_from_pos_files = immediate.excluded_from_pos_files;
    out.is_derived = false;
    out.parent_name.clear();
    out
}

fn inherit(out: &mut LibSymbol, derived: &LibSymbol) {
    for id in MANDATORY_FIELDS {
        if let Some(field) = derived.field(id)
            && !field.text.text.is_empty()
            && let Some(target) = out.field_mut(id)
        {
            *target = field.clone();
        }
    }
    for field in derived.fields.iter().filter(|f| !f.id.is_mandatory()) {
        let name = field.display_name();
        if let Some(at) = out.fields.iter().position(|f| f.display_name() == name) {
            out.fields.remove(at);
        }
        out.fields.push(field.clone());
    }
    if !derived.keywords.is_empty() {
        out.keywords = derived.keywords.clone();
    }
    if !derived.fp_filters.is_empty() {
        out.fp_filters = derived.fp_filters.clone();
    }
}

pub(super) fn shape_cmp(a: &Shape, b: &Shape) -> Ordering {
    a.unit
        .cmp(&b.unit)
        .then(a.body_style.cmp(&b.body_style))
        .then(a.private.cmp(&b.private))
        .then(a.position().x.cmp(&b.position().x))
        .then(a.position().y.cmp(&b.position().y))
        .then_with(|| a.compare_geometry(b))
}

pub(super) fn shape_set(symbol: &LibSymbol) -> Vec<&Shape> {
    let mut set: Vec<&Shape> = Vec::new();
    for item in &symbol.items {
        let LibItem::Shape(shape) = item else { continue };
        let at = set.partition_point(|existing| shape_cmp(existing, shape) == Ordering::Less);
        if at == set.len() || shape_cmp(shape, set[at]) == Ordering::Less {
            set.insert(at, shape);
        }
    }
    set
}

pub(super) fn pins(symbol: &LibSymbol) -> impl Iterator<Item = &Pin> {
    symbol.items.iter().filter_map(|item| match item {
        LibItem::Pin(pin) => Some(pin),
        _ => None,
    })
}

pub(super) fn get_pin<'s>(symbol: &'s LibSymbol, number: &str, unit: i32, body_style: i32) -> Option<&'s Pin> {
    pins(symbol).find(|pin| {
        (unit == 0 || pin.unit == 0 || pin.unit == unit)
            && (body_style == 0 || pin.body_style == 0 || pin.body_style == body_style)
            && pin.number == number
    })
}

pub(super) fn matching_field<'s>(symbol: &'s LibSymbol, field: &Field) -> Option<&'s Field> {
    if field.id.is_mandatory() { symbol.field(field.id) } else { symbol.field_by_name(&field.display_name()) }
}

pub fn matches(flattened: &LibSymbol, schematic: &LibSymbol) -> bool {
    if !same_attributes(flattened, schematic) {
        return false;
    }
    let (a_shapes, b_shapes) = (shape_set(flattened), shape_set(schematic));
    if a_shapes.len() != b_shapes.len() || a_shapes.iter().zip(&b_shapes).any(|(a, b)| shape_cmp(a, b) != Ordering::Equal) {
        return false;
    }
    for a in pins(flattened) {
        match get_pin(schematic, &a.number, a.unit, a.body_style) {
            Some(b) if a.unit == b.unit && a.body_style == b.body_style && a.position == b.position => {}
            _ => return false,
        }
    }
    for a in &flattened.fields {
        match matching_field(schematic, a) {
            Some(b) if a.text.text == b.text.text && a.private == b.private => {}
            _ => return false,
        }
    }
    true
}

fn same_attributes(flattened: &LibSymbol, schematic: &LibSymbol) -> bool {
    flattened.power == schematic.power
        && flattened.unit_count == schematic.unit_count
        && flattened.fp_filters == schematic.fp_filters
        && flattened.keywords == schematic.keywords
        && flattened.pin_name_offset == schematic.pin_name_offset
        && flattened.units_locked == schematic.units_locked
        && flattened.unit_display_names == schematic.unit_display_names
        && flattened.body_style_names == schematic.body_style_names
}

pub fn has_duplicate_pins(symbol: &LibSymbol) -> bool {
    let pins: Vec<&Pin> = pins(symbol).collect();
    let mut logical: Vec<(usize, String)> = Vec::new();
    for (index, pin) in pins.iter().enumerate() {
        let (numbers, valid) = expand_stacked_pin_notation(&pin.number);
        if !valid || numbers.is_empty() {
            logical.push((index, pin.number.clone()));
        } else {
            logical.extend(numbers.into_iter().map(|number| (index, number)));
        }
    }
    logical.sort_by(|(a, a_number), (b, b_number)| {
        a_number
            .cmp(b_number)
            .then(pins[*a].body_style.cmp(&pins[*b].body_style))
            .then(pins[*a].unit.cmp(&pins[*b].unit))
            .then(a.cmp(b))
    });
    logical.array_windows().any(|[(prev, prev_number), (next, next_number)]| {
        let (prev_body, next_body) = (pins[*prev].body_style, pins[*next].body_style);
        prev_number == next_number && prev != next && !(prev_body != 0 && next_body != 0 && prev_body != next_body)
    })
}

fn shapes_11(symbol: &LibSymbol) -> Vec<Cow<'_, Shape>> {
    let mut shapes = Vec::new();
    for item in &symbol.items {
        let LibItem::Shape(shape) = item else { continue };
        let mut shape = Cow::Borrowed(shape);
        if shape.kind == ShapeKind::Poly {
            let n = shape.points.len();
            if n >= 3 && shape.fill.kind != crate::sch::common::FillType::None && shape.points[n - 1] == shape.points[n - 2] {
                let first = shape.points[0];
                shape.to_mut().points[n - 1] = first;
            }
            if n >= 4 && !crate::sch::line_ending::has_endings(&shape.endings) && shape.points[n - 1] == shape.points[0] {
                let count = if shape.points[n - 2] == shape.points[0] { n - 2 } else { n - 1 };
                shape.to_mut().points.truncate(count);
            }
        }
        shapes.push(shape);
    }
    shapes.sort_by(|a, b| shape_cmp(a, b));
    shapes.dedup_by(|a, b| shape_cmp(a, b) == Ordering::Equal);
    shapes
}

pub(super) fn matches_11(lib: &LibSymbol, embedded: &LibSymbol, project: Option<&crate::project::project_file::ProjectFile>) -> bool {
    let options = project.and_then(|file| file.get("schematic.compare_symbols"));
    let enabled = |name: &str, default| options.and_then(|obj| obj.get(name)).and_then(serde_json::Value::as_bool).unwrap_or(default);
    let visibility = enabled("pin_name_number_visibilities", false);
    if !same_attributes(lib, embedded)
        || visibility && (lib.show_pin_names != embedded.show_pin_names || lib.show_pin_numbers != embedded.show_pin_numbers)
        || enabled("exclude_from_board_flags", true) && lib.excluded_from_board != embedded.excluded_from_board
        || enabled("exclude_from_bom_flags", false) && lib.excluded_from_bom != embedded.excluded_from_bom
        || enabled("exclude_from_position_file_flags", true) && lib.excluded_from_pos_files != embedded.excluded_from_pos_files
    {
        return false;
    }
    let (a_shapes, b_shapes) = (shapes_11(lib), shapes_11(embedded));
    if a_shapes.len() != b_shapes.len() || a_shapes.iter().zip(&b_shapes).any(|(a, b)| {
        a.private != b.private || a.position() != b.position() || a.compare_geometry(b) != Ordering::Equal
    }) {
        return false;
    }
    let alternates = enabled("pin_alt_function_definitions", true);
    let mut candidates: std::collections::HashMap<_, Vec<_>> = std::collections::HashMap::new();
    for pin in pins(embedded) {
        candidates.entry(&pin.number).or_default().push(pin);
    }
    for a in pins(lib) {
        let Some(group) = candidates.get_mut(&a.number) else { return false };
        let Some(index) = group.iter().position(|b| {
            (a.unit == 0 || b.unit == 0 || a.unit == b.unit)
                && (a.body_style == 0 || b.body_style == 0 || a.body_style == b.body_style)
                && a.position == b.position
                && a.length == b.length
                && a.orientation == b.orientation
                && a.shape == b.shape
                && a.kind == b.kind
                && (!visibility || a.visible == b.visible)
                && a.name_text_size == b.name_text_size
                && a.number_text_size == b.number_text_size
                && (!alternates || a.alternates == b.alternates)
        }) else { return false };
        group.remove(index);
    }
    if candidates.values().any(|pins| !pins.is_empty()) {
        return false;
    }
    for a in &lib.fields {
        let Some(b) = matching_field(embedded, a) else {
            if enabled("extra_fields", false) {
                return false;
            }
            continue;
        };
        let (x, y) = (&a.text, &b.text);
        if a.private != b.private
            || enabled("field_texts", true) && a.id != FieldId::Reference && x.text != y.text
            || enabled("field_visibilities", false) && (x.visible != y.visible || a.show_name != b.show_name)
            || enabled("field_positions", false) && x.pos != y.pos
            || enabled("field_styles", false) && (x.font != y.font || x.size != y.size || x.thickness != y.thickness
                || x.bold != y.bold || x.italic != y.italic || x.color != y.color || x.line_spacing != y.line_spacing
                || x.h_align != y.h_align || x.v_align != y.v_align || x.mirrored != y.mirrored
                || x.multiline != y.multiline || x.angle != y.angle)
        {
            return false;
        }
    }
    !enabled("missing_fields", true) || embedded.fields.iter().all(|field| matching_field(lib, field).is_some())
}
