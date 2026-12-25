// Port of KiCad 10.0.8 pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr.cpp.

use std::fs;
use std::path::Path;

use kelvin_engine::core::Engine;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::library::{LibraryKind};
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::layer::F_CU;
use kelvin_engine::pcb::footprint_flip::flip_footprint;
use kelvin_engine::pcb::{parse_footprint, write_footprint};
use kelvin_engine::sexpr::{prettify, FormatMode};
use prost::Message;
use serde_json::{json, Value};

use super::query::{hex_bytes, Arguments};
use crate::board::{pack_drawing, pack_footprint, pack_zone, unpack_footprint, BoardCtx, Nets};
use crate::kiapi::board::types as bt;
use crate::kiapi::common::ApiResponseStatus;
use crate::utils::KeepClosingPoint;
use crate::server::bad_request;

const FOOTPRINT_EXTENSION: &str = "kicad_mod";

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn footprint_files(library: &Path) -> Option<Vec<(String, std::path::PathBuf)>> {
    let mut files: Vec<(String, std::path::PathBuf)> = fs::read_dir(library)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case(FOOTPRINT_EXTENSION)))
        .filter_map(|path| Some((path.file_stem()?.to_string_lossy().into_owned(), path)))
        .collect();
    files.sort();
    Some(files)
}

fn enumerate(arguments: &Arguments) -> Value {
    let library = arguments.text("path");
    let Some(files) = footprint_files(Path::new(library)) else {
        return json!({ "found": false, "names": [], "errors": [format!("Footprint library '{library}' not found.")] });
    };
    let mut names = Vec::new();
    let mut errors = Vec::new();
    for (name, path) in files {
        match fs::read_to_string(&path).map_err(|error| error.to_string()).and_then(|text| parse_footprint(&text).map(|_| ()).map_err(|error| error.to_string())) {
            Ok(()) => names.push(name),
            Err(error) => errors.push(format!("Unable to read file '{}'\n{error}", path.display())),
        }
    }
    json!({ "found": true, "names": names, "errors": errors })
}

fn load(board: &Board, board_uuid: Kiid, arguments: &Arguments) -> Value {
    let path = Path::new(arguments.text("path")).join(format!("{}.{FOOTPRINT_EXTENSION}", arguments.text("item")));
    let Some(mut footprint) = fs::read_to_string(path).ok().and_then(|text| parse_footprint(&text).ok()) else {
        return json!({ "footprint": null });
    };
    footprint.fpid.library = String::new();
    footprint.fpid.item = arguments.text("item").to_string();
    let ctx = BoardCtx::new(board, board_uuid);
    let mut message = pack_footprint(&ctx, &footprint);
    message.parent = None;
    json!({ "footprint": to_hex(&message.encode_to_vec()), "origin": write_footprint(&footprint) })
}

fn item_ids(footprint: &Footprint) -> Vec<Kiid> {
    let mut ids: Vec<Kiid> = footprint.fields.iter().map(|field| field.text.uuid).collect();
    ids.extend(footprint.pads.iter().map(|pad| pad.uuid));
    ids.extend(footprint.drawings.iter().map(|drawing| drawing.uuid()));
    ids.extend(footprint.zones.iter().map(|zone| zone.uuid));
    ids.extend(footprint.points.iter().map(|point| point.uuid));
    ids
}

fn zone_without_identity(ctx: &BoardCtx, footprint: Kiid, zone: &kelvin_engine::pcb::zone::Zone) -> Vec<u8> {
    let mut message = pack_zone(ctx, zone, Some(footprint));
    message.id = None;
    message.encode_to_vec()
}

fn set_uuid(drawing: &mut Drawing, uuid: Kiid) {
    match drawing {
        Drawing::Shape(shape) => shape.uuid = uuid,
        Drawing::Text(text) => text.uuid = uuid,
        Drawing::Dimension(dimension) => dimension.text.uuid = uuid,
        Drawing::Target(target) => target.uuid = uuid,
        Drawing::TextBox(textbox) => textbox.uuid = uuid,
        Drawing::ReferenceImage(image) => image.uuid = uuid,
        Drawing::Table(table) => table.uuid = uuid,
        Drawing::Barcode(barcode) => barcode.uuid = uuid,
    }
}

fn restore_what_the_message_cannot_carry(ctx: &BoardCtx, footprint: &mut Footprint, base: &Footprint) {
    let uuid = footprint.uuid;
    for (zone, original) in footprint.zones.iter_mut().zip(&base.zones) {
        if zone_without_identity(ctx, uuid, zone) == zone_without_identity(ctx, uuid, original) {
            let zone_uuid = zone.uuid;
            *zone = original.clone();
            zone.uuid = zone_uuid;
        }
    }
    for (drawing, original) in footprint.drawings.iter_mut().zip(&base.drawings) {
        let mut probe = drawing.clone();
        set_uuid(&mut probe, original.uuid());
        if pack_drawing(ctx, &probe, Some(uuid)) == pack_drawing(ctx, original, Some(uuid)) {
            let drawing_uuid = drawing.uuid();
            *drawing = original.clone();
            set_uuid(drawing, drawing_uuid);
        }
    }
    for (model, original) in footprint.models.iter_mut().zip(&base.models) {
        if model.filename == original.filename && model.offset == original.offset && model.scale == original.scale && model.rotation == original.rotation && model.opacity == original.opacity && model.show == original.show {
            *model = original.clone();
        }
    }
    let (own, theirs) = (item_ids(footprint), item_ids(base));
    if own.len() != theirs.len() {
        return;
    }
    footprint.groups = base
        .groups
        .iter()
        .map(|group| {
            let mut group = group.clone();
            group.members = group
                .members
                .iter()
                .filter_map(|member| match theirs.iter().position(|id| id == member) {
                    Some(at) => Some(own[at]),
                    None => base.groups.iter().any(|other| other.uuid == *member).then_some(*member),
                })
                .collect();
            group
        })
        .filter(|group| !group.members.is_empty())
        .collect();
}

fn format(board: &Board, board_uuid: Kiid, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    let bytes = hex_bytes(arguments.text("footprint")).ok_or_else(|| bad_request("the footprint is not hexadecimal"))?;
    let message = bt::FootprintInstance::decode(bytes.as_slice()).map_err(|error| bad_request(format!("the footprint does not decode: {error}")))?;
    let mut names = Vec::new();
    let keep = KeepClosingPoint::new();
    let mut footprint = unpack_footprint(&message, board.copper_layer_count, &mut Nets(&mut names))?.ok_or_else(|| bad_request("the footprint does not unpack"))?;
    drop(keep);
    footprint.set_orientation(Default::default());
    if footprint.layer != F_CU {
        flip_footprint(board, &mut footprint);
    }
    let origin = arguments.text("origin");
    if !origin.is_empty() {
        let base = parse_footprint(origin).map_err(|error| bad_request(format!("the origin footprint does not parse: {error}")))?;
        restore_what_the_message_cannot_carry(&BoardCtx::new(board, board_uuid), &mut footprint, &base);
    }
    Ok(json!({ "text": write_footprint(&footprint) }))
}

fn nicknames(engine: &Engine) -> Value {
    json!({ "names": engine.libraries().rows(LibraryKind::Footprint).iter().filter(|row| !row.disabled).map(|row| row.nickname.clone()).collect::<Vec<_>>() })
}

fn nickname_footprints(engine: &Engine, arguments: &Arguments) -> Value {
    let nickname = arguments.text("nickname");
    let row = engine.libraries().rows(LibraryKind::Footprint).iter().find(|row| !row.disabled && row.nickname == nickname);
    let names: Vec<String> = row.and_then(|row| footprint_files(&row.path)).map_or_else(Vec::new, |files| files.into_iter().map(|(name, _)| name).collect());
    json!({ "names": names })
}

pub(super) fn answer(engine: &Engine, board: &Board, board_uuid: Kiid, name: &str, arguments: &Arguments) -> Result<Value, ApiResponseStatus> {
    Ok(match name {
        "library.nicknames" => nicknames(engine),
        "library.nickname_footprints" => nickname_footprints(engine, arguments),
        "library.footprints" => enumerate(arguments),
        "library.footprint_load" => load(board, board_uuid, arguments),
        "library.footprint_format" => format(board, board_uuid, arguments)?,
        "library.prettify" => json!({ "text": prettify(arguments.text("text"), FormatMode::Normal) }),
        _ => return Err(bad_request(format!("unknown query {name}"))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOOTPRINT: &str = "(footprint \"R_Test\" (version 20260206) (generator \"pcbnew\") (layer \"F.Cu\") (at 0 0) (pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\" \"F.Mask\" \"F.Paste\")) (pad \"2\" smd rect (at 1 0) (size 1 1) (layers \"F.Cu\" \"F.Mask\" \"F.Paste\")))";

    fn without_uuids(text: &str) -> String {
        text.lines().filter(|line| !line.contains("(uuid ")).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn a_library_footprint_loads_and_formats_back_to_the_same_text() {
        let directory = crate::tests::scratch("library-query");
        fs::write(directory.join("R_Test.kicad_mod"), FOOTPRINT).expect("the footprint is written");
        let board = Board::default();
        let path = directory.to_string_lossy().into_owned();

        let listing = enumerate(&Arguments(json!({ "path": path })));
        assert_eq!(listing["names"], json!(["R_Test"]));

        let loaded = load(&board, Kiid::random(), &Arguments(json!({ "path": path, "item": "R_Test" })));
        let hex = loaded["footprint"].as_str().expect("the footprint loads").to_string();
        let formatted = format(&board, Kiid::random(), &Arguments(json!({ "footprint": hex }))).expect("the footprint formats");
        let expected = write_footprint(&parse_footprint(FOOTPRINT).expect("the footprint parses"));
        assert_eq!(without_uuids(formatted["text"].as_str().expect("text")), without_uuids(&expected));
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_bad_origin_argument_is_a_bad_request() {
        let directory = crate::tests::scratch("library-query-origin");
        fs::write(directory.join("R_Test.kicad_mod"), FOOTPRINT).expect("the footprint is written");
        let board = Board::default();
        let path = directory.to_string_lossy().into_owned();
        let loaded = load(&board, Kiid::random(), &Arguments(json!({ "path": path, "item": "R_Test" })));
        let hex = loaded["footprint"].as_str().expect("the footprint loads").to_string();
        let error = format(&board, Kiid::random(), &Arguments(json!({ "footprint": hex, "origin": "not a footprint" }))).expect_err("a bad origin is an error, not a silent skip");
        assert_eq!(error.status, crate::kiapi::common::ApiStatusCode::AsBadRequest as i32);
        assert!(error.error_message.starts_with("the origin footprint does not parse: "), "{}", error.error_message);
        let _ = fs::remove_dir_all(&directory);
    }
}
