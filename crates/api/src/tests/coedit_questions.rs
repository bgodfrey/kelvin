use super::coedit_stale::*;
use super::plan::send_as;
use super::*;
use crate::coedit::Holds;
use crate::kiapi::backplane::coedit as co;
use crate::kiapi::schematic::types as st;
use kelvin_engine::core::Call;
use serde_json::json;

const CHILD: &str = "ffffffff-0000-4000-8000-000000000002";
const BOTH: [&str; 2] = ["ffffffff-0000-4000-8000-000000000011", "ffffffff-0000-4000-8000-000000000012"];
const SYMBOL: &str = "eeeeeeee-0000-4000-8000-000000000009";

fn shared_sheet(name: &str) -> Option<ApiServer> {
    if !kelvin_engine::backplane::compatible() {
        return None;
    }
    let directory = scratch(name);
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
    Some(server)
}

fn instance(server: &ApiServer, at: usize) -> ct::DocumentSpecifier {
    let path = [SHEET, BOTH[at]].map(|id| ct::Kiid { value: id.to_owned() }).to_vec();
    ct::DocumentSpecifier { identifier: Some(ct::document_specifier::Identifier::SheetPath(ct::SheetPath { path, ..Default::default() })), ..schematic(server) }
}

#[test]
fn both_instances_of_a_symbol_on_a_shared_sheet_keep_the_reference_that_a_commit_gave_them() {
    let Some(mut server) = shared_sheet("coedit-shared-sheet") else { return };
    let reference = |symbol: &st::SchematicSymbolInstance| symbol.reference_field.as_ref().unwrap().text.as_ref().unwrap().text.clone();
    let document = schematic(&server);
    let commit = begin(&mut server, "agent:one", document);
    for at in 0..2 {
        let document = instance(&server, at);
        let mut symbol: st::SchematicSymbolInstance = read_from(&mut server, "agent:one", document.clone(), SYMBOL);
        symbol.reference_field.as_mut().unwrap().text.as_mut().unwrap().text = format!("R{}", at + 5);
        assert_eq!(write_in(&mut server, "agent:one", header(document, None), &symbol), cmd::ItemStatusCode::IscOk);
    }
    person_moves(&mut server, SYMBOL);
    let document = schematic(&server);
    end(&mut server, "agent:one", document, commit);
    let after = [0, 1].map(|at| {
        let document = instance(&server, at);
        reference(&read_from(&mut server, "host", document, SYMBOL))
    });
    assert_eq!(after, ["R5", "R6"]);
}

#[test]
fn the_change_of_a_commit_to_a_symbol_on_a_sub_sheet_can_be_taken() {
    let Some(mut server) = shared_sheet("coedit-take-sub-sheet") else { return };
    let (sheet, document) = (schematic(&server), instance(&server, 1));
    let commit = begin(&mut server, "agent:one", sheet.clone());
    let mut symbol: st::SchematicSymbolInstance = read_from(&mut server, "agent:one", document.clone(), SYMBOL);
    symbol.position.as_mut().unwrap().x_nm += 5 * MM;
    assert_eq!(write_in(&mut server, "agent:one", header(document.clone(), None), &symbol), cmd::ItemStatusCode::IscOk);
    person_moves(&mut server, SYMBOL);
    end(&mut server, "agent:one", sheet.clone(), commit);
    assert!(server.collision().is_some());
    let take = co::ResolveCollision { document: Some(sheet), choice: co::CollisionChoice::CcTakeAgents as i32 };
    let _: co::ResolveCollisionResponse = answer(send_as(&mut server, "person:x", &take));
    let after: st::SchematicSymbolInstance = read_from(&mut server, "host", document, SYMBOL);
    assert_eq!(x(&after.position), 105 * MM);
}

fn changes<M: prost::Name + Default>(server: &mut ApiServer, client: &str, document: &ct::DocumentSpecifier, id: &str, change: impl FnOnce(&mut M)) {
    let mut item: M = read_from(server, client, document.clone(), id);
    change(&mut item);
    assert_eq!(write_in(server, client, header(document.clone(), None), &item), cmd::ItemStatusCode::IscOk);
}

fn deletes(server: &mut ApiServer, id: &str) {
    server.engine.apply_batch(&[Call { command: "item.delete".to_owned(), args: json!({ "ids": [id] }) }]).unwrap();
}

fn resolve(server: &mut ApiServer, document: &ct::DocumentSpecifier, choice: co::CollisionChoice) -> u32 {
    answer::<co::ResolveCollisionResponse>(send_as(server, "person:x", &co::ResolveCollision { document: Some(document.clone()), choice: choice as i32 })).remaining
}

fn wide(nm: i64) -> impl FnOnce(&mut bt::Track) {
    move |track| track.width = Some(ct::Distance { value_nm: nm })
}

fn left(track: &mut bt::Track) {
    for at in [&mut track.start, &mut track.end] {
        at.as_mut().unwrap().x_nm -= 5 * MM;
    }
}

fn named(name: &str) -> impl FnOnce(&mut st::SchematicSymbolInstance) {
    let name = name.to_owned();
    move |symbol| symbol.reference_field.as_mut().unwrap().text.as_mut().unwrap().text = name
}

fn name_at(server: &mut ApiServer, at: usize) -> String {
    let document = instance(server, at);
    let symbol: st::SchematicSymbolInstance = read_from(server, "host", document, SYMBOL);
    symbol.reference_field.unwrap().text.unwrap().text
}

#[test]
fn a_commit_on_a_sub_sheet_goes_on_when_the_person_adds_or_deletes_another_sheet() {
    for adds in [true, false] {
        let Some(mut server) = shared_sheet(&format!("coedit-sheets-{adds}")) else { return };
        let (sheet, document) = (schematic(&server), instance(&server, 1));
        let commit = begin(&mut server, "agent:one", sheet.clone());
        changes(&mut server, "agent:one", &document, SYMBOL, named("R6"));
        if adds {
            let mut third: st::SheetSymbol = read_from(&mut server, "person:x", sheet.clone(), BOTH[0]);
            third.id = Some(ct::Kiid { value: "ffffffff-0000-4000-8000-000000000010".to_owned() });
            third.position.as_mut().unwrap().y_nm += 40 * MM;
            third.name_field.as_mut().unwrap().text.as_mut().unwrap().text = "c2".to_owned();
            let made: cmd::CreateItemsResponse = answer(send_as(&mut server, "person:x", &cmd::CreateItems { header: header(sheet.clone(), None), items: vec![pack_any(&third)], ..Default::default() }));
            assert_eq!(made.created_items[0].status.as_ref().unwrap().code(), cmd::ItemStatusCode::IscOk);
        } else {
            deletes(&mut server, BOTH[0]);
        }
        person_moves(&mut server, SYMBOL);
        assert_eq!(server.engine.design().schematic().hierarchy.len(), if adds { 4 } else { 2 });
        end(&mut server, "agent:one", sheet, commit);
        assert_eq!(name_at(&mut server, 1), "R6", "adds {adds}");
        if adds {
            assert_eq!(name_at(&mut server, 0), "R1");
        }
    }
}

#[test]
fn each_instance_of_a_shared_sheet_has_its_own_question_about_the_reference() {
    let Some(mut server) = shared_sheet("coedit-two-questions") else { return };
    let sheet = schematic(&server);
    let commit = begin(&mut server, "agent:one", sheet.clone());
    for (client, names) in [("agent:one", ["R5", "R6"]), ("person:x", ["R8", "R9"])] {
        for (at, name) in names.iter().enumerate() {
            let document = instance(&server, at);
            changes(&mut server, client, &document, SYMBOL, named(name));
        }
    }
    end(&mut server, "agent:one", sheet.clone(), commit);
    assert_eq!([name_at(&mut server, 0), name_at(&mut server, 1)], ["R8", "R9"]);
    assert_eq!(resolve(&mut server, &sheet, co::CollisionChoice::CcKeepMine), 1);
    assert_eq!(resolve(&mut server, &sheet, co::CollisionChoice::CcTakeAgents), 0);
    assert_eq!([name_at(&mut server, 0), name_at(&mut server, 1)], ["R8", "R6"]);
}

#[test]
fn a_group_goes_on_without_an_item_that_the_commit_changed_and_the_person_deleted() {
    let Some(mut server) = opened("coedit-group-changed") else { return };
    let id = |value: &str| ct::Kiid { value: value.to_owned() };
    let group = "99999999-0000-4000-8000-000000000003";
    let board = board_document(BOARD);
    let commit = begin(&mut server, "agent:one", board.clone());
    changes(&mut server, "agent:one", &board, TRACK, wide(400_000));
    let pair = bt::Group { id: Some(id(group)), name: "pair".to_owned(), items: vec![id(TRACK), id(PARTS[1])], ..Default::default() };
    let _: cmd::CreateItemsResponse = answer(send_as(&mut server, "agent:one", &cmd::CreateItems { header: header(board.clone(), None), items: vec![pack_any(&pair)], ..Default::default() }));
    deletes(&mut server, TRACK);
    end(&mut server, "agent:one", board, commit);
    let made: bt::Group = read(&mut server, "host", group);
    assert_eq!(made.items, [id(PARTS[1])]);
}

#[test]
fn two_questions_about_one_item_are_both_asked() {
    let Some(mut server) = opened("coedit-two-fields") else { return };
    let board = board_document(BOARD);
    let mut old: bt::Track = read(&mut server, "agent:one", TRACK);
    changes(&mut server, "person:x", &board, TRACK, wide(300_000));
    wide(400_000)(&mut old);
    write(&mut server, "agent:one", &old);
    let mut old: bt::Track = read(&mut server, "agent:one", TRACK);
    person_moves(&mut server, TRACK);
    left(&mut old);
    write(&mut server, "agent:one", &old);
    let track: bt::Track = read(&mut server, "host", TRACK);
    assert_eq!((x(&track.start), track.width.unwrap().value_nm), (101 * MM, 300_000));
    assert_eq!(resolve(&mut server, &board, co::CollisionChoice::CcTakeAgents), 1);
    assert_eq!(resolve(&mut server, &board, co::CollisionChoice::CcTakeAgents), 0);
    let track: bt::Track = read(&mut server, "host", TRACK);
    assert_eq!((x(&track.start), track.width.unwrap().value_nm), (95 * MM, 400_000));
}

#[test]
fn a_question_that_comes_up_in_an_open_commit_is_asked_when_it_ends_and_not_when_it_is_dropped() {
    for (action, asks) in [(cmd::CommitAction::CmaCommit, true), (cmd::CommitAction::CmaDrop, false)] {
        let Some(mut server) = opened(&format!("coedit-asks-{asks}")) else { return };
        let board = board_document(BOARD);
        let id = begin(&mut server, "agent:one", board.clone());
        changes(&mut server, "agent:one", &board, TRACK, left);
        person_moves(&mut server, TRACK);
        changes(&mut server, "agent:one", &board, PARTS[1], |part: &mut bt::FootprintInstance| part.locked = ct::LockedState::LsLocked as i32);
        assert_eq!(server.collision(), None, "the commit is still open");
        let _: cmd::EndCommitResponse = answer(send_as(&mut server, "agent:one", &cmd::EndCommit { header: header(board.clone(), None), id, action: action as i32, message: String::new() }));
        assert_eq!(server.collision().is_some(), asks);
        if asks {
            resolve(&mut server, &board, co::CollisionChoice::CcTakeAgents);
        }
        let track: bt::Track = read(&mut server, "host", TRACK);
        assert_eq!(x(&track.start), if asks { 95 * MM } else { 101 * MM });
    }
}

#[test]
fn a_change_that_the_person_took_back_does_not_make_the_copy_of_an_agent_old() {
    let Some(mut server) = opened("coedit-took-back") else { return };
    let part: bt::FootprintInstance = read(&mut server, "agent:one", PARTS[0]);
    let mut track: bt::Track = read(&mut server, "agent:one", TRACK);
    for id in [PARTS[0], TRACK] {
        person_moves(&mut server, id);
        server.engine.undo().unwrap();
    }
    server.engine.redo().unwrap();
    write(&mut server, "agent:one", &turned(part));
    wide(400_000)(&mut track);
    write(&mut server, "agent:one", &track);
    let track: bt::Track = read(&mut server, "host", TRACK);
    assert_eq!((state(&mut server), x(&track.start), track.width.unwrap().value_nm), ((100 * MM, 90.0), 101 * MM, 400_000));
    assert_eq!(server.collision(), None);
}

#[test]
fn a_refused_move_leaves_no_commit_behind() {
    let Some(mut server) = opened("coedit-refused-move") else { return };
    let items = [TRACK, PADS[0]].map(|id| ct::Kiid { value: id.to_owned() }).to_vec();
    let refused = bc::KelvinMoveItems { header: header(board_document(BOARD), None), items, delta: Some(ct::Vector2 { x_nm: MM, y_nm: 0 }), ..Default::default() };
    assert_ne!(status_of(&send_as(&mut server, "agent:one", &refused)), ApiStatusCode::AsOk as i32);
    let commit = begin(&mut server, "agent:one", board_document(BOARD));
    changes(&mut server, "agent:one", &board_document(BOARD), TRACK, wide(400_000));
    end(&mut server, "agent:one", board_document(BOARD), commit);
    assert_eq!(read::<bt::Track>(&mut server, "host", TRACK).width.unwrap().value_nm, 400_000);
}

#[test]
fn an_old_copy_that_an_agent_sends_again_does_not_take_back_a_move_of_the_person() {
    let Some(mut server) = opened("coedit-sent-again") else { return };
    let mut track: bt::Track = read(&mut server, "agent:one", TRACK);
    person_moves(&mut server, TRACK);
    for width in [300_000, 400_000, 500_000] {
        wide(width)(&mut track);
        write(&mut server, "agent:one", &track);
        let now: bt::Track = read(&mut server, "host", TRACK);
        assert_eq!((x(&now.start), now.width.unwrap().value_nm), (101 * MM, width));
    }
    assert_eq!(server.collision(), None);
}

#[test]
fn an_answer_with_a_move_that_the_person_undid_does_not_bring_the_move_back() {
    let Some(mut server) = opened("coedit-answered") else { return };
    let board = board_document(BOARD);
    let mut track: bt::Track = read(&mut server, "agent:one", TRACK);
    person_moves(&mut server, TRACK);
    for width in [300_000, 400_000] {
        wide(width)(&mut track);
        let request = cmd::UpdateItems { header: header(board.clone(), None), items: vec![pack_any(&track)] };
        let done: cmd::UpdateItemsResponse = answer(send_as(&mut server, "agent:one", &request));
        track = unpack_any(done.updated_items[0].item.as_ref().unwrap()).unwrap();
        if width == 300_000 {
            assert_eq!(x(&track.start), 101 * MM);
            server.engine.undo().unwrap();
        }
    }
    assert_eq!(resolve(&mut server, &board, co::CollisionChoice::CcTakeAgents), 0, "the undo took the first width back, so the person is asked about the second");
    let now: bt::Track = read(&mut server, "host", TRACK);
    assert_eq!((x(&now.start), now.width.unwrap().value_nm), (100 * MM, 400_000));
}

#[test]
fn an_agent_reads_and_deletes_in_its_own_commit_what_the_commit_holds() {
    let Some(mut server) = opened("coedit-own-commit") else { return };
    let board = board_document(BOARD);
    let commit = begin(&mut server, "agent:one", board.clone());
    changes(&mut server, "agent:one", &board, TRACK, wide(400_000));
    changes(&mut server, "agent:one", &board, TRACK, left);
    assert_eq!(x(&read::<bt::Track>(&mut server, "host", TRACK).start), 100 * MM, "others see the board as it is");
    let delete = cmd::DeleteItems { header: header(board.clone(), None), item_ids: vec![ct::Kiid { value: PARTS[1].to_owned() }] };
    for status in [cmd::ItemDeletionStatus::IdsOk, cmd::ItemDeletionStatus::IdsNonexistent] {
        let done: cmd::DeleteItemsResponse = answer(send_as(&mut server, "agent:one", &delete));
        assert_eq!(done.deleted_items[0].status(), status);
    }
    end(&mut server, "agent:one", board, commit);
    let track: bt::Track = read(&mut server, "host", TRACK);
    assert_eq!((x(&track.start), track.width.unwrap().value_nm, server.engine.design().pcb().footprints.len()), (95 * MM, 400_000, 1));
}

#[test]
fn an_agent_that_drops_its_commit_can_make_the_same_change_again() {
    let Some(mut server) = opened("coedit-dropped") else { return };
    let board = board_document(BOARD);
    let mut track: bt::Track = read(&mut server, "agent:one", TRACK);
    person_moves(&mut server, TRACK);
    let id = begin(&mut server, "agent:one", board.clone());
    wide(400_000)(&mut track);
    write(&mut server, "agent:one", &track);
    let _: cmd::EndCommitResponse = answer(send_as(&mut server, "agent:one", &cmd::EndCommit { header: header(board, None), id, action: cmd::CommitAction::CmaDrop as i32, message: String::new() }));
    write(&mut server, "agent:one", &track);
    let now: bt::Track = read(&mut server, "host", TRACK);
    assert_eq!((x(&now.start), now.width.unwrap().value_nm), (101 * MM, 400_000));
}
