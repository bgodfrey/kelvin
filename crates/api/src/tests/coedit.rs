use super::plan::send_as;
use super::*;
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
