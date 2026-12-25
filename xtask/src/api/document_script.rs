use std::fs;
use std::path::Path;

use kelvin_api::kiapi::board::commands as bc;
use kelvin_api::kiapi::common::commands as cmd;
use kelvin_api::kiapi::common::types as ct;
use kelvin_api::kiapi::common::{ApiResponse, ApiStatusCode};
use kelvin_api::server::ApiServer;
use kelvin_engine::core::Engine;
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::{parse_board, write_board};
use prost::Message;

use super::common_script::other_board;
use super::{error, ok, request, Tally};

const DOCUMENT_BOARD_LIMIT: u64 = 300_000;

fn counts(board: &kelvin_engine::pcb::board::Board) -> [usize; 5] {
    [board.footprints.len(), board.tracks.len(), board.zones.len(), board.drawings.len(), board.nets.len()]
}

pub fn run(tally: &mut Tally, name: &str, copy: &Path, scratch: &Path) {
    if fs::metadata(copy).map_or(u64::MAX, |meta| meta.len()) > DOCUMENT_BOARD_LIMIT {
        return;
    }
    let _ = fs::remove_dir_all(scratch);
    fs::create_dir_all(scratch).expect("the scratch directory is created");
    let board_file = scratch.join(copy.file_name().expect("a board file"));
    for extension in ["kicad_pcb", "kicad_pro", "kicad_prl", "kicad_dru"] {
        let source = copy.with_extension(extension);
        if source.exists() {
            fs::copy(&source, board_file.with_extension(extension)).expect("the board files are copied");
        }
    }
    let Ok(engine) = Engine::open(&board_file) else { return };
    let mut api = ApiServer::new(engine);
    let token = api.token().to_string();
    let document = ct::DocumentSpecifier {
        r#type: ct::DocumentType::DoctypePcb as i32,
        project: None,
        identifier: Some(ct::document_specifier::Identifier::BoardFilename(board_file.file_name().expect("a board file").to_string_lossy().into_owned())),
    };
    let other = other_board(&document);
    let missing = "the requested document other.kicad_pcb is not open";
    let original = api.engine.design().board.as_ref().map(|(_, board)| write_board(board)).unwrap_or_default();

    let save_string = |document: &ct::DocumentSpecifier| request(&token, &cmd::SaveDocumentToString { document: Some(document.clone()) });
    let response = api.handle(1, &save_string(&document));
    let contents = ApiResponse::decode(response.as_slice())
        .ok()
        .and_then(|response| response.message)
        .and_then(|any| kelvin_api::utils::unpack_any::<cmd::SavedDocumentResponse>(&any))
        .map(|saved| (saved.document == Some(document.clone()), saved.contents));
    let reparsed = contents.as_ref().and_then(|(_, text)| parse_board(text).ok()).map(|board| counts(&board));
    let held = api.engine.design().board.as_ref().map(|(_, board)| counts(board));
    tally.check(name, "SaveDocumentToString (document echoed)", contents.as_ref().is_some_and(|(echoed, _)| *echoed), || "the document differs".to_string());
    tally.check(
        name,
        "SaveDocumentToString (header)",
        contents.as_ref().is_some_and(|(_, text)| {
            let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
            flat.starts_with("(kicad_pcb (version ") && flat.contains("(generator \"pcbnew\") (generator_version ")
        }),
        || "the text does not start with the board header".to_string(),
    );
    tally.check(name, "SaveDocumentToString (parses back to the same item counts)", reparsed.is_some() && reparsed == held, || format!("parsed {reparsed:?}, board {held:?}"));
    let response = api.handle(1, &save_string(&other));
    tally.response(name, "SaveDocumentToString (other board)", &response, &error(&token, ApiStatusCode::AsBadRequest, missing));

    let parse = |document: &ct::DocumentSpecifier| request(&token, &cmd::ParseAndCreateItemsFromString { document: Some(document.clone()), contents: "(footprint \"x\")".to_string() });
    tally.response(name, "ParseAndCreateItemsFromString", &api.handle(1, &parse(&document)), &ok(&token, &cmd::CreateItemsResponse::default()));
    tally.response(name, "ParseAndCreateItemsFromString (other board)", &api.handle(1, &parse(&other)), &error(&token, ApiStatusCode::AsBadRequest, missing));

    let copies = scratch.join("copies");
    fs::create_dir_all(&copies).expect("the copy directory is created");
    let save_copy = |document: &ct::DocumentSpecifier, path: &str, options: Option<cmd::SaveOptions>| {
        request(&token, &cmd::SaveCopyOfDocument { document: Some(document.clone()), path: path.to_string(), options })
    };
    let target = copies.join("copy.kicad_pcb");
    let shown = |path: &Path| path.display().to_string();
    let response = api.handle(1, &save_copy(&document, &shown(&target), None));
    tally.response(name, "SaveCopyOfDocument", &response, &ok(&token, &()));
    let written = fs::read_to_string(&target).unwrap_or_default();
    tally.check(name, "SaveCopyOfDocument (board file, text mode: CRLF on Windows)", written.replace("\r\n", "\n") == original.replace("\r\n", "\n"), || "the copied board differs from the board".to_string());
    let source_project = board_file.with_extension("kicad_pro");
    if source_project.exists() {
        let project = fs::read_to_string(target.with_extension("kicad_pro")).ok().and_then(|text| kelvin_engine::project::project_file::ProjectFile::parse(&text).ok());
        let source_stem = source_project.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        let original_project = fs::read_to_string(&source_project).ok().and_then(|text| kelvin_engine::project::project_file::ProjectFile::parse(&text).ok());
        let verdict = match (project, original_project) {
            (Some(copied), Some(mut source)) => {
                source.migrate();
                source.complete_for_save(&source_stem);
                source.set("meta.filename", serde_json::json!(format!("{source_stem}.kicad_pro")));
                let filename = copied.get("meta.filename").and_then(|value| value.as_str().map(String::from));
                if filename.as_deref() != source_project.file_name().and_then(|name| name.to_str()) {
                    Err(format!("the copy is named {filename:?}: KiCad writes the name of the project that is open"))
                } else if copied.write() == source.write() {
                    Ok(())
                } else {
                    Err(super::first_line_difference(&source.write(), &copied.write()))
                }
            }
            _ => Err("a project file does not parse".to_string()),
        };
        tally.check(name, "SaveCopyOfDocument (project file)", verdict.is_ok(), || verdict.clone().unwrap_err());
        tally.check(name, "SaveCopyOfDocument (no local settings: SaveProjectLocalSettings saved them before the copy)", !target.with_extension("kicad_prl").exists(), || "a .kicad_prl was written".to_string());
    }
    if board_file.with_extension("kicad_dru").exists() {
        tally.check(
            name,
            "SaveCopyOfDocument (rules file)",
            fs::read(target.with_extension("kicad_dru")).ok() == fs::read(board_file.with_extension("kicad_dru")).ok(),
            || "the copied rules differ".to_string(),
        );
    }
    let exists = format!("save path '{}' exists and cannot be overwritten", shown(&target));
    tally.response(name, "SaveCopyOfDocument (exists)", &api.handle(1, &save_copy(&document, &shown(&target), None)), &error(&token, ApiStatusCode::AsBadRequest, &exists));
    let no_overwrite = Some(cmd::SaveOptions { overwrite: false, include_project: true });
    tally.response(name, "SaveCopyOfDocument (exists, options)", &api.handle(1, &save_copy(&document, &shown(&target), no_overwrite)), &error(&token, ApiStatusCode::AsBadRequest, &exists));
    let overwrite = Some(cmd::SaveOptions { overwrite: true, include_project: false });
    tally.response(name, "SaveCopyOfDocument (overwrite)", &api.handle(1, &save_copy(&document, &shown(&target), overwrite)), &ok(&token, &()));
    let bare = copies.join("bare.kicad_pcb");
    let options = Some(cmd::SaveOptions { overwrite: false, include_project: false });
    tally.response(name, "SaveCopyOfDocument (no project)", &api.handle(1, &save_copy(&document, &shown(&bare), options)), &ok(&token, &()));
    tally.check(name, "SaveCopyOfDocument (no project file written)", !bare.with_extension("kicad_pro").exists(), || "a project file was written".to_string());
    let wrong_extension = copies.join("copy.txt");
    let message = format!("save path '{}' must have a kicad_pcb extension", shown(&wrong_extension));
    tally.response(name, "SaveCopyOfDocument (extension)", &api.handle(1, &save_copy(&document, &shown(&wrong_extension), None)), &error(&token, ApiStatusCode::AsBadRequest, &message));
    let nowhere = copies.join("no such directory").join("copy.kicad_pcb");
    let message = format!("save path '{}' could not be opened", shown(&nowhere));
    tally.response(name, "SaveCopyOfDocument (no directory)", &api.handle(1, &save_copy(&document, &shown(&nowhere), None)), &error(&token, ApiStatusCode::AsBadRequest, &message));
    tally.response(name, "SaveCopyOfDocument (other board)", &api.handle(1, &save_copy(&other, &shown(&target), None)), &error(&token, ApiStatusCode::AsBadRequest, missing));
    let relative = save_copy(&document, "relative.kicad_pcb", None);
    tally.response(name, "SaveCopyOfDocument (relative path)", &api.handle(1, &relative), &ok(&token, &()));
    tally.check(name, "SaveCopyOfDocument (relative path is under the project)", scratch.join("relative.kicad_pcb").exists(), || "the copy is not beside the board".to_string());

    let inject = request(
        &token,
        &bc::InjectDrcError {
            board: Some(document.clone()),
            severity: bc::DrcSeverity::DrsWarning as i32,
            message: "api-compare marker".to_string(),
            position: Some(ct::Vector2 { x_nm: 1_000, y_nm: 2_000 }),
            items: Vec::new(),
        },
    );
    let answered = ApiResponse::decode(api.handle(1, &inject).as_slice())
        .ok()
        .and_then(|response| response.message)
        .and_then(|any| kelvin_api::utils::unpack_any::<bc::InjectDrcErrorResponse>(&any))
        .and_then(|response| response.marker)
        .map(|marker| marker.value);
    let stored = api.engine.design().board.as_ref().and_then(|(_, board)| board.markers.last().map(|marker| (marker.uuid.to_string(), marker.message.clone(), marker.layer)));
    tally.check(
        name,
        "InjectDrcError (the marker is on the board and its id is answered)",
        matches!((&answered, &stored), (Some(id), Some((stored_id, message, layer))) if id == stored_id && message == "api-compare marker" && *layer == kelvin_engine::settings::layer_ids::LAYER_DRC_WARNING),
        || format!("answered {answered:?}, stored {stored:?}"),
    );
    tally.response(name, "InjectDrcError (other board)", &api.handle(1, &request(&token, &bc::InjectDrcError { board: Some(other.clone()), ..Default::default() })), &error(&token, ApiStatusCode::AsBadRequest, missing));

    let shape = |api: &ApiServer| {
        api.engine.design().board.as_ref().map(|(_, board)| (board.design.grid_origin, board.tracks.len(), board.footprints.len(), board.zones.len(), board.drawings.len()))
    };
    let before = shape(&api);
    let origin = bc::SetBoardOrigin {
        board: Some(document.clone()),
        r#type: bc::BoardOriginType::BotGrid as i32,
        origin: Some(ct::Vector2 { x_nm: 7_000_000, y_nm: 8_000_000 }),
    };
    tally.response(name, "SetBoardOrigin (before revert)", &api.handle(1, &request(&token, &origin)), &ok(&token, &()));
    let revert = |document: &ct::DocumentSpecifier| request(&token, &cmd::RevertDocument { document: Some(document.clone()) });
    tally.response(name, "RevertDocument (other board)", &api.handle(1, &revert(&other)), &error(&token, ApiStatusCode::AsBadRequest, missing));
    tally.response(name, "RevertDocument", &api.handle(1, &revert(&document)), &ok(&token, &()));
    let after = shape(&api);
    tally.check(name, "RevertDocument (board is the file again)", after == before, || format!("the board is {after:?}, the file holds {before:?}"));

    let refill = |document: &ct::DocumentSpecifier, zones: Vec<ct::Kiid>| request(&token, &bc::RefillZones { board: Some(document.clone()), zones });
    tally.response(name, "RefillZones (other board)", &api.handle(1, &refill(&other, Vec::new())), &error(&token, ApiStatusCode::AsBadRequest, missing));
    let one = vec![ct::Kiid { value: Kiid::random().to_string() }];
    tally.response(name, "RefillZones (some zones)", &api.handle(1, &refill(&document, one)), &error(&token, ApiStatusCode::AsUnimplemented, ""));
    let zones = api.engine.design().board.as_ref().map_or(0, |(_, board)| board.zones.len());
    let zone_ids: std::collections::BTreeSet<Kiid> = api.engine.design().board.as_ref().map(|(_, board)| board.zones.iter().map(|zone| zone.uuid).collect()).unwrap_or_default();
    if zones <= 3 && zone_ids.len() == zones {
        let response = api.handle(1, &refill(&document, Vec::new()));
        let reused = ApiResponse::decode(response.as_slice()).ok().and_then(|response| response.status).is_some_and(|status| {
            status.status == ApiStatusCode::AsBadRequest as i32 && status.error_message.starts_with("Step 1 (zone.fill) failed: The id ") && status.error_message.ends_with("Choose another id.")
        });
        if reused {
            tally.check(name, "RefillZones (the engine refuses a fill id that the board already uses)", true, String::new);
        } else {
            tally.response(name, "RefillZones", &response, &ok(&token, &()));
        }
    }

    let save = |document: &ct::DocumentSpecifier| request(&token, &cmd::SaveDocument { document: Some(document.clone()) });
    tally.response(name, "SaveDocument (other board)", &api.handle(1, &save(&other)), &error(&token, ApiStatusCode::AsBadRequest, missing));
    let moved = bc::SetBoardOrigin {
        board: Some(document.clone()),
        r#type: bc::BoardOriginType::BotGrid as i32,
        origin: Some(ct::Vector2 { x_nm: 9_000_000, y_nm: 10_000_000 }),
    };
    tally.response(name, "SetBoardOrigin (before save)", &api.handle(1, &request(&token, &moved)), &ok(&token, &()));
    tally.response(name, "SaveDocument", &api.handle(1, &save(&document)), &ok(&token, &()));
    let stored = fs::read_to_string(&board_file).ok().and_then(|text| parse_board(&text).ok()).map(|board| board.design.grid_origin);
    tally.check(name, "SaveDocument (the board file holds the change)", stored == Some(V2::new(9_000_000, 10_000_000)), || format!("the file holds {stored:?}"));
    let _ = fs::remove_dir_all(scratch);
}
