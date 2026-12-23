use serde_json::Value;

use super::plan::send_as;
use super::*;
use crate::kiapi::board as kb;
use crate::kiapi::board::types::BoardLayer;

const BOARD: &str = "pic_programmer.kicad_pcb";

fn rules_of(response: ApiResponse) -> kb::BoardDesignRules {
    assert_eq!(status_of(&response), ApiStatusCode::AsOk as i32);
    bc::BoardDesignRulesResponse::decode(response.message.unwrap().value.as_slice()).unwrap().rules.unwrap()
}

#[test]
fn an_agent_sets_the_design_rules_in_one_change_and_a_refused_request_changes_nothing() {
    let directory = pic_programmer_copy("ipc-design-rules");
    let mut server = ApiServer::new(Engine::open(&directory.join(BOARD)).unwrap());
    let board = Some(board_document(BOARD));
    let get = bc::GetBoardDesignRules { board: board.clone() };
    if !kelvin_engine::backplane::compatible() {
        assert_eq!(status_of(&send_as(&mut server, "agent:one", &bc::SetBoardDesignRules { board, rules: None })), ApiStatusCode::AsUnhandled as i32);
        return;
    }
    let before = rules_of(send_as(&mut server, "agent:one", &get));
    let mm = |mm: f64| Some(ct::Distance { value_nm: (mm * 1e6) as i64 });
    let mut wanted = before.clone();
    let limits = wanted.constraints.as_mut().unwrap();
    limits.min_clearance = mm(0.123);
    limits.min_silk_text_thickness = mm(0.077);
    let teardrops = wanted.teardrops.as_mut().unwrap();
    teardrops.target_t_junction = Some(true);
    for entry in &mut teardrops.target_params {
        let params = entry.params.as_mut().unwrap();
        params.enabled = true;
        params.max_length = mm(0.9);
    }
    wanted.via_protection.as_mut().unwrap().fill = true;
    wanted.severities.iter_mut().find(|entry| entry.rule_type() == kb::DrcErrorType::DrcetClearance).unwrap().severity = ct::RuleSeverity::RsIgnore as i32;
    wanted.exclusions = vec![kb::DrcExclusion {
        marker: Some(kb::DrcMarker {
            error_type: kb::DrcErrorType::DrcetClearance as i32,
            position: Some(ct::Vector2 { x_nm: 5, y_nm: 0 }),
            items: vec![ct::Kiid { value: "11111111-0000-4000-8000-000000000001".to_string() }],
            layer: BoardLayer::BlBCu as i32,
            marker_type: ct::MarkerType::MtDrc as i32,
            ..Default::default()
        }),
        comment: "fine".to_string(),
    }];
    let mut refused = wanted.clone();
    refused.predefined_sizes = Some(kb::PredefinedSizes { vias: vec![kb::PresetViaDimension { diameter: mm(0.3), drill: mm(0.3) }], ..Default::default() });
    let answer = send_as(&mut server, "agent:one", &bc::SetBoardDesignRules { board: board.clone(), rules: Some(refused) });
    let message = answer.status.unwrap().error_message;
    assert_eq!(message, "Invalid board design rules: via_dimensions_list[1]: Via hole size must be smaller than via diameter");
    assert_eq!(rules_of(send_as(&mut server, "agent:one", &get)), before);
    let set = rules_of(send_as(&mut server, "agent:one", &bc::SetBoardDesignRules { board, rules: Some(wanted.clone()) }));
    assert_eq!(set, wanted);
    server.engine.save().unwrap();
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(directory.join("pic_programmer.kicad_pro")).unwrap()).unwrap();
    assert_eq!(saved["board"]["design_settings"]["teardrop_options"][0]["td_ontjunction"], true);
    assert_eq!(rules_of(send_as(&mut ApiServer::new(Engine::open(&directory.join(BOARD)).unwrap()), "", &get)), wanted);
    server.engine.step_in_order(false).unwrap();
    assert_eq!(rules_of(send_as(&mut server, "agent:one", &get)), before);
}
