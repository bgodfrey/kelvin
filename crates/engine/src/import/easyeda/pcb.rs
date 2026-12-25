// Port of KiCad 10.0.8 pcbnew/pcb_io/easyeda/pcb_io_easyeda_plugin.cpp (FindBoardInStream, CanReadBoard, LoadBoard,
// FootprintEnumerate and FootprintLoad) with common/io/easyeda/easyeda_parser_structs.cpp.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

use crate::io_error::IoError;
use crate::geom::util::ki_round;
use crate::import::common::board::set_layer_name;
use crate::import::common::wx_log::WxLog;
use crate::import::easyedapro::pcb_board::auto_position_fields;
use crate::geom::vector2d::V2D;
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::board_bbox::board_edges_bbox;
use crate::pcb::footprint::Footprint;
use crate::pcb::layer::{Lset, PcbLayerId};
use crate::pcb::text::FieldId;
use crate::pcb::trigo::{EdaAngle, ANGLE_0};
use crate::pcb::units::{mils_to_iu, mm_to_iu};

use super::base::{at, convert, wx_atoi, wx_split};
use crate::import::common::render_cache::fill_render_caches;
use super::pcb_parser::{layer_to_ki, PcbParser};
use super::structs::{json_optional_string_map, DocType, Document};
use super::zip;

pub fn find_board_in_stream(name: &str, bytes: &[u8], log: &mut WxLog) -> Result<Option<(Value, Document)>, IoError> {
    let lower = name.to_lowercase();
    if lower.ends_with(".json") {
        let Ok(json) = serde_json::from_slice::<Value>(strip_bom(bytes)) else { return Ok(None) };
        let doc = Document::from_json(&json)?;
        if matches!(doc.head.doc_type, DocType::Pcb | DocType::PcbModule | DocType::PcbComponent) {
            return Ok(Some((json, doc)));
        }
    } else if lower.ends_with(".zip") {
        let Ok(entries) = zip::read_entries(bytes) else { return Ok(None) };
        for entry in entries {
            if let Some(found) = find_board_in_stream(&entry.name, &entry.data, log)? {
                if let Some(warning) = &entry.warning {
                    log.message(warning);
                }
                return Ok(Some(found));
            }
        }
    }
    Ok(None)
}

pub fn strip_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes)
}

fn file_name(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

pub fn can_read_board(path: &Path) -> bool {
    let name = file_name(path);
    let lower = name.to_lowercase();
    if !lower.ends_with(".json") && !lower.ends_with(".zip") {
        return false;
    }
    std::fs::read(path).ok().is_some_and(|bytes| matches!(find_board_in_stream(&name, &bytes, &mut WxLog::default()), Ok(Some(_))))
}

struct DocumentPcb {
    c_para: Option<BTreeMap<String, String>>,
    layers: Vec<String>,
}

impl DocumentPcb {
    fn from_json(json: &Value) -> Result<DocumentPcb, IoError> {
        let c_para = json_optional_string_map(json.get("c_para"))?;
        let layers = json.get("layers").ok_or_else(|| IoError::new("[json.exception.out_of_range.403] key 'layers' not found"))?;
        let Value::Array(items) = layers else {
            return Err(IoError::new("[json.exception.type_error.302] type must be array"));
        };
        let layers = items
            .iter()
            .map(|item| item.as_str().map(str::to_string))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| IoError::new("[json.exception.type_error.302] type must be string"))?;
        Ok(DocumentPcb { c_para, layers })
    }
}

fn set_copper_layer_count(board: &mut Board, count: i32) {
    let copper = Lset::all_cu();
    board.enabled_layers = board.enabled_layers.without(copper).or(Lset::all_cu_mask(count));
    board.copper_layer_count = count;
}

pub(crate) fn move_board(board: &mut Board, delta: V2) {
    use crate::core::pcb_item::{move_drawing, move_footprint, move_item, move_zone, BoardItem};
    for footprint in &mut board.footprints {
        move_footprint(footprint, delta);
    }
    for drawing in &mut board.drawings {
        move_drawing(drawing, delta);
    }
    for track in &mut board.tracks {
        let mut item = BoardItem::Track(track.clone());
        move_item(&mut item, delta);
        if let BoardItem::Track(moved) = item {
            *track = moved;
        }
    }
    for zone in &mut board.zones {
        move_zone(zone, delta);
    }
    for point in &mut board.points {
        point.pos += delta;
    }
}

pub fn load_board_for_job(path: &Path, log: &mut WxLog) -> Result<Board, IoError> {
    load_board(path, log)
}

pub fn load_board(path: &Path, log: &mut WxLog) -> Result<Board, IoError> {
    let name = file_name(path);
    let bytes = std::fs::read(path).map_err(|error| IoError::new(format!("Unable to read '{name}': {error}")))?;
    let wrap = |error: IoError| IoError::new(format!("Error loading board '{name}': {error}"));
    let (json, doc) = find_board_in_stream(&name, &bytes, log)
        .map_err(wrap)?
        .ok_or_else(|| IoError::new(format!("Unable to find a valid board in '{name}'")))?;
    let pcb_doc = DocumentPcb::from_json(&json).map_err(wrap)?;

    let mut board = Board::default();
    let mut parser = PcbParser::new();
    const INNER_START: i32 = 21;
    const INNER_END: i32 = 52;
    let mut max_layer = INNER_START;
    let mut layer_names: BTreeMap<PcbLayerId, String> = BTreeMap::new();
    for layer_line in &pcb_doc.layers {
        let parts = wx_split(layer_line, '~');
        let layer_id = wx_atoi(at(&parts, 0));
        let layer_name = at(&parts, 1).to_string();
        let enabled = at(&parts, 5) != "false";
        if (INNER_START..=INNER_END).contains(&layer_id) && enabled {
            max_layer = layer_id + 1;
        }
        layer_names.insert(layer_to_ki(at(&parts, 0)), layer_name);
    }
    set_copper_layer_count(&mut board, 2 + max_layer - INNER_START);
    for (layer, name) in &layer_names {
        set_layer_name(&mut board, *layer, name);
    }

    let origin = V2D::new(doc.head.x, doc.head.y);
    let mut footprints: BTreeMap<String, Footprint> = BTreeMap::new();
    let parsed = parser.parse_board(&mut board, origin, &mut footprints, &doc.shape);
    for message in &parser.load_info {
        log.message(message);
    }
    parsed?;

    let outline_bbox = board_edges_bbox(&board);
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
    move_board(&mut board, offset);
    board.design.aux_origin = offset;
    fill_render_caches(&mut board);
    Ok(board)
}

struct LibShape {
    params_root: Vec<String>,
    package_name: String,
    params: BTreeMap<String, String>,
    children: Vec<String>,
}

impl LibShape {
    fn parse(shape: &str) -> Option<LibShape> {
        let replaced = shape.replace("#@$", "\n");
        let mut parts = wx_split(&replaced, '\n');
        if parts.is_empty() {
            return None;
        }
        let params_root = wx_split(&parts.remove(0), '~');
        if at(&params_root, 0) != "LIB" || params_root.len() < 4 {
            return None;
        }
        let mut package_name = format!("Unknown_{}_{}", params_root[1], params_root[2]);
        let mut params = BTreeMap::new();
        for [name, value] in wx_split(&params_root[3], '`').as_chunks().0 {
            if name == "package" {
                package_name.clone_from(value);
            }
            params.insert(name.clone(), value.clone());
        }
        Some(LibShape { params_root, package_name, params, children: parts })
    }
}

fn library_document(path: &Path, log: &mut WxLog, wrap: impl Fn(IoError) -> IoError) -> Result<(Value, Document), IoError> {
    let name = file_name(path);
    let bytes = std::fs::read(path).unwrap_or_default();
    find_board_in_stream(&name, &bytes, log)
        .map_err(wrap)?
        .ok_or_else(|| IoError::new(format!("Unable to find valid footprints in '{name}'")))
}

fn component_package(pcb_doc: DocumentPcb, doc: &Document) -> (String, Option<BTreeMap<String, String>>) {
    let c_para = pcb_doc.c_para.or_else(|| doc.head.c_para.clone());
    let package = c_para.as_ref().and_then(|c_para| c_para.get("package").cloned());
    (package.unwrap_or_else(|| "Unknown_Unknown".to_string()), c_para)
}

pub fn footprint_enumerate(library_path: &Path, log: &mut WxLog) -> Result<Vec<String>, IoError> {
    let name = file_name(library_path);
    let wrap = |error: IoError| IoError::new(format!("Error enumerating footprints in library '{name}': {error}"));
    let (json, doc) = library_document(library_path, log, wrap)?;
    Ok(match doc.head.doc_type {
        DocType::Pcb | DocType::PcbModule => doc.shape.iter().filter_map(|shape| LibShape::parse(shape)).map(|lib| lib.package_name).collect(),
        DocType::PcbComponent => vec![component_package(DocumentPcb::from_json(&json).map_err(wrap)?, &doc).0],
        _ => Vec::new(),
    })
}

pub fn footprint_load(library_path: &Path, footprint_name: &str) -> Result<Option<Footprint>, IoError> {
    let name = file_name(library_path);
    let wrap =
        |error: IoError| IoError::new(format!("Error reading footprint '{footprint_name}' from library '{name}': {error}"));
    let (json, doc) = library_document(library_path, &mut WxLog::default(), wrap)?;
    let mut parser = PcbParser::new();
    let mut footprints = BTreeMap::new();
    let footprint = match doc.head.doc_type {
        DocType::Pcb | DocType::PcbModule => {
            let mut found = None;
            for lib in doc.shape.iter().filter_map(|shape| LibShape::parse(shape)) {
                let origin = V2D::new(convert(&lib.params_root[1])?, convert(&lib.params_root[2])?);
                let orientation = match at(&lib.params_root, 4) {
                    "" => ANGLE_0,
                    text => EdaAngle(convert(text)?),
                };
                let layer = match at(&lib.params_root, 7) {
                    "" => 1,
                    text => convert(text)? as i32,
                };
                if lib.package_name == footprint_name {
                    found = Some(parser.parse_footprint(origin, orientation, layer, None, lib.params, &mut footprints, &lib.children)?);
                    break;
                }
            }
            found
        }
        DocType::PcbComponent => match component_package(DocumentPcb::from_json(&json).map_err(wrap)?, &doc) {
            (package, Some(c_para)) if package == footprint_name => {
                let origin = V2D::new(doc.head.x, doc.head.y);
                Some(parser.parse_footprint(origin, ANGLE_0, 0, None, c_para, &mut footprints, &doc.shape)?)
            }
            _ => None,
        },
        _ => None,
    };
    Ok(footprint.map(place_library_fields))
}

fn place_library_fields(mut footprint: Footprint) -> Footprint {
    for field in footprint.fields.iter_mut().filter(|field| matches!(field.id, FieldId::Reference | FieldId::Value)) {
        field.text.base.pos = V2::default();
        field.text.base.set_text_angle(ANGLE_0);
        field.text.base.visible = true;
    }
    auto_position_fields(&Board::default(), &mut footprint);
    footprint
}
