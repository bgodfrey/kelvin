// Port of KiCad 10.0.8 qa/tests/pcbnew/pcb_io/allegro/test_allegro_boards.cpp (the header, block, import and expectation tests of board_data_registry.json), qa/tests/pcbnew/pcb_io/allegro/test_block_additional.cpp (additionalBlockTests, additionalDbObjTests) and qa/pcbnew_utils/board_expectations.cpp (net, netclass, layers and item expectations).

use std::path::PathBuf;
use std::sync::OnceLock;

use serde_json::Value;

use crate::import::common::wx_log::WxLog;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::layer::{F_CU, Lset};
use crate::pcb::net_settings::NetSettings;
use crate::pcb::pad::Pad;
use crate::pcb::padstack::PadShape;
use crate::pcb::shape::{Shape, ShapeType};
use crate::pcb::track::{BoardTrack, Track, Via, ViaType};
use crate::pcb::units::{ki_round, mm_to_iu};

use super::block_types::{Block, Data, pad_type};
use super::blocks::{BlockParser, Parsed};
use super::stream::FileStream;
use super::structs::FmtVer;
use super::tests::{board_path, cached};

fn strip_comments(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let (mut index, mut in_string) = (0, false);
    while index < chars.len() {
        let c = chars[index];
        if in_string {
            out.push(c);
            if c == '\\' && index + 1 < chars.len() {
                out.push(chars[index + 1]);
                index += 2;
                continue;
            }
            in_string = c != '"';
            index += 1;
            continue;
        }
        match (c, chars.get(index + 1)) {
            ('"', _) => {
                in_string = true;
                out.push(c);
                index += 1;
            }
            ('/', Some('/')) => {
                while index < chars.len() && chars[index] != '\n' {
                    index += 1;
                }
            }
            ('/', Some('*')) => {
                index += 2;
                while index + 1 < chars.len() && !(chars[index] == '*' && chars[index + 1] == '/') {
                    index += 1;
                }
                index += 2;
            }
            _ => {
                out.push(c);
                index += 1;
            }
        }
    }
    out
}

fn registry() -> &'static Value {
    static REGISTRY: OnceLock<Value> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let text = std::fs::read_to_string(board_path("board_data_registry.json")).expect("the registry is read");
        serde_json::from_str(&strip_comments(&text)).expect("the registry is valid JSON")
    })
}

fn registry_boards() -> Vec<(&'static str, &'static Value)> {
    registry()["boards"].as_object().expect("the registry has a boards object").iter().map(|(name, entry)| (name.as_str(), entry)).collect()
}

fn board_directory(name: &str) -> PathBuf {
    board_path(name)
}

fn format_version(text: &str) -> Option<FmtVer> {
    Some(match text {
        "16.0" => FmtVer::V160,
        "16.2" => FmtVer::V162,
        "16.4" => FmtVer::V164,
        "16.5" => FmtVer::V165,
        "16.6" => FmtVer::V166,
        "17.2" => FmtVer::V172,
        "17.4" => FmtVer::V174,
        "17.5" => FmtVer::V175,
        "18.0" => FmtVer::V180,
        _ => return None,
    })
}

fn parse_integer(text: &str) -> usize {
    let text = text.trim();
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => usize::from_str_radix(hex, 16).expect("a hexadecimal number"),
        None => text.parse().expect("a decimal number"),
    }
}

fn block_type_of(entry: &Value) -> u8 {
    let value = &entry["type"];
    let number = match value {
        Value::Number(number) => number.as_u64().expect("an unsigned block type") as usize,
        Value::String(text) => parse_integer(text),
        _ => panic!("a block test needs a type"),
    };
    u8::try_from(number).expect("the block type fits a byte")
}

fn block_data_name(block_type: u8, offset: usize) -> String {
    format!("0x{block_type:02x}_0x{offset:08x}.bin")
}

fn skipped(entry: &Value) -> bool {
    entry["skip"].as_bool().unwrap_or(false)
}

fn parse_registered_block(board: &str, block_type: u8, offset: usize) -> (Block, Vec<u8>, FmtVer) {
    let version = registry()["boards"][board]["formatVersion"].as_str().and_then(format_version).unwrap_or(FmtVer::PreV16);
    let data = std::fs::read(board_directory(board).join(block_data_name(block_type, offset))).unwrap_or_else(|error| panic!("{board} {block_type:#04x} {offset:#x}: {error}"));
    let mut stream = FileStream::new(&data);
    let parsed = BlockParser { stream: &mut stream, ver: version, x27_end: 0 }.parse_block().unwrap_or_else(|error| panic!("{board} {block_type:#04x} {offset:#x}: {error}"));
    let Parsed::Block(block) = parsed else { panic!("{board} {block_type:#04x} {offset:#x}: the data is not a block") };
    assert_eq!(block.block_type, block_type, "{board} {offset:#x}");
    assert_eq!(stream.position(), data.len(), "{board} {block_type:#04x} {offset:#x}");
    (*block, data, version)
}

fn read_u32_at(data: &[u8], position: usize) -> u32 {
    u32::from_le_bytes(data[position..position + 4].try_into().expect("four bytes"))
}

struct SlotFields {
    slot_name: u32,
    device_type: String,
    next: u32,
    pointer_0x06: u32,
    pointer_0x11: u32,
}

fn slot_fields(data: &[u8], version: FmtVer) -> SlotFields {
    let slot_name = read_u32_at(data, 8);
    let mut position = 12;
    if version >= FmtVer::V174 {
        position += 4;
    }
    let raw = &data[position..position + 32];
    let device_type = String::from_utf8_lossy(&raw[..raw.iter().position(|byte| *byte == 0).unwrap_or(raw.len())]).into_owned();
    position += 32;
    let next = read_u32_at(data, position);
    SlotFields { slot_name, device_type, next, pointer_0x06: read_u32_at(data, position + 4), pointer_0x11: read_u32_at(data, position + 8) }
}

fn padstack_of(block: &Block) -> &super::block_types::Padstack {
    let Data::Padstack(padstack) = &block.data else { panic!("block {:#x} is not a padstack", block.key) };
    padstack
}

fn run_additional_block_test(board: &str, offset: usize, block: &Block, data: &[u8], version: FmtVer) {
    match (board, offset) {
        ("Olympus_15061-1b_v165", 0x0131553c) => {
            assert_eq!(block.block_type, 0x20);
            assert_eq!(u16::from_le_bytes([data[2], data[3]]), 0x0507);
            assert_eq!(block.key, 0x812AB498);
            assert_eq!(block.next, 0x824DF8F0);
        }
        ("BeagleBone_Black_RevC", 0x0000c8b8) => {
            assert_eq!(block.block_type, 0x0f);
            let slot = slot_fields(data, version);
            assert_eq!(block.key, 0xbf0);
            assert_eq!(slot.pointer_0x06, 0xb91);
            assert_eq!(block.next, 0xb91);
            assert_eq!(slot.next, 0xb91);
            assert_eq!(slot.slot_name, 0x2ba);
            assert_eq!(slot.pointer_0x11, 0x060aa);
            assert_eq!(slot.device_type, "RES_10K_1/16W_1%_0402_402_10K,1");
        }
        ("OpenBreath_encoder_v174", 0x00001c3c) => {
            assert_eq!(block.block_type, 0x0f);
            let slot = slot_fields(data, version);
            assert_eq!(block.key, 0x12d);
            assert_eq!(slot.pointer_0x06, 0x126);
            assert_eq!(block.next, 0x126);
            assert_eq!(slot.slot_name, 0x87);
            assert_eq!(slot.pointer_0x11, 0x264);
            assert_eq!(slot.device_type, "AM4096");
        }
        ("parallella_v163", 0x000368c8) => {
            let padstack = padstack_of(block);
            assert_eq!(block.key, 0x0acda700);
            assert_eq!(padstack.layer_count, 1);
            assert_eq!(padstack.components.len(), 10 + 3);
        }
        ("parallella_v163", 0x0002cc08) => {
            let padstack = padstack_of(block);
            assert_eq!(block.key, 0x0acd0920);
            assert_eq!(padstack.drill_char_16x, Some(b'L'));
            assert!(!padstack.plated);
        }
        ("parallella_v163", 0x0002e168) => {
            let padstack = padstack_of(block);
            assert_eq!(block.key, 0x0acd1ea0);
            assert_eq!(padstack.drill_size, 2559);
            assert_eq!(padstack.slot_x, 2559);
            assert_eq!(padstack.slot_y, 6693);
            assert!(padstack.plated);
        }
        ("BeagleBone_Black_RevC", 0x0007c420) => {
            let padstack = padstack_of(block);
            assert_eq!(block.key, 0x1421);
            assert_eq!(padstack.layer_count, 6);
            assert_eq!(padstack.drill_size, 4000);
            assert_eq!(padstack.slot_x, 12000);
            assert_eq!(padstack.slot_y, 4000);
            assert!(padstack.plated);
        }
        ("BeagleBone-AI", 0x00047f44) => {
            let padstack = padstack_of(block);
            assert_eq!(block.key, 0x1fda);
            assert_eq!(padstack.layer_count, 12);
            assert_eq!(padstack.drill_size, 125000);
            assert_eq!(padstack.components.len(), 21 + 4 * 12);
            assert_eq!(padstack.components[0].kind, pad_type::RECTANGLE);
            assert_eq!(padstack.components[0].w, 244000);
            assert_eq!(padstack.components[0].h, 244000);
            assert!(padstack.plated);
        }
        ("CutiePi_V2_3_v166", 0x0001ef8c) => {
            let padstack = padstack_of(block);
            assert_eq!(block.key, 0x0bfa9588);
            assert_eq!(padstack.layer_count, 6);
            assert_eq!(padstack.drill_size, 133858);
            assert_eq!(padstack.components.len(), 11 + 3 * 6);
            assert_eq!(padstack.components[0].kind, pad_type::CIRCLE);
            assert_eq!(padstack.components[0].w, 275591);
            assert_eq!(padstack.components[0].h, 275591);
            assert!(!padstack.plated);
        }
        ("MIMXRT1170_EVKB", 0x00cce25c) => {
            assert_eq!(block.block_type, 0x36);
            let Data::DefTable(table) = &block.data else { panic!("the block is not a definition table") };
            assert_eq!(table.code, 0x05);
        }
        _ => panic!("No additional test defined for the block {board} {offset:#x}"),
    }
}

#[test]
fn every_registered_block_parses_to_its_end_and_passes_its_additional_test() {
    let mut run = 0;
    let mut additional = 0;
    for (name, entry) in registry_boards() {
        let Some(blocks) = entry.get("blocks").and_then(Value::as_array) else { continue };
        for block_entry in blocks {
            if skipped(block_entry) {
                continue;
            }
            let block_type = block_type_of(block_entry);
            let offset = parse_integer(block_entry["offset"].as_str().expect("a block test needs an offset"));
            let (block, data, version) = parse_registered_block(name, block_type, offset);
            if block_entry["extraBlockTest"].as_bool().unwrap_or(false) {
                run_additional_block_test(name, offset, &block, &data, version);
                additional += 1;
            }
            run += 1;
        }
    }
    assert_eq!(run, 12);
    assert_eq!(additional, 10);
}

#[test]
fn every_registered_board_with_a_board_file_loads_without_errors_and_the_unreadable_one_is_refused() {
    let mut loaded = 0;
    for (name, entry) in registry_boards() {
        let Some(file) = entry["boardFile"].as_str() else { continue };
        let path = board_directory(name).join(file);
        assert!(path.exists(), "{name}: {}", path.display());
        if entry["expectLoadFailure"].as_bool().unwrap_or(false) {
            assert!(super::load_board_file(&path, &mut WxLog::default()).is_err(), "{name}");
            continue;
        }
        let file_name = path.file_name().expect("a file name").to_string_lossy().into_owned();
        let errors = cached().error_counts.get(&file_name).unwrap_or_else(|| panic!("{name}: the board did not load"));
        assert_eq!(*errors, 0, "{name}");
        loaded += 1;
    }
    assert_eq!(loaded, 14);
}

struct Scalar {
    min: Option<i64>,
    max: Option<i64>,
}

fn dimension_in_nanometers(text: &str) -> i64 {
    let text = text.trim();
    let split = text.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(text.len());
    let value: f64 = text[..split].trim().parse().unwrap_or_else(|_| panic!("a number in {text:?}"));
    let scale = match text[split..].trim() {
        "" | "mm" => 1_000_000.0,
        "mil" | "mils" => 25_400.0,
        "in" | "inch" | "inches" => 25_400_000.0,
        unit => panic!("unknown unit {unit:?}"),
    };
    i64::from(ki_round(value * scale))
}

fn bound(value: &Value, dimension: bool) -> i64 {
    match value {
        Value::Number(number) if number.is_i64() => {
            let raw = number.as_i64().expect("an integer");
            if dimension { i64::from(mm_to_iu(raw as f64)) } else { raw }
        }
        Value::Number(number) => {
            assert!(dimension, "a float is not valid for a count");
            i64::from(mm_to_iu(number.as_f64().expect("a float")))
        }
        Value::String(text) => {
            assert!(dimension, "a string is not valid for a count");
            dimension_in_nanometers(text)
        }
        _ => panic!("invalid scalar constraint value {value}"),
    }
}

fn scalar(value: &Value, dimension: bool) -> Scalar {
    if let Some(object) = value.as_object() {
        if let Some(exact) = object.get("exact") {
            let exact = bound(exact, dimension);
            return Scalar { min: Some(exact), max: Some(exact) };
        }
        let min = object.get("min").map(|value| bound(value, dimension));
        let max = object.get("max").map(|value| bound(value, dimension));
        assert!(min.is_some() || max.is_some(), "a scalar constraint object needs min, max or exact: {value}");
        return Scalar { min, max };
    }
    let exact = bound(value, dimension);
    Scalar { min: Some(exact), max: Some(exact) }
}

fn constraint_failure(constraint: &Scalar, actual: i64) -> Option<String> {
    if constraint.min.is_some_and(|min| actual < min) || constraint.max.is_some_and(|max| actual > max) {
        Some(format!("{actual} is outside {:?}..{:?}", constraint.min, constraint.max))
    } else {
        None
    }
}

fn glob_matches(name: &str, pattern: &str) -> bool {
    fn matches(name: &[char], pattern: &[char]) -> bool {
        match pattern.split_first() {
            None => name.is_empty(),
            Some(('*', rest)) => (0..=name.len()).any(|skip| matches(&name[skip..], rest)),
            Some(('?', rest)) => !name.is_empty() && matches(&name[1..], rest),
            Some((c, rest)) => name.first() == Some(c) && matches(&name[1..], rest),
        }
    }
    matches(&name.chars().collect::<Vec<_>>(), &pattern.chars().collect::<Vec<_>>())
}

fn string_array(value: &Value) -> Vec<String> {
    match value {
        Value::String(text) => vec![text.clone()],
        Value::Array(entries) => entries.iter().map(|entry| entry.as_str().expect("a string").to_string()).collect(),
        _ => panic!("a string or an array of strings is expected"),
    }
}

fn net_failures(board: &Board, expectation: &Value) -> Vec<String> {
    let patterns = expectation.get("name").map(string_array).unwrap_or_default();
    let count = expectation.get("count").map(|count| scalar(count, false));
    assert!(count.is_some() || !patterns.is_empty(), "a net expectation needs a count or a name pattern");
    let matching: Vec<&String> = board.nets.iter().filter(|net| patterns.is_empty() || patterns.iter().any(|pattern| glob_matches(net, pattern))).collect();
    let mut failures = Vec::new();
    match &count {
        Some(count) => failures.extend(constraint_failure(count, matching.len() as i64).map(|failure| format!("net count: {failure}"))),
        None => {
            for pattern in &patterns {
                if !matching.iter().any(|net| glob_matches(net, pattern)) {
                    failures.push(format!("no net matches {pattern:?}"));
                }
            }
        }
    }
    failures
}

fn netclass_failures(board: &Board, expectation: &Value) -> Vec<String> {
    let settings = NetSettings::load(None, &board.legacy);
    let patterns = expectation.get("name").map(string_array).unwrap_or_default();
    let count = expectation.get("count").map(|count| scalar(count, false));
    let mut failures = Vec::new();
    if count.is_some() && patterns.is_empty() {
        failures.extend(constraint_failure(count.as_ref().expect("a count"), settings.net_classes.len() as i64).map(|failure| format!("net class count: {failure}")));
        return failures;
    }
    let matching: Vec<&crate::pcb::netclass::NetClass> = settings
        .net_classes
        .iter()
        .filter(|(name, _)| patterns.is_empty() || patterns.iter().any(|pattern| glob_matches(name, pattern)))
        .map(|(_, netclass)| netclass)
        .collect();
    match &count {
        Some(count) => failures.extend(constraint_failure(count, matching.len() as i64).map(|failure| format!("net class count: {failure}"))),
        None => {
            for pattern in &patterns {
                if !matching.iter().any(|netclass| glob_matches(&netclass.name(), pattern)) {
                    failures.push(format!("no net class matches {pattern:?}"));
                }
            }
        }
    }
    let dimensions: [(&str, fn(&crate::pcb::netclass::NetClass) -> &crate::pcb::netclass::Param); 4] = [
        ("trackWidth", |netclass| &netclass.track_width),
        ("clearance", |netclass| &netclass.clearance),
        ("dpGap", |netclass| &netclass.diff_pair_gap),
        ("dpWidth", |netclass| &netclass.diff_pair_width),
    ];
    for netclass in &matching {
        for (key, parameter) in dimensions {
            let Some(expected) = expectation.get(key) else { continue };
            let parameter = parameter(netclass);
            if !parameter.has() {
                failures.push(format!("net class {}: {key} is not set", netclass.name()));
                continue;
            }
            failures.extend(constraint_failure(&scalar(expected, true), i64::from(parameter.get())).map(|failure| format!("net class {}: {key} {failure}", netclass.name())));
        }
    }
    if let Some(expected) = expectation.get("netCount") {
        let mut assigned: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
        for (pattern, netclass) in settings.loaded().pattern_assignments {
            assigned.insert(pattern, netclass);
        }
        let matching_nets = board.nets.iter().skip(1).filter(|net| assigned.get(*net).is_some_and(|assigned| matching.iter().any(|netclass| netclass.name() == *assigned))).count();
        failures.extend(constraint_failure(&scalar(expected, false), matching_nets as i64).map(|failure| format!("matching net count: {failure}")));
    }
    failures
}

fn layer_failures(board: &Board, expectation: &Value) -> Vec<String> {
    let names = expectation.get("cuNames").map(string_array).unwrap_or_default();
    let count = match expectation.get("cuCount") {
        Some(count) => Some(scalar(count, false)),
        None if !names.is_empty() => Some(Scalar { min: Some(names.len() as i64), max: Some(names.len() as i64) }),
        None => None,
    };
    let mut failures = Vec::new();
    if let Some(count) = &count {
        failures.extend(constraint_failure(count, i64::from(board.copper_layer_count)).map(|failure| format!("copper layer count: {failure}")));
    }
    if !names.is_empty() {
        let actual: Vec<String> = board.enabled_layers.and(Lset::all_cu()).seq().map(|layer| board.layer_name(layer)).collect();
        if actual != names {
            failures.push(format!("copper layer names {actual:?} differ from {names:?}"));
        }
    }
    failures
}

#[derive(Clone, Copy)]
enum Item<'a> {
    Track(&'a Track),
    Via(&'a Via),
    Shape(&'a Shape),
    Footprint(&'a Footprint),
    Pad(&'a Pad, &'a Footprint),
}

enum Property {
    Number(f64),
    Text(String),
}

fn shape_center(shape: &Shape) -> (i32, i32) {
    let base = &shape.base;
    match base.shape {
        ShapeType::Arc => (base.arc_center.x, base.arc_center.y),
        ShapeType::Circle => (base.start.x, base.start.y),
        _ => ((base.start.x.wrapping_add(base.end.x)) / 2, (base.start.y.wrapping_add(base.end.y)) / 2),
    }
}

fn pad_shape_name(shape: PadShape) -> &'static str {
    match shape {
        PadShape::Circle => "Circle",
        PadShape::Rectangle => "Rectangle",
        PadShape::Oval => "Oval",
        PadShape::Trapezoid => "Trapezoid",
        PadShape::RoundRect => "Rounded rectangle",
        PadShape::ChamferedRect => "Chamfered rectangle",
        PadShape::Custom => "Custom",
    }
}

fn shape_name(shape: ShapeType) -> &'static str {
    match shape {
        ShapeType::Segment => "Segment",
        ShapeType::Rectangle => "Rectangle",
        ShapeType::Arc => "Arc",
        ShapeType::Circle => "Circle",
        ShapeType::Poly => "Polygon",
        ShapeType::Bezier => "Bezier",
        ShapeType::Ellipse => "Ellipse",
        ShapeType::EllipseArc => "EllipseArc",
    }
}

fn property(item: Item, name: &str) -> Property {
    let name = name.to_ascii_lowercase();
    match (item, name.as_str()) {
        (Item::Track(track), "width") => Property::Number(f64::from(track.width)),
        (Item::Via(via), "diameter" | "width") => Property::Number(f64::from(via.padstack.copper_layer(F_CU).shape.size.x)),
        (Item::Via(via), "hole") => Property::Number(f64::from(via.padstack.drill.size.x)),
        (Item::Via(via), "via_type") => Property::Text(
            match via.via_type {
                ViaType::Through => "Through",
                ViaType::Blind => "Blind",
                ViaType::Buried => "Buried",
                ViaType::Micro => "Micro",
            }
            .to_string(),
        ),
        (Item::Shape(shape), "radius") => Property::Number(f64::from(shape.base.radius())),
        (Item::Shape(shape), "center_x") => Property::Number(f64::from(shape_center(shape).0)),
        (Item::Shape(shape), "center_y") => Property::Number(f64::from(shape_center(shape).1)),
        (Item::Shape(shape), "shape") => Property::Text(shape_name(shape.base.shape).to_string()),
        (Item::Pad(pad, _), "pad_shape") => Property::Text(pad_shape_name(pad.shape(F_CU)).to_string()),
        (Item::Pad(pad, _), "position_x") => Property::Number(f64::from(pad.pos.x)),
        (Item::Pad(pad, _), "position_y") => Property::Number(f64::from(pad.pos.y)),
        (Item::Pad(pad, _), "pad_number") => Property::Text(pad.number.clone()),
        (Item::Footprint(footprint), "reference") => Property::Text(footprint.reference().to_string()),
        _ => panic!("the item has no property {name:?}"),
    }
}

fn clause_holds(item: Item, clause: &str) -> bool {
    let clause = clause.trim();
    let rest = clause.strip_prefix("A.").unwrap_or_else(|| panic!("an expression clause starts with A.: {clause:?}"));
    let name_end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).expect("an operator follows the property name");
    let name = &rest[..name_end];
    let rest = rest[name_end..].trim_start();
    let operator_end = rest.find(|c: char| !"=!<>".contains(c)).expect("a value follows the operator");
    let operator = &rest[..operator_end];
    let literal = rest[operator_end..].trim();
    let ordering = match (property(item, name), literal.strip_prefix('\'')) {
        (Property::Text(text), Some(quoted)) => text.as_str().cmp(quoted.strip_suffix('\'').expect("a closed string literal")),
        (Property::Number(number), None) => number.partial_cmp(&(dimension_in_nanometers(literal) as f64)).expect("comparable numbers"),
        _ => panic!("the property {name:?} and the literal {literal:?} differ in type"),
    };
    match operator {
        "==" => ordering.is_eq(),
        "!=" => ordering.is_ne(),
        "<" => ordering.is_lt(),
        "<=" => ordering.is_le(),
        ">" => ordering.is_gt(),
        ">=" => ordering.is_ge(),
        _ => panic!("unknown operator {operator:?}"),
    }
}

fn expression_holds(item: Item, expression: &str) -> bool {
    expression.split("&&").all(|clause| clause_holds(item, clause))
}

fn collect_items<'a>(board: &'a Board, item_type: &str) -> Vec<Item<'a>> {
    match item_type {
        "track" => board.tracks.iter().filter_map(|item| if let BoardTrack::Track(track) = item { Some(Item::Track(track)) } else { None }).collect(),
        "via" => board.tracks.iter().filter_map(|item| if let BoardTrack::Via(via) = item { Some(Item::Via(via)) } else { None }).collect(),
        "footprint" => board.footprints.iter().map(|footprint| Item::Footprint(footprint)).collect(),
        "board_graphic" => board.drawings.iter().filter_map(|drawing| if let Drawing::Shape(shape) = drawing { Some(Item::Shape(shape)) } else { None }).collect(),
        "pad" => board.footprints.iter().flat_map(|footprint| footprint.pads.iter().map(move |pad| Item::Pad(pad, footprint))).collect(),
        other => panic!("no registered expectation uses the item type {other:?}"),
    }
}

fn item_failures(board: &Board, expectation: &Value) -> Vec<String> {
    let item_type = expectation["itemType"].as_str().expect("an item expectation needs an itemType");
    let expression = expectation.get("expr").map(|expression| expression.as_str().expect("an expression string"));
    let parent_expression = expectation.get("parentExpr").map(|expression| expression.as_str().expect("a parent expression string"));
    let mut failures = Vec::new();
    let mut matches = 0;
    for item in collect_items(board, item_type) {
        if expression.is_some_and(|expression| !expression_holds(item, expression)) {
            continue;
        }
        matches += 1;
        if let (Some(parent_expression), Item::Pad(_, footprint)) = (parent_expression, item) {
            if !expression_holds(Item::Footprint(footprint), parent_expression) {
                failures.push(format!("the parent {} does not satisfy {parent_expression}", footprint.reference()));
            }
        }
    }
    match expectation.get("count") {
        Some(count) => failures.extend(constraint_failure(&scalar(count, false), matches).map(|failure| format!("{item_type} matches: {failure}"))),
        None if matches == 0 => failures.push(format!("no {item_type} matched")),
        None => {}
    }
    failures
}

#[test]
#[ignore = "release: every registered board expectation holds"]
fn every_registered_board_expectation_holds() {
    let mut run = 0;
    let mut failures = Vec::new();
    for (name, entry) in registry_boards() {
        let Some(expectations) = entry.get("boardExpectations").and_then(Value::as_array) else { continue };
        let file = entry["boardFile"].as_str().unwrap_or_else(|| panic!("{name}: expectations need a boardFile"));
        let file_name = board_directory(name).join(file).file_name().expect("a file name").to_string_lossy().into_owned();
        let board = &cached().boards.iter().find(|(cached_name, _)| *cached_name == file_name).unwrap_or_else(|| panic!("{name}: the board did not load")).1;
        for (index, expectation) in expectations.iter().enumerate() {
            if skipped(expectation) {
                continue;
            }
            let kind = expectation["type"].as_str().unwrap_or_else(|| panic!("{name}[{index}]: an expectation needs a type"));
            let found = match kind {
                "net" => net_failures(board, expectation),
                "netclass" => netclass_failures(board, expectation),
                "layers" => layer_failures(board, expectation),
                "item" => item_failures(board, expectation),
                other => panic!("{name}[{index}]: unsupported expectation type {other:?}"),
            };
            failures.extend(found.into_iter().map(|failure| format!("{name}[{index}] {kind}: {failure}")));
            run += 1;
        }
    }
    assert!(failures.is_empty(), "{} failures:\n{}", failures.len(), failures.join("\n"));
    assert_eq!(run, 27);
}
