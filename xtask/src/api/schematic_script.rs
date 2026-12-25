use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use kelvin_api::kiapi::common::commands as cmd;
use kelvin_api::kiapi::common::types as ct;
use kelvin_api::kiapi::common::{ApiResponse, ApiStatusCode};
use kelvin_api::nng::RequestClient;
use kelvin_api::server::ApiServer;
use kelvin_engine::core::Engine;
use kelvin_engine::kiid::Kiid;

use super::common_script::pcb_document;
use super::{error, ok, request, with_server, Snapshot, Tally};

const SIZE_LIMIT: u64 = 1_500_000;
const BOARD_TYPE_URL: &str = "type.googleapis.com/kiapi.board.types.Track";

pub fn run_all(tally: &mut Tally, client: &mut RequestClient, shared: &Arc<Mutex<Option<ApiServer>>>, filter: Option<&str>, schematics: &mut usize) {
    for (path, name) in crate::corpus_cases(&["kicad_sch"], filter) {
        if fs::metadata(&path).map_or(0, |meta| meta.len()) > SIZE_LIMIT {
            continue;
        }
        let Ok(engine) = Engine::open(&path) else { continue };
        if engine.design().schematic.is_none() {
            continue;
        }
        let api = ApiServer::new(engine);
        let token = api.token().to_string();
        *shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(api);
        eprintln!("{name}: schematic script");
        run(tally, client, shared, &name, &path, &token);
        *schematics += 1;
    }
}

fn run(tally: &mut Tally, client: &mut RequestClient, shared: &Arc<Mutex<Option<ApiServer>>>, name: &str, path: &PathBuf, token: &str) {
    let mut send = |label: &str, bytes: Vec<u8>, expected: ApiResponse| {
        let got = client.request(&bytes).unwrap_or_else(|e| panic!("{name}: {label}: {e}"));
        tally.response(name, label, &got, &expected);
    };
    let with_board = with_server(shared, |api| api.engine.design().board.is_some());
    let file_name = path.file_name().map_or(String::new(), |file| file.to_string_lossy().into_owned());
    let document = ct::DocumentSpecifier { r#type: ct::DocumentType::DoctypeSchematic as i32, project: None, identifier: Some(ct::document_specifier::Identifier::BoardFilename(file_name.clone())) };
    let pcb = ct::DocumentSpecifier { r#type: ct::DocumentType::DoctypePcb as i32, project: None, identifier: Some(ct::document_specifier::Identifier::BoardFilename(file_name.clone())) };
    let header = |container: Option<&str>| Some(ct::ItemHeader { document: Some(document.clone()), container: container.map(|value| ct::Kiid { value: value.to_string() }), field_mask: None });
    let unhandled = |kind: &str| error(token, ApiStatusCode::AsUnhandled, &format!("no handler available for request of type kiapi.common.commands.{kind}"));
    let for_pcb_document = |kind: &str| {
        if with_board {
            error(token, ApiStatusCode::AsBadRequest, &format!("the requested document {file_name} is not open"))
        } else {
            unhandled(kind)
        }
    };
    let first_item = with_server(shared, |api| {
        let schematic = api.engine.design().schematic.as_ref().expect("a schematic");
        schematic.top_levels.first().and_then(|top| schematic.screens[top.screen].screen.items.first().map(kelvin_engine::sch::screen::SchItem::uuid))
    });
    let track = prost_types::Any { type_url: BOARD_TYPE_URL.to_string(), value: Vec::new() };
    let stranger = prost_types::Any { type_url: "type.googleapis.com/kiapi.schematic.types.Line".to_string(), value: Vec::new() };
    let result = |code: cmd::ItemStatusCode, message: &str, item: &prost_types::Any| (cmd::ItemStatus { code: code as i32, error_message: message.to_string() }, item.clone());

    send(
        "GetOpenDocuments",
        request(token, &cmd::GetOpenDocuments { r#type: ct::DocumentType::DoctypeSchematic as i32 }),
        ok(token, &cmd::GetOpenDocumentsResponse { documents: vec![document.clone()] }),
    );
    let board_document = with_board.then(|| with_server(shared, |api| {
        let snapshot = Snapshot::of(&api.engine);
        let directory = format!("{}{}", snapshot.dir.display(), std::path::MAIN_SEPARATOR);
        ct::DocumentSpecifier { project: Some(ct::ProjectSpecifier { name: snapshot.project_name.clone(), path: directory }), ..pcb_document(&snapshot) }
    }));
    send(
        "GetOpenDocuments (pcb)",
        request(token, &cmd::GetOpenDocuments { r#type: ct::DocumentType::DoctypePcb as i32 }),
        match board_document {
            Some(document) => ok(token, &cmd::GetOpenDocumentsResponse { documents: vec![document] }),
            None => unhandled("GetOpenDocuments"),
        },
    );

    for (label, kind) in [("CreateItems", true), ("UpdateItems", false)] {
        let build = |header: Option<ct::ItemHeader>, items: Vec<prost_types::Any>| {
            if kind {
                request(token, &cmd::CreateItems { header, items, container: None })
            } else {
                request(token, &cmd::UpdateItems { header, items })
            }
        };
        let answer = |results: Vec<(cmd::ItemStatus, prost_types::Any)>| {
            if kind {
                ok(
                    token,
                    &cmd::CreateItemsResponse {
                        header: None,
                        status: ct::ItemRequestStatus::IrsOk as i32,
                        created_items: results.into_iter().map(|(status, item)| cmd::ItemCreationResult { status: Some(status), item: Some(item) }).collect(),
                    },
                )
            } else {
                ok(
                    token,
                    &cmd::UpdateItemsResponse {
                        header: None,
                        status: ct::ItemRequestStatus::IrsOk as i32,
                        updated_items: results.into_iter().map(|(status, item)| cmd::ItemUpdateResult { status: Some(status), item: Some(item) }).collect(),
                    },
                )
            }
        };
        send(&format!("{label} (no header)"), build(None, vec![track.clone()]), unhandled(label));
        send(&format!("{label} (a pcb document)"), build(Some(ct::ItemHeader { document: Some(pcb.clone()), container: None, field_mask: None }), vec![track.clone()]), for_pcb_document(label));
        send(
            &format!("{label} (no container)"),
            build(header(None), vec![track.clone(), stranger.clone()]),
            answer(vec![
                result(cmd::ItemStatusCode::IscInvalidType, "Tried to create an item in a null container", &track),
                result(cmd::ItemStatusCode::IscInvalidType, &format!("Could not decode a valid type from {}", stranger.type_url), &stranger),
            ]),
        );
        let missing = "6f1d7a22-35f4-4c1a-a0e5-8b1d7a3c9e10";
        send(
            &format!("{label} (a container that is not there)"),
            build(header(Some(missing)), vec![track.clone()]),
            error(token, ApiStatusCode::AsBadRequest, &format!("The requested container {missing} does not exist in this document")),
        );
        if let Some(container) = first_item {
            send(
                &format!("{label} (an item as the container)"),
                build(header(Some(&container.to_string())), vec![track.clone(), stranger.clone()]),
                answer(vec![
                    result(cmd::ItemStatusCode::IscInvalidType, "Tried to create an item of type PCB_TRACE_T, which is unhandled", &track),
                    result(cmd::ItemStatusCode::IscInvalidType, &format!("Could not decode a valid type from {}", stranger.type_url), &stranger),
                ]),
            );
        }
    }

    let delete = |header: Option<ct::ItemHeader>, ids: &[&str]| {
        request(token, &cmd::DeleteItems { header, item_ids: ids.iter().map(|id| ct::Kiid { value: id.to_string() }).collect() })
    };
    send("DeleteItems (no header)", delete(None, &["6f1d7a22-35f4-4c1a-a0e5-8b1d7a3c9e10"]), unhandled("DeleteItems"));
    send("DeleteItems (no ids)", delete(header(None), &[]), error(token, ApiStatusCode::AsBadRequest, "no valid items to delete were given"));
    let ids = ["a0000000-0000-4000-8000-000000000003", "a0000000-0000-4000-8000-000000000001", "a0000000-0000-4000-8000-000000000002"];
    let mut sorted: Vec<Kiid> = ids.iter().map(|id| Kiid::parse(id).expect("a valid id")).collect();
    sorted.sort();
    send(
        "DeleteItems (ids that are not there)",
        delete(header(None), &ids),
        ok(
            token,
            &cmd::DeleteItemsResponse {
                header: None,
                status: ct::ItemRequestStatus::IrsOk as i32,
                deleted_items: sorted.iter().map(|id| cmd::ItemDeletionResult { id: Some(ct::Kiid { value: id.to_string() }), status: cmd::ItemDeletionStatus::IdsNonexistent as i32 }).collect(),
            },
        ),
    );
    let hit = |header: Option<ct::ItemHeader>| request(token, &cmd::HitTest { header, id: Some(ct::Kiid { value: ids[0].to_string() }), position: None, tolerance: 0 });
    send("HitTest (no header)", hit(None), unhandled("HitTest"));
    send("HitTest", hit(header(None)), error(token, ApiStatusCode::AsBadRequest, "the requested item ID is not present in the given document"));
    send("BeginCommit (a pcb document)", request(token, &cmd::BeginCommit { header: Some(ct::ItemHeader { document: Some(pcb.clone()), container: None, field_mask: None }) }), for_pcb_document("BeginCommit"));
    send("EndCommit (a pcb document)", request(token, &cmd::EndCommit { header: Some(ct::ItemHeader { document: Some(pcb), container: None, field_mask: None }), id: None, action: 0, message: String::new() }), for_pcb_document("EndCommit"));
}
