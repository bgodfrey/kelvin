use serde_json::json;

use crate::geom::V2;
use crate::pcb::track::BoardTrack;

use super::Engine;
use super::pcb_tests::{PAD, board, call, footprint, track};

#[test]
fn an_unsaved_rule_is_used_by_the_router_and_the_via_check() {
    use crate::core::args::Anchor;
    use crate::core::pcb_route::RouterInputs;
    use crate::core::pcb_route_why::Request;
    use crate::pcb::layer::F_CU;
    use crate::router::pns_kicad_iface::net_handle;
    use crate::router::pns_routing_settings::PnsMode;

    let pad = format!("(pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (net \"N2\") (uuid \"{PAD}\"))");
    let mut engine = board("via-unsaved-rule", &format!("{}\n{}", footprint(&pad), track()));
    let via_at = json!({ "at": [5_000_000, 1_000_000], "net": "N2" });
    engine.apply_batch(&[call("board.add_via", via_at.clone())]).unwrap();
    engine.undo().unwrap();
    engine
        .apply_batch(&[call("drc_rules.set", json!({ "text": "(version 1)\n(rule \"wide\" (constraint clearance (min 2mm)))\n" }))])
        .unwrap();
    let refused = engine.apply_batch(&[call("board.add_via", via_at)]).unwrap_err().error.to_string();
    assert!(refused.contains("violates DRC") && refused.contains("mm short"), "{refused}");

    let pad_at = |number: &str, at: &str, net: &str, uuid: &str| format!("(pad \"{number}\" smd rect (at {at}) (size 1 1) (layers \"F.Cu\") (net \"{net}\") (uuid \"{uuid}\"))");
    let text = format!(
        "(footprint \"U\" (layer \"F.Cu\") (uuid \"eeeeeeee-0000-4000-8000-000000000001\") (at 10 10) \
         (property \"Reference\" \"U1\" (at 0 -3 0) (layer \"F.Fab\") (uuid \"eeeeeeee-0000-4000-8000-000000000002\") (effects (font (size 1 1) (thickness 0.15)))) \
         {} {}) \
         (footprint \"U\" (layer \"F.Cu\") (uuid \"eeeeeeee-0000-4000-8000-000000000003\") (at 15 11) \
         (property \"Reference\" \"U2\" (at 0 -3 0) (layer \"F.Fab\") (uuid \"eeeeeeee-0000-4000-8000-000000000004\") (effects (font (size 1 1) (thickness 0.15)))) \
         {})",
        pad_at("1", "0 0", "A", "eeeeeeee-0000-4000-8000-000000000005"),
        pad_at("2", "10 0", "A", "eeeeeeee-0000-4000-8000-000000000006"),
        pad_at("1", "0 0", "B", "eeeeeeee-0000-4000-8000-000000000007"),
    );
    let mut engine = board("router-unsaved-rule", &text);
    let routed = |engine: &Engine| -> (bool, Vec<BoardTrack>) {
        let board = engine.design().pcb();
        let net = net_handle(board.find_net_by_name("A").unwrap());
        let mut tool = RouterInputs::of(engine.design(), engine.project.as_ref(), None, None).build(board).unwrap();
        tool.use_command_settings();
        let free = tool.segment_free(V2::new(15_000_000, 10_000_000), V2::new(15_000_000, 10_000_000), F_CU, net, 250_000);
        let request = Request {
            from: V2::new(10_000_000, 10_000_000),
            to: V2::new(20_000_000, 10_000_000),
            layer: F_CU,
            net,
            width: None,
            mode: PnsMode::Walkaround,
            ends: [Anchor::Point([10_000_000, 10_000_000]), Anchor::Point([20_000_000, 10_000_000])],
        };
        request.run(&mut tool).unwrap();
        let tracks = tool
            .take_changes()
            .into_iter()
            .filter_map(|change| match change {
                crate::router::pns_kicad_iface::BoardChange::Add { item, .. } => Some(item),
                _ => None,
            })
            .collect();
        (free, tracks)
    };
    let on_line = |track: &BoardTrack| match track {
        BoardTrack::Track(track) => track.start.y == 10_000_000 && track.end.y == 10_000_000 && track.mid.is_none_or(|mid| mid.y == 10_000_000),
        _ => false,
    };
    let (free, straight) = routed(&engine);
    assert!(free, "the way under the B pad is clear without a rule");
    assert!(straight.iter().all(on_line), "the route is straight without a rule: {straight:?}");
    let before_inputs = RouterInputs::of(engine.design(), engine.project.as_ref(), None, None);
    engine
        .apply_batch(&[call("drc_rules.set", json!({ "text": "(version 1)\n(rule \"wide\" (constraint clearance (min 2mm)))\n" }))])
        .unwrap();
    let after_inputs = RouterInputs::of(engine.design(), engine.project.as_ref(), None, None);
    assert!(before_inputs != after_inputs, "an unsaved rule change moves the router cache key");
    assert!(!before_inputs.same_rules(&after_inputs), "an unsaved rule change moves the rules key");
    assert!(after_inputs == RouterInputs::of(engine.design(), engine.project.as_ref(), None, None), "the same rules give the same key");
    let (free, detoured) = routed(&engine);
    assert!(!free, "the way under the B pad is blocked by the unsaved rule");
    assert!(detoured.iter().any(|track| !on_line(track)), "the route detours around the B pad: {detoured:?}");
}

#[test]
fn a_custom_clearance_against_the_fourth_net_survives_the_table_and_only_marks_routed_layers() {
    let segments = (1..=4)
        .map(|n| format!(r#"(segment (start 0 {n}) (end 10 {n}) (width 0.25) (layer "F.Cu") (net "N{n}") (uuid "10000000-0000-4000-8000-00000000000{n}"))"#))
        .collect::<Vec<_>>().join("\n");
    let mut engine = board("pair-clearance", &segments);
    let text = r#"(version 1)
(rule "Power to clock" (condition "A.NetName == 'N1' && B.NetName == 'N4'") (constraint clearance (min 0.937mm)))"#;
    engine.apply_batch(&[call("drc_rules.set", json!({ "text": text }))]).unwrap();
    for detail in [true, false] {
        let reply = engine.query("board.net_rules", &json!({ "nets": ["N1"], "detail": detail })).unwrap();
        let answers = reply["nets"][0]["clearance"].as_array().unwrap();
        let pair = answers.iter().find(|row| row["with"] == json!(["N4"])).expect("N4 has a separate clearance");
        assert_eq!(pair["min"], 937_000);
        assert_eq!(pair["from"]["min"]["name"], "Power to clock");
        assert_eq!(pair["layers"], json!(["F.Cu"]));
        assert_eq!(pair["assumed_layers"], json!(["B.Cu"]));
    }
}
