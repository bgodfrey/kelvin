use std::fs;
use std::path::{Path, PathBuf};

use kelvin_engine::core::Engine;
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::shape::ShapeType;
use prost::Message;

use crate::kiapi::board::commands as bc;
use crate::kiapi::board::types as bt;
use crate::kiapi::common::commands as cmd;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::{ApiRequest, ApiRequestHeader, ApiResponse, ApiStatusCode};
use crate::server::ApiServer;
use crate::utils::{pack_any, unpack_any};

mod agent_edits;
mod coedit;
mod coedit_questions;
mod coedit_random;
mod coedit_stale;
mod design_rules;
mod extensions;
mod origin;
mod plan;

fn send<M: prost::Name>(server: &mut ApiServer, message: &M) -> ApiResponse {
    let header = Some(ApiRequestHeader { kicad_token: server.token().to_string(), client_name: "test".to_string() });
    let bytes = ApiRequest { header, message: Some(pack_any(message)) }.encode_to_vec();
    ApiResponse::decode(server.handle(1, &bytes).as_slice()).expect("the response decodes")
}

fn status_of(response: &ApiResponse) -> i32 {
    response.status.as_ref().expect("the response has a status").status
}

pub(crate) fn scratch(name: &str) -> PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let folder = std::env::temp_dir().join(format!("kelvin-{name}-{}-{}", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn copy_dir(source: &Path, target: &Path) {
    fs::create_dir_all(target).expect("the target folder is created");
    for entry in fs::read_dir(source).expect("the source folder is read").flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy_dir(&path, &target.join(entry.file_name()));
        } else {
            fs::copy(&path, target.join(entry.file_name())).expect("the file is copied");
        }
    }
}

pub(crate) fn pic_programmer_copy(name: &str) -> PathBuf {
    let source = PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF is set in .cargo/config.toml")).join("kicad/demos/pic_programmer");
    let directory = scratch(name);
    copy_dir(&source, &directory);
    directory
}

pub(crate) fn board_document(name: &str) -> ct::DocumentSpecifier {
    ct::DocumentSpecifier {
        r#type: ct::DocumentType::DoctypePcb as i32,
        project: None,
        identifier: Some(ct::document_specifier::Identifier::BoardFilename(name.to_string())),
    }
}

#[test]
fn save_document_writes_the_changed_board_to_its_file() {
    let directory = pic_programmer_copy("save-document");
    let board_file = directory.join("pic_programmer.kicad_pcb");
    let mut server = ApiServer::new(Engine::open(&board_file).expect("the board opens"));
    let document = board_document("pic_programmer.kicad_pcb");
    let origin = ct::Vector2 { x_nm: 1_234_567, y_nm: -7_654_321 };
    let set = bc::SetBoardOrigin { board: Some(document.clone()), r#type: bc::BoardOriginType::BotGrid as i32, origin: Some(origin) };
    assert_eq!(status_of(&send(&mut server, &set)), ApiStatusCode::AsOk as i32);
    let before = fs::read_to_string(&board_file).expect("the board file is read");
    assert!(!before.contains("(grid_origin 1.234567 -7.654321)"));
    let save = cmd::SaveDocument { document: Some(document) };
    assert_eq!(status_of(&send(&mut server, &save)), ApiStatusCode::AsOk as i32);
    let after = fs::read_to_string(&board_file).expect("the board file is read");
    assert!(after.contains("(grid_origin 1.234567 -7.654321)"));
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn saving_a_schematic_says_when_a_changed_sheet_was_not_written() {
    if !kelvin_engine::backplane::compatible() {
        return;
    }
    let directory = scratch("save-incomplete");
    let head = "(kicad_sch (version 20250114) (generator \"eeschema\") (uuid \"11111111-1111-4111-8111-111111111111\") (paper \"A4\") (lib_symbols)\n";
    let sheet = "(sheet (at 127 76.2) (size 12.7 12.7) (uuid \"55555555-5555-4555-8555-555555555555\") (property \"Sheetname\" \"SUB\" (at 127 75 0)) (property \"Sheetfile\" \"sub.kicad_sch\" (at 127 90 0)))";
    fs::write(directory.join("t.kicad_sch"), format!("{head}{sheet})\n")).unwrap();
    fs::write(directory.join("sub.kicad_sch"), format!("{head}(not_a_schematic_item))\n")).unwrap();
    let mut server = ApiServer::new(Engine::open(&directory.join("t.kicad_sch")).unwrap());
    let project = ct::ProjectSpecifier { name: "t".to_owned(), path: directory.display().to_string() };
    let document = ct::DocumentSpecifier { r#type: ct::DocumentType::DoctypeSchematic as i32, project: Some(project), identifier: None };
    let save = cmd::SaveDocument { document: Some(document) };
    let first = send(&mut server, &save);
    assert_eq!(status_of(&first), ApiStatusCode::AsOk as i32, "nothing was changed on the sheet that did not load: {first:?}");
    let sub = server.engine.design().schematic().screens.iter().position(|loaded| loaded.file.ends_with("sub.kicad_sch")).unwrap();
    server.engine.mark_unsaved(kelvin_engine::core::DocId::Screen(sub));
    let second = send(&mut server, &save).status.unwrap();
    assert_eq!(second.status, ApiStatusCode::AsBadRequest as i32);
    assert!(second.error_message.contains("sub.kicad_sch"), "{}", second.error_message);
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn save_document_of_a_board_that_is_not_open_is_a_bad_request_and_writes_nothing() {
    let directory = pic_programmer_copy("save-other");
    let board_file = directory.join("pic_programmer.kicad_pcb");
    let mut server = ApiServer::new(Engine::open(&board_file).expect("the board opens"));
    let before = fs::read_to_string(&board_file).expect("the board file is read");
    let save = cmd::SaveDocument { document: Some(board_document("other.kicad_pcb")) };
    let response = send(&mut server, &save);
    assert_eq!(status_of(&response), ApiStatusCode::AsBadRequest as i32);
    assert_eq!(response.status.expect("a status").error_message, "the requested document other.kicad_pcb is not open");
    assert_eq!(fs::read_to_string(&board_file).expect("the board file is read"), before);
    let _ = fs::remove_dir_all(&directory);
}

fn first_footprint_arc(server: &ApiServer) -> (kelvin_engine::kiid::Kiid, kelvin_engine::kiid::Kiid, V2) {
    let (_, board) = server.engine.design().board.as_ref().expect("the server holds a board");
    board
        .footprints
        .iter()
        .find_map(|footprint| {
            footprint.drawings.iter().find_map(|drawing| match drawing {
                Drawing::Shape(shape) if shape.base.shape == ShapeType::Arc => Some((footprint.uuid, shape.uuid, shape.base.arc_center)),
                _ => None,
            })
        })
        .expect("pic_programmer has a footprint with an arc")
}

fn footprint_arc_center(server: &ApiServer, footprint_id: kelvin_engine::kiid::Kiid, shape_id: kelvin_engine::kiid::Kiid) -> V2 {
    let (_, board) = server.engine.design().board.as_ref().expect("the server holds a board");
    let footprint = board.footprints.iter().find(|footprint| footprint.uuid == footprint_id).expect("the footprint stays");
    footprint
        .drawings
        .iter()
        .find_map(|drawing| match drawing {
            Drawing::Shape(shape) if shape.uuid == shape_id => Some(shape.base.arc_center),
            _ => None,
        })
        .expect("the arc stays")
}

#[test]
fn kelvin_move_items_moves_the_stored_arc_centre_by_the_exact_vector() {
    let directory = pic_programmer_copy("kelvin-move-items");
    let mut server = ApiServer::new(Engine::open(&directory.join("pic_programmer.kicad_pcb")).expect("the board opens"));
    let (footprint_id, shape_id, before) = first_footprint_arc(&server);
    let header = Some(ct::ItemHeader { document: Some(board_document("pic_programmer.kicad_pcb")), container: None, field_mask: None });
    let delta = V2::new(1_234_567, -765_431);
    let request = bc::KelvinMoveItems {
        header: header.clone(),
        items: vec![ct::Kiid { value: footprint_id.to_string() }],
        delta: Some(ct::Vector2 { x_nm: i64::from(delta.x), y_nm: i64::from(delta.y) }),
    };
    let response = send(&mut server, &request);
    assert_eq!(status_of(&response), ApiStatusCode::AsOk as i32);
    assert_eq!(footprint_arc_center(&server, footprint_id, shape_id), before + delta);
    let rotate = bc::KelvinRotateItems {
        header,
        items: vec![ct::Kiid { value: footprint_id.to_string() }],
        center: None,
        angle: Some(ct::Angle { value_degrees: 90.0 }),
        set_orientation: false,
    };
    assert_eq!(status_of(&send(&mut server, &rotate)), ApiStatusCode::AsOk as i32);
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn kelvin_get_arc_centers_answers_the_stored_centre_of_each_arc_shape() {
    let directory = pic_programmer_copy("kelvin-arc-centers");
    let mut server = ApiServer::new(Engine::open(&directory.join("pic_programmer.kicad_pcb")).expect("the board opens"));
    let (_, shape_id, center) = first_footprint_arc(&server);
    let header = Some(ct::ItemHeader { document: Some(board_document("pic_programmer.kicad_pcb")), container: None, field_mask: None });
    let response = send(&mut server, &bc::KelvinGetArcCenters { header });
    assert_eq!(status_of(&response), ApiStatusCode::AsOk as i32);
    let answer = unpack_any::<bc::KelvinArcCentersResponse>(&response.message.expect("the response has a message")).expect("an arc centre response");
    let found = answer.arcs.iter().find(|arc| arc.id.as_ref().is_some_and(|id| id.value == shape_id.to_string())).expect("the arc is listed");
    let stored = found.center.as_ref().expect("the arc has a centre");
    assert_eq!((stored.x_nm, stored.y_nm), (i64::from(center.x), i64::from(center.y)));
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn run_action_answers_ok_for_a_name_that_the_editor_knows_invalid_for_another_and_posts_only_the_known() {
    use kelvin_engine::core::AppRequest;
    let directory = pic_programmer_copy("run-action");
    let mut server = ApiServer::new(Engine::open(&directory.join("pic_programmer.kicad_pcb")).expect("the board opens"));
    let run = |server: &mut ApiServer, name: &str| {
        let response = send(server, &cmd::RunAction { action: name.to_string() });
        (status_of(&response), response.message.and_then(|message| unpack_any::<cmd::RunActionResponse>(&message)).map(|answer| answer.status))
    };
    assert_eq!(run(&mut server, "common.Control.zoomFitScreen").0, ApiStatusCode::AsUnimplemented as i32, "a headless server has no editor");
    server.engine.host_app(|name| name == "common.Control.zoomFitScreen");
    assert_eq!(run(&mut server, "common.Control.zoomFitScreen"), (ApiStatusCode::AsOk as i32, Some(cmd::RunActionStatus::RasOk as i32)));
    assert_eq!(run(&mut server, "pcbnew.NoSuchAction"), (ApiStatusCode::AsOk as i32, Some(cmd::RunActionStatus::RasInvalid as i32)));
    assert_eq!(server.engine.take_app_requests(), vec![AppRequest::RunAction("common.Control.zoomFitScreen".to_string())]);
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn a_move_that_the_editor_stages_for_a_client_is_one_undo_entry_at_the_end_of_the_commit_and_none_before() {
    use kelvin_engine::core::Call;
    let directory = pic_programmer_copy("staged-move");
    let mut server = ApiServer::new(Engine::open(&directory.join("pic_programmer.kicad_pcb")).expect("the board opens"));
    let footprint = server.engine.design().board.as_ref().expect("a board").1.footprints[0].uuid;
    let position = |server: &ApiServer| server.engine.design().board.as_ref().expect("a board").1.footprints[0].pos;
    let start = position(&server);
    let header = || Some(ct::ItemHeader { document: Some(board_document("pic_programmer.kicad_pcb")), container: None, field_mask: None });
    let step = |server: &mut ApiServer| server.stage_call(1, "test", Call { command: "item.move".to_string(), args: serde_json::json!({ "ids": [footprint.to_string()], "dx": 1_000_000, "dy": 0 }) });
    let begin = send(&mut server, &cmd::BeginCommit { header: header() });
    assert_eq!(status_of(&begin), ApiStatusCode::AsOk as i32, "{:?}", begin.status);
    let id = unpack_any::<cmd::BeginCommitResponse>(begin.message.as_ref().expect("a message")).expect("the response unpacks").id.expect("a commit id");
    let depth = server.engine.undo_depth();
    assert!(step(&mut server));
    assert_eq!((server.staged_calls(), server.engine.undo_depth(), position(&server)), (1, depth, start), "the move waits in the commit of the client");
    let end = |server: &mut ApiServer, action: cmd::CommitAction| send(server, &cmd::EndCommit { header: header(), id: Some(id.clone()), action: action as i32, message: "Moved by script".to_string() });
    assert_eq!(status_of(&end(&mut server, cmd::CommitAction::CmaCommit)), ApiStatusCode::AsOk as i32);
    assert_eq!((server.staged_calls(), server.engine.undo_depth(), position(&server)), (0, depth + 1, V2::new(start.x + 1_000_000, start.y)));
    assert_eq!(server.engine.step_in_order(false).expect("the entry of the commit").description, "Undo Moved by script");
    let begin = send(&mut server, &cmd::BeginCommit { header: header() });
    assert_eq!(status_of(&begin), ApiStatusCode::AsOk as i32, "{:?}", begin.status);
    let id = unpack_any::<cmd::BeginCommitResponse>(begin.message.as_ref().expect("a message")).expect("the response unpacks").id.expect("a commit id");
    assert!(step(&mut server));
    let dropped = send(&mut server, &cmd::EndCommit { header: header(), id: Some(id), action: cmd::CommitAction::CmaDrop as i32, message: String::new() });
    assert_eq!((status_of(&dropped), server.staged_calls(), server.engine.undo_depth(), position(&server)), (ApiStatusCode::AsOk as i32, 0, depth, start), "a dropped commit takes the move with it");
    assert!(step(&mut server));
    assert_eq!((server.staged_calls(), server.engine.undo_depth()), (1, depth), "a client without a commit keeps the move staged, as KiCad does");
    let _ = fs::remove_dir_all(&directory);
}

fn flip(server: &mut ApiServer, file: &str, ids: &[kelvin_engine::kiid::Kiid], direction: bc::BoardFlipDirection) -> ApiResponse {
    let header = Some(ct::ItemHeader { document: Some(board_document(file)), container: None, field_mask: None });
    let items = ids.iter().map(|id| ct::Kiid { value: id.to_string() }).collect();
    send(server, &bc::FlipItems { header, items, direction: direction as i32 })
}

#[test]
fn flip_items_flips_a_pad_and_a_group_and_a_second_flip_restores_them() {
    use kelvin_engine::pcb::pad::PadAttrib;
    struct Case {
        label: &'static str,
        board_file: &'static str,
        one_item_back: bool,
    }
    let cases = [
        Case { label: "flip_items_flips_a_pad_about_its_own_position_and_a_second_flip_restores_it", board_file: "pic_programmer.kicad_pcb", one_item_back: true },
        Case { label: "flip_items_flips_the_members_of_a_group_about_the_centre_of_the_group", board_file: "groups_load_save.kicad_pcb", one_item_back: false },
    ];
    for case in cases {
        let (mut server, directory, target, board_file, read): (ApiServer, PathBuf, kelvin_engine::kiid::Kiid, &str, Box<dyn Fn(&ApiServer) -> String>) = if case.one_item_back {
            let directory = pic_programmer_copy("flip-pad");
            let server = ApiServer::new(Engine::open(&directory.join("pic_programmer.kicad_pcb")).expect("the board opens"));
            let (footprint, pad) = server.engine.design().board.as_ref().expect("a board").1.footprints.iter().find_map(|footprint| footprint.pads.iter().find(|pad| pad.attribute == PadAttrib::Smd).map(|pad| (footprint.uuid, pad.uuid))).expect("pic_programmer has an SMD pad");
            let read: Box<dyn Fn(&ApiServer) -> String> = Box::new(move |server: &ApiServer| {
                let (_, board) = server.engine.design().board.as_ref().expect("a board");
                let pad = board.footprints.iter().find(|candidate| candidate.uuid == footprint).expect("the footprint stays").pads.iter().find(|candidate| candidate.uuid == pad).expect("the pad stays");
                format!("{:?}{:?}", pad.pos, pad)
            });
            (server, directory, pad, case.board_file, read)
        } else {
            let source = PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF is set in .cargo/config.toml")).join("kicad/qa/data/pcbnew");
            let directory = scratch("flip-group");
            for name in ["groups_load_save.kicad_pcb", "groups_load_save.kicad_pro"] {
                fs::copy(source.join(name), directory.join(name)).expect("the file is copied");
            }
            let server = ApiServer::new(Engine::open(&directory.join("groups_load_save.kicad_pcb")).expect("the board opens"));
            let group = server.engine.design().board.as_ref().expect("a board").1.groups[0].uuid;
            let read: Box<dyn Fn(&ApiServer) -> String> = Box::new(|server: &ApiServer| {
                let (_, board) = server.engine.design().board.as_ref().expect("a board");
                format!("{:?}{:?}{:?}{:?}", board.footprints, board.tracks, board.drawings, board.zones)
            });
            (server, directory, group, case.board_file, read)
        };
        let before = read(&server);
        let response = flip(&mut server, board_file, &[target], bc::BoardFlipDirection::BfdTopBottom);
        assert_eq!(status_of(&response), ApiStatusCode::AsOk as i32, "{}", case.label);
        let answer = unpack_any::<bc::FlipItemsResponse>(&response.message.expect("a message")).expect("a flip response");
        if case.one_item_back {
            assert_eq!(answer.flipped_items.len(), 1, "{}", case.label);
            assert!(answer.flipped_items[0].item.is_some(), "{}: the flipped pad comes back", case.label);
        }
        assert_eq!(answer.flipped_items[0].status.as_ref().expect("a status").code, cmd::ItemStatusCode::IscOk as i32, "{}", case.label);
        assert_ne!(read(&server), before, "{}: flipped once", case.label);
        let response = flip(&mut server, board_file, &[target], bc::BoardFlipDirection::BfdTopBottom);
        assert_eq!(status_of(&response), ApiStatusCode::AsOk as i32, "{}", case.label);
        assert_eq!(read(&server), before, "{}: two flips restore", case.label);
        let _ = fs::remove_dir_all(&directory);
    }
}

fn serve_on_socket(api: ApiServer, name: &str) -> (std::sync::Arc<std::sync::Mutex<ApiServer>>, PathBuf, crate::nng::StopHandle) {
    let api = std::sync::Arc::new(std::sync::Mutex::new(api));
    let path = scratch(name).join("api.sock");
    let server = crate::nng::RequestServer::bind(&path).expect("the socket binds");
    let stop = server.stop_handle();
    let run_api = std::sync::Arc::clone(&api);
    let closed_api = std::sync::Arc::clone(&api);
    std::thread::spawn(move || {
        let callback: Box<crate::nng::Callback> = Box::new(move |connection, bytes: &[u8]| {
            run_api.lock().expect("the server lock").handle(connection, bytes)
        });
        let closed: Box<crate::nng::ConnectionClosed> = Box::new(move |connection| {
            closed_api.lock().expect("the server lock").connection_closed(connection);
        });
        let _ = server.run(callback, closed);
    });
    (api, path, stop)
}

fn socket_send<M: prost::Name>(client: &mut crate::nng::RequestClient, token: &str, client_name: &str, message: &M) -> ApiResponse {
    let bytes = crate::server::request_bytes(token, client_name, message);
    ApiResponse::decode(client.request(&bytes).expect("the server answers").as_slice()).expect("the response decodes")
}

fn first_footprint_of(engine: &Engine) -> (kelvin_engine::kiid::Kiid, V2) {
    let (_, board) = engine.design().board.as_ref().expect("a board");
    (board.footprints[0].uuid, board.footprints[0].pos)
}

#[test]
fn a_commit_dies_with_its_connection() {
    let directory = pic_programmer_copy("commit-dies");
    let engine = Engine::open(&directory.join("pic_programmer.kicad_pcb")).expect("the board opens");
    let (footprint, start) = first_footprint_of(&engine);
    let depth = engine.undo_depth();
    let api = ApiServer::new(engine);
    let token = api.token().to_owned();
    let (api, path, stop) = serve_on_socket(api, "commit-dies");
    let header = || Some(ct::ItemHeader { document: Some(board_document("pic_programmer.kicad_pcb")), container: None, field_mask: None });
    let move_items = bc::KelvinMoveItems {
        header: header(),
        items: vec![ct::Kiid { value: footprint.to_string() }],
        delta: Some(ct::Vector2 { x_nm: 1_000_000, y_nm: 0 }),
    };
    let mut a = crate::nng::RequestClient::dial(&path).expect("client A connects");
    let begin = socket_send(&mut a, &token, "x", &cmd::BeginCommit { header: header() });
    assert_eq!(status_of(&begin), ApiStatusCode::AsOk as i32, "{:?}", begin.status);
    assert_eq!(status_of(&socket_send(&mut a, &token, "x", &move_items)), ApiStatusCode::AsOk as i32);
    drop(a);
    let mut b = crate::nng::RequestClient::dial(&path).expect("client B connects");
    let begin_b = socket_send(&mut b, &token, "x", &cmd::BeginCommit { header: header() });
    assert_eq!(status_of(&begin_b), ApiStatusCode::AsOk as i32, "{:?}", begin_b.status);
    let id_b = unpack_any::<cmd::BeginCommitResponse>(begin_b.message.as_ref().expect("a message"))
        .expect("a begin response")
        .id
        .expect("a commit id");
    let end_b = socket_send(
        &mut b,
        &token,
        "x",
        &cmd::EndCommit { header: header(), id: Some(id_b), action: cmd::CommitAction::CmaCommit as i32, message: "B".to_string() },
    );
    assert_eq!(status_of(&end_b), ApiStatusCode::AsOk as i32, "{:?}", end_b.status);
    drop(b);
    stop.stop();
    let locked = api.lock().expect("the server lock");
    let (_, board) = locked.engine.design().board.as_ref().expect("a board");
    assert_eq!(board.footprints[0].pos, start, "the commit of the disconnected client pushed nothing");
    assert_eq!(locked.engine.undo_depth(), depth, "the disconnected commit left no undo entry");
    drop(locked);
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn two_connections_with_one_name_do_not_share_a_commit() {
    let directory = pic_programmer_copy("two-connections");
    let engine = Engine::open(&directory.join("pic_programmer.kicad_pcb")).expect("the board opens");
    let (footprint, start) = first_footprint_of(&engine);
    let depth = engine.undo_depth();
    let api = ApiServer::new(engine);
    let token = api.token().to_owned();
    let (api, path, stop) = serve_on_socket(api, "two-connections");
    let header = || Some(ct::ItemHeader { document: Some(board_document("pic_programmer.kicad_pcb")), container: None, field_mask: None });
    let move_items = bc::KelvinMoveItems {
        header: header(),
        items: vec![ct::Kiid { value: footprint.to_string() }],
        delta: Some(ct::Vector2 { x_nm: 1_000_000, y_nm: 0 }),
    };
    let mut a = crate::nng::RequestClient::dial(&path).expect("client A connects");
    let mut b = crate::nng::RequestClient::dial(&path).expect("client B connects");
    let begin_a = socket_send(&mut a, &token, "x", &cmd::BeginCommit { header: header() });
    assert_eq!(status_of(&begin_a), ApiStatusCode::AsOk as i32, "{:?}", begin_a.status);
    let id_a = unpack_any::<cmd::BeginCommitResponse>(begin_a.message.as_ref().expect("a message"))
        .expect("a begin response")
        .id
        .expect("a commit id");
    let begin_b = socket_send(&mut b, &token, "x", &cmd::BeginCommit { header: header() });
    assert_eq!(status_of(&begin_b), ApiStatusCode::AsOk as i32, "{:?}", begin_b.status);
    let id_b = unpack_any::<cmd::BeginCommitResponse>(begin_b.message.as_ref().expect("a message"))
        .expect("a begin response")
        .id
        .expect("a commit id");
    assert_eq!(status_of(&socket_send(&mut a, &token, "x", &move_items)), ApiStatusCode::AsOk as i32);
    let end_b = socket_send(
        &mut b,
        &token,
        "x",
        &cmd::EndCommit { header: header(), id: Some(id_b), action: cmd::CommitAction::CmaCommit as i32, message: "B".to_string() },
    );
    assert_eq!(status_of(&end_b), ApiStatusCode::AsOk as i32, "{:?}", end_b.status);
    {
        let locked = api.lock().expect("the server lock");
        let (_, board) = locked.engine.design().board.as_ref().expect("a board");
        assert_eq!(board.footprints[0].pos, start, "the end of the other connection pushed nothing");
        assert_eq!(locked.engine.undo_depth(), depth);
    }
    let end_a = socket_send(
        &mut a,
        &token,
        "x",
        &cmd::EndCommit { header: header(), id: Some(id_a), action: cmd::CommitAction::CmaCommit as i32, message: "A".to_string() },
    );
    assert_eq!(status_of(&end_a), ApiStatusCode::AsOk as i32, "{:?}", end_a.status);
    drop(a);
    drop(b);
    stop.stop();
    let locked = api.lock().expect("the server lock");
    let (_, board) = locked.engine.design().board.as_ref().expect("a board");
    assert_eq!(board.footprints[0].pos, V2::new(start.x + 1_000_000, start.y), "its own end pushes its staged move");
    assert_eq!(locked.engine.undo_depth(), depth + 1);
    drop(locked);
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn a_missing_board_is_a_bad_request() {
    let directory = pic_programmer_copy("missing-board");
    let mut engine = Engine::open(&directory.join("pic_programmer.kicad_pcb")).expect("the board opens");
    let (footprint, _) = first_footprint_of(&engine);
    let mut server = ApiServer::for_session(&engine, "test-token");
    let token = server.token().to_owned();
    let header = || Some(ct::ItemHeader { document: Some(board_document("pic_programmer.kicad_pcb")), container: None, field_mask: None });
    let ask = |server: &mut ApiServer, engine: &mut Engine, bytes: Vec<u8>| {
        ApiResponse::decode(server.handle_with(engine, 7, &bytes).as_slice()).expect("the response decodes")
    };
    let begin = ask(&mut server, &mut engine, crate::server::request_bytes(&token, "test", &cmd::BeginCommit { header: header() }));
    assert_eq!(status_of(&begin), ApiStatusCode::AsOk as i32, "{:?}", begin.status);
    let id = unpack_any::<cmd::BeginCommitResponse>(begin.message.as_ref().expect("a message"))
        .expect("a begin response")
        .id
        .expect("a commit id");
    let move_items = bc::KelvinMoveItems {
        header: header(),
        items: vec![ct::Kiid { value: footprint.to_string() }],
        delta: Some(ct::Vector2 { x_nm: 1_000_000, y_nm: 0 }),
    };
    let moved = ask(&mut server, &mut engine, crate::server::request_bytes(&token, "test", &move_items));
    assert_eq!(status_of(&moved), ApiStatusCode::AsOk as i32, "{:?}", moved.status);
    let mut empty = Engine::empty();
    let end = ask(
        &mut server,
        &mut empty,
        crate::server::request_bytes(
            &token,
            "test",
            &cmd::EndCommit { header: None, id: Some(id), action: cmd::CommitAction::CmaCommit as i32, message: "Moved".to_string() },
        ),
    );
    assert_eq!(status_of(&end), ApiStatusCode::AsBadRequest as i32, "{:?}", end.status);
    assert_eq!(end.status.expect("a status").error_message, "the board is not open");
    let ping = ask(&mut server, &mut engine, crate::server::request_bytes(&token, "test", &cmd::Ping {}));
    assert_eq!(status_of(&ping), ApiStatusCode::AsOk as i32, "the same connection answers the next request");
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn a_panic_in_a_handler_leaves_the_engine_where_it_was() {
    let directory = pic_programmer_copy("panic-board");
    let mut caller = Engine::open(&directory.join("pic_programmer.kicad_pcb")).expect("the board opens");
    let mut server = ApiServer::for_session(&caller, "test-token");
    let mut lent = false;
    let bytes = server.answer_with(&mut caller, |server| {
        lent = server.engine.design().board.is_some();
        panic!("a handler fault")
    });
    let reply = ApiResponse::decode(bytes.as_slice()).expect("the response decodes");
    assert!(lent, "the handler held the caller's engine");
    assert_eq!(status_of(&reply), ApiStatusCode::AsBadRequest as i32, "{:?}", reply.status);
    assert_eq!(reply.status.expect("a status").error_message, "internal error in the API server: a handler fault; the request had no effect");
    assert!(caller.design().board.is_some(), "the caller engine is back with the caller");
    assert!(server.engine.design().board.is_none(), "the placeholder engine is back in the server");
    let _ = fs::remove_dir_all(&directory);
}

fn item_header(document: ct::DocumentSpecifier) -> ct::ItemHeader {
    ct::ItemHeader { document: Some(document), container: None, field_mask: None }
}

#[test]
fn a_track_beyond_the_32_bit_range_is_refused() {
    let directory = pic_programmer_copy("track-range");
    let board_file = directory.join("pic_programmer.kicad_pcb");
    let mut server = ApiServer::new(Engine::open(&board_file).expect("the board opens"));
    let track_count = |server: &ApiServer| server.engine.design().board.as_ref().expect("a board").1.tracks.len();
    let before = track_count(&server);
    let track = bt::Track {
        start: Some(ct::Vector2 { x_nm: 0, y_nm: 0 }),
        end: Some(ct::Vector2 { x_nm: 3_000_000_000, y_nm: 0 }),
        width: Some(ct::Distance { value_nm: 200_000 }),
        layer: bt::BoardLayer::BlFCu as i32,
        ..Default::default()
    };
    let request = cmd::CreateItems { header: Some(item_header(board_document("pic_programmer.kicad_pcb"))), items: vec![pack_any(&track)], container: None };
    let response = send(&mut server, &request);
    let created = unpack_any::<cmd::CreateItemsResponse>(&response.message.expect("a message")).expect("a create response");
    assert_eq!(created.created_items.len(), 1);
    let status = created.created_items[0].status.as_ref().expect("a status");
    assert_eq!(status.code, cmd::ItemStatusCode::IscInvalidData as i32, "{}", status.error_message);
    assert!(status.error_message.contains("end"), "{}", status.error_message);
    assert!(status.error_message.contains("3000000000"), "{}", status.error_message);
    assert_eq!(track_count(&server), before, "no track was created");
    let _ = fs::remove_dir_all(&directory);
}

#[test]
fn a_new_item_never_gets_an_id_that_another_item_holds() {
    let empty = ct::Kiid { value: String::new() };
    let made = || crate::utils::kiid_or_random(Some(&empty));
    assert_ne!(made(), made());

    let directory = pic_programmer_copy("copied-table");
    let mut server = ApiServer::new(Engine::open(&directory.join("pic_programmer.kicad_pcb")).expect("the board opens"));
    server.engine.set_keep_nets_on_commit(true);
    let kiid = |id: &kelvin_engine::kiid::Kiid| Some(ct::Kiid { value: id.to_string() });
    let cells = [kelvin_engine::kiid::Kiid::random(), kelvin_engine::kiid::Kiid::random()];
    let copy = || {
        let cell = |id| bt::TableCell { text_box: Some(bt::BoardTextBox { id: kiid(id), textbox: Some(Default::default()), ..Default::default() }), column_span: 1, row_span: 1 };
        let table = bt::Table { id: kiid(&kelvin_engine::kiid::Kiid::random()), column_count: 2, cells: cells.iter().map(cell).collect(), ..Default::default() };
        let definition = bt::Footprint { items: vec![pack_any(&table)], ..Default::default() };
        pack_any(&bt::FootprintInstance { position: Some(Default::default()), definition: Some(definition), ..Default::default() })
    };
    for items in [vec![copy(), copy()], vec![copy()]] {
        let count = items.len();
        let response = send(&mut server, &cmd::CreateItems { header: Some(item_header(board_document("pic_programmer.kicad_pcb"))), items, container: None });
        let created = unpack_any::<cmd::CreateItemsResponse>(&response.message.expect("a message")).expect("a create response");
        let codes: Vec<i32> = created.created_items.iter().map(|item| item.status.as_ref().expect("a status").code).collect();
        assert_eq!(codes, vec![cmd::ItemStatusCode::IscOk as i32; count]);
    }
    let board = &server.engine.design().board.as_ref().expect("a board").1;
    let tables: Vec<Vec<_>> = board
        .footprints
        .iter()
        .flat_map(|footprint| &footprint.drawings)
        .filter_map(|drawing| match drawing {
            Drawing::Table(table) => Some(table.cells.iter().map(|cell| cell.textbox.uuid).collect()),
            _ => None,
        })
        .collect();
    assert_eq!(tables.len(), 3, "every copy is on the board");
    assert_eq!(tables.iter().filter(|held| held[..] == cells).count(), 1, "the first copy keeps the free cell ids");
    let distinct: std::collections::HashSet<_> = tables.iter().flatten().collect();
    assert_eq!(distinct.len(), 6, "the other copies get their own cell ids");

    let later = kelvin_engine::kiid::Kiid::random();
    let pad = bt::Pad { id: kiid(&later), pad_stack: Some(Default::default()), position: Some(Default::default()), ..Default::default() };
    let first = bt::Footprint { items: vec![pack_any(&pad)], ..Default::default() };
    let items = vec![
        pack_any(&bt::FootprintInstance { position: Some(Default::default()), definition: Some(first), ..Default::default() }),
        pack_any(&bt::FootprintInstance { id: kiid(&later), position: Some(Default::default()), definition: Some(Default::default()), ..Default::default() }),
    ];
    send(&mut server, &cmd::CreateItems { header: Some(item_header(board_document("pic_programmer.kicad_pcb"))), items, container: None });
    let board = &server.engine.design().board.as_ref().expect("a board").1;
    assert!(board.footprints.iter().any(|footprint| footprint.uuid == later), "the later footprint keeps its id and the earlier pad gives way");

    server.engine.set_keep_nets_on_commit(false);
    let tracks: Vec<_> = server.engine.design().pcb().tracks.iter().take(2).map(|track| track.uuid()).collect();
    let group = bt::Group {
        name: "Fence".into(),
        items: tracks.iter().map(|id| ct::Kiid { value: id.to_string() }).collect(),
        ..Default::default()
    };
    let request = cmd::CreateItems { header: Some(item_header(board_document("pic_programmer.kicad_pcb"))), items: vec![pack_any(&group)], container: None };
    let response = send(&mut server, &request);
    let made = unpack_any::<cmd::CreateItemsResponse>(response.message.as_ref().unwrap()).unwrap();
    let reply = &made.created_items[0];
    let status = reply.status.as_ref().unwrap();
    assert_eq!(status.code, cmd::ItemStatusCode::IscOk as i32, "{}", status.error_message);
    let group = unpack_any::<bt::Group>(reply.item.as_ref().unwrap()).unwrap();
    let id = kelvin_engine::kiid::Kiid::parse(&group.id.unwrap().value).expect("a plugin must get the id of the group it just created");
    let fence = server.engine.design().pcb().groups.iter().find(|g| g.uuid == id).unwrap();
    assert_eq!(fence.members, tracks);
    assert_eq!(fence.name, "Fence");
    server.engine.step_in_order(false).unwrap();
    assert!(server.engine.design().pcb().groups.iter().all(|g| g.uuid != id));
    assert!(tracks.iter().all(|id| server.engine.design().pcb().tracks.iter().any(|track| track.uuid() == *id)));
    let _ = fs::remove_dir_all(&directory);
}
