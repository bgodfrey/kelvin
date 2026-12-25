use std::collections::HashMap;

use serde_json::json;

use crate::geom::V2;
use crate::pcb::layer::{B_CU, F_CU};
use crate::pcb::track::BoardTrack;
use crate::router::pns_kicad_iface::{BoardChange, net_handle};
use crate::router::pns_routing_settings::PnsMode;
use crate::router::pns_via::ViaType;
use crate::router::router_tool::LayerEvent;

use super::pcb_tests::{board, call};
use super::Engine;

fn pad(index: usize, at: (f64, f64), layer: &str, net: usize) -> String {
    format!(
        "(footprint \"P\" (layer \"F.Cu\") (uuid \"dddddddd-0000-4000-8000-0000000003{index:02}\") (at {} {}) \
         (pad \"1\" smd rect (at 0 0) (size 0.4 0.4) (layers \"{layer}\") (net \"N{net}\") (uuid \"dddddddd-0000-4000-8000-0000000004{index:02}\"))) ",
        at.0, at.1
    )
}

#[test]
fn a_shove_moves_a_via_that_the_same_router_world_committed_earlier() {
    let pads = [(10.0, 10.0, 1), (30.0, 10.0, 1), (20.3, 5.0, 2), (20.3, 15.0, 2)];
    let text: String = pads.iter().enumerate().map(|(index, &(x, y, net))| pad(index, (x, y), "F.Cu", net)).collect();
    let engine = board("route-shove-own-via", &text);
    let pcb = engine.design().pcb();
    let (one, two) = (net_handle(pcb.find_net_by_name("N1").unwrap()), net_handle(pcb.find_net_by_name("N2").unwrap()));
    let at = |x: f64, y: f64| V2::new((x * 1e6) as i32, (y * 1e6) as i32);
    let mut tool = super::pcb_route::router_tool(engine.design(), None, None, None).unwrap();
    tool.use_command_settings();
    tool.set_active_layer(F_CU);
    tool.start(at(10.0, 10.0), one).unwrap();
    tool.move_to(at(20.0, 10.0));
    tool.layer_event(LayerEvent::Via { via_type: ViaType::Through, select_layer: Some(B_CU) }).unwrap();
    tool.fix(at(20.0, 10.0));
    tool.cancel();
    let placed = tool.take_changes().into_iter().find_map(|change| match change {
        BoardChange::Add { item: BoardTrack::Via(via), .. } => Some(via),
        _ => None,
    });
    let placed = placed.expect("the first route leaves a via");

    tool.set_mode(PnsMode::Shove);
    tool.set_active_layer(F_CU);
    tool.start(at(20.3, 5.0), two).unwrap();
    tool.move_to(at(20.3, 8.0));
    tool.route_to(at(20.3, 15.0)).unwrap();
    let changes = tool.take_changes();
    assert!(
        changes.iter().any(|change| matches!(change, BoardChange::Modify(BoardTrack::Via(via)) if via.uuid == placed.uuid && via.pos != placed.pos)),
        "the pushed via is not among the changes: {changes:?}"
    );
}

#[test]
fn a_kept_world_flashes_a_pad_by_the_tracks_it_committed_itself() {
    let dir = crate::test_ref::scratch("route-flash");
    let file = dir.join("b.kicad_pcb");
    let mut empty = crate::pcb::board::Board::default();
    empty.set_copper_layer_count(4);
    std::fs::write(&file, crate::pcb::write_board(&empty)).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    let through = |index: usize, at: (f64, f64)| {
        pad(index, at, "*.Cu", 1).replace("smd rect (at 0 0) (size 0.4 0.4)", "thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (remove_unused_layers yes) (keep_end_layers yes)")
    };
    let text = format!("{} {} {}", through(0, (10.0, 10.0)), through(1, (20.0, 10.0)), pad(2, (40.0, 40.0), "F.Cu", 2));
    engine.apply_batch(&[call("item.add", json!({ "document": "b.kicad_pcb", "text": text }))]).unwrap();
    let pcb = engine.design().pcb();
    let (one, two) = (net_handle(pcb.find_net_by_name("N1").unwrap()), net_handle(pcb.find_net_by_name("N2").unwrap()));
    let inner = crate::pcb::layer::PcbLayerId(4);
    let beside_the_ring = |tool: &mut crate::router::router_tool::RouterTool| tool.segment_free(V2::new(9_000_000, 10_800_000), V2::new(11_000_000, 10_800_000), inner, two, 200_000);

    let mut kept = super::pcb_route::router_tool(engine.design(), None, None, None).unwrap();
    kept.use_command_settings();
    assert!(beside_the_ring(&mut kept), "an unconnected inner ring is not there");
    kept.set_active_layer(inner);
    kept.start(V2::new(10_000_000, 10_000_000), one).unwrap();
    kept.route_to(V2::new(20_000_000, 10_000_000)).unwrap();
    let changes = kept.take_changes();
    assert!(kept.committed(&changes), "the world can follow its own commit");

    engine.apply_batch(&[call("board.route", json!({ "from": [10_000_000, 10_000_000], "to": [20_000_000, 10_000_000], "layer": engine.design().pcb().layer_name(inner) }))]).unwrap();
    let mut fresh = super::pcb_route::router_tool(engine.design(), None, None, None).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!beside_the_ring(&mut fresh));
    assert!(!beside_the_ring(&mut kept));
}

#[test]
#[ignore = "release: kept routing world must match a fresh world after its own commits"]
fn a_default_autoroute_of_cm5_moves_no_track_or_via_that_was_there() {
    let mut engine = Engine::open(&crate::test_ref::reference("kicad/demos/cm5_minima/CM5_MINIMA_3.kicad_pcb")).unwrap();
    let names = [
        "/CM5/EEPROM_nWP",
        "/IO/SCL",
        "/IO/SDA",
        "/CM5/TACHO",
        "VBUS_USB2.0",
        "+1V8",
        "Net-(J701-DAS{slash}~{DSS}{slash}~{LED1})",
        "/CM5/SCL0",
        "/CM5/PCIE_PI.TX_N",
        "/CM5/PCIE_PI.PWR_EN",
        "/CM5/PCIE_PI.TX_P",
        "/CM5/BL_GPIO24",
    ];
    let pcb = engine.design().pcb();
    let stripped: Vec<i32> = names.iter().map(|name| pcb.find_net_by_name(name).unwrap()).collect();
    let ids: Vec<String> = pcb.tracks.iter().filter(|track| stripped.contains(&track.net())).map(|track| track.uuid().to_string()).collect();
    engine.apply_batch(&[call("board_item.delete", json!({ "ids": ids }))]).unwrap();
    let tracks = |engine: &Engine| engine.design().pcb().tracks.iter().map(|track| (track.uuid(), track.clone())).collect::<HashMap<_, _>>();
    let before = tracks(&engine);

    let output = engine.apply_batch(&[call("board.autoroute", json!({ "nets": names }))]).unwrap().output.remove(0);

    assert!(output["routed"].as_u64().unwrap() > 0, "{output}");
    let after = tracks(&engine);
    let changed = before.iter().filter(|(uuid, track)| after.get(uuid) != Some(*track)).count();
    assert_eq!(changed, 0, "tracks and vias that were there before the run: {output}");
    assert!(after.iter().all(|(uuid, track)| before.contains_key(uuid) || stripped.contains(&track.net())), "new copper only on the nets of the call: {output}");
}
