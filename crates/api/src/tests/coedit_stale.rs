use super::plan::send_as;
use super::*;
use crate::coedit::Holds;
use crate::kiapi::backplane::coedit as co;
use crate::kiapi::schematic::types as st;
use kelvin_engine::core::Call;
use serde_json::json;

const BOARD: &str = "t.kicad_pcb";
const PARTS: [&str; 2] = ["aaaaaaaa-0000-4000-8000-000000000001", "aaaaaaaa-0000-4000-8000-000000000002"];
const PADS: [&str; 2] = ["bbbbbbbb-0000-4000-8000-000000000001", "bbbbbbbb-0000-4000-8000-000000000002"];
const TRACK: &str = "dddddddd-0000-4000-8000-000000000001";
const LABEL: &str = "eeeeeeee-0000-4000-8000-000000000001";
const SHEET: &str = "ffffffff-0000-4000-8000-000000000001";
const MM: i64 = 1_000_000;
const LONG: Option<ct::Distance> = Some(ct::Distance { value_nm: 500_000 });

fn opened(name: &str) -> Option<ApiServer> {
    if !kelvin_engine::backplane::compatible() {
        return None;
    }
    let directory = scratch(name);
    let part = |at: usize| {
        let field = |name: &str, value: &str, id: usize| format!("(property \"{name}\" \"{value}\" (at 0 -2 0) (layer \"F.SilkS\") (uuid \"cccccccc-0000-4000-8000-0000000000{at}{id}\") (effects (font (size 1 1) (thickness 0.15))))");
        format!(
            "(footprint \"t:R\" (layer \"F.Cu\") (uuid \"{}\") (at {} 100) {} {} (attr smd) (pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (net \"A\") (uuid \"{}\")) (pad \"2\" smd rect (at 1 0) (size 1 1) (layers \"F.Cu\") (net \"B\") (uuid \"bbbbbbbb-0000-4000-8000-00000000001{at}\")))",
            PARTS[at], 100 + 20 * at, field("Reference", &format!("R{at}"), 1), field("Value", "1k", 2), PADS[at]
        )
    };
    let layers = "(layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (5 \"F.SilkS\" user) (7 \"B.SilkS\" user) (25 \"Edge.Cuts\" user) (35 \"F.Fab\" user))";
    let track = format!("(segment (start 100 120) (end 110 120) (width 0.25) (layer \"F.Cu\") (net \"A\") (uuid \"{TRACK}\"))");
    fs::write(directory.join(BOARD), format!("(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") {layers} {} {} {track})", part(0), part(1))).unwrap();
    let text = format!("(text \"one\" (exclude_from_sim no) (at 50 50 0) (effects (font (size 1.27 1.27))) (uuid \"{LABEL}\"))");
    fs::write(directory.join("t.kicad_sch"), format!("(kicad_sch (version 20260101) (generator \"eeschema\") (generator_version \"10.0\") (uuid \"{SHEET}\") (paper \"A4\") (lib_symbols) {text} (sheet_instances (path \"/\" (page \"1\"))))")).unwrap();
    fs::write(directory.join("t.kicad_pro"), "{\"meta\":{\"filename\":\"t.kicad_pro\",\"version\":3}}").unwrap();
    let mut server = ApiServer::new(Engine::open(&directory.join("t.kicad_pro")).unwrap());
    server.set_holds(Some([Holds::default(), Holds::default()]));
    Some(server)
}

fn schematic(server: &ApiServer) -> ct::DocumentSpecifier {
    crate::sch::backplane::open_document(&server.engine).unwrap()
}

fn header(document: ct::DocumentSpecifier, container: Option<&str>) -> Option<ct::ItemHeader> {
    Some(ct::ItemHeader { document: Some(document), container: container.map(|id| ct::Kiid { value: id.to_owned() }), ..Default::default() })
}

fn answer<M: prost::Name + Default>(response: ApiResponse) -> M {
    assert_eq!(status_of(&response), ApiStatusCode::AsOk as i32, "{:?}", response.status);
    M::decode(response.message.unwrap().value.as_slice()).unwrap()
}

fn read_from<M: prost::Name + Default>(server: &mut ApiServer, client: &str, document: ct::DocumentSpecifier, id: &str) -> M {
    let items: cmd::GetItemsResponse = answer(send_as(server, client, &cmd::GetItemsById { header: header(document, None), items: vec![ct::Kiid { value: id.to_owned() }] }));
    unpack_any(&items.items[0]).unwrap()
}

fn read<M: prost::Name + Default>(server: &mut ApiServer, client: &str, id: &str) -> M {
    read_from(server, client, board_document(BOARD), id)
}

fn write_in(server: &mut ApiServer, client: &str, header: Option<ct::ItemHeader>, item: &impl prost::Name) -> cmd::ItemStatusCode {
    let response: cmd::UpdateItemsResponse = answer(send_as(server, client, &cmd::UpdateItems { header, items: vec![pack_any(item)] }));
    response.updated_items[0].status.as_ref().unwrap().code()
}

fn write(server: &mut ApiServer, client: &str, item: &impl prost::Name) {
    assert_eq!(write_in(server, client, header(board_document(BOARD), None), item), cmd::ItemStatusCode::IscOk);
}

fn person_moves(server: &mut ApiServer, id: &str) {
    server.engine.apply_batch(&[Call { command: "item.move".to_owned(), args: json!({ "ids": [id], "dx": MM, "dy": 0 }) }]).unwrap();
}

fn begin(server: &mut ApiServer, client: &str, document: ct::DocumentSpecifier) -> Option<ct::Kiid> {
    answer::<cmd::BeginCommitResponse>(send_as(server, client, &cmd::BeginCommit { header: header(document, None) })).id
}

fn end(server: &mut ApiServer, client: &str, document: ct::DocumentSpecifier, id: Option<ct::Kiid>) {
    let _: cmd::EndCommitResponse = answer(send_as(server, client, &cmd::EndCommit { header: header(document, None), id, action: cmd::CommitAction::CmaCommit as i32, message: "agent".to_owned() }));
}

fn notices(server: &ApiServer, actor: &str) -> Vec<&'static str> {
    server.engine.coedit().log().notices_for(actor, true).iter().map(|notice| notice.kind).collect()
}

fn x(at: &Option<ct::Vector2>) -> i64 {
    at.as_ref().unwrap().x_nm
}

fn turned(mut part: bt::FootprintInstance) -> bt::FootprintInstance {
    part.orientation = Some(ct::Angle { value_degrees: 90.0 });
    part
}

fn state(server: &mut ApiServer) -> (i64, f64) {
    let part: bt::FootprintInstance = read(server, "host", PARTS[0]);
    (x(&part.position), part.orientation.unwrap().value_degrees)
}

#[test]
fn a_commit_of_an_agent_keeps_what_the_person_changed_while_it_was_open() {
    let Some(mut server) = opened("coedit-commit") else { return };
    let part: bt::FootprintInstance = read(&mut server, "agent:one", PARTS[0]);
    let mut pad: bt::Pad = read(&mut server, "agent:one", PADS[1]);
    let mut track: bt::Track = read(&mut server, "agent:one", TRACK);
    let commit = begin(&mut server, "agent:one", board_document(BOARD));
    write(&mut server, "agent:one", &turned(part));
    pad.pad_to_die_length = LONG;
    assert_eq!(write_in(&mut server, "agent:one", header(board_document(BOARD), Some(PARTS[1])), &pad), cmd::ItemStatusCode::IscOk);
    track.width = Some(ct::Distance { value_nm: 400_000 });
    write(&mut server, "agent:one", &track);
    for id in [PARTS[0], PARTS[1], TRACK] {
        person_moves(&mut server, id);
    }
    end(&mut server, "agent:one", board_document(BOARD), commit);
    assert_eq!(state(&mut server), (101 * MM, 90.0));
    let pad: bt::Pad = read(&mut server, "host", PADS[1]);
    assert_eq!((x(&pad.position), pad.pad_to_die_length), (120 * MM, LONG));
    let track: bt::Track = read(&mut server, "host", TRACK);
    assert_eq!((x(&track.start), track.width.unwrap().value_nm), (101 * MM, 400_000));
    assert_eq!(notices(&server, "agent:one"), ["rebased", "rebased", "rebased"]);

    let sheet = schematic(&server);
    let mut text: st::SchematicText = read_from(&mut server, "agent:one", sheet.clone(), LABEL);
    let commit = begin(&mut server, "agent:one", sheet.clone());
    text.text.as_mut().unwrap().text = "two".to_owned();
    assert_eq!(write_in(&mut server, "agent:one", header(sheet.clone(), None), &text), cmd::ItemStatusCode::IscOk);
    person_moves(&mut server, LABEL);
    let before: st::SchematicText = read_from(&mut server, "host", sheet.clone(), LABEL);
    end(&mut server, "agent:one", sheet.clone(), commit);
    let after: st::SchematicText = read_from(&mut server, "host", sheet.clone(), LABEL);
    let (before, after) = (before.text.unwrap(), after.text.unwrap());
    assert_eq!((after.text.as_str(), after.position), ("two", before.position));
}

#[test]
fn copper_keeps_its_net_when_the_person_adds_another_net_during_a_commit() {
    let Some(mut server) = opened("coedit-nets") else { return };
    let new = |id: &str, net: &str, y: i64| {
        let at = |x: i64| Some(ct::Vector2 { x_nm: x * MM, y_nm: y * MM });
        let net = Some(bt::Net { name: net.to_owned(), ..Default::default() });
        bt::Track { id: Some(ct::Kiid { value: id.to_owned() }), start: at(100), end: at(105), width: Some(ct::Distance { value_nm: 250_000 }), layer: bt::BoardLayer::BlFCu as i32, net, ..Default::default() }
    };
    let ids = ["dddddddd-0000-4000-8000-000000000011", "dddddddd-0000-4000-8000-000000000012"];
    let commit = begin(&mut server, "agent:one", board_document(BOARD));
    for (client, id, net, y) in [("agent:one", ids[0], "OF_AGENT", 130), ("person:bom", ids[1], "OF_PERSON", 140)] {
        let _: cmd::CreateItemsResponse = answer(send_as(&mut server, client, &cmd::CreateItems { header: header(board_document(BOARD), None), items: vec![pack_any(&new(id, net, y))], ..Default::default() }));
    }
    end(&mut server, "agent:one", board_document(BOARD), commit);
    let nets = ids.map(|id| read::<bt::Track>(&mut server, "host", id).net.unwrap().name);
    assert_eq!(nets, ["OF_AGENT", "OF_PERSON"]);
}

#[test]
fn only_reading_an_item_makes_the_copy_of_an_agent_current_and_an_undo_makes_it_old() {
    let Some(mut server) = opened("coedit-reads") else { return };
    let part: bt::FootprintInstance = read(&mut server, "agent:one", PARTS[0]);
    person_moves(&mut server, PARTS[0]);
    let _: bc::NetsResponse = answer(send_as(&mut server, "agent:one", &bc::GetNets { board: Some(board_document(BOARD)), ..Default::default() }));
    read::<bt::FootprintInstance>(&mut server, "agent:one", PARTS[1]);
    write(&mut server, "agent:one", &turned(part));
    assert_eq!(state(&mut server), (101 * MM, 90.0), "a request about something else was no look at this part");

    let Some(mut server) = opened("coedit-undone") else { return };
    person_moves(&mut server, PARTS[0]);
    let part: bt::FootprintInstance = read(&mut server, "agent:one", PARTS[0]);
    server.engine.undo().unwrap();
    write(&mut server, "agent:one", &turned(part));
    assert_eq!(state(&mut server), (100 * MM, 90.0), "the undo of the person is their newest edit");
}

#[test]
fn a_pad_that_an_agent_changes_stays_in_the_part_that_the_person_moved() {
    let Some(mut server) = opened("coedit-pad") else { return };
    let mut pad: bt::Pad = read(&mut server, "agent:one", PADS[0]);
    let mut part: bt::FootprintInstance = read(&mut server, "agent:two", PARTS[0]);
    person_moves(&mut server, PARTS[0]);
    pad.pad_to_die_length = LONG;
    assert_eq!(write_in(&mut server, "agent:one", header(board_document(BOARD), Some(PARTS[0])), &pad), cmd::ItemStatusCode::IscOk);
    for item in &mut part.definition.as_mut().unwrap().items {
        if let Some(mut second) = unpack_any::<bt::Pad>(item).filter(|pad| pad.number == "2") {
            second.pad_to_die_length = LONG;
            *item = pack_any(&second);
        }
    }
    write(&mut server, "agent:two", &part);
    let part: bt::FootprintInstance = read(&mut server, "host", PARTS[0]);
    let pads: Vec<bt::Pad> = part.definition.unwrap().items.iter().filter_map(unpack_any).collect();
    assert_eq!(pads.iter().map(|pad| (x(&pad.position), pad.pad_to_die_length)).collect::<Vec<_>>(), [(100 * MM, LONG), (102 * MM, LONG)]);
    assert_eq!(server.collision(), None);
}

#[test]
fn a_waiting_update_waits_for_the_tool_and_the_draft_and_keeps_an_edit_made_before_it_was_sent() {
    let Some(mut server) = opened("coedit-waits") else { return };
    let part: bt::FootprintInstance = read(&mut server, "agent:one", PARTS[0]);
    person_moves(&mut server, PARTS[0]);
    let tool = Holds { defer_deletes: true, ..Holds::default() };
    server.set_holds(Some([tool, Holds::default()]));
    assert_eq!(write_in(&mut server, "agent:one", header(board_document(BOARD), None), &turned(part)), cmd::ItemStatusCode::IscDeferred);
    assert!(!server.process_deferred(), "the tool is still open");
    server.set_holds(Some([Holds::default(), Holds::default()]));
    let draft = server.engine.begin_draft().unwrap();
    assert!(!server.process_deferred() && server.has_waiting(), "a draft is open");
    server.engine.abort_draft(draft);
    assert!(server.process_deferred());
    assert_eq!(state(&mut server), (101 * MM, 90.0));
}

#[test]
fn an_answer_about_one_document_leaves_the_question_of_the_other_and_says_when_it_cannot_be_done() {
    let Some(mut server) = opened("coedit-answers") else { return };
    let mut part: bt::FootprintInstance = read(&mut server, "agent:one", PARTS[0]);
    person_moves(&mut server, PARTS[0]);
    part.position.as_mut().unwrap().x_nm -= 5 * MM;
    write(&mut server, "agent:one", &part);
    assert!(server.collision().is_some());
    let sheet = schematic(&server);
    let take = |document| co::ResolveCollision { document: Some(document), choice: co::CollisionChoice::CcTakeAgents as i32 };
    let left: co::ResolveCollisionResponse = answer(send_as(&mut server, "person:x", &take(sheet.clone())));
    assert_eq!((left.remaining, state(&mut server).0), (0, 101 * MM));
    assert!(server.collision().is_some(), "the question is about the board");

    let draft = server.engine.begin_draft().unwrap();
    assert_eq!(status_of(&send_as(&mut server, "person:x", &take(board_document(BOARD)))), ApiStatusCode::AsBusy as i32);
    server.engine.abort_draft(draft);
    server.engine.apply_batch(&[Call { command: "item.delete".to_owned(), args: json!({ "ids": [PARTS[0]] }) }]).unwrap();
    assert_eq!(status_of(&send_as(&mut server, "person:x", &take(board_document(BOARD)))), ApiStatusCode::AsBadRequest as i32);
    assert_eq!(server.collision(), None);
    assert_eq!(notices(&server, "agent:one"), ["collision", "dropped"]);
}

#[test]
fn a_client_without_a_name_gets_only_its_own_notices_and_the_person_hears_of_an_edit_that_an_undo_took() {
    let Some(mut server) = opened("coedit-notices") else { return };
    let part: bt::FootprintInstance = read(&mut server, "agent:one", PARTS[0]);
    write(&mut server, "agent:one", &turned(part));
    person_moves(&mut server, PARTS[0]);
    let seq = server.engine.coedit().log().of_agents().next().unwrap().seq;
    let undone: co::UndoAgentChangeResponse = answer(send_as(&mut server, "person:x", &co::UndoAgentChange { document: Some(board_document(BOARD)), seq }));
    assert!(undone.undone);
    let all = server.engine.coedit().log().notices_for("", false);
    assert_eq!(all.iter().map(|notice| (notice.kind, notice.actor.as_str())).collect::<Vec<_>>(), [("undo_took_back", "")]);

    server.engine.coedit().log().post(kelvin_engine::core::Notice { kind: "deferred", actor: "agent:one".to_owned(), doc: "pcb", details: json!({}) });
    let nameless: co::GetNoticesResponse = answer(send_as(&mut server, "", &co::GetNotices { actor: String::new(), clear: true }));
    assert_eq!(nameless.notices.len(), 0);
    assert_eq!(notices(&server, "agent:one"), ["deferred"]);
}

fn place(server: &mut ApiServer) -> (i64, f64, Vec<(i64, i64)>) {
    let part: bt::FootprintInstance = read(server, "host", PARTS[0]);
    let pads = part.definition.as_ref().unwrap().items.iter().filter_map(unpack_any::<bt::Pad>).map(|pad| pad.position.unwrap()).map(|at| (at.x_nm, at.y_nm)).collect();
    (x(&part.position), part.orientation.unwrap().value_degrees, pads)
}

fn end_as(server: &mut ApiServer, id: Option<ct::Kiid>) -> i32 {
    status_of(&send_as(server, "agent:one", &cmd::EndCommit { header: header(board_document(BOARD), None), id, action: cmd::CommitAction::CmaCommit as i32, message: String::new() }))
}

#[test]
fn an_undo_of_the_person_during_a_commit_is_not_taken_back_by_a_second_update() {
    let Some(mut server) = opened("coedit-second") else { return };
    let mut part: bt::FootprintInstance = read(&mut server, "agent:one", PARTS[0]);
    let commit = begin(&mut server, "agent:one", board_document(BOARD));
    write(&mut server, "agent:one", &turned(part.clone()));
    person_moves(&mut server, PARTS[0]);
    part.locked = ct::LockedState::LsLocked as i32;
    write(&mut server, "agent:one", &turned(part));
    server.engine.undo().unwrap();
    end(&mut server, "agent:one", board_document(BOARD), commit);
    assert_eq!(state(&mut server), (100 * MM, 90.0));

    let sheet = schematic(&server);
    let mut text: st::SchematicText = read_from(&mut server, "agent:one", sheet.clone(), LABEL);
    let home = text.text.as_ref().unwrap().position;
    let commit = begin(&mut server, "agent:one", sheet.clone());
    for words in ["two", "three"] {
        text.text.as_mut().unwrap().text = words.to_owned();
        assert_eq!(write_in(&mut server, "agent:one", header(sheet.clone(), None), &text), cmd::ItemStatusCode::IscOk);
        if words == "two" {
            person_moves(&mut server, LABEL);
        }
    }
    server.engine.undo().unwrap();
    end(&mut server, "agent:one", sheet.clone(), commit);
    let after: st::SchematicText = read_from(&mut server, "host", sheet, LABEL);
    let after = after.text.unwrap();
    assert_eq!((after.text.as_str(), after.position), ("three", home));
}

#[test]
fn what_an_agent_reads_in_its_own_schematic_commit_is_as_old_as_the_commit() {
    let Some(mut server) = opened("coedit-draft-read") else { return };
    let sheet = schematic(&server);
    let mut text: st::SchematicText = read_from(&mut server, "agent:one", sheet.clone(), LABEL);
    let commit = begin(&mut server, "agent:one", sheet.clone());
    text.text.as_mut().unwrap().text = "two".to_owned();
    write_in(&mut server, "agent:one", header(sheet.clone(), None), &text);
    person_moves(&mut server, LABEL);
    let there: st::SchematicText = read_from(&mut server, "host", sheet.clone(), LABEL);
    let mut text: st::SchematicText = read_from(&mut server, "agent:one", sheet.clone(), LABEL);
    let _: cmd::EndCommitResponse = answer(send_as(&mut server, "agent:one", &cmd::EndCommit { header: header(sheet.clone(), None), id: commit, action: cmd::CommitAction::CmaDrop as i32, message: String::new() }));
    text.text.as_mut().unwrap().text = "three".to_owned();
    write_in(&mut server, "agent:one", header(sheet.clone(), None), &text);
    let after: st::SchematicText = read_from(&mut server, "host", sheet, LABEL);
    let (after, there) = (after.text.unwrap(), there.text.unwrap());
    assert_eq!((after.text.as_str(), after.position), ("three", there.position));
}

#[test]
fn an_update_from_a_copy_that_is_no_longer_kept_is_refused_until_the_agent_reads_again() {
    let Some(mut server) = opened("coedit-unseen") else { return };
    let part: bt::FootprintInstance = read(&mut server, "agent:one", PARTS[0]);
    person_moves(&mut server, PARTS[0]);
    server.engine.save().unwrap();
    server.engine = Engine::open(&server.engine.design().dir.join("t.kicad_pro")).unwrap();
    assert_eq!(write_in(&mut server, "agent:one", header(board_document(BOARD), None), &turned(part)), cmd::ItemStatusCode::IscInvalidData);
    assert_eq!(state(&mut server), (101 * MM, 0.0));
    let part: bt::FootprintInstance = read(&mut server, "agent:one", PARTS[0]);
    write(&mut server, "agent:one", &turned(part));
    assert_eq!(state(&mut server), (101 * MM, 90.0));
}

#[test]
fn an_end_of_a_commit_that_is_refused_changes_nothing() {
    let Some(mut server) = opened("coedit-refused-end") else { return };
    let part: bt::FootprintInstance = read(&mut server, "agent:one", PARTS[0]);
    let commit = begin(&mut server, "agent:one", board_document(BOARD));
    write(&mut server, "agent:one", &turned(part));
    person_moves(&mut server, PARTS[0]);
    let held = Holds { items: [kelvin_engine::kiid::Kiid::parse(PARTS[0]).unwrap()].into(), ..Holds::default() };
    server.set_holds(Some([held, Holds::default()]));
    assert_eq!(end_as(&mut server, Some(ct::Kiid { value: PARTS[1].to_owned() })), ApiStatusCode::AsBadRequest as i32);
    let draft = server.engine.begin_draft().unwrap();
    assert_eq!(end_as(&mut server, commit.clone()), ApiStatusCode::AsBusy as i32);
    server.engine.abort_draft(draft);
    assert!(!server.has_waiting());
    end(&mut server, "agent:one", board_document(BOARD), commit);
    assert_eq!((server.has_waiting(), state(&mut server)), (true, (101 * MM, 0.0)), "the update still waits for the person");

    let Some(mut server) = opened("coedit-wrong-id") else { return };
    let part: bt::FootprintInstance = read(&mut server, "agent:one", PARTS[0]);
    let commit = begin(&mut server, "agent:one", board_document(BOARD));
    write(&mut server, "agent:one", &turned(part));
    person_moves(&mut server, PARTS[0]);
    assert_eq!(end_as(&mut server, None), ApiStatusCode::AsBadRequest as i32);
    end(&mut server, "agent:one", board_document(BOARD), commit);
    assert_eq!(notices(&server, "agent:one"), ["rebased"]);
}

#[test]
fn a_flip_waits_for_the_part_that_the_person_holds_and_keeps_what_the_commit_changed_before() {
    let Some(mut server) = opened("coedit-flip") else { return };
    let mut pad: bt::Pad = read(&mut server, "agent:one", PADS[0]);
    let held = || Some([Holds { items: [kelvin_engine::kiid::Kiid::parse(PARTS[0]).unwrap()].into(), ..Holds::default() }, Holds::default()]);
    let flip = bc::FlipItems { header: header(board_document(BOARD), None), items: vec![ct::Kiid { value: PARTS[0].to_owned() }], direction: bc::BoardFlipDirection::BfdLeftRight as i32 };
    let back = |server: &mut ApiServer| read::<bt::FootprintInstance>(server, "host", PARTS[0]).layer == bt::BoardLayer::BlBCu as i32;
    server.set_holds(held());
    assert_eq!((status_of(&send_as(&mut server, "agent:one", &flip)), back(&mut server)), (ApiStatusCode::AsBusy as i32, false));
    server.set_holds(Some([Holds::default(), Holds::default()]));
    let commit = begin(&mut server, "agent:one", board_document(BOARD));
    pad.pad_to_die_length = LONG;
    write_in(&mut server, "agent:one", header(board_document(BOARD), Some(PARTS[0])), &pad);
    let _: bc::FlipItemsResponse = answer(send_as(&mut server, "agent:one", &flip));
    server.set_holds(held());
    assert_eq!((end_as(&mut server, commit.clone()), back(&mut server)), (ApiStatusCode::AsBusy as i32, false));
    server.set_holds(Some([Holds::default(), Holds::default()]));
    end(&mut server, "agent:one", board_document(BOARD), commit);
    let pad: bt::Pad = read(&mut server, "host", PADS[0]);
    assert_eq!((back(&mut server), pad.pad_to_die_length), (true, LONG));
}

#[test]
fn a_client_without_a_name_hears_what_became_of_its_update() {
    let Some(mut server) = opened("coedit-nameless") else { return };
    let part: bt::FootprintInstance = read(&mut server, "", PARTS[0]);
    person_moves(&mut server, PARTS[0]);
    write(&mut server, "", &turned(part));
    let told: co::GetNoticesResponse = answer(send_as(&mut server, "", &co::GetNotices { actor: String::new(), clear: true }));
    assert_eq!(told.notices.iter().map(|notice| notice.kind.as_str()).collect::<Vec<_>>(), ["rebased"]);
}

#[test]
fn the_pads_follow_a_part_that_the_person_turned_and_an_agent_moved() {
    let Some(mut server) = opened("coedit-turned") else { return };
    let mut part: bt::FootprintInstance = read(&mut server, "agent:one", PARTS[0]);
    let turn = bc::KelvinRotateItems { header: header(board_document(BOARD), None), items: vec![ct::Kiid { value: PARTS[0].to_owned() }], angle: Some(ct::Angle { value_degrees: 90.0 }), center: part.position, ..Default::default() };
    let _: bc::KelvinMoveItemsResponse = answer(send_as(&mut server, "person:x", &turn));
    let (_, angle, pads) = place(&mut server);
    part.position.as_mut().unwrap().x_nm += 5 * MM;
    for item in &mut part.definition.as_mut().unwrap().items {
        if let Some(mut pad) = unpack_any::<bt::Pad>(item) {
            pad.position.as_mut().unwrap().x_nm += 5 * MM;
            *item = pack_any(&pad);
        }
    }
    write(&mut server, "agent:one", &part);
    assert_eq!(place(&mut server), (105 * MM, angle, pads.into_iter().map(|(x, y)| (x + 5 * MM, y)).collect()));
    assert_eq!(server.collision(), None);
}

#[test]
fn two_pads_changed_before_and_after_the_person_moved_the_part_stay_in_it() {
    let Some(mut server) = opened("coedit-two-pads") else { return };
    let second = "bbbbbbbb-0000-4000-8000-000000000010";
    let mut pads: Vec<bt::Pad> = [PADS[0], second].iter().map(|id| read(&mut server, "agent:one", id)).collect();
    let commit = begin(&mut server, "agent:one", board_document(BOARD));
    for (at, pad) in pads.iter_mut().enumerate() {
        pad.pad_to_die_length = LONG;
        assert_eq!(write_in(&mut server, "agent:one", header(board_document(BOARD), Some(PARTS[0])), pad), cmd::ItemStatusCode::IscOk);
        if at == 0 {
            person_moves(&mut server, PARTS[0]);
        }
    }
    end(&mut server, "agent:one", board_document(BOARD), commit);
    assert_eq!(place(&mut server), (101 * MM, 0.0, vec![(100 * MM, 100 * MM), (102 * MM, 100 * MM)]));
    for id in [PADS[0], second] {
        assert_eq!(read::<bt::Pad>(&mut server, "host", id).pad_to_die_length, LONG);
    }
}

#[test]
fn a_new_group_goes_on_without_an_item_that_the_person_deleted() {
    let Some(mut server) = opened("coedit-group") else { return };
    let id = |value: &str| ct::Kiid { value: value.to_owned() };
    let group = "99999999-0000-4000-8000-000000000001";
    let commit = begin(&mut server, "agent:one", board_document(BOARD));
    let made: cmd::CreateItemsResponse = answer(send_as(&mut server, "agent:one", &cmd::CreateItems { header: header(board_document(BOARD), None), items: vec![pack_any(&bt::Group { id: Some(id(group)), name: "pair".to_owned(), items: vec![id(TRACK), id(PARTS[1])], ..Default::default() })], ..Default::default() }));
    assert_eq!(made.created_items[0].status.as_ref().unwrap().code(), cmd::ItemStatusCode::IscOk);
    server.engine.apply_batch(&[Call { command: "item.delete".to_owned(), args: json!({ "ids": [TRACK] }) }]).unwrap();
    end(&mut server, "agent:one", board_document(BOARD), commit);
    let made: bt::Group = read(&mut server, "host", group);
    assert_eq!(made.items, [id(PARTS[1])]);
}

#[test]
fn taking_the_change_of_the_agent_brings_back_a_line_that_the_person_deleted() {
    if !kelvin_engine::backplane::compatible() {
        return;
    }
    let with = |items: Vec<bt::Pad>| pack_any(&bt::FootprintInstance { definition: Some(bt::Footprint { items: items.iter().map(pack_any).collect(), ..Default::default() }), ..Default::default() });
    let pad = |number: &str| bt::Pad { id: Some(ct::Kiid { value: PADS[0].to_owned() }), number: number.to_owned(), ..Default::default() };
    for (agent_wins, left) in [(true, 1), (false, 0)] {
        let merged = crate::proto_merge::three_way(&with(vec![pad("1")]), &with(Vec::new()), &with(vec![pad("2")]), agent_wins).unwrap();
        let items = unpack_any::<bt::FootprintInstance>(&merged.item).unwrap().definition.unwrap().items;
        assert_eq!((items.len(), merged.kept_from_person.len()), (left, 1));
    }
}

const CHILD: &str = "ffffffff-0000-4000-8000-000000000002";
const BOTH: [&str; 2] = ["ffffffff-0000-4000-8000-000000000011", "ffffffff-0000-4000-8000-000000000012"];
const SYMBOL: &str = "eeeeeeee-0000-4000-8000-000000000009";

#[test]
fn both_instances_of_a_symbol_on_a_shared_sheet_keep_the_reference_that_a_commit_gave_them() {
    if !kelvin_engine::backplane::compatible() {
        return;
    }
    let directory = scratch("coedit-shared-sheet");
    let field = |name: &str, value: &str| format!("(property \"{name}\" \"{value}\" (at 0 0 0) (effects (font (size 1.27 1.27))))");
    let sheet = |at: usize| format!("(sheet (at {} 40) (size 20 10) (uuid \"{}\") {} {} (instances (project \"t\" (path \"/{SHEET}\" (page \"{}\")))))", 40 + 40 * at, BOTH[at], field("Sheetname", &format!("c{at}")), field("Sheetfile", "c.kicad_sch"), at + 2);
    fs::write(directory.join("t.kicad_sch"), format!("(kicad_sch (version 20260101) (generator \"eeschema\") (generator_version \"10.0\") (uuid \"{SHEET}\") (paper \"A4\") (lib_symbols) {} {} (sheet_instances (path \"/\" (page \"1\"))))", sheet(0), sheet(1))).unwrap();
    let library = format!("(symbol \"t:R\" (exclude_from_sim no) (in_bom yes) (on_board yes) {} {} (symbol \"R_1_1\" (pin passive line (at 0 3.81 270) (length 1.27) (name \"~\" (effects (font (size 1.27 1.27)))) (number \"1\" (effects (font (size 1.27 1.27)))))))", field("Reference", "R"), field("Value", "R"));
    let paths: String = (0..2).map(|at| format!("(path \"/{SHEET}/{}\" (reference \"R{}\") (unit 1))", BOTH[at], at + 1)).collect();
    let symbol = format!("(symbol (lib_id \"t:R\") (at 100 100 0) (unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) (uuid \"{SYMBOL}\") {} {} (pin \"1\" (uuid \"eeeeeeee-0000-4000-8000-000000000010\")) (instances (project \"t\" {paths})))", field("Reference", "R1"), field("Value", "1k"));
    fs::write(directory.join("c.kicad_sch"), format!("(kicad_sch (version 20260101) (generator \"eeschema\") (generator_version \"10.0\") (uuid \"{CHILD}\") (paper \"A4\") (lib_symbols {library}) {symbol})")).unwrap();
    fs::write(directory.join("t.kicad_pro"), "{\"meta\":{\"filename\":\"t.kicad_pro\",\"version\":3}}").unwrap();
    let mut server = ApiServer::new(Engine::open(&directory.join("t.kicad_pro")).unwrap());
    server.set_holds(Some([Holds::default(), Holds::default()]));
    let on = |server: &ApiServer, at: usize| {
        let mut document = schematic(server);
        document.identifier = Some(ct::document_specifier::Identifier::SheetPath(ct::SheetPath { path: [SHEET, BOTH[at]].map(|id| ct::Kiid { value: id.to_owned() }).to_vec(), ..Default::default() }));
        document
    };
    let reference = |symbol: &st::SchematicSymbolInstance| symbol.reference_field.as_ref().unwrap().text.as_ref().unwrap().text.clone();
    let document = schematic(&server);
    let commit = begin(&mut server, "agent:one", document);
    for at in 0..2 {
        let document = on(&server, at);
        let mut symbol: st::SchematicSymbolInstance = read_from(&mut server, "agent:one", document.clone(), SYMBOL);
        symbol.reference_field.as_mut().unwrap().text.as_mut().unwrap().text = format!("R{}", at + 5);
        assert_eq!(write_in(&mut server, "agent:one", header(document, None), &symbol), cmd::ItemStatusCode::IscOk);
    }
    person_moves(&mut server, SYMBOL);
    let document = schematic(&server);
    end(&mut server, "agent:one", document, commit);
    let after = [0, 1].map(|at| {
        let document = on(&server, at);
        reference(&read_from(&mut server, "host", document, SYMBOL))
    });
    assert_eq!(after, ["R5", "R6"]);
}
