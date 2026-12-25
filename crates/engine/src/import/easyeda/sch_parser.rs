// Port of KiCad 10.0.8 eeschema/sch_io/easyeda/sch_easyeda_parser.cpp.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;

use crate::font::strings::{escape_string, EscapeContext};
use crate::geom::box2::Box2I;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::util::ki_round;
use crate::geom::vector2d::V2D;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::trigo::EdaAngle;
use crate::sch::annotate::set_ref;
use crate::sch::bounding_box::{symbol_body_bbox, DrawingSettings};
use crate::sch::common::{EdaText, Fill, FillType, HAlign, KiidPath, LibId, LineStyle, Stroke, VAlign, KICAD_FONT_NAME};
use crate::sch::field::{Field, FieldId};
use crate::sch::format::IU_PER_MILS;
use crate::sch::items::{base64_decode, Junction, Line, LineLayer, NoConnect};
use crate::sch::label::{rotate_ccw, set_spin_style, Label, LabelKind, LabelShape, SpinStyle};
use crate::sch::lib_symbol::{LibItem, LibSymbol, Pin, PinOrientation, PinType, PowerKind};
use crate::sch::screen::{SchItem, Screen};
use crate::sch::shape::{Shape, ShapeKind};
use crate::sch::symbol::{Symbol, SYM_MIRROR_X, SYM_ROTATE_CLOCKWISE, SYM_ROTATE_COUNTERCLOCKWISE};
use crate::sch::text::Text;
use crate::sch::transform::{label_rotate90, shape_move, symbol_set_orientation};

use super::super::common::sch_screen::{append_symbol, new_symbol, set_page_size};
use super::base::{at, baseline_offset, convert, wx_split, ParserBase};
use super::common::unescape_html;
use super::svg_picture;
use crate::import_gfx::gfx_import_utils::{convert_image_to_lib_shapes, Pixels};
use super::IoError;

const ATTRIBUTES_WHITELIST: [&str; 10] = [
    "Datasheet",
    "Manufacturer Part",
    "Manufacturer",
    "BOM_Manufacturer Part",
    "BOM_Manufacturer",
    "Supplier Part",
    "Supplier",
    "BOM_Supplier Part",
    "BOM_Supplier",
    "LCSC Part Name",
];

fn mils_to_iu(mils: i32) -> i32 {
    let x = f64::from(mils) * IU_PER_MILS;
    (if x < 0.0 { x - 0.5 } else { x + 0.5 }) as i32
}

pub fn scale_size(value: f64) -> f64 {
    f64::from(mils_to_iu((value * 10.0) as i32))
}

fn easyeda_to_kicad_lib_id(lib_reference: &str) -> LibId {
    let lib_reference = escape_string(lib_reference, EscapeContext::LibId);
    let item_name = lib_reference
        .chars()
        .map(|c| if matches!(c, ':' | '\t' | '\n' | '\r' | '\\' | '<' | '>' | '"') { '_' } else { c })
        .collect();
    LibId { lib_nickname: String::new(), item_name }
}

fn convert_stroke_style(style: &str) -> LineStyle {
    match style {
        "0" => LineStyle::Solid,
        "1" => LineStyle::Dash,
        "2" => LineStyle::Dot,
        _ => LineStyle::Default,
    }
}

fn convert_elec_type(kind: &str) -> PinType {
    match kind {
        "1" => PinType::Input,
        "2" => PinType::Output,
        "3" => PinType::Bidi,
        "4" => PinType::Passive,
        _ => PinType::Unspecified,
    }
}

fn fill_of(fill_color: &str, stroke_color: &str) -> Fill {
    let kind = if fill_color == "none" {
        FillType::None
    } else if fill_color == stroke_color {
        FillType::Outline
    } else {
        FillType::Background
    };
    Fill { kind, ..Fill::default() }
}

fn h_align(halign: &str) -> HAlign {
    match halign {
        "middle" => HAlign::Center,
        "end" => HAlign::Right,
        _ => HAlign::Left,
    }
}

fn font_name(name: &str) -> String {
    if name.is_empty() || name.starts_with(KICAD_FONT_NAME) { KICAD_FONT_NAME.to_string() } else { name.to_string() }
}

fn is_number(text: &str) -> bool {
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    digits.chars().all(|c| c.is_ascii_digit())
}

fn wx_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn device_shape(kind: ShapeKind) -> Shape {
    Shape::new(kind, Kiid::NIL)
}

fn poly(points: &[(i32, i32)], width_mils: i32) -> LibItem {
    let mut shape = device_shape(ShapeKind::Poly);
    shape.stroke = Stroke::new(mils_to_iu(width_mils), LineStyle::Solid);
    shape.points = points.iter().map(|&(x, y)| V2::new(mils_to_iu(x), mils_to_iu(y))).collect();
    LibItem::Shape(shape)
}

fn circle(center: (i32, i32), radius: i32, width_mils: i32) -> LibItem {
    let mut shape = device_shape(ShapeKind::Circle);
    shape.stroke = Stroke::new(mils_to_iu(width_mils), LineStyle::Solid);
    shape.start = V2::new(mils_to_iu(center.0), mils_to_iu(center.1));
    shape.end = shape.start + V2::new(mils_to_iu(radius), 0);
    LibItem::Shape(shape)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PowerFlagStyle {
    Circle,
    PowerGround,
    SignalGround,
    Earth,
    Bar,
}

fn generate_power_port_graphics(symbol: &mut LibSymbol, style: PowerFlagStyle) -> V2 {
    let items = &mut symbol.items;
    match style {
        PowerFlagStyle::Circle => {
            items.push(poly(&[(0, 0), (0, 50)], 10));
            items.push(circle((0, 75), 25, 5));
            V2::new(0, mils_to_iu(150))
        }
        PowerFlagStyle::PowerGround | PowerFlagStyle::SignalGround | PowerFlagStyle::Earth => {
            items.push(poly(&[(0, 0), (0, 100)], 10));
            match style {
                PowerFlagStyle::PowerGround => {
                    items.push(poly(&[(-100, 100), (100, 100)], 10));
                    items.push(poly(&[(-70, 120), (70, 120)], 10));
                    items.push(poly(&[(-40, 140), (40, 140)], 10));
                    items.push(poly(&[(-10, 160), (10, 160)], 10));
                }
                PowerFlagStyle::SignalGround => {
                    items.push(poly(&[(-100, 100), (100, 100), (0, 160), (-100, 100)], 10));
                }
                _ => {
                    items.push(poly(&[(-150, 200), (-100, 100), (100, 100), (50, 200)], 10));
                    items.push(poly(&[(0, 100), (-50, 200)], 10));
                }
            }
            V2::new(0, mils_to_iu(250))
        }
        PowerFlagStyle::Bar => {
            items.push(poly(&[(0, 0), (0, 100)], 10));
            items.push(poly(&[(-50, 100), (50, 100)], 10));
            V2::new(0, mils_to_iu(150))
        }
    }
}

static PIN_LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^M\s*([-\d.]+)[,\s]([-\d.]+)\s*([h|v])\s*([-\d.]+)\s*$").expect("valid pattern"));

pub struct SchParser {
    pub base: ParserBase,
}

impl Default for SchParser {
    fn default() -> SchParser {
        SchParser { base: ParserBase { rel_origin: V2D::new(0.0, 0.0), scale: scale_size } }
    }
}

impl SchParser {
    fn scale_i(&self, value: f64) -> i32 {
        self.base.scale_size(value) as i32
    }

    fn rel_pos_sym_trunc(&self, x: f64, y: f64) -> V2 {
        V2::new(self.base.rel_pos_x(x.trunc()) as i32, self.base.rel_pos_y(y.trunc()) as i32)
    }

    fn rel_pos_sym(&self, value: V2D) -> V2 {
        self.base.rel_pos_i(value)
    }

    fn stroke(&self, width: &str, style: &str) -> Result<Stroke, IoError> {
        Ok(Stroke::new(self.scale_i(convert(width)?), convert_stroke_style(style)))
    }

    fn line_chain_shapes(&self, data: &str) -> Result<Vec<ShapeLineChain>, IoError> {
        self.base.parse_line_chains(data, mils_to_iu(10), false)
    }

    fn parse_symbol_shapes(&self, symbol: &mut LibSymbol, shapes: &[String]) -> Result<(), IoError> {
        for shape_str in shapes {
            let arr = wx_split(shape_str, '~');
            match at(&arr, 0) {
                el_type @ ("PL" | "PG") => {
                    let pt_arr = wx_split(at(&arr, 1), ' ');
                    let stroke_color = at(&arr, 2);
                    let stroke = self.stroke(at(&arr, 3), at(&arr, 4))?;
                    let fill_color = at(&arr, 5).to_lowercase();
                    let mut chain = ShapeLineChain::new();
                    for i in (1..pt_arr.len()).step_by(2) {
                        chain.append(self.rel_pos_sym_trunc(convert(&pt_arr[i - 1])?, convert(&pt_arr[i])?), false);
                    }
                    if el_type == "PG" {
                        chain.set_closed(true);
                    }
                    if chain.point_count() < 2 {
                        continue;
                    }
                    let mut line = device_shape(ShapeKind::Poly);
                    line.points = chain.cpoints().to_vec();
                    if chain.is_closed() {
                        line.points.push(chain.cpoint(0));
                    }
                    line.stroke = stroke;
                    line.fill = fill_of(&fill_color, stroke_color);
                    symbol.items.push(LibItem::Shape(line));
                }
                "PT" => {
                    let stroke_color = at(&arr, 2);
                    let stroke = self.stroke(at(&arr, 3), at(&arr, 4))?;
                    let fill_color = at(&arr, 5).to_lowercase();
                    for mut outline in self.line_chain_shapes(at(&arr, 1))? {
                        if outline.is_closed() {
                            outline.append(outline.cpoint(0), true);
                        }
                        let mut shape = device_shape(ShapeKind::Poly);
                        shape.points = outline.cpoints().to_vec();
                        shape.stroke = stroke;
                        shape.fill = fill_of(&fill_color, stroke_color);
                        symbol.items.push(LibItem::Shape(shape));
                    }
                }
                "A" => {
                    let stroke_color = at(&arr, 3);
                    let stroke = self.stroke(at(&arr, 4), at(&arr, 5))?;
                    let fill_color = at(&arr, 6).to_lowercase();
                    for chain in self.line_chain_shapes(at(&arr, 1))? {
                        let mut i = 0;
                        while i <= chain.point_count() && i != -1 {
                            if chain.is_arc_start(i as usize) {
                                let arc = chain.arc(chain.arc_index(i as usize) as usize);
                                let mut shape = device_shape(ShapeKind::Arc);
                                shape.set_arc_geometry(arc.p0(), arc.arc_mid(), arc.p1());
                                shape.stroke = stroke;
                                shape.fill = fill_of(&fill_color, stroke_color);
                                symbol.items.push(LibItem::Shape(shape));
                            } else {
                                let seg = chain.csegment(i);
                                let mut shape = device_shape(ShapeKind::Poly);
                                shape.points = vec![seg.a, seg.b];
                                shape.stroke = stroke;
                                symbol.items.push(LibItem::Shape(shape));
                            }
                            i = chain.next_shape(i);
                        }
                    }
                }
                "R" => {
                    let start = V2D::new(convert(at(&arr, 1))?, convert(at(&arr, 2))?);
                    let size = V2D::new(convert(at(&arr, 5))?, convert(at(&arr, 6))?);
                    let stroke_color = at(&arr, 7);
                    let stroke = self.stroke(at(&arr, 8), at(&arr, 9))?;
                    let fill_color = at(&arr, 10).to_lowercase();
                    let mut rect = device_shape(ShapeKind::Rectangle);
                    rect.start = self.rel_pos_sym(start);
                    rect.end = self.rel_pos_sym(V2D::new(start.x + size.x, start.y + size.y));
                    rect.stroke = stroke;
                    rect.fill = fill_of(&fill_color, stroke_color);
                    symbol.items.push(LibItem::Shape(rect));
                }
                "E" => {
                    let center = V2D::new(convert(at(&arr, 1))?, convert(at(&arr, 2))?);
                    let radius = V2D::new(convert(at(&arr, 3))?, convert(at(&arr, 4))?);
                    let stroke_color = at(&arr, 5);
                    let stroke = self.stroke(at(&arr, 6), at(&arr, 7))?;
                    let fill_color = at(&arr, 8).to_lowercase();
                    let mut shape = device_shape(ShapeKind::Circle);
                    shape.start = self.rel_pos_sym(center);
                    shape.end = self.rel_pos_sym(V2D::new(center.x + radius.x.trunc(), center.y));
                    shape.stroke = stroke;
                    shape.fill = fill_of(&fill_color, stroke_color);
                    symbol.items.push(LibItem::Shape(shape));
                }
                "Pimage" => {
                    let start = V2D::new(convert(at(&arr, 6))?, convert(at(&arr, 7))?);
                    let size = V2D::new(convert(at(&arr, 8))?, convert(at(&arr, 9))?);
                    let (mime_type, data) = svg_picture::data_url(at(&arr, 10));
                    if let Some(bytes) = base64_decode(&data) {
                        let offset = self.rel_pos_sym(start);
                        if mime_type == "image/svg+xml" {
                            symbol.items.extend(svg_picture::symbol_items(&bytes, size, V2D::new(f64::from(offset.x), f64::from(offset.y)), false));
                        } else if let Some(image) = Pixels::decode(&bytes).map(Pixels::within_pixel_budget) {
                            let pixel_scale = V2D::new(scale_size(size.x) / f64::from(image.width), scale_size(size.y) / f64::from(image.height));
                            convert_image_to_lib_shapes(symbol, 0, &image, pixel_scale, offset);
                        }
                    }
                }
                "P" => self.parse_pin(symbol, shape_str)?,
                "T" => self.parse_symbol_text(symbol, &arr)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn parse_pin(&self, symbol: &mut LibSymbol, shape_str: &str) -> Result<(), IoError> {
        let segments = wx_split(&shape_str.replace("^^", "\n"), '\n');
        let segment = |index: usize| wx_split(at(&segments, index), '~');
        let main_parts = segment(0);
        let pin_dot_parts = segment(1);
        let pin_path_color_parts = segment(2);
        let pin_name_parts = segment(3);
        let pin_num_parts = segment(4);

        let elec_type = convert_elec_type(at(&main_parts, 2));
        let pin_number = at(&main_parts, 3).to_string();
        let pin_pos = V2D::new(convert(at(&main_parts, 4))?, convert(at(&main_parts, 5))?);
        convert(at(&pin_dot_parts, 0))?;
        convert(at(&pin_dot_parts, 1))?;

        let name_visible = at(&pin_name_parts, 0) != "0";
        let pin_name = at(&pin_name_parts, 4).to_string();
        let num_visible = at(&pin_num_parts, 0) != "0";

        let mut start_point = V2D::new(0.0, 0.0);
        let mut vertical = false;
        let mut pin_len = 0.0;
        if let Some(captures) = PIN_LINE.captures(at(&pin_path_color_parts, 0)) {
            start_point.x = convert(&captures[1])?;
            start_point.y = convert(&captures[2])?;
            vertical = captures[3].contains('v');
            pin_len = convert(&captures[4])?;
        }

        let mut pin_rotation = 0;
        if !vertical {
            if start_point.x == pin_pos.x && pin_len < 0.0 {
                pin_rotation = 180;
            } else if start_point.x != pin_pos.x && pin_len > 0.0 {
                pin_rotation = 180;
            }
        } else if (start_point.y == pin_pos.y && pin_len < 0.0) || (start_point.y != pin_pos.y && pin_len > 0.0) {
            pin_rotation = 90;
        } else if (start_point.y == pin_pos.y && pin_len > 0.0) || (start_point.y != pin_pos.y && pin_len < 0.0) {
            pin_rotation = 270;
        }
        let orientation = match pin_rotation {
            90 => PinOrientation::Up,
            180 => PinOrientation::Left,
            270 => PinOrientation::Down,
            _ => PinOrientation::Right,
        };
        let k_pin_len = self.scale_i(pin_len.abs());

        if segments.len() > 5 {
            let dot_parts = segment(5);
            let clock_parts = segment(6);
            if dot_parts.len() == 3 && clock_parts.len() == 2 {
                if dot_parts[0] == "1" {
                    let dot_pos = V2D::new(convert(&dot_parts[1])?, convert(&dot_parts[2])?);
                    let along = V2D::new(dot_pos.x - pin_pos.x, dot_pos.y - pin_pos.y).resize(pin_len.abs());
                    let mut dot = device_shape(ShapeKind::Circle);
                    dot.start = self.rel_pos_sym(dot_pos);
                    dot.end = self.rel_pos_sym(V2D::new(pin_pos.x + along.x, pin_pos.y + along.y));
                    symbol.items.push(LibItem::Shape(dot));
                }
                if clock_parts[0] == "1" {
                    for mut outline in self.line_chain_shapes(&clock_parts[1])? {
                        if outline.is_closed() {
                            outline.append(outline.cpoint(0), true);
                        }
                        let mut shape = device_shape(ShapeKind::Poly);
                        shape.points = outline.cpoints().to_vec();
                        symbol.items.push(LibItem::Shape(shape));
                    }
                }
            }
        }

        let mut pin = Pin::new();
        pin.set_name(&pin_name);
        pin.set_number(&pin_number);
        pin.orientation = orientation;
        pin.kind = elec_type;
        pin.length = k_pin_len;
        pin.position = self.rel_pos_sym(pin_pos);
        let number_len = wx_len(&pin_number);
        if pin.number_text_size as i64 * number_len as i64 > i64::from(k_pin_len) {
            pin.number_text_size = (k_pin_len as u64 / number_len as u64) as i32;
        }
        if !name_visible {
            pin.name_text_size = mils_to_iu(1);
        }
        if !num_visible {
            pin.number_text_size = mils_to_iu(1);
        }
        symbol.items.push(LibItem::Pin(pin));
        Ok(())
    }

    fn set_text_style(&self, text: &mut EdaText, angle: i32, fontname: &str, pt_size: f64, multiline: bool) {
        text.angle = f64::from((360 - angle) % 360);
        text.v_align = VAlign::Top;
        text.font = font_name(fontname);
        let mut size = self.base.scale_size(pt_size);
        size *= if multiline { 0.8 } else { 0.95 };
        text.set_text_size(V2::new(size as i32, size as i32), true);
    }

    fn parse_symbol_text(&self, symbol: &mut LibSymbol, arr: &[String]) -> Result<(), IoError> {
        let text_type = at(arr, 1);
        let pos = V2D::new(convert(at(arr, 2))?, convert(at(arr, 3))?);
        let angle = convert(at(arr, 4))? as i32;
        let fontname = at(arr, 6);
        let font_size = at(arr, 7);
        let baseline_align = at(arr, 10);
        let text_str = unescape_html(&at(arr, 12).replace("\\n", "\n"));
        let visible = at(arr, 13) != "0";
        let halign = at(arr, 14);

        let mut pt_size = 7.0;
        if !font_size.is_empty() {
            if font_size.ends_with("pt") {
                pt_size = convert(font_size.split('p').next().unwrap_or(""))?;
            } else if is_number(font_size) {
                pt_size = convert(font_size)?;
            }
        }

        let position = self.rel_pos_sym(pos);
        let mut added = None;
        let text: &mut EdaText = match text_type {
            "P" | "N" => {
                let id = if text_type == "P" { FieldId::Reference } else { FieldId::Value };
                let field = symbol.field_mut(id).expect("a library symbol has its mandatory fields");
                field.text.pos = position;
                field.set_text(&text_str);
                &mut field.text
            }
            _ => {
                let mut item = Text::new(Kiid::NIL);
                item.text.text = text_str.clone();
                item.text.pos = position;
                &mut added.insert(item).text
            }
        };
        text.h_align = h_align(halign);
        text.visible = visible;
        self.set_text_style(text, angle, fontname, pt_size, text_str.contains('\n'));
        text.pos = text.pos + baseline_offset(text.size.y, EdaAngle(text.angle), baseline_align);
        if let Some(item) = added {
            symbol.items.push(LibItem::Text(item));
        }
        Ok(())
    }

    pub fn parse_symbol(&mut self, origin: V2D, params: &BTreeMap<String, String>, shapes: &[String]) -> Result<LibSymbol, IoError> {
        self.base.rel_origin = origin;
        let symbol_name = params.get("name").or_else(|| params.get("spiceSymbolName")).cloned().unwrap_or_else(|| "Unknown".to_string());
        let symbol_prefix = params.get("pre").or_else(|| params.get("spicePre")).cloned().unwrap_or_default();

        let mut symbol = LibSymbol::new("");
        symbol.lib_id = easyeda_to_kicad_lib_id(&symbol_name);
        symbol.name = symbol_name.clone();
        symbol.lib_id.item_name = symbol_name.clone();
        mandatory(&mut symbol, FieldId::Reference).set_text(&symbol_prefix);
        mandatory(&mut symbol, FieldId::Value).set_text(&symbol_name);

        for attr_name in ATTRIBUTES_WHITELIST {
            let src_name = if attr_name == "Datasheet" { "link" } else { attr_name };
            let Some(value) = params.get(src_name) else { continue };
            if value.is_empty() {
                continue;
            }
            let index = match symbol.fields.iter().position(|field| field.display_name().to_lowercase() == attr_name.to_lowercase()) {
                Some(index) => index,
                None => {
                    let ordinal = symbol.next_field_ordinal();
                    symbol.fields.push(Field::new(FieldId::User, attr_name, ordinal));
                    symbol.fields.len() - 1
                }
            };
            let field = &mut symbol.fields[index];
            field.set_text(value);
            field.text.visible = false;
        }

        self.parse_symbol_shapes(&mut symbol, shapes)?;
        Ok(symbol)
    }

    fn make_power_symbol(&mut self, flag_typename: &str, netname: &str) -> (LibSymbol, bool) {
        self.base.rel_origin = V2D::new(0.0, 0.0);
        let mut symbol = LibSymbol::new("");
        symbol.power = PowerKind::Global;
        symbol.lib_id = easyeda_to_kicad_lib_id(netname);
        symbol.name = netname.to_string();
        symbol.lib_id.item_name = netname.to_string();
        let reference = mandatory(&mut symbol, FieldId::Reference);
        reference.set_text("#PWR");
        reference.text.visible = false;
        let value = mandatory(&mut symbol, FieldId::Value);
        value.set_text(netname);
        value.text.visible = true;
        mandatory(&mut symbol, FieldId::Description).set_text(&format!("Power symbol creates a global label with name '{netname}'"));
        symbol.keywords = "power-flag".to_string();
        symbol.show_pin_names = false;
        symbol.show_pin_numbers = false;

        let mut pin = Pin::new();
        pin.set_name(netname);
        pin.set_number("1");
        pin.orientation = PinOrientation::Down;
        pin.kind = PinType::PowerIn;
        pin.length = 0;
        symbol.items.push(LibItem::Pin(pin));

        let (style, flip) = match flag_typename {
            "part_netLabel_GNd" => (PowerFlagStyle::SignalGround, false),
            "part_netLabel_gNd" | "part_netLabel_VEE" | "part_netLabel_-5V" => (PowerFlagStyle::Bar, false),
            "part_netLabel_GnD" => (PowerFlagStyle::Earth, false),
            "part_netLabel_VCC" | "part_netLabel_+5V" => (PowerFlagStyle::Bar, true),
            "part_netLabel_Bar" => (PowerFlagStyle::Circle, true),
            _ => (PowerFlagStyle::PowerGround, false),
        };
        let value_field_pos = generate_power_port_graphics(&mut symbol, style);
        mandatory(&mut symbol, FieldId::Value).text.pos = value_field_pos;
        (symbol, flip)
    }

    pub fn parse_schematic(&mut self, screen: &mut Screen, sheet_path: &KiidPath, shapes: &[String]) -> Result<(), IoError> {
        let mut names_counter: BTreeMap<String, i32> = BTreeMap::new();
        let mut created: Vec<Created> = Vec::new();

        for shap in shapes {
            let mut parts = wx_split(&shap.replace("#@$", "\n"), '\n');
            if parts.is_empty() {
                continue;
            }
            let arr = wx_split(&parts[0], '~');
            if arr.is_empty() {
                continue;
            }
            match arr[0].as_str() {
                "LIB" => {
                    if arr.len() < 4 {
                        continue;
                    }
                    let origin = V2D::new(convert(&arr[1])?, convert(&arr[2])?);
                    let (symbol_name, params) = lib_params(&arr, &mut names_counter);
                    parts.remove(0);
                    let pcb_origin = self.base.rel_origin;
                    let lib = self.parse_symbol(origin, &params, &parts)?;
                    let reference = lib.field(FieldId::Reference).map(|field| field.text.text.clone()).unwrap_or_default();
                    self.base.rel_origin = pcb_origin;
                    let mut symbol = new_symbol(&lib, easyeda_to_kicad_lib_id(&symbol_name), sheet_path, 0);
                    set_symbol_position(&mut symbol, self.base.rel_pos_i(origin));
                    set_ref(&mut symbol, sheet_path, &reference, false);
                    created.push(Created::Symbol(symbol, lib));
                }
                "F" => self.parse_flag(&parts[0], &arr, sheet_path, &mut created)?,
                "W" => {
                    let pt_arr = wx_split(at(&arr, 1), ' ');
                    let mut chain = ShapeLineChain::new();
                    for i in (1..pt_arr.len()).step_by(2) {
                        chain.append(
                            V2::new(self.base.rel_pos_x_str(&pt_arr[i - 1])? as i32, self.base.rel_pos_y_str(&pt_arr[i])? as i32),
                            false,
                        );
                    }
                    for seg_id in 0..chain.segment_count() {
                        let seg = chain.csegment(seg_id);
                        created.push(Created::Item(SchItem::Line(Line {
                            layer: LineLayer::Wire,
                            start: seg.a,
                            end: seg.b,
                            stroke: Stroke::new(0, LineStyle::Default),
                            uuid: Kiid::random(),
                        })));
                    }
                }
                "N" => {
                    let pos = V2D::new(convert(at(&arr, 1))?, convert(at(&arr, 2))?);
                    let angle = convert(at(&arr, 3))?;
                    let netname = at(&arr, 5);
                    let halign = at(&arr, 7);
                    convert(at(&arr, 8))?;
                    convert(at(&arr, 9))?;
                    let mut label = Label::new(LabelKind::Local);
                    label.text.text = netname.to_string();
                    label.text.pos = self.base.rel_pos_i(pos);
                    label.text.h_align = h_align(halign);
                    let mut left = angle as i32;
                    while left > 0 {
                        label_rotate90(&mut label, false, netname, &DrawingSettings::default());
                        left -= 90;
                    }
                    created.push(Created::Item(SchItem::Label(label)));
                }
                "O" => {
                    let pos = V2D::new(convert(at(&arr, 1))?, convert(at(&arr, 2))?);
                    created.push(Created::Item(SchItem::NoConnect(NoConnect { position: self.base.rel_pos_i(pos), uuid: Kiid::random() })));
                }
                "J" => {
                    let pos = V2D::new(convert(at(&arr, 1))?, convert(at(&arr, 2))?);
                    created.push(Created::Item(SchItem::Junction(Junction {
                        position: self.base.rel_pos_i(pos),
                        diameter: 0,
                        color: Default::default(),
                        uuid: Kiid::random(),
                    })));
                }
                "T" => {
                    let pos = V2D::new(convert(at(&arr, 2))?, convert(at(&arr, 3))?);
                    let angle = convert(at(&arr, 4))? as i32;
                    let fontname = at(&arr, 6);
                    let font_size = at(&arr, 7);
                    let baseline_align = at(&arr, 10);
                    let text_str = unescape_html(&at(&arr, 12).replace("\\n", "\n"));
                    let halign = at(&arr, 14);
                    let multiline = text_str.contains('\n');
                    let mut item = Text::new(Kiid::random());
                    item.text.text = text_str;
                    item.text.pos = self.base.rel_pos_i(pos);
                    item.text.h_align = h_align(halign);
                    let pt_size = if font_size.ends_with("pt") { convert(font_size.split('p').next().unwrap_or(""))? } else { 7.0 };
                    self.set_text_style(&mut item.text, angle, fontname, pt_size, multiline);
                    item.text.pos = item.text.pos + baseline_offset(item.text.size.y, EdaAngle(item.text.angle), baseline_align);
                    created.push(Created::Item(SchItem::Text(item)));
                }
                "I" => {
                    let start = V2D::new(convert(at(&arr, 1))?, convert(at(&arr, 2))?);
                    let size = V2D::new(convert(at(&arr, 3))?, convert(at(&arr, 4))?);
                    let (mime_type, data) = svg_picture::data_url(at(&arr, 6));
                    if let Some(bytes) = base64_decode(&data) {
                        let commands = svg_picture::parse_image_transform(at(&arr, 9));
                        if mime_type == "image/svg+xml" {
                            for mut item in svg_picture::sheet_items(&bytes, size, self.base.rel_pos(start)) {
                                self.apply_image_transform(&mut item, &commands);
                                created.push(Created::Item(item));
                            }
                        } else if let Some(mut item) = svg_picture::sheet_bitmap(&bytes, size, self.base.rel_pos(start), self.base.scale_pos(size)) {
                            self.apply_image_transform(&mut item, &commands);
                            created.push(Created::Item(item));
                        }
                    }
                }
                "R" => {
                    let start = V2D::new(convert(at(&arr, 1))?, convert(at(&arr, 2))?);
                    let size = V2D::new(convert(at(&arr, 5))?, convert(at(&arr, 6))?);
                    let stroke_color = at(&arr, 7);
                    let stroke = self.stroke(at(&arr, 8), at(&arr, 9))?;
                    let fill_color = at(&arr, 10).to_lowercase();
                    let mut rect = Shape::new(ShapeKind::Rectangle, Kiid::random());
                    rect.start = self.base.rel_pos_i(start);
                    rect.end = self.base.rel_pos_i(V2D::new(start.x + size.x, start.y + size.y));
                    rect.stroke = stroke;
                    rect.fill = fill_of(&fill_color, stroke_color);
                    created.push(Created::Item(SchItem::Shape(rect)));
                }
                _ => {}
            }
        }

        let max_error = DrawingSettings::default().max_error;
        let mut sheet_bbox = Box2I::default();
        for item in &created {
            if let Created::Symbol(symbol, lib) = item {
                sheet_bbox.merge(&symbol_body_bbox(symbol, Some(lib), false, max_error));
            }
        }

        let align_grid = mils_to_iu(50);
        let snap = |value: i32| ki_round(f64::from(-value) / f64::from(align_grid)) * align_grid;
        let offset = V2::new(snap(sheet_bbox.left()), snap(sheet_bbox.top()));
        set_page_size(screen, sheet_bbox.width(), sheet_bbox.height());

        for item in created {
            match item {
                Created::Symbol(mut symbol, lib) => {
                    move_symbol(&mut symbol, offset);
                    append_symbol(screen, symbol, lib);
                }
                Created::Item(mut item) => {
                    move_item(&mut item, offset);
                    screen.items.push(item);
                }
            }
        }
        Ok(())
    }

    fn apply_image_transform(&self, item: &mut SchItem, commands: &[(String, Vec<f64>)]) {
        let to_v2 = |value: V2D| V2::new(value.x as i32, value.y as i32);
        for (name, arguments) in commands {
            match (name.as_str(), arguments.as_slice()) {
                ("rotate", &[angle, x, y]) => {
                    let around = to_v2(self.base.rel_pos(V2D::new(x, y)));
                    let mut left = 360.0 - angle;
                    while left > 0.0 {
                        svg_picture::rotate_clockwise(item, around);
                        left -= 90.0;
                    }
                }
                ("translate", &[x, y]) => svg_picture::move_by(item, to_v2(self.base.scale_pos(V2D::new(x, y)))),
                ("scale", &[x, y]) => {
                    if x < 0.0 {
                        svg_picture::mirror_horizontally(item, 0);
                    }
                    if y < 0.0 {
                        svg_picture::mirror_vertically(item, 0);
                    }
                }
                _ => {}
            }
        }
    }

    fn parse_flag(&mut self, part: &str, arr: &[String], sheet_path: &KiidPath, created: &mut Vec<Created>) -> Result<(), IoError> {
        let segments = wx_split(&part.replace("^^", "\n"), '\n');
        let value_parts = wx_split(at(&segments, 2), '~');

        let flag_typename = at(arr, 1);
        let pos = V2D::new(convert(at(arr, 2))?, convert(at(arr, 3))?);
        let angle = convert(at(arr, 4))?;

        let netname_value = at(&value_parts, 0).to_string();
        let value_pos = V2D::new(convert(at(&value_parts, 2))?, convert(at(&value_parts, 3))?);
        let text_angle = convert(at(&value_parts, 4))?;
        let halign = at(&value_parts, 5);
        let value_fontname = at(&value_parts, 7);
        let value_fontsize = at(&value_parts, 8);

        if flag_typename == "part_netLabel_netPort" {
            let mut label = Label::new(LabelKind::Global);
            label.text.text = netname_value.clone();
            label.text.pos = self.base.rel_pos_i(pos);
            label.fields[0].text.pos = label.text.pos;
            let mut spin = SpinStyle::Left;
            let mut i = angle;
            while i > 0.0 {
                spin = rotate_ccw(spin);
                i -= 90.0;
            }
            if segments.len() > 3 {
                let shape_parts = wx_split(&segments[3], '~');
                if at(&shape_parts, 0) == "PL" {
                    let pt_arr = wx_split(at(&shape_parts, 1), ' ');
                    let mut chain = ShapeLineChain::new();
                    for i in (1..pt_arr.len()).step_by(2) {
                        let point = V2D::new(convert(&pt_arr[i - 1])?.trunc(), convert(&pt_arr[i])?.trunc());
                        chain.append(self.base.rel_pos_i(point), false);
                    }
                    chain.move_by(V2::ZERO - self.base.rel_pos_i(pos));
                    let shape_center = chain.bbox(0).centre();
                    spin = if shape_center.x.abs() >= shape_center.y.abs() {
                        if shape_center.x >= 0 { SpinStyle::Right } else { SpinStyle::Left }
                    } else if shape_center.y >= 0 {
                        SpinStyle::Bottom
                    } else {
                        SpinStyle::Up
                    };
                }
            }
            set_spin_style(&mut label.text, spin, true);
            label.shape = LabelShape::Input;
            created.push(Created::Item(SchItem::Label(label)));
            return Ok(());
        }

        let (lib, flip) = self.make_power_symbol(flag_typename, &netname_value);
        let mut symbol = new_symbol(&lib, easyeda_to_kicad_lib_id(&netname_value), sheet_path, 0);
        if flip {
            symbol_set_orientation(&mut symbol, SYM_MIRROR_X);
        }
        if angle == 90.0 {
            symbol_set_orientation(&mut symbol, SYM_ROTATE_COUNTERCLOCKWISE);
        }
        if angle == 180.0 {
            symbol_set_orientation(&mut symbol, SYM_ROTATE_COUNTERCLOCKWISE);
            symbol_set_orientation(&mut symbol, SYM_ROTATE_COUNTERCLOCKWISE);
        }
        if angle == 270.0 {
            symbol_set_orientation(&mut symbol, SYM_ROTATE_CLOCKWISE);
        }
        set_symbol_position(&mut symbol, self.base.rel_pos_i(pos));

        let value_drawn = self.base.rel_pos_i(value_pos);
        let field = symbol.field_mut(FieldId::Value);
        field.text.pos = value_drawn;
        field.text.angle = text_angle - angle;
        field.text.v_align = if flip { VAlign::Top } else { VAlign::Bottom };
        field.text.h_align = h_align(halign);
        if flip && (angle == 90.0 || angle == 270.0) {
            field.text.v_align = field.text.v_align.flipped();
            field.text.h_align = field.text.h_align.flipped();
            if flag_typename == "part_netLabel_Bar" {
                field.text.v_align = VAlign::Center;
            }
        }
        if angle == 0.0 && flag_typename == "part_netLabel_Bar" {
            field.text.v_align = VAlign::Bottom;
        }
        field.text.font = font_name(value_fontname);
        let pt_size = if value_fontsize.ends_with("pt") { convert(value_fontsize.split('p').next().unwrap_or(""))? } else { 7.0 };
        let mut size = self.base.scale_size(pt_size);
        size *= if netname_value.contains('\n') { 0.8 } else { 0.95 };
        field.text.set_text_size(V2::new(size as i32, size as i32), true);
        created.push(Created::Symbol(symbol, lib));
        Ok(())
    }
}

enum Created {
    Symbol(Symbol, LibSymbol),
    Item(SchItem),
}

fn mandatory(symbol: &mut LibSymbol, id: FieldId) -> &mut Field {
    symbol.field_mut(id).expect("a library symbol has its mandatory fields")
}

pub fn lib_params(arr: &[String], names_counter: &mut BTreeMap<String, i32>) -> (String, BTreeMap<String, String>) {
    let mut symbol_name = format!("Unknown_{}_{}", arr[1], arr[2]);
    let param_parts = wx_split(&arr[3], '`');
    let mut params = BTreeMap::new();
    for i in (1..param_parts.len()).step_by(2) {
        let key = &param_parts[i - 1];
        let value = &param_parts[i];
        if key == "spiceSymbolName" && !value.is_empty() {
            symbol_name = value.clone();
        }
        params.insert(key.clone(), value.clone());
    }
    let serial = names_counter.entry(symbol_name.clone()).or_insert(0);
    if *serial > 0 {
        symbol_name = format!("{symbol_name}_{serial}");
    }
    *serial += 1;
    params.insert("spiceSymbolName".to_string(), symbol_name.clone());
    (symbol_name, params)
}

fn set_symbol_position(symbol: &mut Symbol, position: V2) {
    let offset = position - symbol.position;
    move_symbol(symbol, offset);
}

fn move_symbol(symbol: &mut Symbol, offset: V2) {
    symbol.position = symbol.position + offset;
    for field in &mut symbol.fields {
        field.text.pos = field.text.pos + offset;
    }
}

fn move_item(item: &mut SchItem, offset: V2) {
    match item {
        SchItem::Line(line) => {
            line.start = line.start + offset;
            line.end = line.end + offset;
        }
        SchItem::Label(label) => {
            label.text.pos = label.text.pos + offset;
            for field in &mut label.fields {
                field.text.pos = field.text.pos + offset;
            }
        }
        SchItem::NoConnect(no_connect) => no_connect.position = no_connect.position + offset,
        SchItem::Junction(junction) => junction.position = junction.position + offset,
        SchItem::Text(text) => text.text.pos = text.text.pos + offset,
        SchItem::Shape(shape) => shape_move(shape, offset),
        _ => unreachable!("ParseSchematic makes no other item"),
    }
}
