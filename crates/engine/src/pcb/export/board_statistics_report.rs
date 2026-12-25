// Port of KiCad 10.0.8 pcbnew/board_statistics_report.cpp, pcbnew/board_statistics.cpp (CollectDrillLineItems)
// and common/eda_units.cpp (MessageTextFromValue).

use crate::geom::convert_basic_shapes_to_polygon::{transform_arc_to_polygon, transform_circle_to_polygon, transform_oval_to_polygon};
use crate::geom::shape::{ErrorLoc, ShapeRef, ARC_LOW_DEF};
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_circle::ShapeCircle;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::shape_segment::ShapeSegment;
use crate::geom::stl_sort;
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_outline::board_polygon_outlines;
use crate::pcb::dimension_geom::dimension_to_polygon;
use crate::pcb::footprint_courtyard::courtyard;
use crate::pcb::board_stackup::board_stackup;
use crate::pcb::footprint::{Footprint, FP_SMD, FP_THROUGH_HOLE};
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib, PadProp};
use crate::pcb::padstack::DrillShape;
use crate::pcb::setup::StackupItemType;
use crate::pcb::text_polygons::text_to_polygon;
use crate::pcb::track::{BoardTrack, Via, ViaType};
use crate::libeval::units::{EdaDataType as DataType, EdaUnits, PCB_IU_SCALE};

use super::{DateTime, BUILD_VERSION};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Units {
    Mm,
    Mil,
    Inch,
}

#[derive(Default)]
pub struct BoardStatisticsOptions {
    pub exclude_footprints_without_pads: bool,
    pub subtract_holes_from_board_area: bool,
    pub subtract_holes_from_copper_areas: bool,
}

struct FpEntry {
    attribute_mask: i32,
    attribute_value: i32,
    title: &'static str,
    front_count: i32,
    back_count: i32,
}

struct InfoEntry<T> {
    attribute: T,
    title: &'static str,
    quantity: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DrillLineItem {
    pub(crate) x_size: i32,
    pub(crate) y_size: i32,
    pub(crate) shape: DrillShape,
    pub(crate) is_plated: bool,
    pub(crate) is_pad: bool,
    pub(crate) start_layer: PcbLayerId,
    pub(crate) stop_layer: PcbLayerId,
    pub(crate) qty: i32,
}

pub(crate) struct BoardStatisticsData {
    has_outline: bool,
    board_width: i32,
    board_height: i32,
    board_area: f64,
    front_copper_area: f64,
    back_copper_area: f64,
    front_footprint_courtyard_area: f64,
    back_footprint_courtyard_area: f64,
    front_footprint_density: f64,
    back_footprint_density: f64,
    pub(crate) min_clearance_track_to_track: i32,
    pub(crate) min_track_width: i32,
    pub(crate) min_drill_size: i32,
    pub(crate) board_thickness: i32,
    footprint_entries: Vec<FpEntry>,
    pad_entries: Vec<InfoEntry<PadAttrib>>,
    pad_property_entries: Vec<InfoEntry<PadProp>>,
    via_entries: Vec<InfoEntry<ViaType>>,
    drill_entries: Vec<DrillLineItem>,
}

fn info<T>(attribute: T, title: &'static str) -> InfoEntry<T> {
    InfoEntry { attribute, title, quantity: 0 }
}

fn initialize_board_statistics_data() -> BoardStatisticsData {
    let fp = |mask, value, title| FpEntry { attribute_mask: mask, attribute_value: value, title, front_count: 0, back_count: 0 };
    BoardStatisticsData {
        has_outline: false,
        board_width: 0,
        board_height: 0,
        board_area: 0.0,
        front_copper_area: 0.0,
        back_copper_area: 0.0,
        front_footprint_courtyard_area: 0.0,
        back_footprint_courtyard_area: 0.0,
        front_footprint_density: 0.0,
        back_footprint_density: 0.0,
        min_clearance_track_to_track: i32::MAX,
        min_track_width: i32::MAX,
        min_drill_size: i32::MAX,
        board_thickness: 0,
        footprint_entries: vec![
            fp(FP_THROUGH_HOLE, FP_THROUGH_HOLE, "THT:"),
            fp(FP_SMD, FP_SMD, "SMD:"),
            fp(FP_THROUGH_HOLE | FP_SMD, 0, "Unspecified:"),
        ],
        pad_entries: vec![
            info(PadAttrib::Pth, "Through hole:"),
            info(PadAttrib::Smd, "SMD:"),
            info(PadAttrib::Conn, "Connector:"),
            info(PadAttrib::Npth, "NPTH:"),
        ],
        pad_property_entries: vec![info(PadProp::Castellated, "Castellated:"), info(PadProp::Pressfit, "Press-fit:")],
        via_entries: vec![
            info(ViaType::Through, "Through vias:"),
            info(ViaType::Blind, "Blind vias:"),
            info(ViaType::Buried, "Buried vias:"),
            info(ViaType::Micro, "Micro vias:"),
        ],
        drill_entries: Vec::new(),
    }
}

fn has_hole(pad: &Pad) -> bool {
    let size = pad.padstack.drill.size;
    size.x > 0 && size.y > 0
}

fn pad_hole_to_polygon(pad: &Pad, buffer: &mut ShapePolySet, clearance: i32, error: i32, error_loc: ErrorLoc) {
    if !has_hole(pad) {
        return;
    }
    let hole = pad.effective_hole_shape();
    transform_oval_to_polygon(buffer, hole.get_start(), hole.get_end(), hole.width() + 2 * clearance, error, error_loc, 0);
}

fn collect_drill_line_items(board: &Board) -> Vec<DrillLineItem> {
    collect_drill_rows(board).into_iter().map(|(item, _)| item).collect()
}

pub(crate) fn collect_drill_rows(board: &Board) -> Vec<(DrillLineItem, Vec<Kiid>)> {
    let mut out: Vec<(DrillLineItem, Vec<Kiid>)> = Vec::new();
    let mut add_or_increment = |item: DrillLineItem, member: Kiid| {
        if let Some((entry, members)) = out.iter_mut().find(|(entry, _)| DrillLineItem { qty: entry.qty, ..item.clone() } == *entry) {
            entry.qty += 1;
            members.push(member);
        } else {
            out.push((DrillLineItem { qty: 1, ..item }, vec![member]));
        }
    };
    for footprint in &board.footprints {
        for pad in &footprint.pads {
            if !has_hole(pad) {
                continue;
            }
            let size = pad.padstack.drill.size;
            let stack = pad.padstack.layer_set.cu_stack();
            let (top, bottom) = match (stack.first(), stack.last()) {
                (Some(&top), Some(&bottom)) => (top, bottom),
                _ => (UNDEFINED_LAYER, UNDEFINED_LAYER),
            };
            add_or_increment(DrillLineItem {
                x_size: size.x,
                y_size: size.y,
                shape: pad.padstack.drill.shape,
                is_plated: pad.attribute != PadAttrib::Npth,
                is_pad: true,
                start_layer: top,
                stop_layer: bottom,
                qty: 0,
            }, pad.uuid);
        }
    }
    for track in &board.tracks {
        let BoardTrack::Via(via) = track else { continue };
        let drill = via.drill_value(&board.legacy, board.net_name(via.net));
        if drill <= 0 {
            continue;
        }
        let (top, bottom) = via.layer_pair();
        add_or_increment(DrillLineItem {
            x_size: drill,
            y_size: drill,
            shape: DrillShape::Circle,
            is_plated: true,
            is_pad: false,
            start_layer: top,
            stop_layer: bottom,
            qty: 0,
        }, via.uuid);
    }
    out
}

enum TrackShape {
    Segment(ShapeSegment),
    Arc(ShapeArc),
    Circle(ShapeCircle),
}

impl TrackShape {
    fn as_ref(&self) -> ShapeRef<'_> {
        match self {
            TrackShape::Segment(s) => ShapeRef::Segment(s),
            TrackShape::Arc(s) => ShapeRef::Arc(s),
            TrackShape::Circle(s) => ShapeRef::Circle(s),
        }
    }

    fn bbox(&self) -> Box2I {
        match self {
            TrackShape::Segment(s) => s.bbox(0),
            TrackShape::Arc(s) => s.bbox(0),
            TrackShape::Circle(s) => s.bbox(0),
        }
    }
}

fn via_shape(via: &Via, layer: PcbLayerId) -> ShapeCircle {
    ShapeCircle::new(via.pos, via.padstack.copper_layer(layer).shape.size.x / 2)
}

fn track_shape(track: &BoardTrack) -> TrackShape {
    match track {
        BoardTrack::Track(t) => match t.mid {
            Some(mid) => TrackShape::Arc(ShapeArc::new(t.start, mid, t.end, t.width)),
            None => TrackShape::Segment(ShapeSegment::new(t.start, t.end, t.width)),
        },
        BoardTrack::Via(via) => TrackShape::Circle(via_shape(via, track.layer())),
    }
}

fn track_net(track: &BoardTrack) -> i32 {
    match track {
        BoardTrack::Track(t) => t.net,
        BoardTrack::Via(v) => v.net,
    }
}

fn bbox_gap(a: &Box2I, b: &Box2I) -> i64 {
    let dx = (i64::from(b.left()) - i64::from(a.right())).max(i64::from(a.left()) - i64::from(b.right())).max(0);
    let dy = (i64::from(b.top()) - i64::from(a.bottom())).max(i64::from(a.top()) - i64::from(b.bottom())).max(0);
    dx.max(dy)
}

fn min_track_clearance(board: &Board) -> i32 {
    let mut minimum = i32::MAX;
    let items: Vec<(PcbLayerId, i32, TrackShape, Box2I)> = board
        .tracks
        .iter()
        .map(|track| {
            let shape = track_shape(track);
            let bbox = shape.bbox();
            (track.layer(), track_net(track), shape, bbox)
        })
        .collect();
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by_key(|&i| (items[i].0, items[i].3.left()));
    for (position, &i) in order.iter().enumerate() {
        let (layer, net, shape, bbox) = &items[i];
        for &j in &order[position + 1..] {
            let (other_layer, other_net, other_shape, other_bbox) = &items[j];
            if other_layer != layer || i64::from(other_bbox.left()) - i64::from(bbox.right()) >= i64::from(minimum) {
                break;
            }
            if other_net == net || bbox_gap(bbox, other_bbox) >= i64::from(minimum) {
                continue;
            }
            let mut actual = 0;
            if shape.as_ref().collide(&other_shape.as_ref(), minimum, Some(&mut actual), None) {
                minimum = minimum.min(actual);
            }
        }
    }
    minimum
}

fn pad_own_clearance(pad: &Pad, footprint: &Footprint, layer: PcbLayerId, default_clearance: i32) -> i32 {
    pad.padstack.copper_layer(layer).clearance.or(footprint.clearance).unwrap_or(default_clearance)
}

pub(crate) fn compute_board_statistics(board: &Board, options: &BoardStatisticsOptions, default_clearance: i32) -> BoardStatisticsData {
    let mut data = initialize_board_statistics_data();
    for footprint in &board.footprints {
        if options.exclude_footprints_without_pads && footprint.pads.is_empty() {
            continue;
        }
        if let Some(entry) =
            data.footprint_entries.iter_mut().find(|entry| footprint.attributes & entry.attribute_mask == entry.attribute_value)
        {
            match footprint.side() {
                F_CU => entry.front_count += 1,
                B_CU => entry.back_count += 1,
                _ => {}
            }
        }
        for pad in &footprint.pads {
            if let Some(entry) = data.pad_entries.iter_mut().find(|entry| entry.attribute == pad.attribute) {
                entry.quantity += 1;
            }
            if let Some(entry) = data.pad_property_entries.iter_mut().find(|entry| entry.attribute == pad.property) {
                entry.quantity += 1;
            }
        }
    }
    for track in &board.tracks {
        match track {
            BoardTrack::Track(t) if t.mid.is_none() => data.min_track_width = data.min_track_width.min(t.width),
            BoardTrack::Via(via) => {
                if let Some(entry) = data.via_entries.iter_mut().find(|entry| entry.attribute == via.via_type) {
                    entry.quantity += 1;
                }
            }
            _ => {}
        }
    }
    data.min_clearance_track_to_track = min_track_clearance(board);
    data.drill_entries = collect_drill_line_items(board);
    stl_sort::sort_by(&mut data.drill_entries, |a, b| a.qty > b.qty);
    data.min_drill_size = data
        .drill_entries
        .iter()
        .filter(|drill| drill.shape == DrillShape::Circle)
        .map(|drill| drill.x_size)
        .fold(i32::MAX, i32::min);
    let (has_outline, poly_set) = board_polygon_outlines(board, false);
    data.has_outline = has_outline;
    if has_outline {
        data.board_area = 0.0;
        for i in 0..poly_set.outline_count() {
            data.board_area += poly_set.coutline(i).area(true);
            if options.subtract_holes_from_board_area {
                for j in 0..poly_set.hole_count(i) {
                    data.board_area -= poly_set.chole(i, j).area(true);
                }
                for footprint in &board.footprints {
                    for pad in footprint.pads.iter().filter(|pad| has_hole(pad)) {
                        let hole = pad.effective_hole_shape();
                        let width = f64::from(hole.width());
                        let length = f64::from(hole.get_seg().length());
                        data.board_area -= length * width + std::f64::consts::PI * 0.25 * width * width;
                    }
                }
                for track in &board.tracks {
                    if let BoardTrack::Via(via) = track {
                        let drill = f64::from(via.drill_value(&board.legacy, board.net_name(via.net)));
                        data.board_area -= std::f64::consts::PI * 0.25 * drill * drill;
                    }
                }
            }
        }
        let bbox = poly_set.bbox(0);
        data.board_width = bbox.width() as i32;
        data.board_height = bbox.height() as i32;
    }
    let (mut front_shapes, mut back_shapes) = (ShapePolySet::new(), ShapePolySet::new());
    for footprint in &board.footprints {
        let front = courtyard(footprint, F_CRTYD);
        let back = courtyard(footprint, B_CRTYD);
        if front.outline_count() != 0 {
            front_shapes.append_set(&front);
        }
        if back.outline_count() != 0 {
            back_shapes.append_set(&back);
        }
        for pad in footprint.pads.iter().filter(|pad| has_hole(pad)) {
            if pad.attribute != PadAttrib::Npth {
                for (layer, buffer) in [(F_CU, &mut front_shapes), (B_CU, &mut back_shapes)] {
                    let clearance = default_clearance.min(pad_own_clearance(pad, footprint, layer, default_clearance));
                    pad.transform_shape_to_polygon(buffer, layer, clearance, ARC_LOW_DEF, ErrorLoc::Inside, board.design.max_error);
                }
            } else {
                pad_hole_to_polygon(pad, &mut front_shapes, 0, ARC_LOW_DEF, ErrorLoc::Inside);
                pad_hole_to_polygon(pad, &mut back_shapes, 0, ARC_LOW_DEF, ErrorLoc::Inside);
            }
        }
    }
    front_shapes.simplify();
    back_shapes.simplify();
    data.front_footprint_courtyard_area = front_shapes.area();
    data.back_footprint_courtyard_area = back_shapes.area();
    if data.has_outline {
        data.front_footprint_density = data.front_footprint_courtyard_area * 100.0 / data.board_area;
        data.back_footprint_density = data.back_footprint_courtyard_area * 100.0 / data.board_area;
    }
    let (mut front_copper, mut back_copper) = (ShapePolySet::new(), ShapePolySet::new());
    let (mut front_holes, mut back_holes) = (ShapePolySet::new(), ShapePolySet::new());
    let copper = |layer: PcbLayerId, buffer: &mut ShapePolySet| {
        let add_drawing = |drawing: &Drawing, footprint: Option<&Footprint>, buffer: &mut ShapePolySet| match drawing {
            Drawing::Shape(shape) if shape.layer == layer => {
                shape.base.transform_shape_to_polygon(buffer, 0, ARC_LOW_DEF, ErrorLoc::Inside, false);
            }
            Drawing::Text(text) if text.layer == layer => {
                text_to_polygon(board, footprint, text, buffer, 0, ARC_LOW_DEF, ErrorLoc::Inside);
            }
            Drawing::TextBox(textbox) if textbox.layer == layer => {
                textbox.shape.transform_shape_to_polygon(buffer, 0, ARC_LOW_DEF, ErrorLoc::Inside, false);
            }
            Drawing::Dimension(dim) if dim.text.layer == layer => {
                dimension_to_polygon(board, footprint, dim, buffer, 0, ARC_LOW_DEF, ErrorLoc::Inside);
            }
            Drawing::Barcode(barcode) if barcode.layer == layer => {
                barcode.transform_shape_to_polygon(board, footprint, buffer, layer, 0, ARC_LOW_DEF, ErrorLoc::Inside);
            }
            _ => {}
        };
        let add_zone = |zone: &crate::pcb::zone::Zone, buffer: &mut ShapePolySet| {
            if let Some(fill) = zone.fills.get(&layer) {
                for chain in &fill.outlines {
                    let outline = buffer.new_outline();
                    for &p in &chain.points {
                        buffer.append(p, outline, -1);
                    }
                }
            }
        };
        for footprint in &board.footprints {
            for pad in footprint.pads.iter().filter(|pad| pad.padstack.layer_set.contains(layer)) {
                pad.transform_shape_to_polygon(buffer, layer, 0, ARC_LOW_DEF, ErrorLoc::Inside, board.design.max_error);
            }
            for field in footprint.fields.iter().filter(|field| field.text.layer == layer) {
                text_to_polygon(board, Some(footprint), &field.text, buffer, 0, ARC_LOW_DEF, ErrorLoc::Inside);
            }
            for drawing in &footprint.drawings {
                add_drawing(drawing, Some(footprint), buffer);
            }
            for zone in &footprint.zones {
                add_zone(zone, buffer);
            }
        }
        for drawing in &board.drawings {
            add_drawing(drawing, None, buffer);
        }
        for zone in &board.zones {
            add_zone(zone, buffer);
        }
        for track in &board.tracks {
            match track {
                BoardTrack::Track(t) if t.layer == layer => match t.mid {
                    Some(mid) => transform_arc_to_polygon(buffer, t.start, mid, t.end, t.width, ARC_LOW_DEF, ErrorLoc::Inside),
                    None => transform_oval_to_polygon(buffer, t.start, t.end, t.width, ARC_LOW_DEF, ErrorLoc::Inside, 0),
                },
                BoardTrack::Via(via) if track.layer_set(board.copper_layer_count, true, true).contains(layer) => {
                    let radius = via.padstack.copper_layer(layer).shape.size.x / 2;
                    transform_circle_to_polygon(buffer, via.pos, radius, ARC_LOW_DEF, ErrorLoc::Inside);
                }
                _ => {}
            }
        }
    };
    copper(F_CU, &mut front_copper);
    copper(B_CU, &mut back_copper);
    for footprint in &board.footprints {
        for pad in footprint.pads.iter().filter(|pad| has_hole(pad)) {
            pad_hole_to_polygon(pad, &mut front_holes, 0, ARC_LOW_DEF, ErrorLoc::Outside);
            pad_hole_to_polygon(pad, &mut back_holes, 0, ARC_LOW_DEF, ErrorLoc::Outside);
        }
    }
    for track in &board.tracks {
        if let BoardTrack::Via(via) = track {
            let layers = track.layer_set(board.copper_layer_count, true, true);
            let radius = via.drill_value(&board.legacy, board.net_name(via.net)) / 2;
            if layers.contains(F_CU) {
                transform_circle_to_polygon(&mut front_holes, via.pos, radius, ARC_LOW_DEF, ErrorLoc::Outside);
            }
            if layers.contains(B_CU) {
                transform_circle_to_polygon(&mut back_holes, via.pos, radius, ARC_LOW_DEF, ErrorLoc::Outside);
            }
        }
    }
    if options.subtract_holes_from_copper_areas {
        front_copper.boolean_subtract(&front_holes);
        back_copper.boolean_subtract(&back_holes);
    }
    data.front_copper_area = front_copper.area();
    data.back_copper_area = back_copper.area();
    data.board_thickness = board_stackup(board)
        .items
        .iter()
        .filter(|item| matches!(item.item_type, StackupItemType::Copper | StackupItemType::Dielectric | StackupItemType::SolderMask))
        .flat_map(|item| item.sublayers.iter().map(|sub| sub.thickness))
        .sum();
    data
}

fn message_text_from_value(units: Units, value: f64, data_type: DataType) -> String {
    let units = match units {
        Units::Mm => EdaUnits::Mm,
        Units::Mil => EdaUnits::Mils,
        Units::Inch => EdaUnits::Inch,
    };
    crate::properties::units::message_text_from_value(&PCB_IU_SCALE, units, value, true, data_type)
}

fn append_table(rows: &[Vec<String>], use_first_col_as_label: bool, out: &mut String) {
    let column_count = rows.iter().map(Vec::len).max().unwrap_or(0);
    if column_count == 0 {
        return;
    }
    let mut widths = vec![0; column_count];
    for row in rows {
        for (col, cell) in row.iter().enumerate() {
            widths[col] = widths[col].max(cell.chars().count());
        }
    }
    let cell = |row: &[String], col: usize| row.get(col).cloned().unwrap_or_default();
    let append_data_row = |row: &[String], treat_first_as_label: bool, out: &mut String| {
        if treat_first_as_label && use_first_col_as_label {
            out.push_str(&format!("|{:<width$}  |", cell(row, 0), width = widths[0]));
            for (col, &width) in widths.iter().enumerate().skip(1) {
                out.push_str(&format!(" {:>width$} |", cell(row, col)));
            }
        } else {
            out.push('|');
            for (col, &width) in widths.iter().enumerate() {
                out.push_str(&format!(" {:>width$} |", cell(row, col)));
            }
        }
        out.push('\n');
    };
    append_data_row(&rows[0], false, out);
    out.push('|');
    for &width in &widths {
        out.push_str(&"-".repeat((width + 2).max(3)));
        out.push('|');
    }
    out.push('\n');
    for row in &rows[1..] {
        append_data_row(row, true, out);
    }
}

fn drill_shape_name(shape: DrillShape) -> &'static str {
    match shape {
        DrillShape::Circle => "Round",
        DrillShape::Oblong => "Slot",
        DrillShape::Undefined => "???",
    }
}

fn layer_or_na(board: &Board, layer: PcbLayerId) -> String {
    if layer == UNDEFINED_LAYER { "N/A".to_string() } else { board.layer_name(layer) }
}

fn format_report(data: &BoardStatisticsData, board: &Board, units: Units, project_name: &str, board_name: &str) -> String {
    let distance = |v: i32| message_text_from_value(units, f64::from(v), DataType::Distance);
    let area = |v: f64| message_text_from_value(units, v, DataType::Area);
    let mut report = String::new();
    report.push_str("PCB statistics report\n=====================\n");
    report.push_str(&format!("- Date: {}\n", DateTime::now().date_time()));
    report.push_str(&format!("- Project: {project_name}\n"));
    report.push_str(&format!("- Board name: {board_name}\n\n"));
    report.push_str("Board\n-----\n");
    if data.has_outline {
        report.push_str(&format!("- Width: {}\n", distance(data.board_width)));
        report.push_str(&format!("- Height: {}\n", distance(data.board_height)));
        report.push_str(&format!("- Area: {}\n", area(data.board_area)));
    } else {
        report.push_str("- Dimensions: unknown\n- Area: unknown\n");
    }
    report.push_str(&format!("- Front copper area: {}\n", area(data.front_copper_area)));
    report.push_str(&format!("- Back copper area: {}\n", area(data.back_copper_area)));
    report.push_str(&format!("- Min track clearance: {}\n", distance(data.min_clearance_track_to_track)));
    report.push_str(&format!("- Min track width: {}\n", distance(data.min_track_width)));
    report.push_str(&format!("- Min drill diameter: {}\n", distance(data.min_drill_size)));
    report.push_str(&format!("- Board stackup thickness: {}\n\n", distance(data.board_thickness)));
    report.push_str(&format!("- Front footprint area: {}\n", area(data.front_footprint_courtyard_area)));
    report.push_str(&format!("- Back footprint area: {}\n", area(data.back_footprint_courtyard_area)));
    let density = |v: f64| if data.has_outline { format!("{} %", msvc_fixed2(v)) } else { "unknown".to_string() };
    report.push_str(&format!("- Front component density: {}\n", density(data.front_footprint_density)));
    report.push_str(&format!("- Back component density: {}\n", density(data.back_footprint_density)));
    report.push_str("Pads\n----\n");
    for entry in &data.pad_entries {
        report.push_str(&format!("- {} {}\n", entry.title, entry.quantity));
    }
    for entry in &data.pad_property_entries {
        report.push_str(&format!("- {} {}\n", entry.title, entry.quantity));
    }
    report.push_str("\nVias\n----\n");
    for entry in &data.via_entries {
        report.push_str(&format!("- {} {}\n", entry.title, entry.quantity));
    }
    report.push_str("\nComponents\n----------\n\n");
    let mut rows = vec![vec![String::new(), "Front Side".into(), "Back Side".into(), "Total".into()]];
    let (mut front_total, mut back_total) = (0, 0);
    for entry in &data.footprint_entries {
        rows.push(vec![
            entry.title.to_string(),
            entry.front_count.to_string(),
            entry.back_count.to_string(),
            (entry.front_count + entry.back_count).to_string(),
        ]);
        front_total += entry.front_count;
        back_total += entry.back_count;
    }
    rows.push(vec!["Total:".into(), front_total.to_string(), back_total.to_string(), (front_total + back_total).to_string()]);
    append_table(&rows, true, &mut report);
    report.push_str("\nDrill holes\n-----------\n\n");
    let mut rows: Vec<Vec<String>> =
        vec![["Count", "Shape", "X Size", "Y Size", "Plated", "Via/Pad", "Start Layer", "Stop Layer"].map(String::from).to_vec()];
    for drill in &data.drill_entries {
        rows.push(vec![
            drill.qty.to_string(),
            drill_shape_name(drill.shape).to_string(),
            distance(drill.x_size),
            distance(drill.y_size),
            if drill.is_plated { "PTH" } else { "NPTH" }.to_string(),
            if drill.is_pad { "Pad" } else { "Via" }.to_string(),
            layer_or_na(board, drill.start_layer),
            layer_or_na(board, drill.stop_layer),
        ]);
    }
    append_table(&rows, false, &mut report);
    report
}

fn msvc_fixed2(v: f64) -> String {
    match (v.is_nan(), v.is_sign_negative()) {
        (true, true) => "-nan(ind)".to_string(),
        (true, false) => "nan".to_string(),
        _ => format!("{v:.2}"),
    }
}

enum Json {
    Null,
    Bool(bool),
    Int(i64),
    Str(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

fn json_string(text: &str, out: &mut String) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn dump(value: &Json, indent: usize, out: &mut String) {
    match value {
        Json::Null => out.push_str("null"),
        Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Json::Int(i) => out.push_str(&i.to_string()),
        Json::Str(s) => json_string(s, out),
        Json::Array(items) if items.is_empty() => out.push_str("[]"),
        Json::Object(items) if items.is_empty() => out.push_str("{}"),
        Json::Array(items) => {
            out.push_str("[\n");
            for (i, item) in items.iter().enumerate() {
                out.push_str(&" ".repeat(indent + 2));
                dump(item, indent + 2, out);
                out.push_str(if i + 1 < items.len() { ",\n" } else { "\n" });
            }
            out.push_str(&" ".repeat(indent));
            out.push(']');
        }
        Json::Object(items) => {
            out.push_str("{\n");
            for (i, (key, item)) in items.iter().enumerate() {
                out.push_str(&" ".repeat(indent + 2));
                json_string(key, out);
                out.push_str(": ");
                dump(item, indent + 2, out);
                out.push_str(if i + 1 < items.len() { ",\n" } else { "\n" });
            }
            out.push_str(&" ".repeat(indent));
            out.push('}');
        }
    }
}

fn jsonize(title: &str, remove_suffix: bool) -> String {
    let mut json = title.to_string();
    if remove_suffix {
        if let Some(position) = json.rfind(' ') {
            json.truncate(position);
        } else {
            json.clear();
        }
    }
    if json.ends_with(':') {
        json.pop();
    }
    json.replace(' ', "_").replace('-', "_").to_lowercase()
}

fn format_json(data: &BoardStatisticsData, board: &Board, units: Units, project_name: &str, board_name: &str) -> String {
    let s = |text: String| Json::Str(text);
    let distance = |v: i32| s(message_text_from_value(units, f64::from(v), DataType::Distance));
    let area = |v: f64| s(message_text_from_value(units, v, DataType::Area));
    let outline_only = |value: Json| if data.has_outline { value } else { Json::Null };
    let metadata = Json::Object(vec![
        ("date".into(), s(DateTime::now().iso8601())),
        ("generator".into(), s(format!("KiCad {BUILD_VERSION}"))),
        ("project".into(), s(project_name.to_string())),
        ("board_name".into(), s(board_name.to_string())),
    ]);
    let board_json = Json::Object(vec![
        ("has_outline".into(), Json::Bool(data.has_outline)),
        ("width".into(), outline_only(distance(data.board_width))),
        ("height".into(), outline_only(distance(data.board_height))),
        ("area".into(), outline_only(area(data.board_area))),
        ("front_component_density".into(), outline_only(s(msvc_fixed2(data.front_footprint_density)))),
        ("back_component_density".into(), outline_only(s(msvc_fixed2(data.back_footprint_density)))),
        ("front_copper_area".into(), area(data.front_copper_area)),
        ("back_copper_area".into(), area(data.back_copper_area)),
        ("min_track_clearance".into(), distance(data.min_clearance_track_to_track)),
        ("min_track_width".into(), distance(data.min_track_width)),
        ("min_drill_diameter".into(), distance(data.min_drill_size)),
        ("board_thickness".into(), distance(data.board_thickness)),
        ("front_footprint_area".into(), area(data.front_footprint_courtyard_area)),
        ("back_footprint_area".into(), area(data.back_footprint_courtyard_area)),
        ("front_footprint_density".into(), outline_only(s(msvc_fixed2(data.front_footprint_density)))),
        ("back_footprint_density".into(), outline_only(s(msvc_fixed2(data.back_footprint_density)))),
    ]);
    let mut pads: Vec<(String, Json)> =
        data.pad_entries.iter().map(|e| (jsonize(e.title, false), Json::Int(i64::from(e.quantity)))).collect();
    pads.extend(data.pad_property_entries.iter().map(|e| (jsonize(e.title, false), Json::Int(i64::from(e.quantity)))));
    let vias = data.via_entries.iter().map(|e| (jsonize(e.title, true), Json::Int(i64::from(e.quantity)))).collect();
    let (mut front_total, mut back_total) = (0, 0);
    let mut components = Vec::new();
    for entry in &data.footprint_entries {
        components.push((
            jsonize(entry.title, false),
            Json::Object(vec![
                ("front".into(), Json::Int(i64::from(entry.front_count))),
                ("back".into(), Json::Int(i64::from(entry.back_count))),
                ("total".into(), Json::Int(i64::from(entry.front_count + entry.back_count))),
            ]),
        ));
        front_total += entry.front_count;
        back_total += entry.back_count;
    }
    components.push((
        "total".into(),
        Json::Object(vec![
            ("front".into(), Json::Int(i64::from(front_total))),
            ("back".into(), Json::Int(i64::from(back_total))),
            ("total".into(), Json::Int(i64::from(front_total + back_total))),
        ]),
    ));
    let drills = data
        .drill_entries
        .iter()
        .map(|drill| {
            Json::Object(vec![
                ("count".into(), Json::Int(i64::from(drill.qty))),
                ("shape".into(), s(drill_shape_name(drill.shape).to_string())),
                ("x_size".into(), distance(drill.x_size)),
                ("y_size".into(), distance(drill.y_size)),
                ("plated".into(), Json::Bool(drill.is_plated)),
                ("source".into(), s(if drill.is_pad { "Pad" } else { "Via" }.to_string())),
                ("start_layer".into(), s(layer_or_na(board, drill.start_layer))),
                ("stop_layer".into(), s(layer_or_na(board, drill.stop_layer))),
            ])
        })
        .collect();
    let root = Json::Object(vec![
        ("metadata".into(), metadata),
        ("board".into(), board_json),
        ("pads".into(), Json::Object(pads)),
        ("vias".into(), Json::Object(vias)),
        ("components".into(), Json::Object(components)),
        ("drill_holes".into(), Json::Array(drills)),
    ]);
    let mut out = String::new();
    dump(&root, 0, &mut out);
    out
}

pub fn board_statistics(
    board: &Board,
    options: &BoardStatisticsOptions,
    default_clearance: i32,
    units: Units,
    json: bool,
    project_name: &str,
    board_name: &str,
) -> String {
    let data = compute_board_statistics(board, options, default_clearance);
    if json {
        format_json(&data, board, units, project_name, board_name)
    } else {
        format_report(&data, board, units, project_name, board_name)
    }
}
