// Port of KiCad 10.0.8 eeschema/sch_io/easyedapro/sch_easyedapro_parser.cpp: ParseSchematic.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::io_error::IoError;
use crate::geom::box2::Box2I;
use crate::geom::shape::FlipDirection;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::util::ki_round;
use crate::geom::vector2d::V2D;
use crate::geom::V2;
use crate::import_gfx::gfx_import_utils::{convert_image_to_lib_shapes, Pixels};
use crate::import::common::sch_screen::{append_symbol, new_symbol, set_page_size};
use crate::import::common::wx_log::WxLog;
use crate::import::easyeda::common::unescape_html;
use crate::import::easyeda::sch_parser::scale_size;
use crate::import::easyeda::svg_picture;
use crate::kiid::Kiid;
use crate::sch::annotate::set_ref;
use crate::sch::bitmap_base::read_image;
use crate::sch::bounding_box::{
    bitmap_bbox, label_bbox, line_bbox, no_connect_bbox, png_size, shape_bbox, symbol_body_bbox, text_bbox, DrawingSettings,
};
use crate::sch::common::{HAlign, KiidPath, LineStyle, Stroke, VAlign};
use crate::sch::connectivity::items::transform_coordinate;
use crate::sch::field::{Field, FieldId};
use crate::sch::format::mils_to_iu;
use crate::sch::items::{base64_decode, Bitmap, Line, LineLayer, NoConnect};
use crate::sch::label::{set_spin_style, Label, LabelKind, LabelShape, SpinStyle};
use crate::sch::lib_symbol::{LibItem, LibSymbol, PinType};
use crate::sch::screen::{SchItem, Screen};
use crate::sch::shape::{Shape, ShapeKind};
use crate::sch::symbol::Symbol;
use crate::sch::text::Text;
use crate::sch::transform::{label_rotate90, shape_move, symbol_mirror, symbol_rotate};

use crate::import::altium::sch_records::sch_lib_id;
use super::import_utils::{any_map_to_string_map, to_kicad_lib_id};
use super::json::{at, double, int, key, string_at, type_must_be};
use super::sch_parser::{
    field_of, find_field, replace_celsius, resolve_field_variables, scale_pos, to_v2, SchParser, Styles, SymInfo, ATTRIBUTES_WHITELIST,
};
use super::sch_records::{SchAttr, SchComponent, SchWire, SYMBOL_TYPE_NETPORT, SYMBOL_TYPE_POWER_PORT};

enum Created {
    Symbol(Symbol, LibSymbol),
    Item(SchItem),
}

fn set_symbol_position(symbol: &mut Symbol, position: V2) {
    let offset = position - symbol.position;
    symbol.move_by(offset);
}

fn missing_map_key() -> IoError {
    IoError::new("invalid map<K, T> key")
}

impl SchParser {
    #[allow(clippy::too_many_arguments)]
    pub fn parse_schematic(
        &mut self,
        screen: &mut Screen,
        sheet_path: &KiidPath,
        project: &Value,
        symbols: &BTreeMap<String, SymInfo>,
        blobs: &BTreeMap<String, super::parser::Blob>,
        lines: &[Value],
        lib_name: &str,
        log: &mut WxLog,
    ) -> Result<(), IoError> {
        let mut created: Vec<Created> = Vec::new();
        let mut parented: BTreeMap<String, Vec<Value>> = BTreeMap::new();
        let mut line_styles = Styles::new();
        let mut font_styles = Styles::new();

        for line in lines {
            match string_at(line, 0)?.as_str() {
                "LINESTYLE" => {
                    line_styles.insert(string_at(line, 1)?, line.clone());
                }
                "FONTSTYLE" => {
                    font_styles.insert(string_at(line, 1)?, line.clone());
                }
                _ => {}
            }
        }

        for line in lines {
            let kind = string_at(line, 0)?;
            match kind.as_str() {
                "RECT" => {
                    let start = V2D::new(double(at(line, 2)?)?, double(at(line, 3)?)?);
                    let end = V2D::new(double(at(line, 4)?)?, double(at(line, 5)?)?);
                    let style = string_at(line, 9)?;
                    let mut rect = Shape::new(ShapeKind::Rectangle, Kiid::random());
                    rect.start = to_v2(scale_pos(start.x, start.y));
                    rect.end = to_v2(scale_pos(end.x, end.y));
                    SchParser::apply_line_style(&line_styles, &mut rect.stroke, &style)?;
                    created.push(Created::Item(SchItem::Shape(rect)));
                }
                "CIRCLE" => {
                    let center = V2D::new(double(at(line, 2)?)?, double(at(line, 3)?)?);
                    let radius = double(at(line, 4)?)?;
                    let style = string_at(line, 5)?;
                    let mut circle = Shape::new(ShapeKind::Circle, Kiid::random());
                    circle.start = to_v2(scale_pos(center.x, center.y));
                    circle.end = circle.start + V2::new(scale_size(radius) as i32, 0);
                    SchParser::apply_line_style(&line_styles, &mut circle.stroke, &style)?;
                    created.push(Created::Item(SchItem::Shape(circle)));
                }
                "POLY" => {
                    let Value::Array(points) = at(line, 2)? else { return Err(type_must_be("array", at(line, 2)?)) };
                    let points: Vec<f64> = points.iter().map(double).collect::<Result<_, _>>()?;
                    let style = string_at(line, 4)?;
                    let mut chain = ShapeLineChain::new();
                    for i in (1..points.len()).step_by(2) {
                        chain.append(to_v2(scale_pos(points[i - 1], points[i])), false);
                    }
                    for seg_id in 0..chain.segment_count() {
                        let seg = chain.csegment(seg_id);
                        let mut stroke = Stroke::new(0, LineStyle::Default);
                        SchParser::apply_line_style(&line_styles, &mut stroke, &style)?;
                        created.push(Created::Item(SchItem::Line(Line { endings: Default::default(),
                            layer: LineLayer::Notes,
                            start: seg.a,
                            end: seg.b,
                            stroke,
                            uuid: Kiid::random(),
                        })));
                    }
                }
                "TEXT" => {
                    let position = V2D::new(double(at(line, 2)?)?, double(at(line, 3)?)?);
                    let angle = if at(line, 4)?.is_number() { double(at(line, 4)?)? } else { 0.0 };
                    let text_str = string_at(line, 5)?;
                    let font_style = string_at(line, 6)?;
                    let mut text = Text::new(Kiid::random());
                    text.text.pos = to_v2(scale_pos(position.x, position.y));
                    text.text.text = unescape_html(&text_str);
                    text.text.h_align = HAlign::Left;
                    text.text.v_align = VAlign::Top;
                    text.text.angle = angle;
                    self.apply_font_style(&font_styles, &mut text.text, &font_style)?;
                    created.push(Created::Item(SchItem::Text(text)));
                }
                "OBJ" => self.parse_object(line, blobs, &mut created)?,
                _ => {}
            }
            match kind.as_str() {
                "WIRE" | "COMPONENT" => parented.entry(string_at(line, 1)?).or_default().push(line.clone()),
                "ATTR" => parented.entry(string_at(line, 2)?).or_default().push(line.clone()),
                _ => {}
            }
        }

        for (parent_id, group) in &parented {
            let mut component = None;
            let mut wire = None;
            let mut attributes: BTreeMap<String, SchAttr> = BTreeMap::new();
            for line in group {
                match string_at(line, 0)?.as_str() {
                    "COMPONENT" => component = Some(SchComponent::from_json(line)?),
                    "WIRE" => wire = Some(SchWire::from_json(line)?),
                    "ATTR" => {
                        let attr = SchAttr::from_json(line)?;
                        attributes.entry(attr.key.clone()).or_insert(attr);
                    }
                    _ => {}
                }
            }
            if let Some(component) = component {
                self.parse_component(
                    &component,
                    parent_id,
                    &attributes,
                    &parented,
                    &font_styles,
                    project,
                    symbols,
                    sheet_path,
                    lib_name,
                    log,
                    &mut created,
                )?;
                continue;
            }
            let mut wire_lines: Vec<ShapeLineChain> = Vec::new();
            if let Some(wire) = wire {
                for points in &wire.geometry {
                    let mut chain = ShapeLineChain::new();
                    for i in (1..points.len()).step_by(2) {
                        chain.append(to_v2(scale_pos(points[i - 1], points[i])), false);
                    }
                    if chain.point_count() < 2 {
                        continue;
                    }
                    for seg_id in 0..chain.segment_count() {
                        let seg = chain.csegment(seg_id);
                        created.push(Created::Item(SchItem::Line(Line { endings: Default::default(),
                            layer: LineLayer::Wire,
                            start: seg.a,
                            end: seg.b,
                            stroke: Stroke::new(0, LineStyle::Default),
                            uuid: Kiid::random(),
                        })));
                    }
                    wire_lines.push(chain);
                }
            }
            if let Some(net_attr) = attributes.get("NET") {
                if !net_attr.val_visible || net_attr.value.is_empty() {
                    continue;
                }
                let position = net_attr.position.unwrap_or_default();
                let kpos = to_v2(scale_pos(position.x, position.y));
                let mut nearest = kpos;
                let mut min_dist_sq = i64::MAX;
                for chain in &wire_lines {
                    let point = chain.nearest_point(kpos, false);
                    let delta = point - kpos;
                    let dist_sq = i64::from(delta.x) * i64::from(delta.x) + i64::from(delta.y) * i64::from(delta.y);
                    if dist_sq < min_dist_sq {
                        min_dist_sq = dist_sq;
                        nearest = point;
                    }
                }
                let mut label = Label::new(LabelKind::Local);
                label.text.h_align = HAlign::Left;
                label.text.v_align = VAlign::Bottom;
                let mut left = net_attr.rotation;
                while left > 0.0 {
                    label_rotate90(&mut label, true, "", &DrawingSettings::default());
                    left -= 90.0;
                }
                label.text.pos = nearest;
                label.text.text = net_attr.value.clone();
                self.apply_font_style(&font_styles, &mut label.text, &net_attr.font_style)?;
                created.push(Created::Item(SchItem::Label(label)));
            }
        }

        let settings = DrawingSettings::default();
        let mut sheet_bbox = Box2I::default();
        for item in &created {
            let bbox = match item {
                Created::Symbol(symbol, lib) => symbol_body_bbox(symbol, Some(lib), true, settings.max_error),
                Created::Item(SchItem::Line(line)) => line_bbox(line, &settings),
                Created::Item(SchItem::Shape(shape)) => shape_bbox(shape, settings.max_error),
                Created::Item(SchItem::Text(text)) => text_bbox(&text.text, &text.text.text),
                Created::Item(SchItem::Label(label)) => label_bbox(label, &label.text.text, &settings, &|field: &Field| field.text.text.clone()),
                Created::Item(SchItem::NoConnect(no_connect)) => no_connect_bbox(no_connect, &settings),
                Created::Item(SchItem::Bitmap(bitmap)) => bitmap_bbox(bitmap),
                Created::Item(_) => unreachable!("ParseSchematic makes no other item"),
            };
            sheet_bbox.merge(&bbox);
        }

        let align_grid = mils_to_iu(50.0);
        let snap = |value: i32| ki_round(f64::from(-value) / f64::from(align_grid)) * align_grid;
        let offset = V2::new(snap(sheet_bbox.left()), snap(sheet_bbox.top()));
        set_page_size(screen, sheet_bbox.width(), sheet_bbox.height());

        for item in created {
            match item {
                Created::Symbol(mut symbol, lib) => {
                    symbol.move_by(offset);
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

    fn parse_object(&mut self, line: &Value, blobs: &BTreeMap<String, super::parser::Blob>, created: &mut Vec<Created>) -> Result<(), IoError> {
        let mut start = V2D::default();
        let mut size = V2D::default();
        let mut mime_type = String::new();
        let mut base64_data = String::new();
        let mut angle = 0.0;
        let mut flipped = 0;
        if at(line, 3)?.is_number() {
            start = V2D::new(double(at(line, 3)?)?, double(at(line, 4)?)?);
            size = V2D::new(double(at(line, 5)?)?, double(at(line, 6)?)?);
            angle = double(at(line, 7)?)?;
            flipped = int(at(line, 8)?)?;
            let image_url = string_at(line, 9)?;
            match image_url.split(':').next().unwrap_or("") {
                "data" => (mime_type, base64_data) = svg_picture::data_url(&image_url),
                "blob" => {
                    let object_id = image_url.rsplit(':').next().unwrap_or("");
                    if let Some(blob) = blobs.get(object_id) {
                        (mime_type, base64_data) = svg_picture::data_url(&blob.url);
                    }
                }
                _ => {}
            }
        } else if at(line, 3)?.is_string() {
            mime_type = string_at(line, 3)?.split(';').next().unwrap_or("").to_string();
            start = V2D::new(double(at(line, 4)?)?, double(at(line, 5)?)?);
            size = V2D::new(double(at(line, 6)?)?, double(at(line, 7)?)?);
            angle = double(at(line, 8)?)?;
            base64_data = string_at(line, 9)?;
        }
        let kstart = scale_pos(start.x, start.y);
        let ksize = V2D::new(scale_size(size.x), scale_size(size.y));
        if mime_type.is_empty() || base64_data.is_empty() {
            return Ok(());
        }
        let Some(data) = base64_decode(&base64_data) else { return Ok(()) };
        if mime_type == "image/svg+xml" {
            let origin = to_v2(kstart);
            for mut item in svg_picture::sheet_items(&data, size, kstart) {
                let mut left = angle;
                while left > 0.0 {
                    svg_picture::rotate_clockwise(&mut item, origin);
                    left -= 90.0;
                }
                if flipped != 0 {
                    svg_picture::mirror_horizontally(&mut item, origin.x);
                }
                created.push(Created::Item(item));
            }
            return Ok(());
        }
        let Some(data) = read_image(data) else { return Ok(()) };
        let Some(pixels) = png_size(&data) else { return Ok(()) };
        let ppi = crate::sch::items::png_ppi(&data);
        let kcenter = V2D::new(kstart.x + ksize.x / 2.0, kstart.y + ksize.y / 2.0).to_v2();
        let pixel_size = 254000.0 / f64::from(ppi);
        let scale_factor = scale_size(size.x) / (f64::from(pixels.x) * pixel_size);
        let mut bitmap = Bitmap { position: kcenter, scale: 1.0, uuid: Kiid::random(), ppi, data, transform_origin_offset: V2::ZERO, rotation: 0.0, opacity: 1.0 };
        bitmap.set_image_scale(scale_factor);
        let origin = to_v2(kstart);
        let mut left = angle;
        while left > 0.0 {
            bitmap.rotate(origin, false);
            left -= 90.0;
        }
        if flipped != 0 {
            bitmap.mirror(origin.x, FlipDirection::LeftRight);
        }
        created.push(Created::Item(SchItem::Bitmap(bitmap)));
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn parse_component(
        &mut self,
        component: &SchComponent,
        parent_id: &str,
        attributes: &BTreeMap<String, SchAttr>,
        parented: &BTreeMap<String, Vec<Value>>,
        font_styles: &Styles,
        project: &Value,
        symbols: &BTreeMap<String, SymInfo>,
        sheet_path: &KiidPath,
        lib_name: &str,
        log: &mut WxLog,
        created: &mut Vec<Created>,
    ) -> Result<(), IoError> {
        let Some(device_attr) = attributes.get("Device") else { return Ok(()) };
        let device_attributes = match key(key(key(project, "devices")?, &device_attr.value)?, "attributes")? {
            Value::Object(map) => any_map_to_string_map(map),
            other => return Err(type_must_be("object", other)),
        };
        let mut merged: BTreeMap<String, String> = device_attributes.clone();
        for (name, attr) in attributes {
            merged.insert(name.clone(), attr.value.clone());
        }
        let symbol_id = match attributes.get("Symbol").filter(|attr| !attr.value.is_empty()) {
            Some(attr) => attr.value.clone(),
            None => device_attributes.get("Symbol").cloned().ok_or_else(missing_map_key)?,
        };
        let Some(info) = symbols.get(&symbol_id) else {
            log.error(&format!("Symbol of '{}' with uuid '{symbol_id}' not found.", component.name));
            return Ok(());
        };
        let mut lib = info.lib_symbol.clone();
        let lib_id = sch_lib_id(&to_kicad_lib_id(lib_name, &lib.lib_id.item_name));
        let unit = info.part_units.get(&component.name).copied().unwrap_or(0);
        let mut symbol = new_symbol(&lib, lib_id.clone(), sheet_path, unit);
        let mut left = component.rotation;
        while left > 0.0 {
            symbol_rotate(&mut symbol, V2::ZERO, true);
            left -= 90.0;
        }
        if component.mirror {
            symbol_mirror(&mut symbol, 0, FlipDirection::LeftRight);
        }
        set_symbol_position(&mut symbol, to_v2(scale_pos(component.position.x, component.position.y)));

        if info.symbol_type == SYMBOL_TYPE_POWER_PORT {
            let orientation = symbol.transform.orientation();
            let global_net_attr = attributes.get("Global Net Name");
            let from_project = device_attributes.get("Global Net Name").cloned().unwrap_or_default();
            let global_net_name;
            if let Some(attr) = global_net_attr.filter(|attr| !attr.value.is_empty()) {
                global_net_name = attr.value.clone();
                let mut value = symbol.field_mut(FieldId::Value).clone();
                self.apply_attr_to_field(font_styles, &mut value, attr, &merged, Some(orientation))?;
                *symbol.field_mut(FieldId::Value) = value;
            } else if !from_project.is_empty() {
                global_net_name = from_project.clone();
                symbol.field_mut(FieldId::Value).set_text(&resolve_field_variables(&from_project, &merged));
            } else {
                global_net_name = String::new();
                let text = field_of(&mut lib, FieldId::Value).text.text.clone();
                symbol.field_mut(FieldId::Value).set_text(&text);
            }
            for item in &mut lib.items {
                if let LibItem::Pin(pin) = item {
                    pin.set_name(&global_net_name);
                }
            }
            symbol.update_pins(Some(&lib));
            set_ref(&mut symbol, sheet_path, "#PWR?", false);
            symbol.field_mut(FieldId::Reference).text.visible = false;
        } else if info.symbol_type == SYMBOL_TYPE_NETPORT {
            let name_attr = attributes.get("Name");
            let net_name = match name_attr.filter(|attr| !attr.value.is_empty()) {
                Some(attr) => attr.value.clone(),
                None => device_attributes.get("Name").cloned().ok_or_else(missing_map_key)?,
            };
            let mut label = Label::new(LabelKind::Global);
            label.text.pos = to_v2(scale_pos(component.position.x, component.position.y));
            label.text.text = net_name;
            label.fields[0].text.pos = label.text.pos;
            let first_pin_kind = symbol
                .pins
                .iter()
                .filter_map(|pin| match pin.lib_pin.and_then(|index| lib.items.get(index)) {
                    Some(LibItem::Pin(lib_pin)) => Some(lib_pin),
                    _ => None,
                })
                .find(|lib_pin| symbol.unit == 0 || lib_pin.unit == 0 || lib_pin.unit == symbol.unit)
                .map(|lib_pin| lib_pin.kind);
            match first_pin_kind {
                Some(PinType::Input) => label.shape = LabelShape::Input,
                Some(PinType::Output) => label.shape = LabelShape::Output,
                Some(PinType::Bidi) => label.shape = LabelShape::Bidi,
                _ => {}
            }
            let mut bbox = symbol_body_bbox(&symbol, Some(&lib), true, DrawingSettings::default().max_error);
            bbox.offset(V2::ZERO - symbol.position);
            let center = bbox.centre();
            let spin = if center.x.abs() >= center.y.abs() {
                if center.x >= 0 { SpinStyle::Right } else { SpinStyle::Left }
            } else if center.y >= 0 {
                SpinStyle::Bottom
            } else {
                SpinStyle::Up
            };
            set_spin_style(&mut label.text, spin, true);
            if let Some(name_attr) = name_attr && let Some(style) = font_styles.get(&name_attr.font_style) && at(style, 5)?.is_number() {
                let size = double(at(style, 5)?)? * 0.62;
                let scaled = scale_size(size) as i32;
                label.text.set_text_size(V2::new(scaled, scaled), true);
            }
            created.push(Created::Item(SchItem::Label(label)));
            return Ok(());
        } else {
            let orientation = symbol.transform.orientation();
            for name in ATTRIBUTES_WHITELIST {
                let Some(value) = merged.get(name) else { continue };
                if value.is_empty() {
                    continue;
                }
                let index = user_field(&mut symbol, name);
                let field = &mut symbol.fields[index];
                field.set_text(&replace_celsius(value));
                field.text.visible = false;
            }
            let mut name_attr = attributes.get("Name").cloned();
            let mut value_attr = attributes.get("Value").cloned();
            if let Some(attr) = value_attr.as_mut().filter(|attr| attr.value.is_empty()) {
                attr.value = device_attributes.get("Value").cloned().unwrap_or_default();
            }
            if let Some(attr) = name_attr.as_mut().filter(|attr| attr.value.is_empty()) {
                attr.value = device_attributes.get("Name").cloned().unwrap_or_default();
            }
            let target = if let Some(attr) = value_attr.as_ref().filter(|attr| !attr.value.is_empty() && attr.val_visible) {
                Some(attr)
            } else if let Some(attr) = name_attr.as_ref().filter(|attr| !attr.value.is_empty() && attr.val_visible) {
                Some(attr)
            } else if let Some(attr) = value_attr.as_ref().filter(|attr| !attr.value.is_empty()) {
                Some(attr)
            } else {
                name_attr.as_ref().filter(|attr| !attr.value.is_empty())
            };
            if let Some(attr) = target {
                let mut field = symbol.field_mut(FieldId::Value).clone();
                self.apply_attr_to_field(font_styles, &mut field, attr, &merged, Some(orientation))?;
                *symbol.field_mut(FieldId::Value) = field;
            }
            if let Some(attr) = attributes.get("Description") {
                let mut field = symbol.field_mut(FieldId::Description).clone();
                self.apply_attr_to_field(font_styles, &mut field, attr, &merged, Some(orientation))?;
                *symbol.field_mut(FieldId::Description) = field;
            }
            if let Some(attr) = attributes.get("Designator") {
                let mut field = symbol.field_mut(FieldId::Reference).clone();
                self.apply_attr_to_field(font_styles, &mut field, attr, &merged, Some(orientation))?;
                *symbol.field_mut(FieldId::Reference) = field;
                set_ref(&mut symbol, sheet_path, &attr.value, false);
            }
            for (name, attr) in attributes {
                if ["Name", "Value", "Global Net Name", "Designator", "Description", "Device", "Footprint", "Symbol", "Unique ID"]
                    .contains(&name.as_str())
                    || attr.value.is_empty()
                {
                    continue;
                }
                let index = user_field(&mut symbol, name);
                symbol.fields[index].text.pos = symbol.position;
                let mut field = symbol.fields[index].clone();
                self.apply_attr_to_field(font_styles, &mut field, attr, &merged, Some(orientation))?;
                symbol.fields[index] = field;
            }
        }

        for pin_info in &info.pins {
            let pin_key = format!("{parent_id}{}", pin_info.id);
            let Some(pin_lines) = parented.get(&pin_key) else { continue };
            for pin_line in pin_lines {
                if string_at(pin_line, 0)? != "ATTR" {
                    continue;
                }
                if SchAttr::from_json(pin_line)?.key != "NO_CONNECT" {
                    continue;
                }
                for pin in symbol.pins.iter().filter(|pin| pin.number == pin_info.number) {
                    let Some(LibItem::Pin(lib_pin)) = pin.lib_pin.and_then(|index| lib.items.get(index)) else { continue };
                    let position = transform_coordinate(&symbol.transform, lib_pin.position) + symbol.position;
                    created.push(Created::Item(SchItem::NoConnect(NoConnect { position, uuid: Kiid::random() })));
                }
            }
        }

        lib.lib_id = lib_id;
        created.push(Created::Symbol(symbol, lib));
        Ok(())
    }
}

fn user_field(symbol: &mut Symbol, name: &str) -> usize {
    match find_field(&symbol.fields, name) {
        Some(index) => index,
        None => {
            let ordinal = symbol.next_field_ordinal();
            symbol.fields.push(Field::new(FieldId::User, name, ordinal));
            symbol.fields.len() - 1
        }
    }
}

fn move_item(item: &mut SchItem, offset: V2) {
    match item {
        SchItem::Line(line) => {
            line.start += offset;
            line.end += offset;
        }
        SchItem::Label(label) => {
            label.text.pos += offset;
            for field in &mut label.fields {
                field.text.pos += offset;
            }
        }
        SchItem::NoConnect(no_connect) => no_connect.position += offset,
        SchItem::Text(text) => text.text.pos += offset,
        SchItem::Shape(shape) => shape_move(shape, offset),
        SchItem::Bitmap(bitmap) => bitmap.position += offset,
        _ => unreachable!("ParseSchematic makes no other item"),
    }
}

pub(super) fn symbol_picture(line: &Value, symbol: &mut LibSymbol) -> Result<(), IoError> {
    let mut start = V2D::default();
    let mut size = V2D::default();
    let mut mime_type = String::new();
    let mut data = String::new();
    let mut upside_down = 0;
    if at(line, 3)?.is_number() {
        start = V2D::new(double(at(line, 3)?)?, double(at(line, 4)?)?);
        size = V2D::new(double(at(line, 5)?)?, double(at(line, 6)?)?);
        upside_down = int(at(line, 8)?)?;
        (mime_type, data) = svg_picture::data_url(&string_at(line, 9)?);
    } else if at(line, 3)?.is_string() {
        mime_type = string_at(line, 3)?.split(';').next().unwrap_or("").to_string();
        start = V2D::new(double(at(line, 4)?)?, double(at(line, 5)?)?);
        size = V2D::new(double(at(line, 6)?)?, double(at(line, 7)?)?);
        data = string_at(line, 9)?;
    }
    if mime_type.is_empty() || data.is_empty() {
        return Ok(());
    }
    let Some(bytes) = base64_decode(&data) else { return Ok(()) };
    if mime_type == "image/svg+xml" {
        symbol.items.extend(svg_picture::symbol_items(&bytes, size, scale_pos(start.x, start.y), upside_down != 0));
    } else if let Some(image) = Pixels::decode(&bytes).map(Pixels::within_pixel_budget) {
        let pixel_scale = V2D::new(scale_size(size.x) / f64::from(image.width), scale_size(size.y) / f64::from(image.height));
        convert_image_to_lib_shapes(symbol, 0, &image, pixel_scale, to_v2(scale_pos(start.x, start.y)));
    }
    Ok(())
}
