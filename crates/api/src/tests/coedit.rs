use super::plan::send_as;
use super::*;
use crate::coedit::Holds;
use crate::kiapi::backplane::coedit as co;

const BOARD: &str = "pic_programmer.kicad_pcb";

fn answer<M: prost::Name + Default>(response: ApiResponse) -> M {
    assert_eq!(status_of(&response), ApiStatusCode::AsOk as i32);
    M::decode(response.message.unwrap().value.as_slice()).unwrap()
}

#[test]
fn each_client_is_an_actor_of_the_change_log_and_a_change_is_undone_by_its_number() {
    let directory = pic_programmer_copy("ipc-coedit");
    let mut server = ApiServer::new(Engine::open(&directory.join(BOARD)).unwrap());
    if !kelvin_engine::backplane::compatible() {
        let refused = send_as(&mut server, "agent:one", &co::GetChanges::default());
        assert_eq!(status_of(&refused), ApiStatusCode::AsUnhandled as i32);
        return;
    }
    let board = Some(board_document(BOARD));
    let ids: Vec<String> = server.engine.design().pcb().tracks.iter().take(3).map(|track| track.uuid().to_string()).collect();
    for (client, id) in ["agent:one", "person:bom", ""].into_iter().zip(&ids) {
        let header = Some(ct::ItemHeader { document: board.clone(), ..Default::default() });
        let item_ids = vec![ct::Kiid { value: id.clone() }];
        assert_eq!(status_of(&send_as(&mut server, client, &cmd::DeleteItems { header, item_ids })), ApiStatusCode::AsOk as i32);
    }
    let changes: co::GetChangesResponse = answer(send_as(&mut server, "agent:one", &co::GetChanges::default()));
    let told: Vec<(&str, &str)> = changes.changes.iter().map(|change| (change.actor.as_str(), change.deleted[0].as_str())).collect();
    assert_eq!(told, [("agent:one", ids[0].as_str()), ("", ids[1].as_str()), ("api", ids[2].as_str())]);
    assert_eq!((changes.last, changes.lost), (3, false));
    let there = |server: &ApiServer| -> Vec<bool> { ids.iter().map(|id| server.engine.design().pcb().tracks.iter().any(|track| track.uuid().to_string() == *id)).collect() };
    server.engine.undo().unwrap();
    assert_eq!(there(&server), [false, true, false], "Ctrl+Z takes back the change of the person");
    let undo = co::UndoAgentChange { document: board, seq: changes.changes[0].seq };
    let undone: co::UndoAgentChangeResponse = answer(send_as(&mut server, "backplane", &undo));
    assert_eq!((undone.undone, undone.error.as_str(), there(&server)), (true, "", vec![true, true, false]));
    let again: co::UndoAgentChangeResponse = answer(send_as(&mut server, "backplane", &undo));
    assert_eq!((again.undone, again.error.as_str()), (false, "that change is no longer in the undo history"));
}

fn part(server: &mut ApiServer, client: &str, id: &str) -> bt::FootprintInstance {
    let header = Some(ct::ItemHeader { document: Some(board_document(BOARD)), ..Default::default() });
    let items: cmd::GetItemsResponse = answer(send_as(server, client, &cmd::GetItemsById { header, items: vec![ct::Kiid { value: id.to_owned() }] }));
    unpack_any(&items.items[0]).unwrap()
}

fn update(server: &mut ApiServer, client: &str, part: &bt::FootprintInstance) -> cmd::ItemStatusCode {
    let header = Some(ct::ItemHeader { document: Some(board_document(BOARD)), ..Default::default() });
    let response: cmd::UpdateItemsResponse = answer(send_as(server, client, &cmd::UpdateItems { header, items: vec![pack_any(part)] }));
    response.updated_items[0].status.as_ref().unwrap().code()
}

fn person_moves(server: &mut ApiServer, id: &str) {
    server.engine.apply_batch(&[kelvin_engine::core::Call { command: "item.move".to_owned(), args: serde_json::json!({ "ids": [id], "dx": 1_000_000, "dy": 0 }) }]).unwrap();
}

fn kinds(server: &ApiServer, actor: &str) -> Vec<&'static str> {
    server.engine.coedit().log().notices_for(actor, true).iter().map(|notice| notice.kind).collect()
}

#[test]
fn an_agent_waits_for_the_part_that_the_person_holds_and_both_edits_survive_or_the_person_is_asked() {
    if !kelvin_engine::backplane::compatible() {
        return;
    }
    let directory = pic_programmer_copy("ipc-coedit-holds");
    let mut server = ApiServer::new(Engine::open(&directory.join(BOARD)).unwrap());
    let ids: Vec<String> = server.engine.design().pcb().footprints.iter().take(3).map(|footprint| footprint.uuid.to_string()).collect();
    let x = |part: &bt::FootprintInstance| part.position.as_ref().unwrap().x_nm;
    let board = Some(board_document(BOARD));
    let held = Holds { items: [kelvin_engine::kiid::Kiid::parse(&ids[0]).unwrap()].into(), defer_deletes: true, ..Holds::default() };

    let first = part(&mut server, "agent:one", &ids[0]);
    server.set_holds(Some([held.clone(), Holds::default()]));
    let mut turned = first.clone();
    turned.orientation = Some(ct::Angle { value_degrees: 45.0 });
    assert_eq!(update(&mut server, "agent:one", &turned), cmd::ItemStatusCode::IscDeferred);
    let header = Some(ct::ItemHeader { document: board.clone(), ..Default::default() });
    let deleted: cmd::DeleteItemsResponse = answer(send_as(&mut server, "agent:one", &cmd::DeleteItems { header, item_ids: vec![ct::Kiid { value: ids[1].clone() }] }));
    assert_eq!(deleted.deleted_items[0].status(), cmd::ItemDeletionStatus::IdsDeferred);
    let holds: co::GetHoldsResponse = answer(send_as(&mut server, "agent:one", &co::GetHolds { document: board.clone() }));
    assert_eq!((holds.items, holds.deferred, holds.defer_deletes), (vec![ids[0].clone()], 2, true));
    assert!(!server.process_deferred());
    person_moves(&mut server, &ids[0]);
    server.set_holds(Some([Holds::default(), Holds::default()]));
    assert!(server.process_deferred());
    let both = part(&mut server, "host", &ids[0]);
    assert_eq!((x(&both), both.orientation.as_ref().unwrap().value_degrees), (x(&first) + 1_000_000, 45.0));
    assert!(server.engine.design().pcb().footprints.iter().all(|footprint| footprint.uuid.to_string() != ids[1]));
    assert_eq!(kinds(&server, "agent:one"), ["deferred", "deferred", "rebased"]);

    let mut stale = part(&mut server, "agent:two", &ids[2]);
    let before = x(&stale);
    person_moves(&mut server, &ids[2]);
    stale.position.as_mut().unwrap().x_nm -= 5_000_000;
    assert_eq!(update(&mut server, "agent:two", &stale), cmd::ItemStatusCode::IscOk);
    assert_eq!(x(&part(&mut server, "host", &ids[2])), before + 1_000_000, "the person's place stays");
    assert_eq!(kinds(&server, "agent:two"), ["collision"]);
    assert!(server.collision().unwrap().contains("Agent two wants to move"), "{:?}", server.collision());
    let choice = co::ResolveCollision { document: board, choice: co::CollisionChoice::CcTakeAgents as i32 };
    assert_eq!(status_of(&send_as(&mut server, "agent:two", &choice)), ApiStatusCode::AsBadRequest as i32);
    let left: co::ResolveCollisionResponse = answer(send_as(&mut server, "backplane", &choice));
    assert_eq!((left.remaining, x(&part(&mut server, "host", &ids[2]))), (0, before - 5_000_000));

    server.set_holds(Some([Holds { dialog: Some("Board Setup".to_owned()), exclusive: true, reason: "Board Setup".to_owned(), ..Holds::default() }, Holds::default()]));
    let header = Some(ct::ItemHeader { document: Some(board_document(BOARD)), ..Default::default() });
    let refused = send_as(&mut server, "agent:one", &cmd::UpdateItems { header, items: vec![pack_any(&stale)] });
    assert_eq!(status_of(&refused), ApiStatusCode::AsBusy as i32);
    part(&mut server, "agent:one", &ids[2]);
}

#[test]
fn settings_and_rules_written_beside_unsaved_edits_are_merged_and_outlive_an_undo() {
    if !kelvin_engine::backplane::compatible() {
        return;
    }
    let directory = pic_programmer_copy("ipc-coedit-settings");
    let mut server = ApiServer::new(Engine::open(&directory.join("pic_programmer.kicad_pro")).unwrap());
    let project = directory.join("pic_programmer.kicad_pro");
    let rule = |name: &str| format!("(rule {name}\n\t(constraint clearance (min 1mm))\n)\n");
    let run = |server: &mut ApiServer, command: &str, args: serde_json::Value| {
        server.engine.apply_batch(&[kelvin_engine::core::Call { command: command.to_owned(), args }]).unwrap();
    };
    let on_disk = || serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(&project).unwrap()).unwrap();
    let write = |clearance: f64, reuse: bool| {
        let mut file = on_disk();
        file["board"]["design_settings"]["rules"]["min_clearance"] = clearance.into();
        file["schematic"]["reuse_designators"] = reuse.into();
        std::fs::write(&project, format!("{file}\n\n")).unwrap();
    };
    let constraint = |server: &ApiServer, path: &str| server.engine.project.as_ref().unwrap().file.get(path).cloned().unwrap();

    run(&mut server, "constraints.set", serde_json::json!({ "min_track_width": 170_000 }));
    run(&mut server, "drc_rules.set", serde_json::json!({ "text": format!("(version 1)\n\n{}", rule("person")) }));
    write(0.123, false);
    std::fs::write(directory.join("pic_programmer.kicad_dru"), format!("(version 1)\n\n{}\n{}", rule("agent"), rule("old"))).unwrap();
    assert!(server.engine.merge_settings_from_disk());
    let edit = co::EditCustomRules { board: Some(board_document(BOARD)), remove: vec!["old".to_owned()], ..Default::default() };
    let _: crate::kiapi::board::commands::CustomRulesResponse = answer(send_as(&mut server, "agent:one", &edit));
    assert_eq!(constraint(&server, "board.design_settings.rules.min_clearance"), 0.123);
    assert_eq!(constraint(&server, "board.design_settings.rules.min_track_width"), 0.17);
    let rules = server.engine.design().drc_rules.clone().unwrap();
    assert!(rules.contains("rule person") && rules.contains("rule agent") && !rules.contains("rule old"), "{rules}");

    server.engine.undo().unwrap();
    server.engine.undo().unwrap();
    assert_eq!(constraint(&server, "board.design_settings.rules.min_clearance"), 0.123, "an undo of the person leaves the setting of the agent");
    let rules = server.engine.design().drc_rules.clone().unwrap();
    assert!(!rules.contains("rule person") && rules.contains("rule agent"), "{rules}");

    run(&mut server, "constraints.set", serde_json::json!({ "min_clearance": 300_000 }));
    write(0.4, true);
    server.engine.save().unwrap();
    assert_eq!(on_disk()["board"]["design_settings"]["rules"]["min_clearance"], 0.3);
    assert_eq!(on_disk()["schematic"]["reuse_designators"], true);
    let kinds: Vec<_> = server.engine.coedit().log().notices_for("", false).iter().map(|notice| notice.kind).collect();
    assert_eq!(kinds, ["settings_conflict"]);
}
