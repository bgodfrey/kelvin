// Port of KiCad 10.0.8 eeschema/sch_io/ltspice/sch_io_ltspice_parser.cpp: CreateItems and the creation of every
// schematic item from the LTspice data.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::import::common::wx_log::WxLog;
use crate::core::sch_item::move_item;
use crate::geom::shape::FlipDirection;
use crate::geom::V2;
use crate::import::common::sch_screen::{append_symbol, new_symbol};
use crate::import::common::string_utils::replace_illegal_file_name_chars;
use crate::kiid::Kiid;
use crate::sch::bounding_box::{pin_draw_orient, sheet_pin_bbox, symbol_pin_bbox, DrawingSettings};
use crate::sch::common::{unescape_string, Fill, FillType, KiidPath, LibId, LineStyle as SchLineStyle, Stroke};
use crate::sch::field::{Field, FieldId};
use crate::sch::format::mils_to_iu;
use crate::sch::items::{BusEntry, Line, LineLayer};
use crate::sch::label::{set_spin_style, Label, LabelKind, LabelShape, SpinStyle};
use crate::sch::lib_symbol::{LibItem, LibSymbol, Pin, PinOrientation, PinShape, PinType, PowerKind};
use crate::sch::screen::{SchItem, Screen};
use crate::sch::shape::{Shape, ShapeKind};
use crate::sch::sheet::{Sheet, SheetPin};
use crate::sch::symbol::{
    Symbol, SYM_MIRROR_X, SYM_MIRROR_Y, SYM_ORIENT_0, SYM_ORIENT_180, SYM_ORIENT_270, SYM_ORIENT_90, SYM_ROTATE_CLOCKWISE,
    SYM_ROTATE_COUNTERCLOCKWISE,
};
use crate::sch::text::Text;
use crate::sch::transform::{
    label_autoplace_fields, shape_mirror, shape_rotate, text_mirror, text_rotate,
};

use super::model::*;
use super::schematic::LtspiceSchematic;
use super::sym_fields::add_sym_fields;
use super::text_util::{
    convert_lt_spice_text_to_ngspice, rotate_mirror, set_text_justification, to_kicad_coords, to_kicad_font_size, to_kicad_point,
    to_lt_spice_point,
};

pub const LT_INSTNAME_FIELD: &str = "LT_InstName";

pub(super) struct SchParser<'a> {
    pub lt: &'a LtspiceSchematic,
    pub reports: &'a mut Vec<String>,
    pub origin_offset: V2,
    pub power_symbol_index: i32,
    pub child_screens: Vec<usize>,
    pub settings: DrawingSettings,
}

fn get_line_width(width: LineWidth) -> i32 {
    match width {
        LineWidth::Normal => mils_to_iu(6.0),
        LineWidth::Wide => mils_to_iu(12.0),
    }
}

fn get_line_style(style: LineStyle) -> SchLineStyle {
    match style {
        LineStyle::Solid => SchLineStyle::Solid,
        LineStyle::Dot => SchLineStyle::Dot,
        LineStyle::DashDotDot => SchLineStyle::DashDotDot,
        LineStyle::DashDot => SchLineStyle::DashDot,
        LineStyle::Dash => SchLineStyle::Dash,
    }
}

fn get_stroke(width: LineWidth, style: LineStyle) -> Stroke {
    Stroke::new(get_line_width(width), get_line_style(style))
}

fn get_label_shape(polarity: Polarity) -> LabelShape {
    match polarity {
        Polarity::PinInput => LabelShape::Input,
        Polarity::Output => LabelShape::Output,
        Polarity::Bidir => LabelShape::Bidi,
    }
}

fn half_sum(a: V2, b: V2) -> V2 {
    V2::new((a.x + b.x) / 2, (a.y + b.y) / 2)
}

#[derive(Default)]
struct SpinSet {
    left: bool,
    up: bool,
    right: bool,
    bottom: bool,
}

impl SpinSet {
    fn insert(&mut self, spin: SpinStyle) {
        match spin {
            SpinStyle::Left => self.left = true,
            SpinStyle::Up => self.up = true,
            SpinStyle::Right => self.right = true,
            SpinStyle::Bottom => self.bottom = true,
        }
    }

    fn count(&self) -> usize {
        [self.left, self.up, self.right, self.bottom].iter().filter(|&&present| present).count()
    }
}

fn pin_hit(symbol: &Symbol, lib: &LibSymbol, pin: &Pin, position: V2) -> bool {
    let mut bbox = symbol_pin_bbox(symbol, lib, pin);
    bbox.inflate_by(mils_to_iu(25.0) / 4);
    bbox.contains(position)
}

pub(super) fn auto_label_orientation(screen: &Screen, label_pos: V2, default_spin: SpinStyle, settings: &DrawingSettings) -> SpinStyle {
    let mut preferred = SpinSet::default();
    for item in &screen.items {
        match item {
            SchItem::Line(wire) => {
                if wire.layer != LineLayer::Wire || !crate::sch::wires::line_hit_test(wire, label_pos, 0) {
                    continue;
                }
                let (min, max) = (
                    V2::new(wire.start.x.min(wire.end.x), wire.start.y.min(wire.end.y)),
                    V2::new(wire.start.x.max(wire.end.x), wire.start.y.max(wire.end.y)),
                );
                let (width, height) = (i64::from(max.x) - i64::from(min.x), i64::from(max.y) - i64::from(min.y));
                if width >= height {
                    if label_pos == min {
                        preferred.insert(SpinStyle::Left);
                    } else if label_pos == max {
                        preferred.insert(SpinStyle::Right);
                    } else {
                        preferred.insert(SpinStyle::Up);
                    }
                } else if label_pos == min {
                    preferred.insert(SpinStyle::Up);
                } else if label_pos == max {
                    preferred.insert(SpinStyle::Bottom);
                } else {
                    preferred.insert(SpinStyle::Left);
                }
            }
            SchItem::Symbol(symbol) => {
                let Some(lib) = screen.lib_symbols.get(&symbol.sch_symbol_library_name()) else { continue };
                for pin in lib.items.iter().filter_map(|item| match item {
                    LibItem::Pin(pin) => Some(pin),
                    _ => None,
                }) {
                    if !pin_hit(symbol, lib, pin, label_pos) {
                        continue;
                    }
                    match pin_draw_orient(pin.orientation, &symbol.transform) {
                        PinOrientation::Right => preferred.insert(SpinStyle::Left),
                        PinOrientation::Left => preferred.insert(SpinStyle::Right),
                        PinOrientation::Up => preferred.insert(SpinStyle::Bottom),
                        PinOrientation::Down => preferred.insert(SpinStyle::Up),
                    }
                }
            }
            SchItem::Sheet(sheet) => {
                for pin in &sheet.pins {
                    if !sheet_pin_bbox(pin, settings).contains(label_pos) {
                        continue;
                    }
                    match crate::sch::label::spin_style(&pin.text) {
                        SpinStyle::Left => preferred.insert(SpinStyle::Right),
                        SpinStyle::Right => preferred.insert(SpinStyle::Left),
                        SpinStyle::Bottom => preferred.insert(SpinStyle::Up),
                        SpinStyle::Up => preferred.insert(SpinStyle::Bottom),
                    }
                }
            }
            _ => {}
        }
    }
    match preferred.count() {
        1 => {
            if preferred.left {
                SpinStyle::Left
            } else if preferred.up {
                SpinStyle::Up
            } else if preferred.right {
                SpinStyle::Right
            } else {
                SpinStyle::Bottom
            }
        }
        2 => {
            if preferred.up {
                SpinStyle::Up
            } else if preferred.bottom {
                SpinStyle::Bottom
            } else {
                default_spin
            }
        }
        3 => {
            if preferred.up && preferred.bottom {
                if preferred.left {
                    SpinStyle::Left
                } else if preferred.right {
                    SpinStyle::Right
                } else {
                    default_spin
                }
            } else if preferred.left && preferred.right {
                if preferred.up {
                    SpinStyle::Up
                } else if preferred.bottom {
                    SpinStyle::Bottom
                } else {
                    default_spin
                }
            } else {
                default_spin
            }
        }
        _ => default_spin,
    }
}

fn fix_illegal_item_chars(name: &str) -> String {
    name.chars().map(|c| if matches!(c, ':' | '\t' | '\n' | '\r' | '\\' | '<' | '>' | '"') { '_' } else { c }).collect()
}

impl LtspiceSchematic {
    pub(super) fn get_symbol_name(&self, symbol_name: &str) -> String {
        let name = super::schematic::get_shortest_key(&self.asy_names_map, symbol_name);
        fix_illegal_item_chars(&name)
    }

    pub(super) fn get_schematic_file_name(&self, asc_key: &str) -> String {
        let mut name = super::schematic::get_shortest_key(&self.asc_names_map, asc_key);
        if name.is_empty() {
            name = asc_key.to_lowercase();
        }
        format!("{}.kicad_sch", replace_illegal_file_name_chars(&name, '_'))
    }
}

impl SchParser<'_> {
    pub fn create_items(
        &mut self,
        asc: &mut LtAsc,
        screen: &mut Screen,
        is_root: bool,
        project_dir: &Path,
        unique_asc_names: &[String],
        screen_by_key: &BTreeMap<String, usize>,
        origin_offset: V2,
    ) {
        self.origin_offset = origin_offset;
        self.create_kicad_symbols_and_subsheets(asc, screen, unique_asc_names, screen_by_key);
        self.create_kicad_sch_items(asc, screen, is_root);
        if is_root {
            let mut include_text = String::new();
            if !project_dir.as_os_str().is_empty() {
                let cmp_dir = self.lt.data_dir.join("cmp");
                let out_dir = project_dir.join("ltspice_cmp");
                let _ = fs::create_dir_all(&out_dir);
                for name in ["standard.dio", "standard.bjt", "standard.jft", "standard.mos"] {
                    include_text.push_str(&format!(".include ltspice_cmp/{name}\n"));
                    copy_library(&cmp_dir.join(name), &out_dir.join(name), self.reports);
                }
            }
            include_text.push('\n');
            include_text.push_str(".subckt pwl_file outp outn file=\"\" timerelative=1\n");
            include_text.push_str("Afs %vd([outp outn]) filesrc\n");
            include_text.push_str(
                ".model filesrc filesource (file={file} amploffset=[0] amplscale=[1] timeoffset=0 timescale=1 timerelative={timerelative})\n",
            );
            include_text.push_str(".ends\n");
            let mut text = Text::new(Kiid::random());
            text.text.text = include_text;
            text.text.pos = V2::ZERO;
            text.text.visible = true;
            text.text.multiline = true;
            text.text.h_align = crate::sch::common::HAlign::Left;
            text.text.v_align = crate::sch::common::VAlign::Bottom;
            screen.items.push(SchItem::Text(text));
        }
    }

    fn create_sym_line(&self, lt_symbol: &LtSymbol, index: usize) -> Shape {
        let line = &lt_symbol.lines[index];
        let mut shape = Shape::new(ShapeKind::Poly, Kiid::random());
        shape.points.push(to_kicad_point(line.end));
        shape.points.push(to_kicad_point(line.start));
        shape.stroke = get_stroke(line.line_width, line.line_style);
        shape
    }

    fn create_sym_circle(&self, lt_symbol: &LtSymbol, index: usize) -> Shape {
        let circle = &lt_symbol.circles[index];
        let c = half_sum(circle.top_left, circle.bot_right);
        let r = (circle.top_left.x - circle.bot_right.x) / 2;
        let mut shape = Shape::new(ShapeKind::Circle, Kiid::random());
        shape.start = to_kicad_point(c);
        shape.end = to_kicad_point(c) + V2::new(to_kicad_coords(r).abs(), 0);
        shape.stroke = get_stroke(circle.line_width, circle.line_style);
        shape
    }

    fn create_sym_arc(&self, lt_symbol: &LtSymbol, index: usize) -> Shape {
        let arc = &lt_symbol.arcs[index];
        let mut shape = Shape::new(ShapeKind::Arc, Kiid::random());
        shape.arc_center = to_kicad_point(half_sum(arc.top_left, arc.bot_right));
        shape.start = to_kicad_point(arc.arc_end);
        shape.end = to_kicad_point(arc.arc_start);
        shape.stroke = get_stroke(arc.line_width, arc.line_style);
        shape
    }

    fn create_sym_rect(&self, lt_symbol: &LtSymbol, index: usize) -> Shape {
        let rect = &lt_symbol.rectangles[index];
        let mut shape = Shape::new(ShapeKind::Rectangle, Kiid::random());
        shape.start = to_kicad_point(rect.bot_right);
        shape.end = to_kicad_point(rect.top_left);
        shape.stroke = get_stroke(rect.line_width, rect.line_style);
        if lt_symbol.attribute("PREFIX") == "X" {
            shape.fill = Fill { kind: FillType::Background, ..Fill::default() };
        }
        shape
    }

    fn create_sym_text(&self, lt_symbol: &LtSymbol, index: usize) -> Text {
        let lt_text = &lt_symbol.texts[index];
        let mut text = Text::new(Kiid::random());
        text.text.text = lt_text.value.clone();
        text.text.pos = to_kicad_point(lt_text.offset);
        text.text.set_text_size(to_kicad_font_size(lt_text.font_size), true);
        text.text.visible = true;
        set_text_justification(&mut text.text, lt_text.justification);
        text
    }

    fn create_sym_pin(&self, lt_symbol: &LtSymbol, index: usize) -> Pin {
        let lt_pin = &lt_symbol.pins[index];
        let device = lt_symbol.name.to_lowercase();
        let mut pin = Pin::new();
        let simple_passive = lt_symbol.pins.len() == 2 && matches!(device.as_str(), "res" | "cap" | "ind");
        if !simple_passive {
            pin.name = lt_pin.pin_attribute.get("PinName").cloned().unwrap_or_default();
            if lt_pin.pin_justification == Justification::None {
                pin.name_text_size = 0;
            }
        }
        pin.number = (index + 1).to_string();
        let spice_order = lt_pin.pin_attribute.get("SpiceOrder").cloned().unwrap_or_default();
        if let Some(order) = crate::import::geda::wx::to_long(&spice_order).filter(|&order| order > 0) {
            pin.number = order.to_string();
        }
        pin.kind = PinType::Passive;
        pin.shape = PinShape::Line;
        pin.position = to_kicad_point(lt_pin.pin_location);
        pin.length = mils_to_iu(10.0).max(to_kicad_coords(lt_pin.name_off_set - 8));
        match lt_pin.pin_justification {
            Justification::Left | Justification::VTop => pin.orientation = PinOrientation::Right,
            Justification::Right | Justification::VBottom => pin.orientation = PinOrientation::Left,
            Justification::Bottom | Justification::VLeft => pin.orientation = PinOrientation::Up,
            Justification::Top | Justification::VRight => pin.orientation = PinOrientation::Down,
            _ => {
                for line in &lt_symbol.lines {
                    let min = V2::new(line.start.x.min(line.end.x), line.start.y.min(line.end.y));
                    let max = V2::new(line.start.x.max(line.end.x), line.start.y.max(line.end.y));
                    let (width, height) = (i64::from(max.x) - i64::from(min.x), i64::from(max.y) - i64::from(min.y));
                    if width >= height {
                        if lt_pin.pin_location == min {
                            pin.orientation = PinOrientation::Right;
                        } else if lt_pin.pin_location == max {
                            pin.orientation = PinOrientation::Left;
                        }
                    } else if lt_pin.pin_location == min {
                        pin.orientation = PinOrientation::Down;
                    } else if lt_pin.pin_location == max {
                        pin.orientation = PinOrientation::Up;
                    }
                }
            }
        }
        pin
    }

    fn create_symbol(&self, lt_symbol: &LtSymbol, lib: &mut LibSymbol) {
        for index in 0..lt_symbol.lines.len() {
            lib.items.push(LibItem::Shape(self.create_sym_line(lt_symbol, index)));
        }
        for index in 0..lt_symbol.circles.len() {
            lib.items.push(LibItem::Shape(self.create_sym_circle(lt_symbol, index)));
        }
        for index in 0..lt_symbol.arcs.len() {
            lib.items.push(LibItem::Shape(self.create_sym_arc(lt_symbol, index)));
        }
        for index in 0..lt_symbol.rectangles.len() {
            lib.items.push(LibItem::Shape(self.create_sym_rect(lt_symbol, index)));
        }
        for index in 0..lt_symbol.texts.len() {
            lib.items.push(LibItem::Text(self.create_sym_text(lt_symbol, index)));
        }
        for index in 0..lt_symbol.pins.len() {
            lib.items.push(LibItem::Pin(self.create_sym_pin(lt_symbol, index)));
        }
        lib.show_pin_numbers = false;
    }

    fn rotate_mirror_shape<T>(lt_symbol: &LtSymbol, item: &mut T, rotate: fn(&mut T, V2, bool), mirror: fn(&mut T, i32, FlipDirection)) {
        match lt_symbol.symbol_orientation {
            Orientation::R90 => rotate(item, V2::ZERO, false),
            Orientation::R180 => {
                rotate(item, V2::ZERO, false);
                rotate(item, V2::ZERO, false);
            }
            Orientation::R270 => rotate(item, V2::ZERO, true),
            Orientation::M0 => mirror(item, 0, FlipDirection::LeftRight),
            Orientation::M90 => {
                mirror(item, 0, FlipDirection::TopBottom);
                rotate(item, V2::ZERO, false);
            }
            Orientation::M180 => mirror(item, 0, FlipDirection::TopBottom),
            Orientation::M270 => {
                mirror(item, 0, FlipDirection::TopBottom);
                rotate(item, V2::ZERO, true);
            }
            Orientation::R0 => {}
        }
    }

    fn assign_sym_orientation(lt_symbol: &LtSymbol, symbol: &mut Symbol) {
        let transform = &mut symbol.transform;
        match lt_symbol.symbol_orientation {
            Orientation::R0 => transform.set_orientation(SYM_ORIENT_0),
            Orientation::R90 => {
                transform.set_orientation(SYM_ORIENT_180);
                transform.set_orientation(SYM_ROTATE_COUNTERCLOCKWISE);
            }
            Orientation::R180 => transform.set_orientation(SYM_ORIENT_180),
            Orientation::R270 => transform.set_orientation(SYM_ROTATE_COUNTERCLOCKWISE),
            Orientation::M0 => transform.set_orientation(SYM_MIRROR_Y),
            Orientation::M90 => {
                transform.set_orientation(SYM_MIRROR_Y);
                transform.set_orientation(SYM_ROTATE_COUNTERCLOCKWISE);
            }
            Orientation::M180 => transform.set_orientation(SYM_MIRROR_X),
            Orientation::M270 => {
                transform.set_orientation(SYM_MIRROR_Y);
                transform.set_orientation(SYM_ROTATE_CLOCKWISE);
            }
        }
    }

    fn create_kicad_symbols_and_subsheets(
        &mut self,
        asc: &mut LtAsc,
        screen: &mut Screen,
        unique_asc_names: &[String],
        screen_by_key: &BTreeMap<String, usize>,
    ) {
        let mut existing_symbol: BTreeMap<String, LibSymbol> = BTreeMap::new();
        let symbols = std::mem::take(&mut asc.symbols);
        for lt_symbol in &symbols {
            let lib_name = self.lt.get_symbol_name(&lt_symbol.name);
            if lt_symbol.asy_key.is_empty() || !unique_asc_names.contains(&lt_symbol.asy_key) {
                let lib_symbol = existing_symbol
                    .entry(lib_name.clone())
                    .or_insert_with(|| {
                        let mut lib = LibSymbol::new(&lib_name);
                        self.create_symbol(lt_symbol, &mut lib);
                        lib
                    })
                    .clone();
                let lib_id = LibId { lib_nickname: "ltspice".to_string(), item_name: lib_name.clone() };
                let mut symbol = new_symbol(&lib_symbol, lib_id, &KiidPath(Vec::new()), 1);
                add_sym_fields(lt_symbol, &mut symbol, self.reports);
                Self::assign_sym_orientation(lt_symbol, &mut symbol);
                symbol.move_by(to_kicad_point(lt_symbol.offset) + self.origin_offset);
                append_symbol(screen, symbol, lib_symbol);
            } else {
                let offset = to_kicad_point(lt_symbol.offset) + self.origin_offset;
                for index in 0..lt_symbol.lines.len() {
                    let mut shape = self.create_sym_line(lt_symbol, index);
                    Self::rotate_mirror_shape(lt_symbol, &mut shape, shape_rotate, shape_mirror);
                    push_moved(screen, SchItem::Shape(shape), offset);
                }
                for index in 0..lt_symbol.circles.len() {
                    let mut shape = self.create_sym_circle(lt_symbol, index);
                    Self::rotate_mirror_shape(lt_symbol, &mut shape, shape_rotate, shape_mirror);
                    push_moved(screen, SchItem::Shape(shape), offset);
                }
                for index in 0..lt_symbol.arcs.len() {
                    let mut shape = self.create_sym_arc(lt_symbol, index);
                    Self::rotate_mirror_shape(lt_symbol, &mut shape, shape_rotate, shape_mirror);
                    push_moved(screen, SchItem::Shape(shape), offset);
                }
                for index in 0..lt_symbol.rectangles.len() {
                    let mut shape = self.create_sym_rect(lt_symbol, index);
                    Self::rotate_mirror_shape(lt_symbol, &mut shape, shape_rotate, shape_mirror);
                    push_moved(screen, SchItem::Shape(shape), offset);
                }
                for index in 0..lt_symbol.texts.len() {
                    let mut text = self.create_sym_text(lt_symbol, index);
                    Self::rotate_mirror_shape(lt_symbol, &mut text.text, text_rotate, text_mirror);
                    push_moved(screen, SchItem::Text(text), offset);
                }
                self.add_asc_sym_as_subsheet(asc, lt_symbol, screen);
                if let Some(&child) = screen_by_key.get(&lt_symbol.asy_key) {
                    self.child_screens.push(child);
                }
            }
        }
        asc.symbols = symbols;
    }

    fn add_asc_sym_as_subsheet(&mut self, asc: &mut LtAsc, lt_symbol: &LtSymbol, screen: &mut Screen) {
        let mut sheet = Sheet::new();
        let ordinal = crate::sch::field::next_field_ordinal(&sheet.fields);
        sheet.fields.push(Field::new(FieldId::User, LT_INSTNAME_FIELD, ordinal));

        let inst_name = lt_symbol.sym_attributes.get("INSTNAME").cloned().unwrap_or_else(|| "_".to_string());
        let sanitized_name = replace_illegal_file_name_chars(&lt_symbol.name, '_');
        let sheet_name = format!("{sanitized_name}:{inst_name}");
        let file_name = self.lt.get_schematic_file_name(&lt_symbol.asy_key);
        for field in &mut sheet.fields {
            match field.id {
                FieldId::SheetName => {
                    field.set_text(&sheet_name);
                    field.text.visible = false;
                }
                FieldId::SheetFilename => {
                    field.set_text(&file_name);
                    field.text.visible = false;
                }
                _ if field.name == LT_INSTNAME_FIELD => {
                    field.set_text(&inst_name);
                    field.text.visible = false;
                }
                _ => {}
            }
        }

        let mut bbox_lt = crate::geom::box2::Box2I::default();
        for pin in &lt_symbol.pins {
            bbox_lt.merge_point(rotate_mirror(lt_symbol, pin.pin_location));
        }
        for rect in &lt_symbol.rectangles {
            bbox_lt.merge_point(rotate_mirror(lt_symbol, rect.top_left));
            bbox_lt.merge_point(rotate_mirror(lt_symbol, rect.bot_right));
        }
        for circle in &lt_symbol.circles {
            bbox_lt.merge_point(rotate_mirror(lt_symbol, circle.top_left));
            bbox_lt.merge_point(rotate_mirror(lt_symbol, circle.bot_right));
        }
        for arc in &lt_symbol.arcs {
            bbox_lt.merge_point(rotate_mirror(lt_symbol, arc.top_left));
            bbox_lt.merge_point(rotate_mirror(lt_symbol, arc.bot_right));
        }
        for line in &lt_symbol.lines {
            bbox_lt.merge_point(rotate_mirror(lt_symbol, line.start));
            bbox_lt.merge_point(rotate_mirror(lt_symbol, line.end));
        }
        if bbox_lt.width() == 0 {
            bbox_lt.inflate(16, 0);
        }
        if bbox_lt.height() == 0 {
            bbox_lt.inflate(0, 16);
        }

        sheet.position = to_kicad_point(lt_symbol.offset + bbox_lt.origin()) + self.origin_offset;
        let size = bbox_lt.size();
        sheet.size = V2::new(to_kicad_coords(size.x as i32), to_kicad_coords(size.y as i32));
        sheet.border_width = mils_to_iu(1.0);

        for pin in &lt_symbol.pins {
            let name = pin.pin_attribute.get("PinName").cloned().unwrap_or_default();
            let abs_pin_pos_lt = lt_symbol.offset + rotate_mirror(lt_symbol, pin.pin_location);
            let mut sheet_pin: SheetPin = sheet.new_pin(&name);
            let text_size = if pin.pin_justification != Justification::None { mils_to_iu(40.0) } else { mils_to_iu(10.0) };
            sheet_pin.text.set_text_size(V2::new(text_size, text_size), true);
            sheet.constrain_on_edge(&mut sheet_pin, to_kicad_point(abs_pin_pos_lt) + self.origin_offset);
            let abs_pin_pos_new_lt = to_lt_spice_point(sheet_pin.text.pos - self.origin_offset);
            sheet.pins.push(sheet_pin);

            for wire in &mut asc.wires {
                if wire.start == abs_pin_pos_lt {
                    wire.start = abs_pin_pos_new_lt;
                }
                if wire.end == abs_pin_pos_lt {
                    wire.end = abs_pin_pos_new_lt;
                }
            }
            for iopin in &mut asc.iopins {
                if iopin.location == abs_pin_pos_lt {
                    iopin.location = abs_pin_pos_new_lt;
                }
            }
            for flag in &mut asc.flags {
                if flag.offset == abs_pin_pos_lt {
                    flag.offset = abs_pin_pos_new_lt;
                }
            }
        }
        screen.items.push(SchItem::Sheet(sheet));
    }

    fn create_kicad_sch_items(&mut self, asc: &mut LtAsc, screen: &mut Screen, is_root: bool) {
        for line in &asc.lines {
            let mut item = SchItem::Line(Line { endings: Default::default(),
                layer: LineLayer::Notes,
                start: to_kicad_point(line.start),
                end: to_kicad_point(line.end),
                stroke: get_stroke(line.line_width, line.line_style),
                uuid: Kiid::random(),
            });
            move_item(&mut item, self.origin_offset);
            screen.items.push(item);
        }
        for circle in &asc.circles {
            let c = half_sum(circle.top_left, circle.bot_right);
            let r = (circle.top_left.x - circle.bot_right.x) / 2;
            let mut shape = Shape::new(ShapeKind::Circle, Kiid::random());
            shape.start = to_kicad_point(c);
            shape.end = to_kicad_point(c) + V2::new(to_kicad_coords(r).abs(), 0);
            shape.stroke = get_stroke(circle.line_width, circle.line_style);
            push_moved(screen, SchItem::Shape(shape), self.origin_offset);
        }
        for arc in &asc.arcs {
            let mut shape = Shape::new(ShapeKind::Arc, Kiid::random());
            shape.arc_center = to_kicad_point(half_sum(arc.top_left, arc.bot_right));
            shape.end = to_kicad_point(arc.arc_end);
            shape.start = to_kicad_point(arc.arc_start);
            shape.stroke = get_stroke(arc.line_width, arc.line_style);
            push_moved(screen, SchItem::Shape(shape), self.origin_offset);
        }
        for rect in &asc.rectangles {
            let mut shape = Shape::new(ShapeKind::Rectangle, Kiid::random());
            shape.start = to_kicad_point(rect.top_left);
            shape.end = to_kicad_point(rect.bot_right);
            shape.stroke = get_stroke(rect.line_width, rect.line_style);
            push_moved(screen, SchItem::Shape(shape), self.origin_offset);
        }
        for index in 0..asc.bustap.len() {
            self.add_asc_bus_entry(asc, index, screen);
        }
        for wire in &asc.wires {
            self.add_asc_wire(wire, screen, LineLayer::Wire);
        }
        for index in 0..asc.iopins.len() {
            self.add_asc_iopin(asc, index, screen);
        }
        let flags = asc.flags.clone();
        for flag in &flags {
            if flag.value == "0" {
                let symbol = self.create_power_symbol(flag.offset, flag.font_size, screen);
                let lib = power_lib();
                append_symbol(screen, symbol, lib);
            } else {
                let kind = if is_root { LabelKind::Global } else { LabelKind::Local };
                let label = self.create_sch_label(kind, flag.offset, &flag.value, flag.font_size, screen);
                screen.items.push(SchItem::Label(label));
            }
        }
        for lt_text in &asc.texts {
            let pos = to_kicad_point(lt_text.offset) + self.origin_offset;
            let mut text = Text::new(Kiid::random());
            text.text.text = convert_lt_spice_text_to_ngspice(&lt_text.value);
            text.text.pos = pos;
            text.text.set_text_size(to_kicad_font_size(lt_text.font_size), true);
            text.text.visible = true;
            text.text.multiline = true;
            set_text_justification(&mut text.text, lt_text.justification);
            screen.items.push(SchItem::Text(text));
        }
        for flag in &asc.data_flags {
            let label = self.create_sch_label(LabelKind::Directive, flag.offset, &flag.expression, flag.font_size, screen);
            screen.items.push(SchItem::Label(label));
        }
    }

    fn add_asc_bus_entry(&mut self, asc: &mut LtAsc, index: usize, screen: &mut Screen) {
        let bustap = asc.bustap[index];
        let mut k = 0;
        while k < asc.wires.len() {
            if asc.wires[k].start == bustap.start || asc.wires[k].end == bustap.start {
                let wire = asc.wires[k];
                self.add_asc_wire(&wire, screen, LineLayer::Bus);
                asc.wires.remove(k);
            }
            k += 1;
        }
        let mut entry = BusEntry::new();
        entry.position = to_kicad_point(V2::new(bustap.start.x, bustap.start.y - 16));
        entry.size = V2::new(to_kicad_coords(16), to_kicad_coords(16));
        screen.items.push(SchItem::BusEntry(entry));
    }

    fn add_asc_iopin(&mut self, asc: &mut LtAsc, index: usize, screen: &mut Screen) {
        let iopin = asc.iopins[index];
        let mut io_pin_name = String::new();
        let mut k = 0;
        while k < asc.flags.len() {
            if asc.flags[k].offset.x == iopin.location.x && asc.flags[k].offset.y == iopin.location.y {
                io_pin_name = asc.flags[k].value.clone();
                asc.flags.remove(k);
            }
            k += 1;
        }
        let pin_loc = to_kicad_point(iopin.location) + self.origin_offset;
        let mut label = Label::new(LabelKind::Hierarchical);
        label.text.text = io_pin_name;
        label.text.pos = pin_loc;
        label.shape = get_label_shape(iopin.polarity);
        let spin = auto_label_orientation(screen, pin_loc, SpinStyle::Right, &self.settings);
        let center = label.centers_vertically();
        set_spin_style(&mut label.text, spin, center);
        let shown = unescape_string(&label.text.text);
        label_autoplace_fields(&mut label, &shown, &self.settings);
        screen.items.push(SchItem::Label(label));
    }

    fn add_asc_wire(&self, wire: &Wire, screen: &mut Screen, layer: LineLayer) {
        screen.items.push(SchItem::Line(Line { endings: Default::default(),
            layer,
            start: to_kicad_point(wire.start) + self.origin_offset,
            end: to_kicad_point(wire.end) + self.origin_offset,
            stroke: Stroke::new(get_line_width(LineWidth::Normal), SchLineStyle::Solid),
            uuid: Kiid::random(),
        }));
    }

    fn create_power_symbol(&mut self, offset: V2, font_size: i32, screen: &Screen) -> Symbol {
        let lib = power_lib();
        let lib_id = LibId { lib_nickname: "ltspice".to_string(), item_name: "GND".to_string() };
        let mut symbol = new_symbol(&lib, lib_id, &KiidPath(Vec::new()), 1);
        let reference = format!("#GND{:03}", self.power_symbol_index);
        self.power_symbol_index += 1;
        let field = symbol.field_mut(FieldId::Reference);
        field.set_text(&reference);
        field.text.visible = false;
        let field = symbol.field_mut(FieldId::Value);
        field.set_text("0");
        field.text.set_text_size(to_kicad_font_size(font_size), true);
        field.text.visible = false;
        let pos = to_kicad_point(offset) + self.origin_offset;
        symbol.move_by(pos);
        match auto_label_orientation(screen, pos, SpinStyle::Bottom, &self.settings) {
            SpinStyle::Bottom => symbol.transform.set_orientation(SYM_ORIENT_0),
            SpinStyle::Right => symbol.transform.set_orientation(SYM_ORIENT_90),
            SpinStyle::Up => symbol.transform.set_orientation(SYM_ORIENT_180),
            SpinStyle::Left => symbol.transform.set_orientation(SYM_ORIENT_270),
        }
        symbol
    }

    fn create_sch_label(&self, kind: LabelKind, offset: V2, value: &str, font_size: i32, screen: &Screen) -> Label {
        let mut label = Label::new(kind);
        match kind {
            LabelKind::Local | LabelKind::Global => {
                label.text.text = value.to_string();
                label.text.set_text_size(to_kicad_font_size(font_size), true);
            }
            _ => {
                let center = label.centers_vertically();
                set_spin_style(&mut label.text, SpinStyle::Right, center);
                let ordinal = label.next_field_ordinal();
                let mut field = Field::new(FieldId::User, "DATAFLAG", ordinal);
                field.set_text(value);
                field.text.set_text_size(to_kicad_font_size(font_size), true);
                field.text.visible = true;
                label.fields.push(field);
            }
        }
        label.text.pos = to_kicad_point(offset) + self.origin_offset;
        let spin = auto_label_orientation(screen, label.text.pos, SpinStyle::Right, &self.settings);
        let center = label.centers_vertically();
        set_spin_style(&mut label.text, spin, center);
        let shown = unescape_string(&label.text.text);
        label_autoplace_fields(&mut label, &shown, &self.settings);
        label.text.visible = true;
        label
    }
}

fn push_moved(screen: &mut Screen, mut item: SchItem, delta: V2) {
    move_item(&mut item, delta);
    screen.items.push(item);
}

fn power_lib() -> LibSymbol {
    let mut lib = LibSymbol::new("GND");
    let mut shape = Shape::new(ShapeKind::Poly, Kiid::random());
    for point in [(16, 0), (-16, 0), (0, 15), (16, 0), (-16, 0), (0, 15)] {
        shape.points.push(to_kicad_point(V2::new(point.0, point.1)));
    }
    shape.stroke = Stroke::new(get_line_width(LineWidth::Normal), SchLineStyle::Solid);
    lib.items.push(LibItem::Shape(shape));
    lib.power = PowerKind::Global;
    let mut pin = Pin::new();
    pin.kind = PinType::PowerIn;
    pin.position = to_kicad_point(V2::ZERO);
    pin.length = 5;
    pin.shape = PinShape::Line;
    lib.items.push(LibItem::Pin(pin));
    lib
}

fn copy_library(source: &Path, dest: &Path, reports: &mut Vec<String>) {
    if !source.is_file() || dest.is_file() {
        return;
    }
    let Ok(data) = fs::read(source) else { return };
    if data.is_empty() {
        return;
    }
    let is_utf16 = data.len() >= 4 && data.len() % 2 == 0 && data[1] == 0 && data[3] == 0;
    let mut text = if is_utf16 {
        let units: Vec<u16> = data.as_chunks().0.iter().map(|&unit| u16::from_le_bytes(unit)).collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8(data.clone()).unwrap_or_default()
    };
    if text.is_empty() {
        text = data.iter().map(|&byte| cp1252(byte)).collect();
    }
    let mut log = WxLog::untimed();
    log.write_file(dest, text.as_bytes());
    reports.extend(log.lines.iter().map(|line| line.trim_end().to_string()));
}

fn cp1252(byte: u8) -> char {
    const HIGH: [char; 32] = [
        '\u{20AC}', '\u{81}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}', '\u{02C6}', '\u{2030}', '\u{0160}',
        '\u{2039}', '\u{0152}', '\u{8D}', '\u{017D}', '\u{8F}', '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}',
        '\u{2013}', '\u{2014}', '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{9D}', '\u{017E}', '\u{0178}',
    ];
    match byte {
        0x80..=0x9F => HIGH[usize::from(byte - 0x80)],
        other => char::from(other),
    }
}
