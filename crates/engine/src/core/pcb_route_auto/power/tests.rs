use crate::core::pcb_tests::call;
use crate::core::route_critic_tests::{drc, on_disk};
use crate::pcb::layer::{B_CU, F_CU};
use serde_json::json;

use super::*;

fn pad(n: usize, x: usize, side: &str, extra: &str) -> String {
    format!(
        r#"(footprint "Package_Test:IC" (layer "{side}.Cu") (at {x} 100) (uuid "61234567-0000-4000-8000-{n:012}")
        (property "Reference" "U{n}" (at 0 0) (layer "{side}.SilkS"))
        (pad "1" smd rect (at 0 0) (size 0.3 0.3) (layers "{side}.Cu") (net "VDD") (pintype "power_in") (uuid "71234567-0000-4000-8000-{n:012}"))
        {extra}) "#
    )
}

fn neighbor() -> &'static str {
    r#"(pad "2" smd rect (at 0 0.5) (size 0.2 0.2) (layers "F.Cu") (net "Q") (uuid "71234567-0001-4000-8000-000000000003"))"#
}

const RULES: &str = r#"{"board":{"design_settings":{"rules":{"min_clearance":0.1,"min_through_hole_diameter":0.2,"min_via_diameter":0.5,"min_via_annular_width":0.1}}},"net_settings":{"meta":{"version":4},"classes":[{"name":"Default","clearance":0.1,"track_width":0.25,"via_diameter":0.5,"via_drill":0.2,"priority":2147483647}]}}"#;

#[test]
fn a_power_track_necks_down_at_a_narrow_pad_and_only_there() {
    let (engine, _) = on_disk("power-neck", &pad(1, 100, "F", neighbor()), "", RULES);
    let board = engine.design().pcb();
    let from = V2::new(100_000_000, 100_000_000);
    let track = Track {
        start: from,
        end: from + V2::new(8_000_000, 0),
        net: board.find_net_by_name("VDD").unwrap(),
        layer: F_CU,
        width: 500_000,
        mid: None,
        locked: false,
        has_solder_mask: false,
        local_solder_mask_margin: None,
        uuid: Kiid::random(),
    };
    let (neck, trunk) = neck_down(board, &track, ItemRef::Pad { footprint: 0, pad: 0 }, 250_000).unwrap();
    assert_eq!((neck.width, trunk.width), (300_000, 500_000));
    assert_eq!(neck.start, from);
    assert_eq!(neck.end, V2::new(101_000_000, 100_000_000));
    assert_eq!((trunk.start, trunk.end), (neck.end, track.end));
}

#[test]
fn a_two_ampere_rail_gets_two_vias_where_it_changes_layer() {
    let (mut engine, file) = on_disk("power-array", &(pad(1, 100, "F", "") + &pad(2, 110, "B", "")), "", RULES);
    let report =
        engine.apply_batch(&[call("board.autoroute", json!({"nets":["VDD"],"intent_overrides":[{"net":"VDD","current_a":2.0}]}))]).unwrap().output.remove(0);
    assert_eq!(report["routed"], 1, "{report}");
    assert_eq!(report["vias"], 2, "{report}");
    engine.save().unwrap();
    let reopened = crate::core::Engine::open(&file).unwrap();
    let b = reopened.design().pcb();
    let vias: Vec<_> = b
        .tracks
        .iter()
        .filter_map(|t| match t {
            BoardTrack::Via(v) => Some(v),
            _ => None,
        })
        .collect();
    assert_eq!(vias.len(), 2);
    assert_eq!((vias[0].pos - vias[1].pos).euclidean_norm(), 600_000);
    for via in vias {
        for layer in [F_CU, B_CU] {
            assert!(b.tracks.iter().any(|t| matches!(t,BoardTrack::Track(t) if t.layer==layer && (t.start==via.pos||t.end==via.pos))));
        }
    }
    let issues = drc(&file);
    for code in ["UnconnectedItems", "DanglingVia", "DrilledHolesTooClose", "Clearance"] {
        assert_eq!(issues.get(code).copied().unwrap_or_default(), 0, "{issues:?}");
    }
}
