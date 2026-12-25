use std::cell::RefCell;
use std::collections::BTreeMap;

use serde_json::json;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::layer::F_CU;
use crate::pcb::track::{BoardTrack, Track};
use crate::router::pns_kicad_iface::BoardChange;

use super::args::Args;
use super::design::DocId;
use super::job::Job;
use super::pcb_route::RouterInputs;
use super::pcb_route_close::read_spec;
use super::pcb_route_auto::{AUTOROUTE, Entry, Plan, lay};
use super::pcb_route_couple::settle_tuned;
use super::pcb_route_limits::{Limit, limit};
use super::pcb_route_verify::{Breach, Remedy};
use super::route_tests::pair_board;

#[test]
fn a_pair_that_no_ban_can_fix_is_routed_as_two_single_nets() {
    let engine = pair_board("route-soundness-pair");
    let board = engine.design().pcb();
    let args = Args::parse(AUTOROUTE.args, &json!({ "nets": ["CLK_P", "CLK_N"], "pairs": true })).unwrap();
    let plan = Plan::read(board, engine.design().file(DocId::Board), &args).unwrap();
    let inputs = RouterInputs::of(engine.design(), engine.project.as_ref(), None, None);
    let limits: BTreeMap<usize, Limit> = (0..2).map(|index| (index, Limit { no_pair: true, ..Limit::default() })).collect();
    let rules = RefCell::new(read_spec(&plan, board, &inputs, None));
    let laid = lay(&plan, board, &inputs, None, &limits, None, &mut Default::default(), &Job::default(), &rules).unwrap();
    let mut routed: Vec<Vec<usize>> = laid.log.iter().map(|entry| entry.of.clone()).collect();
    routed.sort();
    assert_eq!(routed, [vec![0], vec![1]]);
}

#[test]
fn a_repeated_breach_stops_changing_limits_so_the_run_loop_can_refuse_it() {
    let breach = Breach { reason: "gap".to_string(), items: Vec::new(), remedy: Remedy::NoVias };
    let pair = Entry { of: vec![0, 1], changes: Vec::new(), narrowed: None };
    let single = Entry { of: vec![2], changes: Vec::new(), narrowed: None };
    let mut limits = BTreeMap::new();
    assert_eq!([(); 2].map(|()| limit(&mut limits, &pair, &breach)), [true, false]);
    assert_eq!([(); 3].map(|()| limit(&mut limits, &single, &breach)), [true, true, false]);
}

fn track(net: i32, y: i32) -> Track {
    Track { start: V2::new(0, y), mid: None, end: V2::new(1_000_000, y), width: 200_000, layer: F_CU, has_solder_mask: false, local_solder_mask_margin: None, net, locked: false, uuid: Kiid::random() }
}

fn entry(index: usize, track: &Track) -> Entry {
    Entry { of: vec![index], changes: vec![BoardChange::Add { item: BoardTrack::Track(track.clone()), group: None }], narrowed: None }
}

fn ids(log: &[Entry]) -> Vec<Kiid> {
    log.iter()
        .flat_map(|entry| &entry.changes)
        .filter_map(|change| match change {
            BoardChange::Add { item, .. } => Some(item.uuid()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_tuned_pair_that_breaks_a_rule_is_taken_back_and_says_why() {
    let straight = [track(1, 0), track(3, 1_000_000), track(5, 2_000_000)];
    let meanders = [track(1, 0), track(3, 1_000_000)];
    let before: Vec<Entry> = straight.iter().enumerate().map(|(index, track)| entry(index, track)).collect();
    let mut log = vec![entry(0, &meanders[0]), entry(1, &meanders[1]), before[2].clone()];
    let overlap = Breach { reason: "the meander overlaps net C".to_string(), items: vec![meanders[0].uuid, straight[2].uuid], remedy: Remedy::Elsewhere };
    let restored = settle_tuned(&mut log, &before, &[&[0], &[1]], &[(2, overlap)]);
    assert_eq!(restored, [(0, "the meander overlaps net C".to_string())]);
    assert_eq!(ids(&log), [straight[0].uuid, meanders[1].uuid, straight[2].uuid]);
}
