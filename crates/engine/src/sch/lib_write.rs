// Port of KiCad 10.0.8 eeschema/sch_io/kicad_sexpr/sch_io_kicad_sexpr_lib_cache.cpp (Save, SaveSymbol and the
// library item savers).

use std::cmp::Ordering;

use crate::sexpr::{FormatMode, Writer};

use super::common::{DEFAULT_PIN_NAME_OFFSET_MILS, LibId, escape_no_space};
use super::embedded::{clear_embedded_fonts, write_embedded};
use super::field::{Field, FieldId};
use super::format::{format_angle, format_g, mils_to_iu};
use super::lib_symbol::{LibItem, LibSymbol, Pin, PinOrientation, PinShape, PinType, PowerKind, SymbolLib};
use super::shape::Shape;
use super::text::{Text, TextBox};
use super::write::{format_bool, iu, write_effects, write_fill, write_shape, write_stroke, xy};

pub fn write_symbol_lib(lib: &SymbolLib) -> String {
    let written = lib_text(lib);
    match &lib.kicad11 {
        Some(origin) => origin.save(written, FormatMode::Normal),
        None => written,
    }
}

fn lib_text(lib: &SymbolLib) -> String {
    let mut w = Writer::new();
    w.open("kicad_symbol_lib");
    w.open("version").sym(&crate::backplane::symbol_lib_file_version().to_string()).close();
    w.open("generator").string("kicad_symbol_editor").close();
    w.open("generator_version").string(crate::backplane::generator_version()).close();
    let mut ordered: Vec<&LibSymbol> = lib.symbols.iter().collect();
    ordered.sort_by(|a, b| lib.inheritance_depth(a).cmp(&lib.inheritance_depth(b)).then_with(|| a.name.cmp(&b.name)));
    for symbol in ordered {
        save_symbol(&mut w, symbol, None, Some(lib));
    }
    w.close();
    w.finish(FormatMode::Normal)
}

pub fn save_symbol(w: &mut Writer, symbol: &LibSymbol, lib_name: Option<&str>, lib: Option<&SymbolLib>) {
    let mut embedded_files = symbol.embedded_files.clone();
    if !symbol.embedded_fonts {
        clear_embedded_fonts(&mut embedded_files);
    }
    let (name, unit_name) = match lib_name {
        Some(lib_name) => {
            let item_name = LibId::parse(lib_name).map(|id| id.item_name).unwrap_or_else(|_| symbol.lib_id.item_name.clone());
            (lib_name.to_string(), item_name)
        }
        None => (symbol.lib_id.item_name.clone(), symbol.lib_id.item_name.clone()),
    };
    let parent = lib.filter(|_| symbol.is_derived).and_then(|lib| lib.symbol(&symbol.parent_name));
    w.open("symbol").string(&name);
    match parent {
        None => {
            save_root_header(w, symbol);
            for field in symbol.ordered_fields() {
                save_field(w, field);
            }
            if symbol.units_locked {
                save_field(w, &Field::new(FieldId::User, "ki_locked", 0));
            }
            save_dcm_info_as_fields(w, &symbol.keywords, &symbol.fp_filters);
            for ((unit, body_style), mut items) in symbol.unit_draw_items() {
                w.open("symbol").string(&format!("{unit_name}_{unit}_{body_style}"));
                if let Some(display_name) = symbol.unit_display_names.get(&unit) {
                    w.open("unit_name").string(display_name).close();
                }
                items.sort_by(|a, b| item_order(a, b));
                for item in items {
                    save_symbol_draw_item(w, item);
                }
                w.close();
            }
        }
        Some(parent) => {
            w.open("extends").string(&parent.name).close();
            for field in symbol.ordered_fields() {
                save_field(w, field);
            }
            let lib = lib.expect("a parent comes from a library");
            save_dcm_info_as_fields(w, inherited_keywords(lib, symbol), inherited_fp_filters(lib, symbol));
        }
    }
    format_bool(w, "embedded_fonts", symbol.embedded_fonts);
    if !embedded_files.0.is_empty() {
        write_embedded(w, &embedded_files, true);
    }
    w.close();
}

fn item_order(a: &LibItem, b: &LibItem) -> Ordering {
    if a.less(b) {
        Ordering::Less
    } else if b.less(a) {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}

fn save_root_header(w: &mut Writer, symbol: &LibSymbol) {
    match symbol.power {
        PowerKind::Global => {
            w.open("power").sym("global").close();
        }
        PowerKind::Local => {
            w.open("power").sym("local").close();
        }
        PowerKind::Normal => {}
    }
    if symbol.is_multi_body_style() {
        w.open("body_styles");
        if symbol.demorgan {
            w.sym("demorgan");
        } else {
            for name in &symbol.body_style_names {
                w.string(name);
            }
        }
        w.close();
    }
    if !symbol.show_pin_numbers {
        w.open("pin_numbers");
        format_bool(w, "hide", true);
        w.close();
    }
    let default_offset = mils_to_iu(DEFAULT_PIN_NAME_OFFSET_MILS);
    if symbol.pin_name_offset != default_offset || !symbol.show_pin_names {
        w.open("pin_names");
        if symbol.pin_name_offset != default_offset {
            w.open("offset");
            iu(w, symbol.pin_name_offset);
            w.close();
        }
        if !symbol.show_pin_names {
            format_bool(w, "hide", true);
        }
        w.close();
    }
    format_bool(w, "exclude_from_sim", symbol.excluded_from_sim);
    format_bool(w, "in_bom", !symbol.excluded_from_bom);
    format_bool(w, "on_board", !symbol.excluded_from_board);
    format_bool(w, "in_pos_files", !symbol.excluded_from_pos_files);
    format_bool(w, "duplicate_pin_numbers_are_jumpers", symbol.duplicate_pin_numbers_are_jumpers);
    if !symbol.jumper_pin_groups.is_empty() {
        w.open("jumper_pin_groups");
        for group in &symbol.jumper_pin_groups {
            w.open("");
            for pin in group {
                w.string(pin);
            }
            w.close();
        }
        w.close();
    }
}

fn inherited_keywords<'a>(lib: &'a SymbolLib, symbol: &'a LibSymbol) -> &'a str {
    let mut current = symbol;
    let mut depth = 0;
    while current.keywords.is_empty() && current.is_derived && depth < lib.symbols.len() {
        let Some(parent) = lib.symbol(&current.parent_name) else { break };
        current = parent;
        depth += 1;
    }
    &current.keywords
}

fn inherited_fp_filters<'a>(lib: &'a SymbolLib, symbol: &'a LibSymbol) -> &'a [String] {
    let mut current = symbol;
    let mut depth = 0;
    while current.fp_filters.is_empty() && current.is_derived && depth < lib.symbols.len() {
        let Some(parent) = lib.symbol(&current.parent_name) else { break };
        current = parent;
        depth += 1;
    }
    &current.fp_filters
}

fn save_dcm_info_as_fields(w: &mut Writer, keywords: &str, fp_filters: &[String]) {
    if !keywords.is_empty() {
        let mut field = Field::new(FieldId::User, "ki_keywords", 0);
        field.text.visible = false;
        field.set_text(keywords);
        save_field(w, &field);
    }
    if !fp_filters.is_empty() {
        let joined = fp_filters.iter().map(|filter| escape_no_space(filter)).collect::<Vec<_>>().join(" ");
        let mut field = Field::new(FieldId::User, "ki_fp_filters", 0);
        field.text.visible = false;
        field.set_text(&joined);
        save_field(w, &field);
    }
}

fn save_field(w: &mut Writer, field: &Field) {
    w.open("property");
    if field.private {
        w.sym("private");
    }
    w.string(&field.display_name());
    w.string(&field.text.text);
    w.open("at");
    xy(w, field.text.pos, true);
    w.sym(&format_g(field.text.angle, 6));
    w.close();
    format_bool(w, "show_name", field.show_name);
    format_bool(w, "do_not_autoplace", !field.can_autoplace);
    if !field.text.visible {
        format_bool(w, "hide", true);
    }
    write_effects(w, &field.text);
    w.close();
}

fn save_symbol_draw_item(w: &mut Writer, item: &LibItem) {
    match item {
        LibItem::Shape(shape) => write_shape(w, &Shape { uuid: crate::kiid::Kiid::NIL, ..shape.clone() }, true),
        LibItem::Pin(pin) => save_pin(w, pin),
        LibItem::Text(text) => save_text(w, text),
        LibItem::TextBox(text_box) => save_text_box(w, text_box),
    }
}

pub fn pin_type_token(kind: PinType) -> &'static str {
    match kind {
        PinType::Input => "input",
        PinType::Output => "output",
        PinType::Bidi => "bidirectional",
        PinType::TriState => "tri_state",
        PinType::Passive => "passive",
        PinType::Nic => "free",
        PinType::Unspecified => "unspecified",
        PinType::PowerIn => "power_in",
        PinType::PowerOut => "power_out",
        PinType::OpenCollector => "open_collector",
        PinType::OpenEmitter => "open_emitter",
        PinType::Nc => "no_connect",
    }
}

pub fn pin_shape_token(shape: PinShape) -> &'static str {
    match shape {
        PinShape::Line => "line",
        PinShape::Inverted => "inverted",
        PinShape::Clock => "clock",
        PinShape::InvertedClock => "inverted_clock",
        PinShape::InputLow => "input_low",
        PinShape::ClockLow => "clock_low",
        PinShape::OutputLow => "output_low",
        PinShape::FallingEdgeClock => "edge_clock_high",
        PinShape::NonLogic => "non_logic",
    }
}

fn pin_angle(orientation: PinOrientation) -> f64 {
    match orientation {
        PinOrientation::Right => 0.0,
        PinOrientation::Left => 180.0,
        PinOrientation::Up => 90.0,
        PinOrientation::Down => 270.0,
    }
}

fn pin_text(w: &mut Writer, name: &str, text: &str, size: i32) {
    w.open(name).string(text);
    w.open("effects").open("font").open("size");
    iu(w, size);
    iu(w, size);
    w.close().close().close().close();
}

fn save_pin(w: &mut Writer, pin: &Pin) {
    w.open("pin").sym(pin_type_token(pin.kind)).sym(pin_shape_token(pin.shape));
    w.open("at");
    xy(w, pin.position, true);
    w.sym(&format_angle(pin_angle(pin.orientation)));
    w.close();
    w.open("length");
    iu(w, pin.length);
    w.close();
    if !pin.visible {
        format_bool(w, "hide", true);
    }
    pin_text(w, "name", &pin.name, pin.name_text_size);
    pin_text(w, "number", &pin.number, pin.number_text_size);
    for alt in pin.alternates.values().filter(|alt| !alt.name.is_empty()) {
        w.open("alternate").string(&alt.name).sym(pin_type_token(alt.kind)).sym(pin_shape_token(alt.shape)).close();
    }
    w.close();
}

fn save_text(w: &mut Writer, text: &Text) {
    w.open("text");
    if text.private {
        w.sym("private");
    }
    w.string(&text.text.text);
    w.open("at");
    xy(w, text.text.pos, true);
    w.sym(&super::format::ki_round(text.text.angle * 10.0).to_string());
    w.close();
    write_effects(w, &text.text);
    w.close();
}

fn save_text_box(w: &mut Writer, text_box: &TextBox) {
    w.open("text_box");
    if text_box.private {
        w.sym("private");
    }
    w.string(&text_box.text.text);
    let pos = text_box.start;
    let size = text_box.end - pos;
    w.open("at");
    xy(w, pos, true);
    w.sym(&format_angle(text_box.text.angle));
    w.close();
    w.open("size");
    xy(w, size, true);
    w.close();
    w.open("margins");
    for margin in text_box.margins {
        iu(w, margin);
    }
    w.close();
    write_stroke(w, &text_box.stroke);
    write_fill(w, &text_box.fill);
    write_effects(w, &text_box.text);
    w.close();
}
