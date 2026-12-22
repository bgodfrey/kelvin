use super::*;
use crate::kiapi::backplane::plan as bp;

const BOARD: &str = "pic_programmer.kicad_pcb";
const PLAN: &str = r#"{"corridors":[{"id":"c-1","layer":"F.Cu","path":[[0,0],[10,0]],"status":"approved"}]}"#;

fn send_as<M: prost::Name>(server: &mut ApiServer, client: &str, message: &M) -> ApiResponse {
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
    server.engine.undo().expect("the approval is undone");
    assert_eq!(status(&server), Some("proposed"));
    server.engine.undo().expect("the proposal is undone");
    assert_eq!(status(&server), None);
    server.engine.redo().expect("the proposal is made again");
    server.engine.save().expect("the board is saved");
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(directory.join("pic_programmer.kicad_plan")).unwrap()).unwrap();
    assert_eq!((&saved["corridors"][0]["author"], &saved["history"][0]["actor"]), (&"agent:one".into(), &"agent:one".into()));
}
