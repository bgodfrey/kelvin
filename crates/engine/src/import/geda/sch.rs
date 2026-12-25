// Port of KiCad 10.0.8 eeschema/sch_io/geda/sch_io_geda.cpp: the file parsers and the entry points.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::geom::V2;
use crate::geom::shape::FlipDirection;
use crate::import::easyeda::IoError;
use crate::kiid::Kiid;
use crate::sch::common::{Fill, FillType, HAlign, KiidPath, LineStyle, Stroke, VAlign};
use crate::sch::format::ki_round;
use crate::sch::items::{Bitmap, Line, LineLayer};
use crate::sch::label::{Label, LabelKind};
use crate::sch::lib_symbol::LibSymbol;
use crate::sch::screen::{SchItem, Screen};
use crate::sch::shape::{Shape, ShapeKind};
use crate::sch::symbol::Transform;
use crate::sch::text::Text;

use super::sch_symbols::{path_tokens, take_numbers};
use super::wx::{make_absolute, next_lines, skip_block, to_long, trim_both, trim_left, trim_right, TextFile, Tokenizer};

pub const GEDA_DEFAULT_TEXT_SIZE_MILS: i32 = 50;
pub const DEFAULT_SYMBOL_SIZE_MILS: i32 = 200;
pub const MILS_TO_IU: i32 = 254;

pub fn convert_overbars(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut result = String::new();
    let mut i = 0;
    while i < chars.len() {
        if i + 1 < chars.len() && chars[i] == '\\' && chars[i + 1] == '_' {
            let bar_end = (i + 2..chars.len().saturating_sub(1)).find(|&j| chars[j] == '\\' && chars[j + 1] == '_');
            match bar_end {
                Some(end) => {
                    result.push_str("~{");
                    result.extend(&chars[i + 2..end]);
                    result.push('}');
                    i = end + 2;
                }
                None => {
                    result.push(chars[i]);
                    i += 1;
                }
            }
        } else if i + 1 < chars.len() && chars[i] == '\\' && chars[i + 1] == '\\' {
            result.push('\\');
            i += 2;
        } else {
            result.push(chars[i]);
            i += 1;
        }
    }
    result
}

#[derive(Debug, Clone, Default)]
pub struct Attr {
    pub name: String,
    pub value: String,
    pub x: i32,
    pub y: i32,
    pub size: i32,
    pub angle: i32,
    pub align: i32,
    pub visible: bool,
    pub show_nv: i32,
}

pub fn find_attr(attrs: &[Attr], name: &str) -> String {
    attrs.iter().find(|attr| attr.name == name).map(|attr| attr.value.clone()).unwrap_or_default()
}

pub fn find_attr_struct<'a>(attrs: &'a [Attr], name: &str) -> Option<&'a Attr> {
    attrs.iter().find(|attr| attr.name == name)
}

pub fn read_longs<const N: usize>(tok: &mut Tokenizer) -> [i64; N] {
    let mut values = [0i64; N];
    for value in &mut values {
        tok.next_long(value);
    }
    values
}

pub fn parse_attributes(file: &TextFile, line_idx: &mut usize) -> Vec<Attr> {
    let mut attrs = Vec::new();
    while *line_idx < file.len() {
        let line = file.line(*line_idx);
        if trim_right(line) == "}" {
            *line_idx += 1;
            break;
        }
        if line.starts_with("T ") {
            let mut tok = Tokenizer::new(line);
            tok.skip();
            let mut fields = [0i64; 8];
            for field in &mut fields {
                tok.next_long(field);
            }
            let mut num_lines = 1i64;
            tok.next_long(&mut num_lines);
            let [x, y, _color, size, vis, show_nv, angle, align] = fields;
            *line_idx += 1;
            let content = next_lines(file, line_idx, num_lines).join("\n");
            if let Some((name, value)) = content.split_once('=') {
                let mut value = value.to_string();
                if value.chars().count() >= 2 && value.starts_with('"') && value.ends_with('"') {
                    value = value[1..value.len() - 1].to_string();
                }
                attrs.push(Attr {
                    name: name.to_string(),
                    value,
                    x: x as i32,
                    y: y as i32,
                    size: size as i32,
                    angle: angle as i32,
                    align: align as i32,
                    visible: vis == 1,
                    show_nv: show_nv as i32,
                });
            }
            continue;
        }
        *line_idx += 1;
    }
    attrs
}

pub fn maybe_parse_attributes(file: &TextFile, line_idx: &mut usize) -> Vec<Attr> {
    if *line_idx < file.len() && trim_right(file.line(*line_idx)) == "{" {
        *line_idx += 1;
        return parse_attributes(file, line_idx);
    }
    Vec::new()
}

pub fn to_line_style(dash_style: i64) -> LineStyle {
    match dash_style {
        1 => LineStyle::Dot,
        2 => LineStyle::Dash,
        3 => LineStyle::DashDot,
        4 => LineStyle::DashDotDot,
        _ => LineStyle::Default,
    }
}

pub fn to_fill(fill_type: i64) -> Fill {
    let kind = match fill_type {
        1 => FillType::Outline,
        2 => FillType::CrossHatch,
        3 => FillType::Hatch,
        _ => FillType::None,
    };
    Fill { kind, ..Fill::default() }
}

pub fn to_kicad_dist(mils: i32) -> i32 {
    (i64::from(mils) * i64::from(MILS_TO_IU)) as i32
}

pub struct Pending {
    pub basename: String,
    pub x: i32,
    pub y: i32,
    pub angle: i32,
    pub mirror: i32,
    pub attrs: Vec<Attr>,
    pub embedded: bool,
    pub embedded_sym: Option<LibSymbol>,
}

#[derive(Clone, Default)]
pub struct SymEntry {
    pub path: PathBuf,
    pub symbol: Option<LibSymbol>,
    pub symversion: String,
    pub net_attr: String,
}

pub struct NetAttrRecord {
    pub netname: String,
    pub pinnumber: String,
    pub lib: LibSymbol,
    pub position: V2,
    pub transform: Transform,
}

pub struct BusSegment {
    pub start: V2,
    pub end: V2,
    pub ripper_dir: i32,
}

pub struct DeferredSheet {
    pub sheet_ordinal: usize,
    pub source_file: PathBuf,
}

pub struct ScreenNode {
    pub screen: Screen,
    pub file: PathBuf,
    pub children: Vec<(usize, ScreenNode)>,
}

pub struct SchIoGeda {
    pub screen: Screen,
    pub file: PathBuf,
    pub project_name: String,
    pub root_path: KiidPath,
    pub max_y: i32,
    pub release_version: i64,
    pub file_format_version: i64,
    pub pending: Option<Pending>,
    pub sym_library: BTreeMap<String, SymEntry>,
    pub sym_library_initialized: bool,
    pub lib_symbols: BTreeMap<String, LibSymbol>,
    pub power_counter: i32,
    pub net_endpoints: BTreeMap<(i32, i32), i32>,
    pub net_attr_records: Vec<NetAttrRecord>,
    pub bus_segments: Vec<BusSegment>,
    pub deferred_sheets: Vec<DeferredSheet>,
    pub import_stack: BTreeSet<PathBuf>,
    pub properties: BTreeMap<String, String>,
    pub reports: Vec<String>,
    pub children: Vec<(usize, ScreenNode)>,
}

pub fn can_read_schematic_file(path: &Path) -> bool {
    if !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("sch")) {
        return false;
    }
    let Some(file) = TextFile::open(path) else { return false };
    if file.len() == 0 {
        return false;
    }
    let first_line = trim_left(file.line(0));
    if !first_line.starts_with("v ") {
        return false;
    }
    let mut tok = Tokenizer::new(first_line);
    tok.skip();
    if !tok.has_more_tokens() {
        return false;
    }
    let date = tok.next_token();
    if date.chars().count() != 8 {
        return false;
    }
    to_long(&date).is_some_and(|value| value >= 19_700_101)
}

impl SchIoGeda {
    pub fn new(screen: Screen, project_name: &str, root_path: KiidPath, properties: BTreeMap<String, String>) -> SchIoGeda {
        SchIoGeda {
            screen,
            file: PathBuf::new(),
            project_name: project_name.to_string(),
            root_path,
            max_y: 0,
            release_version: 0,
            file_format_version: 0,
            pending: None,
            sym_library: BTreeMap::new(),
            sym_library_initialized: false,
            lib_symbols: BTreeMap::new(),
            power_counter: 0,
            net_endpoints: BTreeMap::new(),
            net_attr_records: Vec::new(),
            bus_segments: Vec::new(),
            deferred_sheets: Vec::new(),
            import_stack: BTreeSet::new(),
            properties,
            reports: Vec::new(),
            children: Vec::new(),
        }
    }

    pub fn to_kicad(&self, geda_x: i32, geda_y: i32) -> V2 {
        V2::new(to_kicad_dist(geda_x), to_kicad_dist(self.max_y - geda_y))
    }

    pub fn track_endpoint(&mut self, geda_x: i32, geda_y: i32) {
        *self.net_endpoints.entry((geda_x, geda_y)).or_insert(0) += 1;
    }

    fn parse_version_line(&mut self, line: &str) -> bool {
        let mut tok = Tokenizer::new(line);
        let mut count = 0;
        let mut probe = Tokenizer::new(line);
        while probe.has_more_tokens() {
            probe.next_token();
            count += 1;
        }
        if count < 2 {
            return false;
        }
        if tok.next_token() != "v" {
            return false;
        }
        let mut release = 0i64;
        if let Some(value) = to_long(&tok.next_token()) {
            release = value;
        }
        self.release_version = release;
        if self.release_version < 19_700_101 {
            return false;
        }
        self.file_format_version = 0;
        if tok.has_more_tokens() {
            tok.next_long(&mut self.file_format_version);
        }
        true
    }

    fn append_line(&mut self, layer: LineLayer, start: V2, end: V2, stroke: Stroke) {
        self.screen.items.push(SchItem::Line(Line { layer, start, end, stroke, uuid: Kiid::random() }));
    }

    fn append_label(&mut self, position: V2, text: &str) {
        let mut label = Label::new(LabelKind::Local);
        label.text.text = text.to_string();
        label.text.pos = position;
        let size = to_kicad_dist(GEDA_DEFAULT_TEXT_SIZE_MILS / 2);
        label.text.set_text_size(V2::new(size, size), true);
        self.screen.items.push(SchItem::Label(label));
    }

    fn parse_component(&mut self, line: &str, file: &TextFile, line_idx: &mut usize) {
        self.flush_pending_component();
        let mut tok = Tokenizer::new(line);
        tok.skip();
        let [x, y, _selectable, angle, mirror] = read_longs::<5>(&mut tok);
        let mut basename = if tok.has_more_tokens() { tok.next_token() } else { String::new() };
        if let Some(rest) = basename.strip_prefix("EMBEDDED") {
            basename = rest.to_string();
        }
        let attrs = maybe_parse_attributes(file, line_idx);
        self.pending = Some(Pending {
            basename,
            x: x as i32,
            y: y as i32,
            angle: angle as i32,
            mirror: mirror as i32,
            attrs,
            embedded: false,
            embedded_sym: None,
        });
    }

    fn parse_net(&mut self, line: &str, file: &TextFile, line_idx: &mut usize) {
        let mut tok = Tokenizer::new(line);
        tok.skip();
        let [x1, y1, x2, y2] = read_longs::<4>(&mut tok).map(|v| v as i32);
        let start = self.to_kicad(x1, y1);
        let end = self.to_kicad(x2, y2);
        self.append_line(LineLayer::Wire, start, end, Stroke::new(0, LineStyle::Default));
        self.track_endpoint(x1, y1);
        self.track_endpoint(x2, y2);
        let attrs = maybe_parse_attributes(file, line_idx);
        let netname = find_attr(&attrs, "netname");
        if !netname.is_empty() {
            self.append_label(start, &netname);
        }
    }

    fn parse_bus(&mut self, line: &str, file: &TextFile, line_idx: &mut usize) {
        let mut tok = Tokenizer::new(line);
        tok.skip();
        let [x1, y1, x2, y2, _color] = read_longs::<5>(&mut tok).map(|v| v as i32);
        let mut ripper_dir = 0i64;
        if self.release_version > 20_020_825 {
            tok.next_long(&mut ripper_dir);
        }
        let start = self.to_kicad(x1, y1);
        let end = self.to_kicad(x2, y2);
        self.append_line(LineLayer::Bus, start, end, Stroke::new(0, LineStyle::Default));
        self.bus_segments.push(BusSegment { start, end, ripper_dir: ripper_dir as i32 });
        maybe_parse_attributes(file, line_idx);
    }

    fn parse_pin(&mut self, line: &str, file: &TextFile, line_idx: &mut usize) {
        let mut tok = Tokenizer::new(line);
        tok.skip();
        let [x1, y1, x2, y2, _color] = read_longs::<5>(&mut tok).map(|v| v as i32);
        let (mut _pin_type, mut which_end) = (0i64, 0i64);
        if self.release_version > 20_020_825 {
            tok.next_long(&mut _pin_type);
            tok.next_long(&mut which_end);
        }
        let start = self.to_kicad(x1, y1);
        let end = self.to_kicad(x2, y2);
        self.append_line(LineLayer::Wire, start, end, Stroke::new(0, LineStyle::Default));
        let (connection_point, connection_x, connection_y) = if which_end == 0 { (start, x1, y1) } else { (end, x2, y2) };
        self.track_endpoint(connection_x, connection_y);
        let attrs = maybe_parse_attributes(file, line_idx);
        let pin_label = find_attr(&attrs, "pinlabel");
        if !pin_label.is_empty() {
            self.append_label(connection_point, &pin_label);
        }
    }

    fn parse_embedded_component(&mut self, file: &TextFile, line_idx: &mut usize) {
        let Some(basename) = self.pending.as_ref().map(|pending| pending.basename.clone()) else { return };
        let mut symbol = LibSymbol::new(&basename);
        while *line_idx < file.len() {
            let line = file.line(*line_idx).to_string();
            if trim_right(&line) == "]" {
                *line_idx += 1;
                break;
            }
            if line.is_empty() {
                *line_idx += 1;
                continue;
            }
            let kind = line.chars().next().expect("a line that is not empty has a first character");
            *line_idx += 1;
            match kind {
                'P' => super::sch_symbols::parse_symbol_pin(&mut symbol, &line, file, line_idx),
                'L' | 'B' | 'V' | 'A' | 'H' => super::sch_symbols::add_symbol_graphic(&mut symbol, &line, file, line_idx, kind),
                'T' => {
                    let mut tok = Tokenizer::new(&line);
                    tok.skip();
                    let mut num_lines = 1i64;
                    for i in 0..8 {
                        if !tok.has_more_tokens() {
                            break;
                        }
                        if i == 7 {
                            tok.next_long(&mut num_lines);
                        } else {
                            tok.next_token();
                        }
                    }
                    let mut i = 0;
                    while i < num_lines && *line_idx < file.len() {
                        *line_idx += 1;
                        i += 1;
                    }
                    maybe_parse_attributes(file, line_idx);
                }
                '{' => {
                    while *line_idx < file.len() {
                        if trim_right(file.line(*line_idx)) == "}" {
                            *line_idx += 1;
                            break;
                        }
                        *line_idx += 1;
                    }
                }
                _ => {}
            }
        }
        if let Some(pending) = self.pending.as_mut() {
            pending.embedded = true;
            pending.embedded_sym = Some(symbol);
        }
    }

    fn parse_text(&mut self, line: &str, file: &TextFile, line_idx: &mut usize) {
        let mut tok = Tokenizer::new(line);
        tok.skip();
        let [x, y, _color, size, vis, show_nv, angle] = read_longs::<7>(&mut tok);
        let (mut align, mut num_lines) = (0i64, 1i64);
        if self.file_format_version >= 1 {
            tok.next_long(&mut align);
            tok.next_long(&mut num_lines);
        } else if self.release_version >= 20_000_220 {
            tok.next_long(&mut align);
            num_lines = 1;
        }
        let content = next_lines(file, line_idx, num_lines).join("\n");
        let mut content = convert_overbars(&content);
        if vis == 0 {
            maybe_parse_attributes(file, line_idx);
            return;
        }
        if let Some((name, value)) = content.clone().split_once('=') {
            content = match show_nv {
                1 => value.to_string(),
                2 => name.to_string(),
                _ => format!("{name}={value}"),
            };
        }
        let position = self.to_kicad(x as i32, y as i32);
        let mut text = Text::new(Kiid::random());
        text.text.text = content;
        text.text.pos = position;
        let mut text_size = to_kicad_dist((size * 10) as i32);
        if text_size < to_kicad_dist(10) {
            text_size = to_kicad_dist(10);
        }
        text.text.set_text_size(V2::new(text_size, text_size), true);
        let normalized = ((angle as i32 % 360) + 360) % 360;
        let mut snapped = ((normalized + 45) / 90) * 90;
        if snapped == 360 {
            snapped = 0;
        }
        text.text.angle = f64::from(snapped);
        text.text.h_align = match align / 3 {
            1 => HAlign::Center,
            2 => HAlign::Right,
            _ => HAlign::Left,
        };
        text.text.v_align = match align % 3 {
            1 => VAlign::Center,
            2 => VAlign::Top,
            _ => VAlign::Bottom,
        };
        self.screen.items.push(SchItem::Text(text));
        maybe_parse_attributes(file, line_idx);
    }

    fn parse_line(&mut self, line: &str, file: &TextFile, line_idx: &mut usize) {
        let mut tok = Tokenizer::new(line);
        tok.skip();
        let [x1, y1, x2, y2, _color] = read_longs::<5>(&mut tok).map(|v| v as i32);
        let (mut width, mut dash_style) = (0i64, 0i64);
        if self.release_version > 20_000_704 {
            let [w, _cap, dash, _length, _space] = read_longs::<5>(&mut tok);
            width = w;
            dash_style = dash;
        }
        let start = self.to_kicad(x1, y1);
        let end = self.to_kicad(x2, y2);
        self.append_line(LineLayer::Notes, start, end, Stroke::new(to_kicad_dist(width as i32), to_line_style(dash_style)));
        maybe_parse_attributes(file, line_idx);
    }

    fn read_style_and_fill(&self, tok: &mut Tokenizer) -> (i64, i64, i64) {
        let (mut width, mut dash_style, mut fill_type) = (0i64, 0i64, 0i64);
        if self.release_version > 20_000_704 {
            let [w, _cap, dash, _length, _space, fill, _fill_width, _a1, _p1, _a2, _p2] = read_longs::<11>(tok);
            width = w;
            dash_style = dash;
            fill_type = fill;
        }
        (width, dash_style, fill_type)
    }

    fn parse_box(&mut self, line: &str, file: &TextFile, line_idx: &mut usize) {
        let mut tok = Tokenizer::new(line);
        tok.skip();
        let [x, y, w, h, _color] = read_longs::<5>(&mut tok).map(|v| v as i32);
        let (width, dash_style, fill_type) = self.read_style_and_fill(&mut tok);
        let mut rect = Shape::new(ShapeKind::Rectangle, Kiid::random());
        rect.start = self.to_kicad(x, y + h);
        rect.end = self.to_kicad(x + w, y);
        rect.stroke = Stroke::new(to_kicad_dist(width as i32), to_line_style(dash_style));
        rect.fill = to_fill(fill_type);
        self.screen.items.push(SchItem::Shape(rect));
        maybe_parse_attributes(file, line_idx);
    }

    fn parse_circle(&mut self, line: &str, file: &TextFile, line_idx: &mut usize) {
        let mut tok = Tokenizer::new(line);
        tok.skip();
        let [cx, cy, radius, _color] = read_longs::<4>(&mut tok).map(|v| v as i32);
        let (width, dash_style, fill_type) = self.read_style_and_fill(&mut tok);
        let center = self.to_kicad(cx, cy);
        let mut circle = Shape::new(ShapeKind::Circle, Kiid::random());
        circle.start = center;
        circle.end = V2::new(center.x + to_kicad_dist(radius), center.y);
        circle.stroke = Stroke::new(to_kicad_dist(width as i32), to_line_style(dash_style));
        circle.fill = to_fill(fill_type);
        self.screen.items.push(SchItem::Shape(circle));
        maybe_parse_attributes(file, line_idx);
    }

    fn parse_arc(&mut self, line: &str, file: &TextFile, line_idx: &mut usize) {
        let mut tok = Tokenizer::new(line);
        tok.skip();
        let [cx, cy, radius, start_angle, sweep_angle, _color] = read_longs::<6>(&mut tok);
        let (mut width, mut dash_style) = (0i64, 0i64);
        if self.release_version > 20_000_704 {
            let [w, _cap, dash, _length, _space] = read_longs::<5>(&mut tok);
            width = w;
            dash_style = dash;
        }
        let center = self.to_kicad(cx as i32, cy as i32);
        let r = to_kicad_dist(radius as i32);
        let start_rad = (start_angle as f64).to_radians();
        let end_rad = ((start_angle + sweep_angle) as f64).to_radians();
        let arc_start = V2::new(center.x + ki_round(f64::from(r) * start_rad.cos()), center.y - ki_round(f64::from(r) * start_rad.sin()));
        let arc_end = V2::new(center.x + ki_round(f64::from(r) * end_rad.cos()), center.y - ki_round(f64::from(r) * end_rad.sin()));
        let mut arc = Shape::new(ShapeKind::Arc, Kiid::random());
        arc.arc_center = center;
        arc.start = arc_end;
        arc.end = arc_start;
        arc.stroke = Stroke::new(to_kicad_dist(width as i32), to_line_style(dash_style));
        self.screen.items.push(SchItem::Shape(arc));
        maybe_parse_attributes(file, line_idx);
    }

    fn parse_path(&mut self, line: &str, file: &TextFile, line_idx: &mut usize) {
        let mut tok = Tokenizer::new(line);
        tok.skip();
        let [_color, width, _cap, dash_style, _length, _space, _fill, _fill_width, _a1, _p1, _a2, _p2, num_lines] = read_longs::<13>(&mut tok);
        let path_data = path_tokens(file, line_idx, num_lines);
        let stroke = Stroke::new(to_kicad_dist(width as i32), to_line_style(dash_style));
        let mut start_point = V2::ZERO;
        let mut current = V2::ZERO;
        let relative = |current: V2, dx: i64, dy: i64| current + V2::new(to_kicad_dist(dx as i32), -to_kicad_dist(dy as i32));
        let mut path_tok = Tokenizer::with_delimiters(&path_data, " ,\t");
        while path_tok.has_more_tokens() {
            let token = path_tok.next_token();
            match token.as_str() {
                "M" | "m" => {
                    if let Some([px, py]) = take_numbers::<2>(&mut path_tok) {
                        current = if token == "M" { self.to_kicad(px as i32, py as i32) } else { relative(current, px, py) };
                        start_point = current;
                    }
                }
                "L" | "l" => {
                    if let Some([px, py]) = take_numbers::<2>(&mut path_tok) {
                        let point = if token == "L" { self.to_kicad(px as i32, py as i32) } else { relative(current, px, py) };
                        self.append_line(LineLayer::Notes, current, point, stroke);
                        current = point;
                    }
                }
                "C" | "c" => {
                    if let Some([cx1, cy1, cx2, cy2, px, py]) = take_numbers::<6>(&mut path_tok) {
                        let (cp1, cp2, end_point) = if token == "C" {
                            (
                                self.to_kicad(cx1 as i32, cy1 as i32),
                                self.to_kicad(cx2 as i32, cy2 as i32),
                                self.to_kicad(px as i32, py as i32),
                            )
                        } else {
                            (relative(current, cx1, cy1), relative(current, cx2, cy2), relative(current, px, py))
                        };
                        let mut bezier = Shape::new(ShapeKind::Bezier, Kiid::random());
                        bezier.start = current;
                        bezier.bezier_c1 = cp1;
                        bezier.bezier_c2 = cp2;
                        bezier.end = end_point;
                        bezier.stroke = stroke;
                        self.screen.items.push(SchItem::Shape(bezier));
                        current = end_point;
                    }
                }
                "Z" | "z" => {
                    if current != start_point {
                        self.append_line(LineLayer::Notes, current, start_point, stroke);
                        current = start_point;
                    }
                }
                _ => {}
            }
        }
        maybe_parse_attributes(file, line_idx);
    }

    fn parse_picture(&mut self, line: &str, file: &TextFile, line_idx: &mut usize) {
        let mut tok = Tokenizer::new(line);
        tok.skip();
        let [x, y, w, h, angle, mirror, embedded] = read_longs::<7>(&mut tok);
        let mut filename = String::new();
        if *line_idx < file.len() {
            filename = trim_both(file.line(*line_idx)).to_string();
            *line_idx += 1;
        }
        let mut base64_data = String::new();
        if embedded != 0 {
            while *line_idx < file.len() {
                let data_line = file.line(*line_idx);
                *line_idx += 1;
                if trim_right(data_line) == "." {
                    break;
                }
                base64_data.push_str(trim_right(data_line));
            }
        }
        let mut data: Option<Vec<u8>> = None;
        if embedded != 0 && !base64_data.is_empty() {
            data = crate::sch::items::base64_decode(&base64_data).filter(|bytes| !bytes.is_empty());
        } else if !filename.is_empty() {
            let base = self.file.parent().map(Path::to_path_buf).unwrap_or_default();
            let image_file = make_absolute(Path::new(&filename), &base);
            if image_file.is_file() {
                data = std::fs::read(&image_file).ok();
            }
        }
        let Some(data) = data.and_then(crate::sch::bitmap_base::read_image) else { return };
        let Some(pixels) = crate::sch::bounding_box::png_size(&data) else { return };
        let (x, y, w, h) = (x as i32, y as i32, w as i32, h as i32);
        let center = self.to_kicad(x + w / 2, y + h / 2);
        let target_width = to_kicad_dist(w);
        let ppi = crate::sch::items::png_ppi(&data);
        let image_width = f64::from(pixels.x) * (254_000.0 / f64::from(ppi));
        let mut bitmap = Bitmap { position: center, scale: 1.0, uuid: Kiid::random(), data, ppi, transform_origin_offset: V2::ZERO };
        if image_width > 0.0 {
            bitmap.set_image_scale(f64::from(target_width) / image_width);
        }
        if mirror != 0 {
            bitmap.mirror(center.x, FlipDirection::LeftRight);
        }
        let mut turned = angle;
        while turned > 0 {
            bitmap.rotate(center, false);
            turned -= 90;
        }
        self.max_y = self.max_y.max(y + h);
        self.screen.items.push(SchItem::Bitmap(bitmap));
    }

    pub fn load_schematic_file(&mut self, file_name: &Path) -> Result<(), IoError> {
        self.file = file_name.to_path_buf();
        self.lib_symbols.clear();
        self.net_endpoints.clear();
        self.net_attr_records.clear();
        self.bus_segments.clear();
        self.deferred_sheets.clear();
        self.pending = None;
        if !self.sym_library_initialized {
            self.sym_library.clear();
        }
        self.max_y = 0;
        self.release_version = 0;
        self.file_format_version = 0;
        self.power_counter = 0;

        let Some(file) = TextFile::open(file_name) else {
            return Err(IoError(format!("Cannot open file '{}'.", file_name.display())));
        };
        if file.len() == 0 {
            return Err(IoError(format!("File '{}' is empty.", file_name.display())));
        }
        self.scan_max_y(&file);
        self.max_y += 1000;

        let mut line_idx = 0;
        let first_line = file.line(line_idx).to_string();
        line_idx += 1;
        if !self.parse_version_line(&first_line) {
            return Err(IoError(format!("File '{}' is not a valid gEDA schematic.", file_name.display())));
        }
        while line_idx < file.len() {
            let line = file.line(line_idx).to_string();
            line_idx += 1;
            let Some(kind) = line.chars().next() else { continue };
            match kind {
                'C' => self.parse_component(&line, &file, &mut line_idx),
                'N' => self.parse_net(&line, &file, &mut line_idx),
                'U' => self.parse_bus(&line, &file, &mut line_idx),
                'T' => self.parse_text(&line, &file, &mut line_idx),
                'L' => self.parse_line(&line, &file, &mut line_idx),
                'B' => self.parse_box(&line, &file, &mut line_idx),
                'V' => self.parse_circle(&line, &file, &mut line_idx),
                'A' => self.parse_arc(&line, &file, &mut line_idx),
                'H' => self.parse_path(&line, &file, &mut line_idx),
                'G' => self.parse_picture(&line, &file, &mut line_idx),
                'P' => self.parse_pin(&line, &file, &mut line_idx),
                '[' => self.parse_embedded_component(&file, &mut line_idx),
                '{' => {
                    skip_block(&file, &mut line_idx);
                }
                _ => {}
            }
        }
        self.post_process();
        self.fit_page_to_content();
        self.load_additional_schematics();
        Ok(())
    }

    fn scan_max_y(&mut self, file: &TextFile) {
        let mut i = 0;
        while i < file.len() {
            let line = file.line(i);
            let kind = line.chars().next().unwrap_or('\0');
            if kind == '[' {
                i += 1;
                while i < file.len() {
                    if trim_right(file.line(i)) == "]" {
                        break;
                    }
                    i += 1;
                }
                i += 1;
                continue;
            }
            if matches!(kind, 'C' | 'N' | 'U' | 'T' | 'L' | 'B' | 'V' | 'A' | 'P' | 'G') {
                let mut tok = Tokenizer::new(line);
                tok.skip();
                let mut val = 0i64;
                tok.skip();
                if tok.has_more_tokens() {
                    tok.next_long(&mut val);
                    self.max_y = self.max_y.max(val as i32);
                }
                if matches!(kind, 'N' | 'U' | 'L' | 'P') {
                    tok.skip();
                    if tok.has_more_tokens() {
                        tok.next_long(&mut val);
                        self.max_y = self.max_y.max(val as i32);
                    }
                }
                if kind == 'B' {
                    let (mut bw, mut bh) = (0i64, 0i64);
                    tok.next_long(&mut bw);
                    tok.next_long(&mut bh);
                    let top = val + bh;
                    if top > i64::from(self.max_y) {
                        self.max_y = top as i32;
                    }
                }
                if matches!(kind, 'V' | 'A') {
                    let mut radius = 0i64;
                    tok.next_long(&mut radius);
                    let extent = val + radius;
                    if extent > i64::from(self.max_y) {
                        self.max_y = extent as i32;
                    }
                }
                if kind == 'T' {
                    let mut num_text_lines = 1i64;
                    for _ in 0..6 {
                        tok.skip();
                    }
                    tok.next_long(&mut num_text_lines);
                    i += num_text_lines as usize;
                }
            } else if kind == 'H' {
                let mut tok = Tokenizer::new(line);
                tok.skip();
                let mut num_lines = 0i64;
                for _ in 0..12 {
                    tok.skip();
                }
                tok.next_long(&mut num_lines);
                let mut j = 0;
                while j < num_lines && i + 1 < file.len() {
                    i += 1;
                    let path_line = file.line(i);
                    let mut path_tok = Tokenizer::with_delimiters(path_line, " ,\t");
                    let mut next_is_y = false;
                    while path_tok.has_more_tokens() {
                        let token = path_tok.next_token();
                        if token.chars().count() == 1 && token.chars().all(|c| c.is_alphabetic()) {
                            next_is_y = false;
                            continue;
                        }
                        if let Some(value) = to_long(&token) {
                            if next_is_y && value > i64::from(self.max_y) {
                                self.max_y = value as i32;
                            }
                            next_is_y = !next_is_y;
                        }
                    }
                    j += 1;
                }
            }
            i += 1;
        }
    }

    pub fn lib_name(&self) -> String {
        let name = if self.project_name.is_empty() {
            self.file.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()
        } else {
            self.project_name.clone()
        };
        let name = if name.is_empty() { "noname".to_string() } else { name };
        crate::import::common::string_utils::fix_illegal_library_name_chars(&format!("{name}-geda-import"))
    }
}
