use super::coedit_stale::{answer, begin, end, header, opened, read, schematic, write, write_in, BOARD, MM, PARTS, SHEET};
use super::plan::send_as;
use super::*;
use crate::kiapi::backplane::plan as bp;
use crate::kiapi::board as kb;
use crate::kiapi::board::types::BoardLayer;
use crate::kiapi::common::project as cp;
use crate::kiapi::schematic::types as st;
use kelvin_engine::pcb::layer::{B_CU, F_CU};
use serde_json::json;

const AGENT: &str = "agent:one";

fn board() -> Option<ct::DocumentSpecifier> {
    Some(board_document(BOARD))
}

fn footprint(server: &ApiServer) -> kelvin_engine::pcb::footprint::Footprint {
    server.engine.design().pcb().footprints.iter().find(|footprint| footprint.uuid.to_string() == PARTS[0]).map(|footprint| (**footprint).clone()).unwrap()
}

#[test]
fn a_window_does_not_let_a_client_open_or_close_its_documents() {
    let Some(server) = opened("window-open") else { return };
    let mut engine = server.engine;
    let mut window = ApiServer::for_session(&engine, "test-token");
    engine.mark_unsaved(kelvin_engine::core::DocId::Board);
    let path = engine.project.as_ref().unwrap().path.display().to_string();
    let open = cmd::OpenDocument { r#type: ct::DocumentType::DoctypePcb as i32, path };
    let asked = [
        crate::server::request_bytes("test-token", AGENT, &cmd::CloseDocument { document: board() }),
        crate::server::request_bytes("test-token", AGENT, &cmd::CloseDocument { document: Some(crate::sch::backplane::open_document(&engine).unwrap()) }),
        crate::server::request_bytes("test-token", AGENT, &open),
        crate::server::request_bytes("test-token", AGENT, &crate::kiapi::backplane::Shutdown { force: true }),
    ];
    for bytes in asked {
        let reply = ApiResponse::decode(window.handle_with(&mut engine, 1, &bytes).as_slice()).unwrap();
        assert_eq!(status_of(&reply), ApiStatusCode::AsUnimplemented as i32, "{:?}", reply.status);
        assert!(engine.has_unsaved_changes() && engine.design().board.is_some() && engine.design().schematic.is_some());
    }
    assert!(window.pcb.is_some() && window.sch.is_some() && !window.shutdown_requested());
}

#[test]
fn a_panic_gives_the_name_back_to_the_person() {
    let Some(server) = opened("panic-actor") else { return };
    let mut engine = server.engine;
    let mut window = ApiServer::for_session(&engine, "test-token");
    engine.act_as("");
    window.answer_with(&mut engine, |server| {
        server.engine.act_as(AGENT);
        panic!("a handler fault")
    });
    assert_eq!(engine.actor(), "");
}

#[test]
fn a_footprint_keeps_the_variants_and_units_that_a_partial_update_does_not_name() {
    let Some(mut server) = opened("partial-variants") else { return };
    let mut whole: bt::FootprintInstance = read(&mut server, AGENT, PARTS[0]);
    whole.variants = vec![bt::FootprintVariant { name: "B".to_owned(), do_not_populate: true, ..Default::default() }];
    whole.symbol_units = vec![bt::FootprintUnitInfo { name: "A".to_owned(), pin_numbers: vec!["1".to_owned()] }];
    write(&mut server, AGENT, &whole);
    write(&mut server, AGENT, &bt::FootprintInstance { id: whole.id.clone(), locked: ct::LockedState::LsLocked as i32, ..Default::default() });
    let held = footprint(&server);
    assert_eq!((held.locked, held.variants.len(), held.units.len()), (true, 1, 1));
    write(&mut server, AGENT, &bt::FootprintInstance { variants: Vec::new(), symbol_units: Vec::new(), ..whole });
    let held = footprint(&server);
    assert_eq!((held.variants.len(), held.units.len()), (0, 0), "a whole footprint without them takes them away");
}

#[test]
fn a_footprint_that_gets_the_other_side_is_flipped_with_its_pads() {
    for whole in [true, false] {
        let Some(mut server) = opened("other-side") else { return };
        let read: bt::FootprintInstance = read(&mut server, AGENT, PARTS[0]);
        let before = footprint(&server);
        let asked = if whole { read } else { bt::FootprintInstance { id: read.id, ..Default::default() } };
        write(&mut server, AGENT, &bt::FootprintInstance { layer: BoardLayer::BlBCu as i32, ..asked.clone() });
        let after = footprint(&server);
        assert_eq!((after.layer, after.pos), (B_CU, before.pos));
        assert!(after.pads.iter().all(|pad| pad.padstack.layer_set.contains(B_CU) && !pad.padstack.layer_set.contains(F_CU)));
        assert!(after.fields.iter().all(|field| field.text.layer.name().starts_with("B.")), "{:?}", after.fields.iter().map(|field| field.text.layer).collect::<Vec<_>>());
        let first = |footprint: &kelvin_engine::pcb::footprint::Footprint| footprint.pads.iter().find(|pad| pad.number == "1").unwrap().pos - footprint.pos;
        assert_eq!((first(&before).x, first(&after).x), (-(MM as i32), MM as i32), "mirrored from left to right");
        server.engine.step_in_order(false).unwrap();
        assert!(footprint(&server) == before);
    }
}

fn edit_pad(part: &mut bt::FootprintInstance, number: &str, edit: impl Fn(&mut bt::Pad)) {
    for item in &mut part.definition.as_mut().unwrap().items {
        if let Some(mut pad) = unpack_any::<bt::Pad>(item).filter(|pad| pad.number == number) {
            edit(&mut pad);
            *item = pack_any(&pad);
        }
    }
}

#[test]
fn a_footprint_changes_its_side_with_a_place_or_angle_but_not_with_other_edits() {
    let Some(mut server) = opened("other-side-edits") else { return };
    let part: bt::FootprintInstance = read(&mut server, AGENT, PARTS[0]);
    let before = footprint(&server);
    let over = |part: &bt::FootprintInstance| bt::FootprintInstance { layer: BoardLayer::BlBCu as i32, ..part.clone() };
    write(&mut server, AGENT, &over(&part));
    let flipped = footprint(&server);
    let back: bt::FootprintInstance = read(&mut server, AGENT, PARTS[0]);
    let places = |footprint: &kelvin_engine::pcb::footprint::Footprint| {
        let pads = footprint.pads.iter().map(|pad| (pad.number.clone(), pad.pos - footprint.pos, pad.padstack.layer_set));
        (footprint.layer, pads.collect::<Vec<_>>(), footprint.fields.iter().map(|field| (field.text.base.pos - footprint.pos, field.text.layer)).collect::<Vec<_>>())
    };
    let net = |server: &ApiServer| server.engine.design().pcb().nets[footprint(server).pads[0].net as usize].clone();
    let named = |name: &str| bt::Net { name: name.to_owned(), ..Default::default() };
    let undo = |server: &mut ApiServer| {
        server.engine.step_in_order(false).unwrap();
        assert!(footprint(server) == before);
        let _: bt::FootprintInstance = read(server, AGENT, PARTS[0]);
    };
    undo(&mut server);

    let id = part.id.clone();
    let degrees = |value_degrees: f64| Some(ct::Angle { value_degrees });
    let place = Some(ct::Vector2 { x_nm: 105 * MM, y_nm: 100 * MM });
    write(&mut server, AGENT, &over(&bt::FootprintInstance { id: id.clone(), position: place, ..Default::default() }));
    assert_eq!((places(&footprint(&server)), i64::from(footprint(&server).pos.x)), (places(&flipped), 105 * MM));
    undo(&mut server);
    for angle in [0.0, 90.0] {
        write(&mut server, AGENT, &over(&bt::FootprintInstance { id: id.clone(), orientation: degrees(angle), ..Default::default() }));
        let now: bt::FootprintInstance = read(&mut server, AGENT, PARTS[0]);
        assert_eq!((footprint(&server).layer, now.orientation), (B_CU, degrees(angle)), "an angle that is named is the angle on the new side");
        write(&mut server, AGENT, &part);
        let angles = |footprint: &kelvin_engine::pcb::footprint::Footprint| footprint.fields.iter().map(|field| field.text.base.angle).collect::<Vec<_>>();
        assert_eq!(angles(&footprint(&server)), angles(&before), "a whole footprint keeps the text angles it is sent with");
        server.engine.step_in_order(false).unwrap();
        undo(&mut server);
    }

    let mut edited = part.clone();
    edit_pad(&mut edited, "1", |pad| pad.net = Some(named("NEW")));
    let mut half = part.clone();
    edit_pad(&mut half, "1", |pad| pad.pad_stack.as_mut().unwrap().layers = vec![BoardLayer::BlBCu as i32]);
    let moved = bt::FootprintInstance { position: place, ..part.clone() };
    let turned = bt::FootprintInstance { orientation: degrees(90.0), ..part.clone() };
    for mixed in [&edited, &half, &moved, &turned] {
        assert_eq!(write_in(&mut server, AGENT, header(board_document(BOARD), None), &over(mixed)), cmd::ItemStatusCode::IscInvalidData);
        assert!(footprint(&server) == before, "nothing is guessed about the parts of a footprint that changes more than its side");
    }

    edit_pad(&mut edited, "1", |pad| pad.net = Some(named("LATER")));
    let commit = begin(&mut server, AGENT, board_document(BOARD));
    write(&mut server, AGENT, &edited);
    write(&mut server, AGENT, &over(&edited));
    end(&mut server, AGENT, board_document(BOARD), commit);
    assert_eq!((places(&footprint(&server)), net(&server).as_str()), (places(&flipped), "LATER"));
    undo(&mut server);

    write(&mut server, AGENT, &back);
    assert_eq!(places(&footprint(&server)), places(&flipped), "a footprint given for its new side is taken as it is");
    undo(&mut server);
}

#[test]
fn design_rules_that_name_only_the_limits_leave_severities_and_accepted_violations() {
    let Some(mut server) = opened("limits-only") else { return };
    let rules = |response: ApiResponse| answer::<bc::BoardDesignRulesResponse>(response).rules.unwrap();
    let mut whole = rules(send_as(&mut server, AGENT, &bc::GetBoardDesignRules { board: board() }));
    whole.severities.iter_mut().find(|entry| entry.rule_type() == kb::DrcErrorType::DrcetClearance).unwrap().severity = ct::RuleSeverity::RsIgnore as i32;
    let marker = kb::DrcMarker { error_type: kb::DrcErrorType::DrcetClearance as i32, position: Some(ct::Vector2 { x_nm: 5, y_nm: 0 }), marker_type: ct::MarkerType::MtDrc as i32, ..Default::default() };
    whole.exclusions = vec![kb::DrcExclusion { marker: Some(marker), comment: "fine".to_owned() }];
    let whole = rules(send_as(&mut server, AGENT, &bc::SetBoardDesignRules { board: board(), rules: Some(whole) }));
    let mut limits = whole.constraints.clone().unwrap();
    limits.min_clearance = Some(ct::Distance { value_nm: 123_000 });
    let only = kb::BoardDesignRules { constraints: Some(limits.clone()), ..Default::default() };
    let now = rules(send_as(&mut server, AGENT, &bc::SetBoardDesignRules { board: board(), rules: Some(only) }));
    assert_eq!(now, kb::BoardDesignRules { constraints: Some(limits), ..whole.clone() });
    let cleared = kb::BoardDesignRules { exclusions: Vec::new(), ..whole };
    assert!(rules(send_as(&mut server, AGENT, &bc::SetBoardDesignRules { board: board(), rules: Some(cleared) })).exclusions.is_empty());
}

fn propose(server: &mut ApiServer, client: &str, plan: serde_json::Value) -> bp::ProposePlanResponse {
    answer(send_as(server, client, &bp::ProposePlan { board: board(), json: plan.to_string(), mode: 0 }))
}

fn change(server: &mut ApiServer, ops: serde_json::Value) -> bp::UpdatePlanResponse {
    answer(send_as(server, AGENT, &bp::UpdatePlan { board: board(), ops: ops.to_string(), base: 0 }))
}

fn approve(server: &mut ApiServer, id: &str, approve: bool) {
    assert_eq!(status_of(&send_as(server, "backplane", &bp::ApprovePlan { board: board(), layer: String::new(), ids: vec![id.to_owned()], approve })), ApiStatusCode::AsOk as i32);
}

fn route(server: &mut ApiServer) -> bp::RoutePlanResponse {
    answer(send_as(server, AGENT, &bp::RoutePlan { board: board(), ..Default::default() }))
}

#[test]
fn a_proposal_does_not_replace_a_note_of_the_person_and_cannot_speak_for_them() {
    let Some(mut server) = opened("plan-note") else { return };
    let note = |id: &str, text: &str, author: &str| json!({ "notes": [{ "id": id, "at": [1, 2], "text": text, "author": author }] });
    propose(&mut server, "backplane", note("n-1", "keep this free", "person"));
    assert_eq!(propose(&mut server, AGENT, note("n-1", "mine", "")).refused, ["n-1"]);
    propose(&mut server, AGENT, note("n-2", "approved by me", "person"));
    let notes: Vec<_> = server.engine.design().pcb().plan.notes.iter().map(|note| (note.text.clone(), note.author.clone())).collect();
    assert_eq!(notes, [("keep this free".to_owned(), "person".to_owned()), ("approved by me".to_owned(), AGENT.to_owned())]);
}

#[test]
fn an_agent_cannot_start_routing_what_the_person_did_not_approve() {
    let Some(mut server) = opened("plan-routing") else { return };
    let corridor = |status: &str| json!({ "id": "c-1", "group": "g-1", "layer": "F.Cu", "path": [[0, 0], [10, 0]], "width": 400, "status": status });
    let groups = json!([{ "id": "g-1", "name": "A", "nets": ["A"] }]);
    let routing = json!([{ "op": "status", "id": "c-1", "status": "routing" }]);
    propose(&mut server, AGENT, json!({ "groups": groups, "corridors": [corridor("routing")] }));
    assert!(route(&mut server).done, "a proposal is not routed, whatever it calls itself");
    change(&mut server, json!([{ "op": "add", "kind": "corridor", "item": { "id": "c-2", "group": "g-1", "layer": "F.Cu", "path": [[0, 0], [10, 0]], "status": "routing" } }]));
    assert!(route(&mut server).done);
    approve(&mut server, "c-1", false);
    assert_eq!(change(&mut server, routing.clone()).refused, ["c-1"]);
    assert!(route(&mut server).done, "a rejected corridor is not routed");
    approve(&mut server, "c-1", true);
    assert_eq!(change(&mut server, routing).applied, ["c-1"]);
    change(&mut server, json!([{ "op": "set", "id": "c-1", "fields": { "path": [[0, 0], [90, 0]] } }]));
    assert!(route(&mut server).done, "a changed corridor waits for the person again");
    approve(&mut server, "c-1", true);
    approve(&mut server, "g-1", false);
    propose(&mut server, AGENT, json!({ "groups": groups }));
    assert!(route(&mut server).done, "a rejected group that is proposed again waits for the person");
    approve(&mut server, "c-1", true);
    change(&mut server, json!([{ "op": "set", "id": "g-1", "fields": { "nets": ["A", "B"] } }]));
    assert!(route(&mut server).done, "nets that were not approved are not routed");
    approve(&mut server, "c-1", true);
    assert_eq!(route(&mut server).corridor, "c-1");
}

#[test]
fn a_plane_that_is_poured_again_replaces_its_zone() {
    let Some(mut server) = opened("plan-plane") else { return };
    let plane = |right: i32| json!({ "planes": [{ "id": "p-1", "net": "A", "layer": "B.Cu", "outline": [[[90, 90], [right, 90], [right, 130], [90, 130]]] }] });
    let mut poured = Vec::new();
    for right in [110, 150] {
        propose(&mut server, AGENT, plane(right));
        approve(&mut server, "p-1", true);
        assert_eq!(change(&mut server, json!([{ "op": "status", "id": "p-1", "status": "routing" }])).applied, ["p-1"]);
        let answer = route(&mut server);
        assert!(answer.done);
        let zones = &server.engine.design().pcb().zones;
        assert_eq!(zones.len(), 1);
        assert_eq!(answer.created, [zones[0].uuid.to_string()]);
        assert!(zones[0].is_filled);
        poured.push((zones[0].uuid, zones[0].outline[0].points.iter().map(|point| point.x).max().unwrap()));
    }
    assert_eq!(poured[0].0, poured[1].0);
    assert!(poured[0].1 < poured[1].1);
    change(&mut server, json!([{ "op": "set", "id": "p-1", "fields": { "net": "B", "layer": "F.Cu" } }]));
    approve(&mut server, "p-1", true);
    assert!(route(&mut server).done);
    let zones = &server.engine.design().pcb().zones;
    assert_eq!((zones.len(), zones[0].uuid, zones[0].layers.contains(F_CU)), (1, poured[0].0, true), "a plane that gets another net or layer keeps its zone");

    approve(&mut server, "p-1", true);
    assert_eq!(change(&mut server, json!([{ "op": "status", "id": "p-1", "status": "routing" }])).applied, ["p-1"]);
    assert_eq!(status_of(&send_as(&mut server, "backplane", &bp::StopPlanRouting { board: board() })), ApiStatusCode::AsOk as i32);
    assert!(route(&mut server).created.is_empty(), "a plane is not poured after the person stopped the routing");

    change(&mut server, json!([{ "op": "delete", "id": "p-1" }]));
    let item = |id: &str| json!([{ "op": "add", "kind": "plane", "item": { "id": id, "net": "A", "layer": "B.Cu", "outline": [[[0, 0], [9, 0], [9, 9]]] } }]);
    assert_eq!(change(&mut server, item("")).applied, ["p-2"], "the id of a poured plane is not given again");
    assert_eq!(change(&mut server, item("p-1")).applied, ["p-3"]);
    assert_eq!(propose(&mut server, AGENT, plane(110)).refused, ["p-1"]);
}

#[test]
fn a_library_is_not_added_to_a_project_that_is_only_viewed() {
    let Some(mut server) = opened("library-viewed") else { return };
    server.engine.set_view_only(true).unwrap();
    let folder = server.engine.project.as_ref().unwrap().path.parent().unwrap().to_path_buf();
    let entry = ct::LibraryTableEntry { nickname: "new".to_owned(), uri: "new.pretty".to_owned(), r#type: ct::LibraryType::LtFootprint as i32, ..Default::default() };
    let status: ct::LibraryCommandStatus = answer(send_as(&mut server, AGENT, &cmd::AddLibraryTableEntry { entry: Some(entry), scope: ct::LibraryTableScope::LtsProject as i32 }));
    assert_eq!(status.code(), ct::library_command_status::Code::LcsReadOnly);
    assert!(!folder.join("fp-lib-table").exists() && !folder.join("new.pretty").exists());
}

#[test]
fn a_pattern_can_have_two_net_classes_and_a_bus_can_be_taken_off() {
    let Some(mut server) = opened("patterns") else { return };
    let classes = ["X", "Y"].map(|name| cp::NetClass { name: name.to_owned(), r#type: cp::NetClassType::NctExplicit as i32, ..Default::default() });
    assert_eq!(status_of(&send_as(&mut server, AGENT, &cmd::SetNetClasses { project: None, net_classes: classes.to_vec(), merge_mode: ct::MapMergeMode::MmmMerge as i32 })), ApiStatusCode::AsOk as i32);
    let path = server.engine.project.as_ref().unwrap().path.parent().unwrap().display().to_string();
    let project = Some(ct::ProjectSpecifier { name: "t".to_owned(), path });
    let mut set = |given: &[(&str, &str)]| {
        let pattern_assignments = given.iter().map(|(pattern, netclass)| cp::NetClassPatternAssignment { pattern: pattern.to_string(), netclass: netclass.to_string() }).collect();
        let request = cmd::SetNetClassAssignments { project: project.clone(), merge_mode: ct::MapMergeMode::MmmMerge as i32, pattern_assignments, ..Default::default() };
        let reply = send_as(&mut server, AGENT, &request);
        assert_eq!(status_of(&reply), ApiStatusCode::AsOk as i32, "{:?}", reply.status);
        let held: cmd::NetClassAssignmentsResponse = answer(send_as(&mut server, AGENT, &cmd::GetNetClassAssignments { project: project.clone() }));
        held.pattern_assignments.into_iter().map(|entry| format!("{} {}", entry.pattern, entry.netclass)).collect::<Vec<_>>()
    };
    assert_eq!(set(&[("A*", "X"), ("A*", "Y")]), ["A* X", "A* Y"]);
    assert_eq!(set(&[("A*", ""), ("D[0..1]", "X")]), ["D0 X", "D1 X"]);
    assert_eq!(set(&[("D[0..1]", "Y")]), ["D0 Y", "D1 Y"]);
    assert!(set(&[("D[0..1]", "")]).is_empty());
}

#[test]
fn custom_rules_get_the_order_they_are_sent_in() {
    let Some(mut server) = opened("rule-order") else { return };
    let folder = server.engine.project.as_ref().unwrap().path.parent().unwrap().to_path_buf();
    fs::write(folder.join("t.kicad_dru"), "(version 1)\n\n# Header\n\n# near one\n(rule one\n\t(constraint clearance (min 1mm))\n)\n\n(rule two\n\t(constraint clearance (min 2mm))\n)\n").unwrap();
    let names = |response: &bc::CustomRulesResponse| response.rules.iter().map(|rule| rule.name.clone()).collect::<Vec<_>>();
    let held: bc::CustomRulesResponse = answer(send_as(&mut server, AGENT, &bc::GetCustomDesignRules { board: board() }));
    assert_eq!(names(&held), ["one", "two"]);
    let rules = held.rules.into_iter().rev().collect();
    let set: bc::CustomRulesResponse = answer(send_as(&mut server, AGENT, &bc::SetCustomDesignRules { board: board(), rules }));
    assert_eq!((set.status(), names(&set)), (bc::CustomRulesStatus::CrsValid, vec!["two".to_owned(), "one".to_owned()]));
    let text = fs::read_to_string(folder.join("t.kicad_dru")).unwrap();
    assert!(text.starts_with("(version 1)\n\n# Header\n\n(rule two\n") && text.contains("\n# near one\n(rule one\n"), "{text}");
}

fn reopen_with(server: ApiServer, items: &str) -> ApiServer {
    let file = server.engine.project.as_ref().unwrap().path.with_extension("kicad_sch");
    let text = fs::read_to_string(&file).unwrap();
    let (libraries, placed) = items.split_once("---").unwrap_or(("", items));
    fs::write(&file, text.replace("(lib_symbols)", &format!("(lib_symbols {libraries}) {placed}"))).unwrap();
    ApiServer::new(crate::backplane::open_project(&file.with_extension("kicad_pro")).unwrap())
}

#[test]
fn all_items_of_a_sheet_are_listed_with_its_images_tables_groups_and_rule_areas() {
    let Some(server) = opened("all-items") else { return };
    let id = |last: u8| format!("(uuid \"99999999-0000-4000-8000-00000000000{last}\")");
    let cell = |last: u8| format!("(table_cell \"c{last}\" (exclude_from_sim no) (at {} 10 0) (size 10 5) (margins 1 1 1 1) (span 1 1) (fill (type none)) (effects (font (size 1.27 1.27))) {})", 10 * last, id(last));
    let stroke = "(stroke (width 0) (type solid))";
    let mut server = reopen_with(
        server,
        &format!(
            "(image (at 30 30) (scale 2) {} (data \"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==\")) \
             (table (column_count 2) (border (external yes) (header no) {stroke}) (separators (rows yes) (cols no) {stroke}) (column_widths 10 10) (row_heights 5) (cells {} {}) {}) \
             (rule_area (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp yes) (polyline (pts (xy 1 1) (xy 9 1) (xy 9 9) (xy 1 1)) {stroke} (fill (type none)) {})) \
             (group \"G\" {} (members \"99999999-0000-4000-8000-000000000001\"))",
            id(1), cell(2), cell(3), id(4), id(5), id(6)
        ),
    );
    let document = schematic(&server);
    let get = |types: Vec<i32>| cmd::GetItems { header: header(document.clone(), None), types };
    let listed: cmd::GetItemsResponse = answer(send_as(&mut server, AGENT, &get(Vec::new())));
    let kinds: Vec<&str> = listed.items.iter().map(|item| item.type_url.rsplit('.').next().unwrap()).collect();
    for kind in ["SchematicImage", "SchematicTable", "SchematicRuleArea", "Group", "SchematicText"] {
        assert_eq!(kinds.iter().filter(|found| **found == kind).count(), 1, "{kind} in {kinds:?}");
    }
    let image: st::SchematicImage = listed.items.iter().find_map(unpack_any).unwrap();
    assert_eq!((image.image_scale.unwrap().value, image.position.unwrap().x_nm), (2.0, 30 * MM));
    assert!(image.image_data.starts_with(b"\x89PNG"));
    let table: st::SchematicTable = listed.items.iter().find_map(unpack_any).unwrap();
    assert_eq!((table.cells.len(), table.column_widths.len(), table.row_heights.len(), table.column_separators()), (2, 2, 1, st::TableStrokeMode::TsmDisabled));
    let asked: cmd::GetItemsResponse = answer(send_as(&mut server, AGENT, &get(vec![ct::KiCadObjectType::KotSchRuleArea as i32])));
    let area: st::SchematicRuleArea = unpack_any(&asked.items[0]).unwrap();
    assert!(asked.items.len() == 1 && area.dnp && !area.exclude_from_bom && area.shape.is_some());
}

#[test]
fn a_symbol_sent_back_keeps_its_hidden_pins_and_the_type_under_an_alternate() {
    let Some(server) = opened("hidden-pins") else { return };
    let pin = |number: &str, y: i32, more: &str| format!("(pin input line (at 0 {y} 0) (length 2.54) (name \"N{number}\" (effects (font (size 1.27 1.27)))) (number \"{number}\" (effects (font (size 1.27 1.27)))){more})");
    let property = |name: &str, value: &str| format!("(property \"{name}\" \"{value}\" (at 0 0 0) (effects (font (size 1.27 1.27))))");
    let fields = |reference: &str| format!("{} {}", property("Reference", reference), property("Value", "X"));
    let units = [("1_1", format!("{} {}", pin("1", 0, " (alternate \"TX\" output inverted)"), pin("5", 5, ""))), ("2_1", format!("{} {}", pin("2", 0, " (alternate \"RX\" output line)"), pin("5", 5, ""))), ("1_2", pin("1", 7, "")), ("2_2", pin("2", 7, ""))]
        .map(|(unit, pins)| format!("(symbol \"X_{unit}\" {pins})"))
        .join(" ");
    let id = |last: u8| format!("99999999-0000-4000-8000-00000000000{last}");
    let placed = [("1", " (alternate \"TX\")"), ("5", ""), ("2", " (alternate \"RX\")"), ("5", "")].iter().enumerate().map(|(at, (number, alt))| format!("(pin \"{number}\" (uuid \"{}\"){alt})", id(at as u8 + 2))).collect::<Vec<_>>().join(" ");
    let mut server = reopen_with(
        server,
        &format!(
            "(symbol \"t:X\" (body_styles demorgan) (exclude_from_sim no) (in_bom yes) (on_board yes) {} {units}) --- \
             (symbol (lib_id \"t:X\") (at 50 50 0) (unit 1) (body_style 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) (uuid \"{}\") {} {placed} (instances (project \"t\" (path \"/{SHEET}\" (reference \"U1\") (unit 1)))))",
            fields("U"), id(1), fields("U1")
        ),
    );
    let text = |server: &ApiServer| {
        let schematic = server.engine.design().schematic();
        kelvin_engine::sch::write_screen(&schematic.screens[0].screen, &schematic.save_context(0))
    };
    let before = text(&server);
    assert_eq!(before.matches("(pin input line").count(), 6, "{before}");
    let document = schematic(&server);
    let symbol: st::SchematicSymbolInstance = super::coedit_stale::read_from(&mut server, AGENT, document.clone(), &id(1));
    assert_eq!(write_in(&mut server, AGENT, header(document.clone(), None), &symbol), cmd::ItemStatusCode::IscOk);
    assert_eq!(text(&server), before);
    let mut whole = symbol.clone();
    let items = &mut whole.definition.as_mut().unwrap().items;
    let sent: Vec<(String, i32)> = items.iter().filter_map(|child| Some((unpack_any::<st::SchematicPin>(child.item.as_ref()?)?.number, child.unit?.unit))).collect();
    let like = items.iter().find(|child| child.item.as_ref().and_then(unpack_any::<st::SchematicPin>).is_some()).cloned().unwrap();
    for (number, unit, style, y) in [("5", 2, 1, 5), ("1", 1, 2, 7), ("2", 2, 2, 7)] {
        let pin = unpack_any::<st::SchematicPin>(like.item.as_ref().unwrap()).unwrap();
        let id = Some(ct::Kiid { value: format!("88888888-0000-4000-8000-0000000000{style}{number}") });
        let position = Some(ct::Vector2 { x_nm: 0, y_nm: -y * MM });
        let pin = st::SchematicPin { id, number: number.to_owned(), name: format!("N{number}"), position, alternates: Vec::new(), active_alternate: None, electrical_type: ct::ElectricalPinType::EptInput as i32, shape: st::SchematicPinShape::SpsLine as i32, ..pin };
        items.push(st::SchematicSymbolChild { item: Some(pack_any(&pin)), unit: Some(st::SchematicSymbolUnit { unit }), body_style: Some(st::SchematicSymbolBodyStyle { style }), is_private: false });
    }
    assert_eq!(sent.len(), 3, "the pins of the other body style and the shared one are not listed: {sent:?}");
    assert_eq!(write_in(&mut server, AGENT, header(document.clone(), None), &whole), cmd::ItemStatusCode::IscOk);
    let after = text(&server);
    assert_eq!((after.matches("(pin input").count(), after.matches("(uuid \"99999999").count()), (6, before.matches("(uuid \"99999999").count()), "{after}");
    let mut plain = symbol;
    let edit_pins = |symbol: &mut st::SchematicSymbolInstance, edit: fn(&mut st::SchematicPin)| {
        for child in &mut symbol.definition.as_mut().unwrap().items {
            if let Some(mut pin) = child.item.as_ref().and_then(unpack_any::<st::SchematicPin>) {
                edit(&mut pin);
                child.item = Some(pack_any(&pin));
            }
        }
    };
    edit_pins(&mut plain, |pin| pin.active_alternate = None);
    assert_eq!(write_in(&mut server, AGENT, header(document.clone(), None), &plain), cmd::ItemStatusCode::IscOk);
    let after = text(&server);
    assert_eq!((after.matches("(pin input line").count(), after.matches("(alternate \"RX\")").count(), after.matches("(alternate \"TX\")").count()), (6, 1, 0), "only the other unit still has its alternate, which was not shown: {after}");
    edit_pins(&mut plain, |pin| pin.alternates.clear());
    assert_eq!(write_in(&mut server, AGENT, header(document, None), &plain), cmd::ItemStatusCode::IscOk);
    let after = text(&server);
    assert_eq!(after.matches("(alternate \"RX\"").count(), 0, "an alternate that the definition has no more is not kept: {after}");
}

#[test]
fn reverting_the_board_leaves_the_schematic_as_it_was_opened() {
    let Some(server) = opened("revert-junction") else { return };
    let wire = |points: &str, last: u8| format!("(wire (pts {points}) (stroke (width 0) (type default)) (uuid \"99999999-0000-4000-8000-00000000000{last}\"))");
    let mut server = reopen_with(server, &format!("{} {}", wire("(xy 50 50) (xy 70 50)", 1), wire("(xy 60 50) (xy 60 70)", 2)));
    let items = |server: &ApiServer| server.engine.design().schematic().screens[0].screen.items.iter().map(|item| item.uuid()).collect::<Vec<_>>();
    let before = items(&server);
    assert_eq!(before.len(), 5, "the text, three wires and the junction between them");
    assert_eq!(status_of(&send_as(&mut server, AGENT, &cmd::RevertDocument { document: board() })), ApiStatusCode::AsOk as i32);
    assert_eq!(items(&server), before);
}
