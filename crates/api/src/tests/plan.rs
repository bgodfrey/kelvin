use super::*;
use crate::kiapi::backplane::plan as bp;

const BOARD: &str = "pic_programmer.kicad_pcb";
const PLAN: &str = r#"{"corridors":[{"id":"c-1","layer":"F.Cu","path":[[0,0],[10,0]],"status":"approved"}]}"#;

pub(super) fn send_as<M: prost::Name>(server: &mut ApiServer, client: &str, message: &M) -> ApiResponse {
    let bytes = crate::server::request_bytes(server.token(), client, message);
    ApiResponse::decode(server.handle(1, &bytes).as_slice()).expect("the response decodes")
}

#[test]
fn an_agent_proposes_a_plan_the_person_approves_it_and_undo_takes_it_back() {
    let directory = pic_programmer_copy("ipc-plan");
    let mut server = ApiServer::new(Engine::open(&directory.join(BOARD)).unwrap());
    let board = Some(board_document(BOARD));
    let proposed = send_as(&mut server, "agent:one", &bp::ProposePlan { board: board.clone(), json: PLAN.to_string(), mode: 0 });
    if !kelvin_engine::backplane::compatible() {
        assert_eq!(status_of(&proposed), ApiStatusCode::AsUnhandled as i32);
        return;
    }
    let status = |server: &ApiServer| server.engine.design().pcb().plan.corridors.first().map(|corridor| corridor.status.name());
    assert_eq!(status_of(&proposed), ApiStatusCode::AsOk as i32);
    assert_eq!(status(&server), Some("proposed"));
    let approve = bp::ApprovePlan { board: board.clone(), layer: String::new(), ids: vec!["c-1".to_string()], approve: true };
    assert_eq!(status_of(&send_as(&mut server, "agent:one", &approve)), ApiStatusCode::AsBadRequest as i32);
    assert_eq!(status(&server), Some("proposed"));
    assert_eq!(status_of(&send_as(&mut server, "backplane", &approve)), ApiStatusCode::AsOk as i32);
    assert_eq!(status(&server), Some("approved"));
    server.engine.step_in_order(false).expect("the approval is undone");
    assert_eq!(status(&server), Some("proposed"));
    server.engine.step_in_order(false).expect("the proposal is undone");
    assert_eq!(status(&server), None);
    server.engine.step_in_order(true).expect("the proposal is made again");
    server.engine.save().expect("the board is saved");
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(directory.join("pic_programmer.kicad_plan")).unwrap()).unwrap();
    assert_eq!((&saved["corridors"][0]["author"], &saved["history"][0]["actor"]), (&"agent:one".into(), &"agent:one".into()));
}

#[test]
fn an_approved_corridor_is_routed_again_and_undo_takes_the_new_tracks_off() {
    let directory = pic_programmer_copy("ipc-route-plan");
    let mut server = ApiServer::new(Engine::open(&directory.join(BOARD)).unwrap());
    if !kelvin_engine::backplane::compatible() {
        return;
    }
    let tracks_of = |server: &ApiServer, code: i32| -> Vec<String> {
        server.engine.design().pcb().tracks.iter().filter(|track| track.net() == code).map(|track| track.uuid().to_string()).collect()
    };
    let (code, net) = {
        let design = server.engine.design();
        let pcb = design.pcb();
        let pads = |code: i32| pcb.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| pad.net == code).count();
        let code = (1..pcb.nets.len() as i32).find(|code| pads(*code) == 2 && pcb.tracks.iter().any(|track| track.net() == *code)).unwrap();
        (code, pcb.nets[code as usize].clone())
    };
    let board = Some(board_document(BOARD));
    let header = Some(ct::ItemHeader { document: board.clone(), ..Default::default() });
    let item_ids = tracks_of(&server, code).into_iter().map(|value| ct::Kiid { value }).collect();
    assert_eq!(status_of(&send_as(&mut server, "backplane", &cmd::DeleteItems { header, item_ids })), ApiStatusCode::AsOk as i32);
    assert!(tracks_of(&server, code).is_empty());

    let plan = serde_json::json!({
        "groups": [{ "id": "g-1", "name": "One net", "nets": [net] }],
        "corridors": [{ "id": "c-1", "group": "g-1", "layer": "B.Cu", "path": [[0, 0], [10, 0]], "width": 400 }],
    });
    send_as(&mut server, "agent:one", &bp::ProposePlan { board: board.clone(), json: plan.to_string(), mode: 0 });
    let route = bp::RoutePlan { board: board.clone(), ..Default::default() };
    let step = |server: &mut ApiServer| bp::RoutePlanResponse::decode(send_as(server, "agent:one", &route).message.unwrap().value.as_slice()).unwrap();
    assert_eq!((step(&mut server).done, tracks_of(&server, code).len()), (true, 0));

    send_as(&mut server, "backplane", &bp::ApprovePlan { board, layer: String::new(), ids: vec!["c-1".to_string()], approve: true });
    let routed = step(&mut server);
    assert_eq!((routed.done, routed.corridor.as_str(), routed.routed, routed.total, routed.failed), (false, "c-1", 1, 1, 0));
    assert_eq!(tracks_of(&server, code).len(), routed.created.len());
    assert!(!routed.created.is_empty());
    assert!(step(&mut server).done);
    for _ in 0..2 {
        server.engine.step_in_order(false).unwrap();
    }
    assert!(tracks_of(&server, code).is_empty());
}
