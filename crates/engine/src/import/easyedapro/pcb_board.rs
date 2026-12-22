// Port of KiCad 10.0.8 pcbnew/pcb_io/easyedapro/pcb_io_easyedapro_parser.cpp: `ParseBoard` and `getNet`.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::core::pcb_item::move_footprint;
use crate::core::pcb_transform::{flip_item, mirror_item, set_footprint_orientation, FlipContext};
use crate::core::pcb_item::BoardItem;
use crate::geom::convert_basic_shapes_to_polygon::transform_oval_to_polygon;
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::box2::Box2I;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::util::ki_round;
use crate::geom::vector2d::V2D;
use crate::geom::V2;
use crate::import::common::board::set_layer_name;
use crate::import::easyeda::common::set_poly_shape;
use crate::import::easyeda::pcb_parser::connect_drawing_shapes;
use crate::import::easyeda::IoError;
use crate::pcb::board::Board;
use crate::pcb::board_bbox::board_edges_bbox;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::item_bbox::footprint_bbox;
use crate::pcb::layer::*;
use crate::pcb::shape::{ShapeType, ARC_HIGH_DEF};
use crate::pcb::text::{FieldId, HAlign, Text, VAlign};
use crate::pcb::track::{BoardTrack, Track, Via};
use crate::pcb::trigo::{EdaAngle, ANGLE_0};
use crate::pcb::units::{mils_to_iu, mm_to_iu};
use crate::pcb::zone::{TeardropType, Zone};
use crate::geom::shape::FlipDirection;
use crate::kiid::Kiid;

use super::import_utils::to_kicad_lib_id;
use super::json::{at, double_at, int, int_at, key, size, string, string_at};
use super::parser::{Blob, PcbAttr, Poured, IMPORT_POURED};
use super::pcb_parser::{
    align_text, create_pad, fill_footprint_model_info, int_set, layer_to_ki, new_group, new_shape, parse_contour,
    parse_contour_default, parse_poly, reference_field, rule_area, scale_pos, scale_size, set_filled, set_filled_polys,
    set_zone_layer, to_v2, value_field, FontLog,
};

pub fn get_net(board: &mut Board, net_name: &str) -> i32 {
    if net_name.is_empty() {
        return 0;
    }
    if let Some(code) = board.nets.iter().position(|net| net == net_name) {
        return code as i32;
    }
    board.nets.push(net_name.to_string());
    board.nets.len() as i32 - 1
}

fn new_zone() -> Zone {
    let mut zone = Zone::new();
    zone.net = 0;
    zone
}

struct Rules {
    min_clearance: i32,
    track_min_width: i32,
}

fn value_string(json: &Value, name: &str, default: &str) -> Result<String, IoError> {
    match json.get(name) {
        Some(value) => string(value),
        None => Ok(default.to_string()),
    }
}

fn string_map(json: &Value) -> Result<BTreeMap<String, String>, IoError> {
    match json {
        Value::Object(map) => map.iter().map(|(name, value)| Ok((name.clone(), string(value)?))).collect(),
        other => Err(IoError(format!("[json.exception.type_error.302] type must be object, but is {}", super::json::type_name(other)))),
    }
}

pub fn auto_position_fields(board: &Board, footprint: &mut Footprint) {
    let Some(mut bbox) = footprint_bbox(board, footprint, false) else { return };
    bbox.inflate_by(mm_to_iu(0.2));
    let center_x = bbox.centre().x;
    let (top, bottom) = (bbox.top(), bbox.bottom());
    for (id, above) in [(FieldId::Reference, true), (FieldId::Value, false)] {
        let field = footprint.fields.iter_mut().find(|f| f.id == id).expect("mandatory fields exist");
        let text = &mut field.text.base;
        if text.pos != V2::new(0, 0) {
            continue;
        }
        text.h_align = HAlign::Center;
        text.v_align = VAlign::Center;
        text.set_text_angle(ANGLE_0);
        let half = text.size.y / 2;
        text.pos = V2::new(center_x, if above { top - half } else { bottom + half });
    }
}

fn closed_contours(poly_data_list: &Value, in_fill: bool) -> Result<Vec<ShapeLineChain>, IoError> {
    let mut contours = Vec::new();
    for poly_data in poly_data_list.as_array().into_iter().flatten() {
        let mut contour = parse_contour_default(poly_data, in_fill)?;
        contour.set_closed(true);
        contours.push(contour);
    }
    Ok(contours)
}

#[allow(clippy::too_many_arguments)]
pub fn parse_board(
    board: &mut Board,
    project: &Value,
    footprint_map: &BTreeMap<String, Footprint>,
    blob_map: &BTreeMap<String, Blob>,
    poured_map: &[(String, Poured)],
    lines: &[Value],
    fonts: &mut FontLog,
) -> Result<(), IoError> {
    let mut component_lines: BTreeMap<String, Vec<&Value>> = BTreeMap::new();
    let mut board_poured: Vec<(String, Poured)> = poured_map.to_vec();
    let mut pours_to_fill: BTreeMap<String, usize> = BTreeMap::new();
    let mut rules = Rules { min_clearance: mm_to_iu(0.0), track_min_width: mm_to_iu(0.2) };

    for line in lines {
        if size(line) == 0 {
            continue;
        }
        let line_type = string_at(line, 0)?;
        match line_type.as_str() {
            "LAYER" => {
                let klayer = layer_to_ki(int_at(line, 1)?);
                string_at(line, 2)?;
                let layer_name = string_at(line, 3)?;
                let layer_flag = int_at(line, 4)?;
                if layer_flag != 0 {
                    let mut layers = board.enabled_layers;
                    layers.set(klayer);
                    board.set_enabled_layers(layers);
                    set_layer_name(board, klayer, &layer_name);
                }
            }
            "NET" => {
                let netname = string_at(line, 1)?;
                if !board.nets.contains(&netname) {
                    board.nets.push(netname);
                }
            }
            "RULE" => {
                let rule_type = string_at(line, 1)?;
                string_at(line, 2)?;
                let is_default = int_at(line, 3)?;
                let rule_data = at(line, 4)?;
                if rule_type == "3" && is_default != 0 {
                    string(at(rule_data, 0)?)?;
                    if at(rule_data, 1)?.is_number() {
                        rules.track_min_width = scale_size(double_at(rule_data, 1)?) as i32;
                    } else if let Value::Object(table) = at(rule_data, 1)? {
                        for arr in table.values() {
                            rules.track_min_width = scale_size(double_at(arr, 0)?) as i32;
                        }
                    }
                } else if rule_type == "1" && is_default != 0 {
                    string(at(rule_data, 0)?)?;
                    let table = at(rule_data, 1)?;
                    let mut min_val = i32::MAX;
                    let mut consider = |values: &Value| -> Result<(), IoError> {
                        for value in values.as_array().into_iter().flatten() {
                            let value = int(value)?;
                            if value != 0 && value < min_val {
                                min_val = value;
                            }
                        }
                        Ok(())
                    };
                    match table {
                        Value::Array(rows) if rows.first().is_some_and(Value::is_array) => {
                            for arr in rows {
                                consider(arr)?;
                            }
                        }
                        Value::Object(map) => {
                            for arr in map.values() {
                                for subarr in arr.as_array().into_iter().flatten() {
                                    consider(subarr)?;
                                }
                            }
                        }
                        _ => {}
                    }
                    rules.min_clearance = scale_size(f64::from(min_val)) as i32;
                }
            }
            "POURED" => {
                if !at(line, 2)?.is_string() {
                    continue;
                }
                let poured = Poured::from_json(line)?;
                board_poured.push((poured.parent_id.clone(), poured));
            }
            "VIA" | "LINE" | "ARC" | "POLY" | "FILL" | "POUR" => {
                let uuid = string_at(line, 1)?;
                let netname = string_at(line, 3)?;
                match line_type.as_str() {
                    "VIA" => {
                        let center = V2D::new(double_at(line, 5)?, double_at(line, 6)?);
                        let drill = double_at(line, 7)?;
                        let dia = double_at(line, 8)?;
                        let mut via = Via::new();
                        via.pos = to_v2(scale_pos(center));
                        let drill = scale_size(drill) as i32;
                        via.padstack.drill.size = V2::new(drill, drill);
                        let dia = scale_size(dia) as i32;
                        via.padstack.set_size(V2::new(dia, dia), F_CU);
                        via.net = get_net(board, &netname);
                        board.tracks.push(BoardTrack::Via(via));
                    }
                    "LINE" => {
                        let klayer = layer_to_ki(int_at(line, 4)?);
                        let start = V2D::new(double_at(line, 5)?, double_at(line, 6)?);
                        let end = V2D::new(double_at(line, 7)?, double_at(line, 8)?);
                        let width = double_at(line, 9)?;
                        let net = get_net(board, &netname);
                        board.tracks.push(BoardTrack::Track(Track {
                            start: to_v2(scale_pos(start)),
                            mid: None,
                            end: to_v2(scale_pos(end)),
                            width: scale_size(width) as i32,
                            layer: klayer,
                            has_solder_mask: false,
                            local_solder_mask_margin: None,
                            net,
                            locked: false,
                            uuid: Kiid::random(),
                        }));
                    }
                    "ARC" => {
                        let klayer = layer_to_ki(int_at(line, 4)?);
                        let start = V2D::new(double_at(line, 5)?, double_at(line, 6)?);
                        let end = V2D::new(double_at(line, 7)?, double_at(line, 8)?);
                        let angle = double_at(line, 9)?;
                        let width = double_at(line, 10)?;
                        let delta = end - start;
                        let mid = start + V2D::new(delta.x / 2.0, delta.y / 2.0);
                        let cdist = delta.euclidean_norm() / 2.0 / (angle / 2.0).to_radians().tan();
                        let center = mid + delta.perpendicular().resize(cdist);
                        let mut sarc = ShapeArc::default();
                        sarc.construct_from_start_end_center(
                            to_v2(scale_pos(start)),
                            to_v2(scale_pos(end)),
                            to_v2(scale_pos(center)),
                            angle >= 0.0,
                            width,
                        );
                        let net = get_net(board, &netname);
                        board.tracks.push(BoardTrack::Track(Track {
                            start: sarc.p0(),
                            mid: Some(sarc.arc_mid()),
                            end: sarc.p1(),
                            width: scale_size(width) as i32,
                            layer: klayer,
                            has_solder_mask: false,
                            local_solder_mask_margin: None,
                            net,
                            locked: false,
                            uuid: Kiid::random(),
                        }));
                    }
                    "FILL" => {
                        let klayer = layer_to_ki(int_at(line, 4)?);
                        let mut poly_data_list = at(line, 7)?.clone();
                        if !at(&poly_data_list, 0)?.is_array() {
                            poly_data_list = Value::Array(vec![poly_data_list]);
                        }
                        let mut fill = ShapePolySet::new();
                        for contour in closed_contours(&poly_data_list, true)? {
                            fill.add_outline(&contour);
                        }
                        fill.rebuild_holes_from_contours();
                        fill.fracture(true);
                        let mut zone = new_zone();
                        zone.net = get_net(board, &netname);
                        set_zone_layer(&mut zone, klayer);
                        let bbox = fill.bbox(0);
                        zone.outline.push(crate::import::easyeda::common::line_chain(&rect_outline(&bbox)));
                        set_filled_polys(&mut zone, klayer, &fill);
                        zone.priority = 500;
                        zone.is_filled = true;
                        zone.clearance = rules.min_clearance;
                        zone.min_thickness = rules.track_min_width;
                        board.zones.push(zone.into());
                    }
                    "POLY" => {
                        let klayer = layer_to_ki(int(at(line, 4)?)?);
                        let thickness = double_at(line, 5)?;
                        for mut shape in parse_poly(at(line, 6)?, false, false)? {
                            shape.set_layer(klayer);
                            shape.base.stroke.width = scale_size(thickness) as i32;
                            board.drawings.push(Drawing::Shape(shape));
                        }
                    }
                    _ => {
                        let klayer = layer_to_ki(int_at(line, 4)?);
                        string_at(line, 6)?;
                        let fill_order = int_at(line, 7)?;
                        let poly_data_list = at(line, 8)?;
                        let mut zone = new_zone();
                        zone.net = get_net(board, &netname);
                        set_zone_layer(&mut zone, klayer);
                        zone.priority = (500 - fill_order) as u32;
                        zone.clearance = rules.min_clearance;
                        zone.min_thickness = rules.track_min_width;
                        for contour in closed_contours(poly_data_list, false)? {
                            zone.outline.push(crate::import::easyeda::common::line_chain(&contour));
                        }
                        pours_to_fill.entry(uuid).or_insert(board.zones.len());
                        board.zones.push(zone.into());
                    }
                }
            }
            "TEARDROP" => {
                string_at(line, 1)?;
                let netname = string_at(line, 2)?;
                let klayer = layer_to_ki(int_at(line, 3)?);
                let mut contour = parse_contour_default(at(line, 4)?, false)?;
                contour.set_closed(true);
                let mut zone = new_zone();
                zone.net = get_net(board, &netname);
                set_zone_layer(&mut zone, klayer);
                zone.outline.push(crate::import::easyeda::common::line_chain(&contour));
                set_filled_polys(&mut zone, klayer, &ShapePolySet::from_outline(&contour));
                zone.is_filled = true;
                zone.priority = 600;
                zone.clearance = 0;
                zone.min_thickness = 0;
                zone.teardrop_type = TeardropType::Unspecified;
                board.zones.push(zone.into());
            }
            "REGION" => {
                string_at(line, 1)?;
                let klayer = layer_to_ki(int_at(line, 3)?);
                let flags = int_set(at(line, 5)?)?;
                for contour in closed_contours(at(line, 6)?, false)? {
                    let mut zone = rule_area(&flags, klayer);
                    zone.outline.push(crate::import::easyeda::common::line_chain(&contour));
                    board.zones.push(zone.into());
                }
            }
            "PAD" => {
                let netname = string_at(line, 3)?;
                let mut footprint = Footprint::new();
                let mut pad = create_pad(footprint.pos, board.copper_layer_count, line)?;
                pad.net = get_net(board, &netname);
                let pos = pad.pos;
                let orient = pad.padstack.orientation;
                pad.pos = V2::new(0, 0);
                pad.set_orientation(ANGLE_0);
                footprint.pads.push(pad);
                let delta = pos - footprint.pos;
                move_footprint(&mut footprint, delta);
                set_footprint_orientation(&mut footprint, orient, board.design.max_error);
                footprint.fpid = to_kicad_lib_id("", &format!("Pad_{}", string_at(line, 1)?));
                reference_field(&mut footprint).text.base.visible = true;
                value_field(&mut footprint).text.base.visible = true;
                auto_position_fields(board, &mut footprint);
                board.footprints.push(footprint.into());
            }
            "IMAGE" => parse_image(board, line)?,
            "OBJ" => {
                if !at(line, 3)?.is_number() {
                    continue;
                }
                int_at(line, 3)?;
                for index in 5..=10 {
                    double_at(line, index)?;
                }
                let image_url = string_at(line, 11)?;
                let (scheme, object_id) = (image_url.split(':').next().unwrap_or(""), image_url.rsplit(':').next().unwrap_or(""));
                let mut has_data = false;
                if scheme == "blob"
                    && let Some(blob) = blob_map.get(object_id)
                    && blob.url.split(':').next() == Some("data")
                {
                    let after = blob.url.split_once(':').map_or("", |(_, rest)| rest);
                    let (params, data) = after.split_once(',').unwrap_or((after, ""));
                    let mime = params.split(';').next().unwrap_or("");
                    has_data = !mime.is_empty() && !data.is_empty() && mime != "image/svg+xml";
                }
                if has_data {
                    return Err(IoError("EasyEDA Pro reference images are not ported".into()));
                }
            }
            "STRING" => {
                string_at(line, 1)?;
                let klayer = layer_to_ki(int_at(line, 3)?);
                let location = V2D::new(double_at(line, 4)?, double_at(line, 5)?);
                let text_str = string_at(line, 6)?;
                let font = string_at(line, 7)?;
                let height = double_at(line, 8)?;
                let strokew = double_at(line, 9)?;
                let align = int_at(line, 12)?;
                let angle = double_at(line, 13)?;
                let inverted = int_at(line, 14)?;
                let mirror = int_at(line, 16)?;
                let mut text = Text::new_on_board();
                text.base.text = text_str;
                text.layer = klayer;
                text.base.pos = to_v2(scale_pos(location));
                text.knockout = inverted != 0;
                text.base.stroke_width = scale_size(strokew) as i32;
                text.base.set_text_size(V2::new(scale_size(height * 0.6) as i32, scale_size(height * 0.7) as i32));
                if font != "default" {
                    fonts.get_font(&font);
                    text.base.font_name = font;
                }
                align_text(&mut text.base, align);
                if klayer.is_back() ^ (mirror != 0) {
                    text.base.mirrored = true;
                    text.base.set_text_angle(EdaAngle(-angle));
                } else {
                    text.base.set_text_angle(EdaAngle(angle));
                }
                board.drawings.push(Drawing::Text(Box::new(text)));
            }
            "COMPONENT" | "PAD_NET" => component_lines.entry(string_at(line, 1)?).or_default().push(line),
            "ATTR" => component_lines.entry(string_at(line, 3)?).or_default().push(line),
            _ => {}
        }
    }

    for comp_lines in component_lines.values() {
        place_component(board, project, footprint_map, comp_lines, fonts)?;
    }

    if IMPORT_POURED {
        for (uuid, &zone_index) in &pours_to_fill {
            fill_pour(board, zone_index, board_poured.iter().filter(|(parent, _)| parent == uuid).map(|(_, poured)| poured))?;
        }
    }

    let edge_indices: Vec<usize> = board
        .drawings
        .iter()
        .enumerate()
        .filter(|(_, drawing)| matches!(drawing, Drawing::Shape(shape) if shape.layer_set().contains(EDGE_CUTS)))
        .map(|(index, _)| index)
        .collect();
    connect_drawing_shapes(&mut board.drawings, &edge_indices);

    let outline_bbox = board_edges_bbox(board);
    let page_center = V2D::new(
        f64::from(mils_to_iu(f64::from((board.page.width_mils / 2.0) as i32))),
        f64::from(mils_to_iu(f64::from((board.page.height_mils / 2.0) as i32))),
    );
    let center = outline_bbox.center();
    let mut offset = V2D::new(page_center.x - f64::from(center.x), page_center.y - f64::from(center.y));
    let align_grid = mm_to_iu(10.0);
    offset.x = f64::from(ki_round(offset.x / f64::from(align_grid)) * align_grid);
    offset.y = f64::from(ki_round(offset.y / f64::from(align_grid)) * align_grid);
    let offset = V2::new(ki_round(offset.x), ki_round(offset.y));
    crate::import::easyeda::pcb::move_board(board, offset);
    board.design.aux_origin = offset;
    Ok(())
}

fn rect_outline(bbox: &Box2I) -> ShapeLineChain {
    let (p0, w, h) = (bbox.position(), bbox.width() as i32, bbox.height() as i32);
    let mut outline = ShapeLineChain::new();
    outline.append(p0, false);
    outline.append(V2::new(p0.x + w, p0.y), false);
    outline.append(V2::new(p0.x + w, p0.y + h), false);
    outline.append(V2::new(p0.x, p0.y + h), false);
    outline.set_closed(true);
    outline
}

fn parse_image(board: &mut Board, line: &Value) -> Result<(), IoError> {
    string_at(line, 1)?;
    let klayer = layer_to_ki(int_at(line, 3)?);
    let start = V2D::new(double_at(line, 4)?, double_at(line, 5)?);
    let size = V2D::new(double_at(line, 6)?, double_at(line, 7)?);
    let angle = double_at(line, 8)?;
    let mirror = int_at(line, 9)?;
    let contours = closed_contours(at(line, 10)?, false)?;
    let mut bbox = Box2I::default();
    for contour in &contours {
        bbox.merge(&contour.bbox(0));
    }
    let scale = V2D::new(scale_size(size.x) / bbox.width() as f64, scale_size(size.y) / bbox.height() as f64);
    let mut poly_set = ShapePolySet::new();
    for contour in contours {
        let mut contour = contour;
        for i in 0..contour.point_count() {
            let pt = contour.cpoint(i);
            contour.set_point(i, V2::new((f64::from(pt.x) * scale.x) as i32, (f64::from(pt.y) * scale.y) as i32));
        }
        poly_set.add_outline(&contour);
    }
    poly_set.rebuild_holes_from_contours();
    let mut group = if poly_set.outline_count() > 1 { Some(new_group()) } else { None };
    let poly_bbox = poly_set.bbox(0);
    let kstart = scale_pos(start);
    let context = FlipContext::new(board);
    for polygon in poly_set.cpolygons() {
        let mut shape = new_shape(ShapeType::Poly);
        set_filled(&mut shape, true);
        set_poly_shape(&mut shape.base, &ShapePolySet::from_polygon(polygon));
        shape.set_layer(klayer);
        shape.base.stroke.width = 0;
        let origin = poly_bbox.position();
        shape.base.move_by((kstart - V2D::new(f64::from(origin.x), f64::from(origin.y))).to_v2());
        shape.base.rotate(to_v2(kstart), EdaAngle(angle), ARC_HIGH_DEF);
        let mut item = BoardItem::Drawing(Drawing::Shape(shape));
        if klayer.is_back() ^ (mirror != 0) {
            let direction = if klayer.is_back() { FlipDirection::TopBottom } else { FlipDirection::LeftRight };
            mirror_item(&mut item, to_v2(kstart), direction, &context);
        }
        let BoardItem::Drawing(drawing) = item else { unreachable!() };
        if let Some(group) = &mut group {
            group.members.push(drawing.uuid());
        }
        board.drawings.push(drawing);
    }
    if let Some(group) = group {
        board.groups.push(group);
    }
    Ok(())
}

fn place_component(
    board: &mut Board,
    project: &Value,
    footprint_map: &BTreeMap<String, Footprint>,
    lines: &[&Value],
    fonts: &mut FontLog,
) -> Result<(), IoError> {
    let mut device_id = String::new();
    let mut fp_id_override = String::new();
    let mut fp_designator = String::new();
    let mut local_comp_attribs = BTreeMap::new();
    for line in lines {
        if size(line) == 0 {
            continue;
        }
        match string_at(line, 0)?.as_str() {
            "COMPONENT" => local_comp_attribs = string_map(at(line, 7)?)?,
            "ATTR" => {
                let attr = PcbAttr::from_json(line)?;
                match attr.key.as_str() {
                    "Device" => device_id = attr.value,
                    "Footprint" => fp_id_override = attr.value,
                    "Designator" => fp_designator = attr.value,
                    _ => {}
                }
            }
            _ => {}
        }
    }
    if device_id.is_empty() {
        return Ok(());
    }
    let comp_attrs = key(key(key(project, "devices")?, &device_id)?, "attributes")?;
    let fp_id = if fp_id_override.is_empty() { string(key(comp_attrs, "Footprint")?)? } else { fp_id_override };
    let Some(original) = footprint_map.get(&fp_id) else {
        fonts.load_info.push(format!("Error: Footprint of '{fp_designator}' with uuid '{fp_id}' not found."));
        return Ok(());
    };
    let mut footprint = original.clone();

    let model_uuid = match local_comp_attribs.get("3D Model") {
        Some(value) => value.clone(),
        None => value_string(comp_attrs, "3D Model", "")?,
    };
    let model_title = match local_comp_attribs.get("3D Model Title") {
        Some(value) => value.trim_end().to_string(),
        None => value_string(comp_attrs, "3D Model Title", &model_uuid)?.trim_end().to_string(),
    };
    let model_transform = match local_comp_attribs.get("3D Model Transform") {
        Some(value) => value.clone(),
        None => value_string(comp_attrs, "3D Model Transform", "")?,
    };
    fill_footprint_model_info(&mut footprint, &model_uuid, &model_title, &model_transform)?;

    let context = FlipContext::new(board);
    for line in lines {
        if size(line) == 0 {
            continue;
        }
        match string_at(line, 0)?.as_str() {
            "COMPONENT" => {
                let klayer = layer_to_ki(int(at(line, 3)?)?);
                let center = V2D::new(double_at(line, 4)?, double_at(line, 5)?);
                let orient = double_at(line, 6)?;
                if klayer == B_CU {
                    let mut item = BoardItem::Footprint(footprint);
                    let pos = match &item {
                        BoardItem::Footprint(footprint) => footprint.pos,
                        _ => unreachable!(),
                    };
                    flip_item(&mut item, pos, FlipDirection::TopBottom, &context);
                    let BoardItem::Footprint(flipped) = item else { unreachable!() };
                    footprint = flipped;
                }
                set_footprint_orientation(&mut footprint, EdaAngle(orient), board.design.max_error);
                let target = to_v2(scale_pos(center));
                let delta = target - footprint.pos;
                move_footprint(&mut footprint, delta);
            }
            "ATTR" => {
                let attr = PcbAttr::from_json(line)?;
                let klayer = layer_to_ki(attr.layer);
                if attr.key == "Designator" {
                    let flipped = footprint.layer == B_CU;
                    let field = reference_field(&mut footprint);
                    if attr.font_name != "default" {
                        fonts.get_font(&attr.font_name);
                        field.text.base.font_name = if attr.font_name.starts_with(crate::font::KICAD_FONT_NAME) {
                            String::new()
                        } else {
                            attr.font_name.clone()
                        };
                    }
                    let text = &mut field.text.base;
                    if attr.val_visible && attr.key_visible {
                        text.text = format!("{}:{}", attr.key, attr.value);
                    } else if attr.key_visible {
                        text.text = attr.key.clone();
                    } else {
                        text.visible = false;
                        text.text = attr.value.clone();
                    }
                    field.text.layer = klayer;
                    let text = &mut field.text.base;
                    text.pos = to_v2(scale_pos(attr.position));
                    text.set_text_angle(EdaAngle(if flipped { -attr.rotation } else { attr.rotation }));
                    field.text.knockout = attr.inverted != 0;
                    let text = &mut field.text.base;
                    text.stroke_width = scale_size(attr.stroke_width) as i32;
                    text.set_text_size(V2::new(scale_size(attr.height * 0.55) as i32, scale_size(attr.height * 0.6) as i32));
                    align_text(text, attr.text_origin);
                }
            }
            "PAD_NET" => {
                let pad_number = string_at(line, 2)?;
                let pad_net = string_at(line, 3)?;
                if let Some(index) = footprint.pads.iter().position(|pad| pad.number == pad_number) {
                    let net = get_net(board, &pad_net);
                    footprint.pads[index].net = net;
                }
            }
            _ => {}
        }
    }
    board.footprints.push(footprint.into());
    Ok(())
}

fn fill_pour<'a>(board: &mut Board, zone_index: usize, poured: impl Iterator<Item = &'a Poured>) -> Result<(), IoError> {
    let mut fill = ShapePolySet::new();
    let mut thermal_spokes = ShapePolySet::new();
    for poured in poured {
        let mut this_poly = ShapePolySet::new();
        for (data_id, fill_data) in poured.poly_data.as_array().into_iter().flatten().enumerate() {
            let pt_scale = 10;
            let mut contour = parse_contour(fill_data, false, ARC_HIGH_DEF / pt_scale)?;
            for i in 0..contour.point_count() {
                let pt = contour.cpoint(i);
                contour.set_point(i, pt * pt_scale);
            }
            if poured.is_poly {
                contour.set_closed(true);
                let mut simple = ShapePolySet::from_outline(&contour);
                simple.simplify();
                if data_id == 0 {
                    this_poly.append_set(&simple);
                } else {
                    this_poly.boolean_subtract(&simple);
                }
            } else {
                let thermal_width = mm_to_iu(0.2);
                for seg_id in 0..contour.segment_count() {
                    let seg = contour.csegment(seg_id);
                    transform_oval_to_polygon(&mut thermal_spokes, seg.a, seg.b, thermal_width, ARC_HIGH_DEF, ErrorLoc::Inside, 0);
                }
            }
        }
        fill.append_set(&this_poly);
    }
    if !fill.is_empty() {
        fill.simplify();
        let stroke_width = mils_to_iu(8.0);
        fill.inflate(stroke_width / 2, CornerStrategy::RoundAllCorners, ARC_HIGH_DEF, false);
        fill.boolean_add(&thermal_spokes);
        fill.fracture(true);
        let zone = &mut board.zones[zone_index];
        let layer = zone.layers.seq()[0];
        set_filled_polys(zone, layer, &fill);
        zone.is_filled = true;
    }
    Ok(())
}
