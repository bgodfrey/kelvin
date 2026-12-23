use serde_json::{Value, json};

use crate::geom::seg::Seg;
use crate::geom::V2;
use crate::pcb::layer::B_CU;
use crate::pcb::track::BoardTrack;

use super::pcb_tests::{board, board_with_project, call};
use super::*;

pub(super) fn footprint(index: u32, at: (f64, f64), pad: &str) -> String {
    format!(
        "(footprint \"P\" (layer \"F.Cu\") (uuid \"dddddddd-0000-4000-8000-00000000000{index}\") (at {} {}) \
         (property \"Reference\" \"P{index}\" (at 0 -2 0) (layer \"F.Fab\") (uuid \"dddddddd-0000-4000-8000-00000000010{index}\") (effects (font (size 1 1) (thickness 0.15)))) \
         {pad})",
        at.0, at.1
    )
}

pub(super) const SMD_FRONT: &str = "(pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net \"N1\") (uuid \"dddddddd-0000-4000-8000-000000000201\"))";
pub(super) const SMD_BACK: &str = "(pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"B.Cu\") (net \"N1\") (uuid \"dddddddd-0000-4000-8000-000000000202\"))";
pub(super) const THT: &str = "(pad \"1\" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers \"*.Cu\") (net \"N1\") (uuid \"dddddddd-0000-4000-8000-000000000203\"))";

pub(super) fn mm(x: f64, y: f64) -> Value {
    json!([(x * 1e6) as i64, (y * 1e6) as i64])
}

pub(super) fn step(engine: &mut Engine, name: &str, args: Value) -> RouteStep {
    engine.route_step(name, &args).unwrap_or_else(|error| panic!("{name}: {error}"))
}

pub(super) fn tracks(engine: &Engine) -> (usize, usize) {
    let tracks = &engine.design().pcb().tracks;
    let vias = tracks.iter().filter(|track| matches!(track, BoardTrack::Via(_))).count();
    (tracks.len() - vias, vias)
}

#[test]
pub(super) fn a_route_session_commits_once_when_a_fix_reaches_the_end_pad() {
    let mut engine = board("route-end", &format!("{} {}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 20.0), THT)));
    let revision = engine.revision();

    let started = step(&mut engine, "route.start", json!({ "at": mm(10.0, 10.0) }));
    assert!(started.routing && started.applied.is_none());
    assert_eq!(started.layer, "F.Cu");
    step(&mut engine, "route.move", json!({ "at": mm(20.0, 10.0) }));
    let fixed = step(&mut engine, "route.fix", json!({ "at": mm(20.0, 10.0) }));
    assert!(fixed.routing && fixed.applied.is_none(), "a fix short of the end changes only the session");
    assert_eq!(engine.revision(), revision);

    step(&mut engine, "route.move", json!({ "at": mm(30.0, 20.0) }));
    let ended = step(&mut engine, "route.fix", json!({ "at": mm(30.0, 20.0) }));
    assert!(!ended.routing);
    let applied = ended.applied.expect("the fix on the end pad commits the route");
    assert_eq!(applied.description, "Routing");
    assert!(!applied.diff.added.is_empty());
    let (segments, vias) = tracks(&engine);
    assert!(segments >= 2 && vias == 0, "{segments} segments, {vias} vias");

    engine.undo().unwrap();
    assert_eq!(tracks(&engine), (0, 0), "the route is one undo entry");
}

#[test]
pub(super) fn the_end_of_the_route_snaps_to_a_pad_of_its_net_only_while_magnetic_pads_is_on() {
    let mut engine = board("route-magnetic", &format!("{} {}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 20.0), THT)));
    step(&mut engine, "route.start", json!({ "at": mm(10.0, 10.0) }));

    let snapped = step(&mut engine, "route.move", json!({ "at": mm(30.2, 20.1) }));
    assert_eq!(snapped.end, [30_000_000, 20_000_000], "the end snaps to the centre of the pad");

    step(&mut engine, "route.set_magnetic", json!({ "pads": false }));
    let free = step(&mut engine, "route.move", json!({ "at": mm(30.2, 20.1) }));
    assert_eq!(free.end, [30_200_000, 20_100_000], "the end stays at the mouse");

    step(&mut engine, "route.set_magnetic", json!({ "pads": true, "tracks": false }));
    let again = step(&mut engine, "route.move", json!({ "at": mm(30.2, 20.1) }));
    assert_eq!(again.end, [30_000_000, 20_000_000]);
}

#[test]
pub(super) fn a_via_takes_the_head_to_the_layer_of_the_unrouted_end() {
    let mut engine = board("route-via", &format!("{} {}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 20.0), SMD_BACK)));
    step(&mut engine, "route.start", json!({ "at": mm(10.0, 10.0) }));
    step(&mut engine, "route.move", json!({ "at": mm(20.0, 10.0) }));
    step(&mut engine, "route.place_via", json!({}));
    let after_via = step(&mut engine, "route.fix", json!({ "at": mm(20.0, 10.0) }));
    assert!(after_via.routing);
    assert_eq!(after_via.layer, "B.Cu", "the via goes to the layer of the other pad");

    step(&mut engine, "route.move", json!({ "at": mm(30.0, 20.0) }));
    let ended = step(&mut engine, "route.fix", json!({ "at": mm(30.0, 20.0) }));
    assert!(ended.applied.is_some() && !ended.routing);
    let pcb = engine.design().pcb();
    let layers: std::collections::BTreeSet<_> =
        pcb.tracks.iter().filter_map(|track| if let BoardTrack::Track(t) = track { Some(pcb.layer_name(t.layer).to_string()) } else { None }).collect();
    assert_eq!(tracks(&engine).1, 1);
    assert!(layers.contains("F.Cu") && layers.contains("B.Cu"), "{layers:?}");
}

#[test]
pub(super) fn a_cancel_commits_the_fixed_part_and_drops_the_head() {
    let mut engine = board("route-cancel", &format!("{} {}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 20.0), THT)));
    step(&mut engine, "route.start", json!({ "at": mm(10.0, 10.0) }));
    step(&mut engine, "route.move", json!({ "at": mm(20.0, 10.0) }));
    step(&mut engine, "route.fix", json!({ "at": mm(20.0, 10.0) }));
    step(&mut engine, "route.move", json!({ "at": mm(25.0, 15.0) }));
    let cancelled = step(&mut engine, "route.cancel", json!({}));
    assert!(!cancelled.routing);
    assert!(cancelled.applied.is_some());
    let pcb = engine.design().pcb();
    let reach = pcb.tracks.iter().all(|track| match track {
        BoardTrack::Track(t) => t.start.x <= 20_000_000 && t.end.x <= 20_000_000,
        BoardTrack::Via(_) => false,
    });
    assert!(reach && !pcb.tracks.is_empty(), "only the fixed part up to x = 20 mm stays");
}

#[test]
pub(super) fn an_undone_segment_returns_to_the_head_and_a_cancel_then_commits_nothing() {
    let mut engine = board("route-undo-segment", &format!("{} {}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 20.0), THT)));
    let revision = engine.revision();
    step(&mut engine, "route.start", json!({ "at": mm(10.0, 10.0) }));
    step(&mut engine, "route.move", json!({ "at": mm(20.0, 10.0) }));
    step(&mut engine, "route.fix", json!({ "at": mm(20.0, 10.0) }));
    step(&mut engine, "route.move", json!({ "at": mm(25.0, 15.0) }));
    let undone = step(&mut engine, "route.undo_segment", json!({}));
    assert!(undone.routing && undone.note.is_some());
    let cancelled = step(&mut engine, "route.cancel", json!({}));
    assert!(cancelled.applied.is_none());
    assert_eq!(engine.revision(), revision);
    assert_eq!(tracks(&engine), (0, 0));
}

#[test]
pub(super) fn an_edit_during_a_route_first_commits_its_fixed_part() {
    let mut engine = board("route-edit", &format!("{} {}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 20.0), THT)));
    step(&mut engine, "route.start", json!({ "at": mm(10.0, 10.0) }));
    step(&mut engine, "route.move", json!({ "at": mm(20.0, 10.0) }));
    step(&mut engine, "route.fix", json!({ "at": mm(20.0, 10.0) }));
    let id = "dddddddd-0000-4000-8000-000000000002";
    engine.apply_batch(&[call("item.move", json!({ "ids": [id], "dx": 1_000_000, "dy": 0 }))]).unwrap();
    assert!(tracks(&engine).0 > 0, "the fixed part was committed before the move");
    engine.undo().unwrap();
    engine.undo().unwrap();
    assert_eq!(tracks(&engine), (0, 0));
    let next = step(&mut engine, "route.start", json!({ "at": mm(10.0, 10.0) }));
    assert!(next.routing, "a new tool syncs the board after the change");
}

#[test]
pub(super) fn a_custom_width_applies_to_the_route() {
    let mut engine = board("route-width", &format!("{} {}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 20.0), THT)));
    step(&mut engine, "route.start", json!({ "at": mm(10.0, 10.0), "width": 500_000 }));
    step(&mut engine, "route.move", json!({ "at": mm(30.0, 20.0) }));
    step(&mut engine, "route.fix", json!({ "at": mm(30.0, 20.0) }));
    let widths: Vec<i32> =
        engine.design().pcb().tracks.iter().filter_map(|track| if let BoardTrack::Track(t) = track { Some(t.width) } else { None }).collect();
    assert!(!widths.is_empty() && widths.iter().all(|&w| w == 500_000), "{widths:?}");
}

#[test]
fn route_mode_cycle_cases() {
    let cases: [(&str, fn()); 2] = [("a_mode_change_applies_to_the_route_in_progress", || {
                let mut engine = board("route-mode", &format!("{} {}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 20.0), THT)));
                step(&mut engine, "route.start", json!({ "at": mm(10.0, 10.0), "mode": "shove" }));
                let set = step(&mut engine, "route.set_mode", json!({ "mode": "mark_obstacles" }));
                assert!(set.routing);
                step(&mut engine, "route.move", json!({ "at": mm(30.0, 20.0) }));
                step(&mut engine, "route.fix", json!({ "at": mm(30.0, 20.0) }));
                assert_eq!(tracks(&engine).1, 0);
                assert!(tracks(&engine).0 > 0);
                        }),
        ("each_mode_of_the_router_cycle_routes_a_free_connection", || {
                for mode in ["mark_obstacles", "shove", "walkaround"] {
                    let mut engine = board("route-mode-cycle", &format!("{} {}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 20.0), THT)));
                    step(&mut engine, "route.start", json!({ "at": mm(10.0, 10.0) }));
                    assert!(step(&mut engine, "route.set_mode", json!({ "mode": mode })).routing, "{mode}");
                    step(&mut engine, "route.move", json!({ "at": mm(30.0, 20.0) }));
                    step(&mut engine, "route.fix", json!({ "at": mm(30.0, 20.0) }));
                    assert!(tracks(&engine).0 > 0, "{mode}");
                }
                        }),
    ];
    for (label, case) in cases {
        if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(case)) {
            panic!("case {label}: {}", payload.downcast_ref::<String>().map_or_else(|| payload.downcast_ref::<&str>().map_or("panic".to_owned(), |m| (*m).to_owned()), Clone::clone));
        }
    }
}


#[test]
pub(super) fn a_dragged_segment_follows_the_pointer_and_commits_on_the_drop() {
    let mut engine = board("route-drag", &format!("{} {}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 20.0), THT)));
    step(&mut engine, "route.start", json!({ "at": mm(10.0, 10.0) }));
    step(&mut engine, "route.move", json!({ "at": mm(20.0, 10.0) }));
    step(&mut engine, "route.fix", json!({ "at": mm(20.0, 10.0) }));
    step(&mut engine, "route.move", json!({ "at": mm(30.0, 20.0) }));
    step(&mut engine, "route.fix", json!({ "at": mm(30.0, 20.0) }));
    let before: Vec<(Kiid, i32, i32)> = engine
        .design()
        .pcb()
        .tracks
        .iter()
        .filter_map(|track| if let BoardTrack::Track(t) = track { Some((t.uuid, t.start.y, t.end.y)) } else { None })
        .collect();
    let horizontal = before.iter().find(|(_, a, b)| a == b).expect("the route has a horizontal segment").0;

    let started = step(&mut engine, "route.drag", json!({ "at": mm(15.0, 10.0), "items": [horizontal.to_string()] }));
    assert!(started.routing && started.applied.is_none());
    let moved = step(&mut engine, "route.move", json!({ "at": mm(15.0, 12.0) }));
    assert!(moved.routing);
    assert!(!engine.route_preview().expect("a tool").items.is_empty(), "the dragged tracks are previewed");
    let dropped = step(&mut engine, "route.drag_fix", json!({ "at": mm(15.0, 12.0) }));
    assert!(!dropped.routing);
    assert!(dropped.applied.is_some_and(|applied| !applied.diff.removed.is_empty() || !applied.diff.modified.is_empty()));

    let after: Vec<i32> = engine
        .design()
        .pcb()
        .tracks
        .iter()
        .filter_map(|track| if let BoardTrack::Track(t) = track { Some(t.start.y) } else { None })
        .collect();
    assert!(after.contains(&12_000_000), "{after:?}");
    engine.undo().unwrap();
    let restored: Vec<i32> = engine
        .design()
        .pcb()
        .tracks
        .iter()
        .filter_map(|track| if let BoardTrack::Track(t) = track { Some(t.start.y) } else { None })
        .collect();
    assert!(!restored.contains(&12_000_000));
}

#[test]
pub(super) fn a_dragged_footprint_takes_the_tracks_on_its_pads_with_it() {
    let mut engine = board("route-drag-footprint", &format!("{} {}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 20.0), THT)));
    step(&mut engine, "route.start", json!({ "at": mm(10.0, 10.0) }));
    step(&mut engine, "route.move", json!({ "at": mm(30.0, 20.0) }));
    step(&mut engine, "route.fix", json!({ "at": mm(30.0, 20.0) }));
    let first = "dddddddd-0000-4000-8000-000000000001";

    let started = step(&mut engine, "route.drag", json!({ "at": mm(10.0, 10.0), "items": [first] }));
    assert!(started.routing);
    step(&mut engine, "route.move", json!({ "at": mm(10.0, 14.0) }));
    let dropped = step(&mut engine, "route.drag_fix", json!({ "at": mm(10.0, 14.0) }));
    assert!(!dropped.routing);
    let applied = dropped.applied.expect("the drop commits the drag");
    assert!(applied.diff.modified.iter().any(|item| item.id.to_string() == first), "{:?}", applied.diff);

    let board = engine.design().pcb();
    let footprint = board.footprints.iter().find(|f| f.uuid.to_string() == first).unwrap();
    assert_eq!(footprint.pos.y, 14_000_000);
    let on_pad = board.tracks.iter().filter(|track| matches!(track, BoardTrack::Track(t) if t.start.x == 10_000_000 && t.start.y == 14_000_000 || t.end.x == 10_000_000 && t.end.y == 14_000_000)).count();
    assert!(on_pad >= 1, "a track ends on the moved pad");

    engine.undo().unwrap();
    assert_eq!(engine.design().pcb().footprints.iter().find(|f| f.uuid.to_string() == first).unwrap().pos.y, 10_000_000);
}


pub(super) fn pair_pad(index: u32, net: &str) -> String {
    format!("(pad \"1\" smd rect (at 0 0) (size 0.6 0.6) (layers \"F.Cu\") (net \"{net}\") (uuid \"dddddddd-0000-4000-8000-00000000030{index}\"))")
}

pub(super) fn pair_board(name: &str) -> Engine {
    let pads = [
        footprint(1, (10.0, 10.0), &pair_pad(1, "CLK_P")),
        footprint(2, (10.0, 10.8), &pair_pad(2, "CLK_N")),
        footprint(3, (40.0, 10.0), &pair_pad(3, "CLK_P")),
        footprint(4, (40.0, 10.8), &pair_pad(4, "CLK_N")),
    ];
    board(name, &pads.join(" "))
}

#[test]
pub(super) fn a_differential_pair_session_routes_both_nets_and_highlights_the_pair() {
    let mut engine = pair_board("route-pair");
    let p = engine.design().pcb().find_net_by_name("CLK_P").unwrap();
    let n = engine.design().pcb().find_net_by_name("CLK_N").unwrap();
    let started = step(&mut engine, "route.start", json!({ "at": mm(10.0, 10.0), "diff_pair": true }));
    assert!(started.routing);
    let mut highlighted = started.nets.clone();
    highlighted.sort();
    assert_eq!(highlighted, vec![p.min(n), p.max(n)]);

    step(&mut engine, "route.move", json!({ "at": mm(25.0, 10.0) }));
    step(&mut engine, "route.move", json!({ "at": mm(40.0, 10.0) }));
    let ended = step(&mut engine, "route.finish", json!({}));
    assert!(!ended.routing);
    let routed = |net: i32| engine.design().pcb().tracks.iter().filter(|track| matches!(track, BoardTrack::Track(t) if t.net == net)).count();
    assert!(routed(p) >= 1 && routed(n) >= 1, "P {} N {}", routed(p), routed(n));

    engine.undo().unwrap();
    assert_eq!(tracks(&engine), (0, 0), "the pair is one undo entry");
}

pub(super) fn pair_board_to(name: &str, end: (f64, f64)) -> Engine {
    let pads = [
        footprint(1, (10.0, 10.0), &pair_pad(1, "CLK_P")),
        footprint(2, (10.0, 10.8), &pair_pad(2, "CLK_N")),
        footprint(3, end, &pair_pad(3, "CLK_P")),
        footprint(4, (end.0, end.1 + 0.8), &pair_pad(4, "CLK_N")),
    ];
    board(name, &pads.join(" "))
}

pub(super) fn pair_segments(engine: &Engine, net: i32) -> Vec<(V2, V2, i32)> {
    engine
        .design()
        .pcb()
        .tracks
        .iter()
        .filter_map(|track| if let BoardTrack::Track(t) = track { Some(t) } else { None })
        .filter(|t| t.net == net)
        .map(|t| (t.start, t.end, t.width))
        .collect()
}

#[test]
pub(super) fn a_differential_pair_turns_in_45_degree_steps_and_keeps_its_two_tracks_apart() {
    let cases = [("straight", (40.0, 10.0)), ("quarter turn", (25.0, 40.0)), ("shallow", (40.0, 18.0)), ("backward", (4.0, 30.0)), ("steep", (12.0, 20.0)), ("beside", (20.0, 10.4))];
    for (name, end) in cases {
        let mut engine = pair_board_to(&format!("route-pair-{}", name.replace(' ', "-")), end);
        let p = engine.design().pcb().find_net_by_name("CLK_P").unwrap();
        let n = engine.design().pcb().find_net_by_name("CLK_N").unwrap();
        step(&mut engine, "route.start", json!({ "at": mm(10.0, 10.0), "diff_pair": true }));
        step(&mut engine, "route.move", json!({ "at": mm(end.0, end.1) }));
        let ended = step(&mut engine, "route.finish", json!({}));
        assert!(!ended.routing, "{name}");

        let (on_p, on_n) = (pair_segments(&engine, p), pair_segments(&engine, n));
        assert!(!on_p.is_empty() && !on_n.is_empty(), "{name}: P {} N {}", on_p.len(), on_n.len());
        for (a, b, _) in on_p.iter().chain(on_n.iter()) {
            let (dx, dy) = ((b.x - a.x).abs(), (b.y - a.y).abs());
            assert!(dx == 0 || dy == 0 || dx == dy, "{name}: a segment off the 45 degree grid: {a:?} {b:?}");
        }
        let length = |segments: &[(V2, V2, i32)]| segments.iter().map(|(a, b, _)| ((*b - *a).squared_euclidean_norm() as f64).sqrt()).sum::<f64>();
        assert!((length(&on_p) - length(&on_n)).abs() < 2_000_000.0, "{name}: skew {} nm", (length(&on_p) - length(&on_n)).abs());
        let closest = on_p
            .iter()
            .flat_map(|(pa, pb, width)| on_n.iter().map(move |(na, nb, other)| (Seg::new(*pa, *pb), Seg::new(*na, *nb), *width, *other)))
            .map(|(a, b, width, other)| (a.squared_distance_seg(&b) as f64).sqrt() - f64::from(width + other) / 2.0)
            .fold(f64::MAX, f64::min);
        assert!(closest >= 100_000.0, "{name}: the two tracks are {closest} nm apart, under the gap");
        let reaches = |segments: &[(V2, V2, i32)], at: V2| segments.iter().any(|(a, b, _)| *a == at || *b == at);
        assert!(reaches(&on_p, V2::new((end.0 * 1e6) as i32, (end.1 * 1e6) as i32)), "{name}: P misses its pad");
        assert!(reaches(&on_n, V2::new((end.0 * 1e6) as i32, ((end.1 + 0.8) * 1e6) as i32)), "{name}: N misses its pad");
    }
}

#[test]
pub(super) fn a_differential_pair_cannot_start_on_a_net_without_a_partner() {
    let mut engine = board("route-pair-alone", &format!("{} {}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 20.0), THT)));
    let refused = engine.route_step("route.start", &json!({ "at": mm(10.0, 10.0), "diff_pair": true }));
    assert!(refused.is_err());
}

#[test]
pub(super) fn router_settings_are_set_by_name_and_survive_an_edit() {
    let mut engine = board("route-settings", &format!("{} {}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 20.0), THT)));
    step(&mut engine, "route.set_settings", json!({ "mode": "shove", "shove_vias": false, "free_angle_mode": true }));
    let settings = engine.route.tool.as_mut().expect("the step made the tool").settings();
    assert_eq!(settings.mode(), crate::router::pns_routing_settings::PnsMode::Shove);
    assert!(!settings.shove_vias && settings.free_angle_mode && settings.remove_loops);

    engine.apply_batch(&[call("item.add", json!({ "document": "b.kicad_pcb", "text": footprint(3, (50.0, 50.0), SMD_BACK) }))]).unwrap();
    assert!(engine.route.tool.is_none(), "an edit drops the tool");
    step(&mut engine, "route.set_settings", json!({ "remove_loops": false }));
    let settings = engine.route.tool.as_mut().expect("the tool is back").settings();
    assert!(!settings.shove_vias && settings.free_angle_mode && !settings.remove_loops);
    let read = engine.route_settings().unwrap();
    assert_eq!((read["mode"].as_str(), read["shove_vias"].as_bool(), read["free_angle_mode"].as_bool(), read["remove_loops"].as_bool(), read["smart_pads"].as_bool()), (Some("shove"), Some(false), Some(true), Some(false), Some(true)));
}


#[test]
pub(super) fn the_width_key_steps_the_differential_pair_list_while_a_pair_is_routed_and_the_track_list_otherwise() {
    let pads = [
        footprint(1, (10.0, 10.0), &pair_pad(1, "CLK_P")),
        footprint(2, (10.0, 10.8), &pair_pad(2, "CLK_N")),
        footprint(3, (40.0, 10.0), &pair_pad(3, "CLK_P")),
        footprint(4, (40.0, 10.8), &pair_pad(4, "CLK_N")),
    ];
    let mut engine = board_with_project("route-pair-width-key", &pads.join(" "));
    engine.apply_batch(&[call("predefined_sizes.set", json!({ "diff_pair_dimensions": [{ "width": 150_000, "gap": 200_000, "via_gap": null }, { "width": 200_000, "gap": 250_000, "via_gap": null }] }))]).unwrap();
    step(&mut engine, "route.start", json!({ "at": mm(10.0, 10.0), "diff_pair": true }));
    let before = engine.route_sizes();
    assert!(before.diff_pair_dimensions.len() > 1, "the pair list has more than the net class entry");
    step(&mut engine, "route.set_sizes", json!({ "choice": "track_width_next" }));
    let after = engine.route_sizes();
    assert_eq!((after.diff_pair_index, after.use_custom_diff_pair), ((before.diff_pair_index + 1) % before.diff_pair_dimensions.len(), false));
    assert_eq!(after.track_width_index, before.track_width_index, "the track list stays");
    step(&mut engine, "route.set_sizes", json!({ "choice": "track_width_prev" }));
    assert_eq!(engine.route_sizes().diff_pair_index, before.diff_pair_index);
}

#[test]
pub(super) fn autoroute_selected_finishes_the_ratsnest_of_the_given_pads_in_one_undo_step() {
    let mut engine = board("route-auto", &format!("{} {}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 20.0), THT)));
    let pad = "dddddddd-0000-4000-8000-000000000201";
    let applied = engine.apply_batch(&[call("board.autoroute_selected", json!({ "items": [pad] }))]).unwrap();
    assert_eq!(applied.output[0]["routed"], 1, "{:?}", applied.output);
    assert!(applied.output[0]["failed"].as_array().unwrap().is_empty());
    let (segments, vias) = tracks(&engine);
    assert!(segments >= 1 && vias == 0, "{segments} segments, {vias} vias");
    engine.undo().unwrap();
    assert_eq!(tracks(&engine), (0, 0));

    let footprint_id = "dddddddd-0000-4000-8000-000000000001";
    let both = engine.apply_batch(&[call("board.autoroute_selected", json!({ "items": [footprint_id, "dddddddd-0000-4000-8000-000000000203"] }))]).unwrap();
    assert_eq!(both.output[0]["routed"], 1, "a connection routed from one end is not routed again from the other");

    assert!(engine.apply_batch(&[call("board.autoroute_selected", json!({ "items": ["dddddddd-0000-4000-8000-0000000000ff"] }))]).is_err());
}

#[test]
pub(super) fn route_selected_anchors_list_each_unrouted_end_on_the_selected_items_in_selection_order() {
    let engine = board("route-anchors", &format!("{} {}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 20.0), THT)));
    let query = |items: Value| engine.query("board.route_selected_anchors", &json!({ "items": items }));
    let pad = "dddddddd-0000-4000-8000-000000000201";
    let single = query(json!([pad])).unwrap();
    let anchors = single["anchors"].as_array().unwrap();
    assert_eq!(anchors.len(), 1, "{single}");
    assert_eq!((anchors[0]["item"].as_str(), anchors[0]["at"].clone()), (Some(pad), json!([10_000_000, 10_000_000])));
    assert_eq!(anchors[0]["other"], json!([30_000_000, 20_000_000]));
    let both = query(json!(["dddddddd-0000-4000-8000-000000000002", "dddddddd-0000-4000-8000-000000000001"])).unwrap();
    let ends: Vec<Value> = both["anchors"].as_array().unwrap().iter().map(|anchor| anchor["at"].clone()).collect();
    assert_eq!(ends, [json!([30_000_000, 20_000_000]), json!([10_000_000, 10_000_000])]);
    assert!(query(json!(["dddddddd-0000-4000-8000-0000000000ff"])).is_err());
    assert_eq!(tracks(&engine), (0, 0));
}

#[test]
pub(super) fn route_steps_are_well_formed() {
    let mut names = std::collections::BTreeSet::new();
    for def in ROUTE_STEPS {
        assert!(def.name.starts_with("route.") && def.description.ends_with('.'), "{}", def.name);
        assert!(find_command(def.name).is_none() && find_query(def.name).is_none(), "{} is also a command or query", def.name);
        assert!(names.insert(def.name), "{} twice", def.name);
    }
}

#[test]
pub(super) fn the_preview_holds_the_head_and_its_via_and_ends_with_the_route() {
    use crate::router::pns_kicad_iface::PreviewShape;

    let mut engine = board("route-preview", &format!("{} {}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 20.0), SMD_BACK)));
    assert!(engine.route_preview().is_none(), "no tool before the first step");
    step(&mut engine, "route.start", json!({ "at": mm(10.0, 10.0) }));
    step(&mut engine, "route.move", json!({ "at": mm(20.0, 10.0) }));
    let preview = engine.route_preview().expect("the tool exists");
    let head: Vec<_> = preview.items.iter().filter(|item| item.head).collect();
    assert!(!head.is_empty() && head.iter().all(|item| matches!(item.shape, PreviewShape::Chain { .. })), "{preview:?}");
    let PreviewShape::Chain { points, width } = &head[0].shape else { unreachable!() };
    assert_eq!(points.first().map(|p| (p.x, p.y)), Some((10_000_000, 10_000_000)));
    assert_eq!(points.last().map(|p| (p.x, p.y)), Some((20_000_000, 10_000_000)));
    assert!(*width > 0 && head[0].clearance > 0, "the head shows its width and its clearance");

    step(&mut engine, "route.place_via", json!({}));
    let preview = engine.route_preview().expect("the tool exists");
    assert!(preview.items.iter().any(|item| item.head && matches!(item.shape, PreviewShape::Via { .. })), "{preview:?}");

    step(&mut engine, "route.cancel", json!({}));
    assert!(engine.route_preview().is_none_or(|preview| preview.items.is_empty()));
}

#[test]
pub(super) fn an_attempt_finish_follows_the_ratsnest_to_the_other_pad_and_commits() {
    let mut engine = board("route-finish", &format!("{} {}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 20.0), THT)));
    step(&mut engine, "route.start", json!({ "at": mm(10.0, 10.0) }));
    step(&mut engine, "route.move", json!({ "at": mm(20.0, 10.0) }));
    step(&mut engine, "route.fix", json!({ "at": mm(20.0, 10.0) }));
    step(&mut engine, "route.move", json!({ "at": mm(22.0, 10.0) }));
    let finished = step(&mut engine, "route.attempt_finish", json!({}));
    assert!(!finished.routing, "{:?}", finished.note);
    assert!(finished.applied.is_some_and(|applied| !applied.diff.added.is_empty()));
    let reaches_end = engine.design().pcb().tracks.iter().any(|track| matches!(track, BoardTrack::Track(t) if t.end.x == 30_000_000 && t.end.y == 20_000_000 || t.start.x == 30_000_000 && t.start.y == 20_000_000));
    assert!(reaches_end, "the route ends on the centre of the far pad");
}

#[test]
pub(super) fn a_continue_from_the_other_end_commits_the_fixed_part_and_keeps_routing() {
    let mut engine = board("route-other-end", &format!("{} {}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 20.0), THT)));
    step(&mut engine, "route.start", json!({ "at": mm(10.0, 10.0) }));
    step(&mut engine, "route.move", json!({ "at": mm(20.0, 10.0) }));
    step(&mut engine, "route.fix", json!({ "at": mm(20.0, 10.0) }));
    step(&mut engine, "route.move", json!({ "at": mm(22.0, 10.0) }));
    let moved = step(&mut engine, "route.continue_from_end", json!({}));
    assert!(moved.routing, "{:?}", moved.note);
    assert!(tracks(&engine).0 > 0, "the fixed part is committed");
}

#[test]
pub(super) fn a_break_splits_a_segment_at_the_pointer_and_undoes_in_one_step() {
    let mut engine = board("route-break", &format!("{} {}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 20.0), THT)));
    step(&mut engine, "route.start", json!({ "at": mm(10.0, 10.0) }));
    step(&mut engine, "route.move", json!({ "at": mm(20.0, 10.0) }));
    step(&mut engine, "route.fix", json!({ "at": mm(20.0, 10.0) }));
    step(&mut engine, "route.move", json!({ "at": mm(30.0, 20.0) }));
    step(&mut engine, "route.fix", json!({ "at": mm(30.0, 20.0) }));
    let before = tracks(&engine).0;
    let horizontal = engine
        .design()
        .pcb()
        .tracks
        .iter()
        .find_map(|track| if let BoardTrack::Track(t) = track && t.start.y == t.end.y { Some(t.uuid) } else { None })
        .expect("the route has a horizontal segment");

    let broken = step(&mut engine, "route.break_track", json!({ "at": mm(15.0, 10.0), "item": horizontal.to_string() }));
    assert!(broken.applied.is_some(), "{:?}", broken.note);
    assert_eq!(tracks(&engine).0, before + 1);
    let joint = engine.design().pcb().tracks.iter().any(|track| matches!(track, BoardTrack::Track(t) if t.end.x == 15_000_000 && t.end.y == 10_000_000));
    assert!(joint, "a segment ends at the break point");

    engine.undo().unwrap();
    assert_eq!(tracks(&engine).0, before);
}

#[test]
pub(super) fn custom_sizes_are_checked_and_stay_after_the_route_ends() {
    let mut engine = board("route-custom-sizes", &footprint(1, (10.0, 10.0), SMD_FRONT));
    let kept = step(&mut engine, "route.set_sizes", json!({ "choice": "custom", "width": 400_000, "via_diameter": 900_000, "via_drill": 500_000 }));
    assert_eq!(kept.note.as_deref(), Some("Track 0.4 mm, via 0.9 / 0.5 mm"));
    let sizes = engine.route_sizes();
    assert!(sizes.use_custom_track_via);
    assert_eq!((sizes.custom_track_width, sizes.custom_via_size.diameter, sizes.custom_via_size.drill), (400_000, 900_000, 500_000));

    let refused = engine.route_step("route.set_sizes", &json!({ "choice": "custom", "via_drill": 900_000 }));
    assert!(matches!(refused, Err(CommandError::Argument { ref name, .. }) if name == "via_drill"));
    let too_small = engine.route_step("route.set_sizes", &json!({ "choice": "custom", "width": 5_000 }));
    assert!(matches!(too_small, Err(CommandError::Argument { ref name, .. }) if name == "width"));
    assert_eq!(engine.route_sizes().custom_via_size.drill, 500_000);
    assert_eq!(engine.chosen_via_size(), Some((900_000, 500_000)));
    assert_eq!(engine.via_size(), (900_000, 500_000));
    step(&mut engine, "route.set_sizes", json!({ "choice": "net_class" }));
    assert_eq!(engine.chosen_via_size(), None);
}

#[test]
pub(super) fn the_layer_pair_is_checked_and_read_back() {
    let mut engine = board("route-layer-pair", &footprint(1, (10.0, 10.0), SMD_FRONT));
    let same = step(&mut engine, "route.set_layer_pair", json!({ "top": "B.Cu", "bottom": "B.Cu" }));
    assert_eq!(same.note.as_deref(), Some("Warning: top and bottom layers are same."));
    let pair = engine.route_layer_pairs().current_layer_pair();
    assert_eq!((pair.layer_a, pair.layer_b), (B_CU, B_CU));

    let refused = engine.route_step("route.set_layer_pair", &json!({ "top": "In1.Cu", "bottom": "B.Cu" }));
    assert!(matches!(refused, Err(CommandError::Argument { ref name, .. }) if name == "top"));
    assert_eq!(engine.route_layer_pairs().current_layer_pair().layer_a, B_CU);

    let cycled = step(&mut engine, "route.cycle_layer_pair", json!({}));
    assert_eq!(cycled.note, None, "a board without presets has nothing to cycle to");
}

#[test]
pub(super) fn a_step_reports_the_corner_mode_of_the_router() {
    let mut engine = board("route-corner-report", &format!("{} {}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 20.0), THT)));
    let started = step(&mut engine, "route.start", json!({ "at": mm(10.0, 10.0) }));
    assert_eq!(started.corner_mode, "mitered_45");
    let changed = step(&mut engine, "route.corner_mode", json!({ "mode": "rounded_90" }));
    assert_eq!(changed.corner_mode, "rounded_90");
    let next = step(&mut engine, "route.corner_mode", json!({ "mode": "next" }));
    assert_ne!(next.corner_mode, "rounded_90");
}

pub(super) fn routed_two_pads(name: &str) -> (Engine, String) {
    let mut engine = board(name, &format!("{} {}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 20.0), THT)));
    step(&mut engine, "route.start", json!({ "at": mm(10.0, 10.0) }));
    step(&mut engine, "route.move", json!({ "at": mm(30.0, 20.0) }));
    step(&mut engine, "route.fix", json!({ "at": mm(30.0, 20.0) }));
    let track = engine.design().pcb().tracks.iter().find_map(|track| if let BoardTrack::Track(t) = track { Some(t.uuid.to_string()) } else { None }).expect("the route has a track");
    (engine, track)
}

const FIRST_FOOTPRINT: &str = "dddddddd-0000-4000-8000-000000000001";

#[test]
fn drag_selection_cases() {
    let cases: [(&str, fn()); 2] = [("a_selection_that_starts_with_a_footprint_takes_footprints_only_and_the_free_angle_does_not_refuse_it", || {
                let (mut engine, track) = routed_two_pads("route-drag-select-footprint");
                let refused = engine.route_step("route.drag", &json!({ "at": mm(10.0, 10.0), "items": [FIRST_FOOTPRINT, track] }));
                assert!(refused.unwrap_err().to_string().contains("only with other footprints"));
                let free = step(&mut engine, "route.drag", json!({ "at": mm(10.0, 10.0), "items": [FIRST_FOOTPRINT], "free_angle": true }));
                assert!(free.routing);
                step(&mut engine, "route.cancel", json!({}));
                        }),
        ("a_selection_that_starts_with_a_track_skips_the_footprints_after_it", || {
                let (mut engine, track) = routed_two_pads("route-drag-select-track");
                let started = step(&mut engine, "route.drag", json!({ "at": mm(20.0, 15.0), "items": [track, FIRST_FOOTPRINT] }));
                assert!(started.routing);
                step(&mut engine, "route.cancel", json!({}));
                let refused = engine.route_step("route.drag", &json!({ "at": mm(10.0, 10.0), "items": ["dddddddd-0000-4000-8000-000000000201"] }));
                assert!(refused.unwrap_err().to_string().contains("Only tracks, vias and footprints"));
                        }),
    ];
    for (label, case) in cases {
        if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(case)) {
            panic!("case {label}: {}", payload.downcast_ref::<String>().map_or_else(|| payload.downcast_ref::<&str>().map_or("panic".to_owned(), |m| (*m).to_owned()), Clone::clone));
        }
    }
}



#[test]
pub(super) fn a_single_footprint_drag_starts_at_the_cursor_or_at_the_anchor_when_the_cursor_warps() {
    let dragged_to = |warp: bool| {
        let (mut engine, _) = routed_two_pads("route-drag-warp");
        step(&mut engine, "route.drag", json!({ "at": mm(12.0, 12.0), "items": [FIRST_FOOTPRINT], "warp_cursor": warp }));
        step(&mut engine, "route.move", json!({ "at": mm(10.0, 14.0) }));
        step(&mut engine, "route.drag_fix", json!({ "at": mm(10.0, 14.0) }));
        let pos = engine.design().pcb().footprints.iter().find(|f| f.uuid.to_string() == FIRST_FOOTPRINT).unwrap().pos;
        (pos.x, pos.y)
    };
    assert_eq!(dragged_to(true), (10_000_000, 14_000_000));
    assert_eq!(dragged_to(false), (8_000_000, 12_000_000));
}

#[test]
pub(super) fn a_dragged_footprint_reports_the_footprints_whose_courtyards_it_overlaps() {
    let courtyard = |index: u32, at: (f64, f64)| {
        footprint(index, at, &format!("(pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net \"N1\") (uuid \"dddddddd-0000-4000-8000-00000000050{index}\")) (fp_rect (start -3 -3) (end 3 3) (stroke (width 0.05) (type solid)) (fill none) (layer \"F.CrtYd\") (uuid \"dddddddd-0000-4000-8000-00000000040{index}\"))"))
    };
    let mut engine = board("route-drag-courtyard", &format!("{} {}", courtyard(1, (10.0, 10.0)), courtyard(2, (30.0, 10.0))));
    step(&mut engine, "route.drag", json!({ "at": mm(10.0, 10.0), "items": [FIRST_FOOTPRINT] }));
    step(&mut engine, "route.move", json!({ "at": mm(15.0, 10.0) }));
    assert!(engine.route_courtyard_conflicts().unwrap().is_empty());
    step(&mut engine, "route.move", json!({ "at": mm(26.0, 10.0) }));
    let conflicts: Vec<String> = engine.route_courtyard_conflicts().unwrap().iter().map(|id| id.to_string()).collect();
    assert!(conflicts.contains(&FIRST_FOOTPRINT.to_string()) && conflicts.contains(&"dddddddd-0000-4000-8000-000000000002".to_string()), "{conflicts:?}");
    step(&mut engine, "route.cancel", json!({}));
    assert!(engine.route_courtyard_conflicts().unwrap().is_empty());
}

#[test]
pub(super) fn a_dragged_footprint_shows_the_ratsnest_between_its_pad_and_the_rest_of_its_net() {
    let pad = |index: u32, at: (f64, f64)| {
        footprint(index, at, &format!("(pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net \"N1\") (uuid \"dddddddd-0000-4000-8000-00000000050{index}\"))"))
    };
    let mut engine = board("route-drag-ratsnest", &format!("{} {}", pad(1, (10.0, 10.0)), pad(2, (30.0, 10.0))));
    assert!(engine.route_dynamic_ratsnest().is_empty());
    step(&mut engine, "route.drag", json!({ "at": mm(10.0, 10.0), "items": [FIRST_FOOTPRINT] }));
    step(&mut engine, "route.move", json!({ "at": mm(15.0, 20.0) }));
    let lines = engine.route_dynamic_ratsnest();
    assert_eq!(lines.len(), 1, "{lines:?}");
    let ends = [lines[0].a, lines[0].b];
    assert!(ends.contains(&V2::new(30_000_000, 10_000_000)) && ends.contains(&V2::new(15_000_000, 20_000_000)), "{ends:?}");
    step(&mut engine, "route.cancel", json!({}));
    assert!(engine.route_dynamic_ratsnest().is_empty());
    let connectivity = engine.design().connectivity().unwrap();
    assert!(connectivity.local_ratsnest().is_empty());
    let pad = ItemRef::Pad { footprint: 0, pad: 0 };
    assert_eq!(connectivity.ratsnest_for_pad(engine.design().pcb(), pad).len(), 1, "the pad is back in the static ratsnest");
}

#[test]
pub(super) fn the_layer_pair_cycle_goes_through_the_enabled_presets_of_the_project_and_skips_a_disabled_one() {
    let mut engine = super::pcb_tests::board_with_project("route-layer-pair-presets", &footprint(1, (10.0, 10.0), SMD_FRONT));
    engine.project.as_mut().unwrap().file.set(
        "board.layer_pairs",
        json!([
            { "topLayer": 0, "bottomLayer": 2, "enabled": true, "name": "Outer" },
            { "topLayer": 2, "bottomLayer": 2, "enabled": true, "name": "Bottom only" },
            { "topLayer": 0, "bottomLayer": 0, "enabled": false, "name": "Hidden" }
        ]),
    );
    let pair = |engine: &Engine| {
        let pair = engine.route_layer_pairs().current_layer_pair();
        (pair.layer_a.0, pair.layer_b.0)
    };
    let first = step(&mut engine, "route.cycle_layer_pair", json!({}));
    assert_eq!((first.note.as_deref(), pair(&engine)), (Some("Bottom only"), (2, 2)), "the cycle leaves the preset that is current for the next enabled one");
    let second = step(&mut engine, "route.cycle_layer_pair", json!({}));
    assert_eq!((second.note.as_deref(), pair(&engine)), (Some("Outer"), (0, 2)), "and wraps round; a disabled preset is skipped");
    step(&mut engine, "route.set_layer_pair", json!({ "top": "B.Cu", "bottom": "F.Cu" }));
    assert_eq!(pair(&engine), (2, 0), "a pair is set as given, also when a preset has its layers the other way round");
}

#[test]
pub(super) fn the_layer_pair_presets_are_replaced_by_a_step_and_saved_to_the_project_file() {
    use crate::project::layer_pairs::layer_pair_infos;
    use crate::project::project_file::ProjectFile;

    let mut engine = super::pcb_tests::board_with_project("route-layer-pair-save", &footprint(1, (10.0, 10.0), SMD_FRONT));
    assert!(!engine.project_modified());
    let presets = json!([
        { "top": "F.Cu", "bottom": "B.Cu", "enabled": true, "name": "Outer" },
        { "top": "B.Cu", "bottom": "F.Cu", "enabled": true },
        { "top": "F.Cu", "bottom": "F.Cu", "enabled": false, "name": "Same" }
    ]);
    step(&mut engine, "route.set_layer_pairs", json!({ "pairs": presets }));
    let kept = engine.route_layer_pairs();
    assert_eq!(kept.layer_pairs().len(), 2, "the pair of the same layers in the other order is a duplicate");
    assert!(engine.project_modified());
    assert!(engine.route_step("route.set_layer_pairs", &json!({ "pairs": [{ "top": "In1.Cu", "bottom": "B.Cu" }] })).is_err(), "a layer that the board does not have is refused");
    assert!(engine.route_step("route.set_layer_pairs", &json!({ "pairs": 3 })).is_err());
    std::fs::create_dir_all(engine.project.as_ref().unwrap().path.parent().unwrap()).unwrap();
    engine.accept_disk_changes();
    let written = engine.save_project().unwrap().expect("the changed project is saved");
    let reread = ProjectFile::parse(&std::fs::read_to_string(written).unwrap()).unwrap();
    let infos = layer_pair_infos(&reread);
    assert_eq!(infos.len(), 2);
    assert_eq!((infos[0].enabled, infos[0].name.as_deref()), (true, Some("Outer")));
    assert_eq!((infos[1].enabled, infos[1].name.clone()), (false, Some("Same".to_string())));
}


#[test]
pub(super) fn a_differential_pair_to_the_exact_diagonal_of_the_start_pad_gets_no_head_and_a_target_beside_it_does() {
    for (end, routed) in [((30.0, 30.0), false), ((30.0, 29.0), true), ((30.0, 31.0), true), ((30.5, 30.0), true)] {
        let mut engine = pair_board_to("route-pair-diagonal", end);
        let p = engine.design().pcb().find_net_by_name("CLK_P").unwrap();
        step(&mut engine, "route.start", json!({ "at": mm(10.0, 10.0), "diff_pair": true }));
        step(&mut engine, "route.move", json!({ "at": mm(end.0, end.1) }));
        step(&mut engine, "route.finish", json!({}));
        assert_eq!(!pair_segments(&engine, p).is_empty(), routed, "{end:?}");
    }
}

#[test]
pub(super) fn the_via_type_of_the_place_via_step_is_the_type_of_the_via_that_the_route_leaves() {
    for via_type in ["through", "blind", "micro"] {
        let mut engine = board("route-via-type", &format!("{} {}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 20.0), SMD_BACK)));
        step(&mut engine, "route.start", json!({ "at": mm(10.0, 10.0) }));
        step(&mut engine, "route.move", json!({ "at": mm(20.0, 10.0) }));
        step(&mut engine, "route.place_via", json!({ "type": via_type }));
        step(&mut engine, "route.fix", json!({ "at": mm(20.0, 10.0) }));
        step(&mut engine, "route.move", json!({ "at": mm(30.0, 20.0) }));
        step(&mut engine, "route.fix", json!({ "at": mm(30.0, 20.0) }));
        let types: Vec<String> = engine.design().pcb().tracks.iter().filter_map(|track| if let BoardTrack::Via(via) = track { Some(format!("{:?}", via.via_type)) } else { None }).collect();
        let expected = match via_type {
            "through" => "Through",
            "blind" => "Blind",
            _ => "Micro",
        };
        assert_eq!(types, [expected], "{via_type}");
    }
}

pub(super) fn segments(engine: &Engine) -> Vec<(V2, V2, i32)> {
    let mut found: Vec<(V2, V2, i32)> = engine.design().pcb().tracks.iter().filter_map(|track| match track {
        BoardTrack::Track(t) => Some((t.start, t.end, t.width)),
        BoardTrack::Via(_) => None,
    }).collect();
    found.sort_by_key(|&(a, b, w)| (a.x, a.y, b.x, b.y, w));
    found
}

pub(super) fn lent_move(engine: &mut Engine, at: Value, delay: std::time::Duration) -> std::thread::JoinHandle<()> {
    let mut loan = engine.lend_route_tool().expect("a tool that routes is lent");
    assert!(engine.lend_route_tool().is_none(), "one loan at a time");
    std::thread::spawn(move || {
        std::thread::sleep(delay);
        loan.run("route.move", &json!({ "at": at }));
        loan.give_back();
    })
}

#[test]
pub(super) fn a_move_on_a_lent_tool_answers_as_the_step_does_and_a_later_step_or_edit_waits_for_it() {
    let layout = format!("{} {}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 20.0), THT));
    let (mut direct, mut lent) = (board("route-lend-a", &layout), board("route-lend-b", &layout));
    for engine in [&mut direct, &mut lent] {
        step(engine, "route.start", json!({ "at": mm(10.0, 10.0) }));
    }
    for at in [mm(20.0, 10.0), mm(25.0, 15.0)] {
        let want = step(&mut direct, "route.move", json!({ "at": at.clone() }));
        lent_move(&mut lent, at, std::time::Duration::ZERO).join().unwrap();
        let got = lent.take_route_back().expect("the loan came back").unwrap();
        assert_eq!(got, want);
        assert_eq!(lent.route_preview(), direct.route_preview());
        assert!(lent.take_route_back().is_none(), "a loan comes back once");
    }

    let mover = lent_move(&mut lent, mm(20.0, 10.0), std::time::Duration::from_millis(50));
    assert!(lent.take_route_back().is_none(), "the move still runs");
    step(&mut direct, "route.move", json!({ "at": mm(20.0, 10.0) }));
    let want = step(&mut direct, "route.fix", json!({ "at": mm(20.0, 10.0) }));
    let got = step(&mut lent, "route.fix", json!({ "at": mm(20.0, 10.0) }));
    mover.join().unwrap();
    assert_eq!(got, want, "the fix ran after the lent move");
    assert!(lent.take_route_back().is_none(), "the fix took the tool back");

    let mover = lent_move(&mut lent, mm(25.0, 15.0), std::time::Duration::from_millis(50));
    step(&mut direct, "route.move", json!({ "at": mm(25.0, 15.0) }));
    let id = "dddddddd-0000-4000-8000-000000000002";
    let edit = [call("item.move", json!({ "ids": [id], "dx": 1_000_000, "dy": 0 }))];
    direct.apply_batch(&edit).unwrap();
    lent.apply_batch(&edit).unwrap();
    mover.join().unwrap();
    assert!(!segments(&lent).is_empty(), "the edit committed the fixed part first");
    assert_eq!(segments(&lent), segments(&direct));
    assert!(lent.take_route_back().is_none());
}

type Session = (Vec<Value>, Option<crate::router::pns_kicad_iface::Preview>, Vec<(V2, V2, i32)>);

pub(super) fn without_new_ids(mut value: Value) -> Value {
    match &mut value {
        Value::Object(fields) => {
            fields.remove("id");
            fields.values_mut().for_each(|field| *field = without_new_ids(field.take()));
        }
        Value::Array(items) => items.iter_mut().for_each(|item| *item = without_new_ids(item.take())),
        _ => {}
    }
    value
}

pub(super) fn session(engine: &mut Engine, end: f64, start: impl FnOnce(&mut Engine, Value) -> RouteStep) -> Session {
    let mut answers = vec![start(engine, json!({ "at": mm(10.0, 10.0) }))];
    answers.push(step(engine, "route.move", json!({ "at": mm(end, 20.0) })));
    let preview = engine.route_preview();
    answers.push(step(engine, "route.fix", json!({ "at": mm(end, 20.0) })));
    let answers = answers.iter().map(|answer| without_new_ids(serde_json::to_value(answer).unwrap())).collect();
    (answers, preview, segments(engine))
}

pub(super) fn started(engine: &mut Engine, args: Value) -> RouteStep {
    step(engine, "route.start", args)
}

pub(super) fn started_on_a_loan(engine: &mut Engine, args: Value) -> RouteStep {
    let mut loan = engine.lend_route_start().expect("an engine without a tool lends a start");
    assert!(engine.lend_route_start().is_none() && engine.lend_route_tool().is_none(), "one loan at a time");
    std::thread::spawn(move || {
        loan.run("route.start", &args);
        loan.give_back();
    })
    .join()
    .unwrap();
    engine.wait_route_back().expect("the start came back").unwrap()
}

#[test]
pub(super) fn a_start_on_a_warmed_or_lent_tool_answers_as_the_step_does_and_an_edit_retires_the_warmed_tool() {
    let layout = format!("{} {}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 20.0), THT));
    let want = session(&mut board("route-warm-a", &layout), 30.0, started);
    assert!(!want.2.is_empty(), "the fix reaches the end pad and commits");

    let mut warmed = board("route-warm-b", &layout);
    warmed.warm_route_tool();
    assert_eq!(session(&mut warmed, 30.0, started), want);

    assert_eq!(session(&mut board("route-warm-c", &layout), 30.0, started_on_a_loan), want);

    let mut warmed_and_lent = board("route-warm-d", &layout);
    warmed_and_lent.warm_route_tool();
    assert_eq!(session(&mut warmed_and_lent, 30.0, started_on_a_loan), want);

    let edit = [call("item.move", json!({ "ids": ["dddddddd-0000-4000-8000-000000000002"], "dx": 1_000_000, "dy": 0 }))];
    let mut cold = board("route-warm-e", &layout);
    cold.apply_batch(&edit).unwrap();
    let moved = session(&mut cold, 31.0, started);
    assert!(!moved.2.is_empty() && moved != want, "the route ends on the moved pad");
    let mut stale = board("route-warm-f", &layout);
    stale.warm_route_tool();
    stale.apply_batch(&edit).unwrap();
    assert_eq!(session(&mut stale, 31.0, started_on_a_loan), moved);
}

#[test]
pub(super) fn a_route_commit_adopts_child_ids_prepared_at_its_revision_and_keeps_the_index_current() {
    let layout = format!("{} {}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 20.0), THT));
    let mut prepared = board("route-children-a", &layout);
    prepared.design.pcb_mut();
    let at = prepared.revision;
    prepared.board_children.prepare(at, || super::design::board_child_counts(prepared.design.pcb()));
    assert!(!prepared.design.knows_board_children());
    let routed = session(&mut prepared, 30.0, started);
    assert!(prepared.board_children.take(at).is_none(), "the commit took the prepared map");
    assert!(!routed.2.is_empty());
    assert!(prepared.design.knows_board_children() && prepared.design.uuid_index_is_current());

    let mut stale = board("route-children-b", &layout);
    stale.design.pcb_mut();
    stale.board_children.prepare(stale.revision, || super::design::board_child_counts(stale.design.pcb()));
    let edit = [call("item.move", json!({ "ids": ["dddddddd-0000-4000-8000-000000000002"], "dx": 1_000_000, "dy": 0 }))];
    stale.apply_batch(&edit).unwrap();
    session(&mut stale, 31.0, started);
    assert!(stale.board_children.take(stale.revision).is_none());
    assert!(stale.design.uuid_index_is_current());
}

#[test]
pub(super) fn a_loan_job_stops_at_its_first_error_and_a_plugin_draft_lends_no_tool() {
    let layout = format!("{} {}", footprint(1, (10.0, 10.0), SMD_FRONT), footprint(2, (30.0, 20.0), THT));
    let mut engine = board("route-loan-error", &layout);
    assert!(started_on_a_loan(&mut engine, json!({ "at": mm(10.0, 10.0) })).routing);
    let before = segments(&engine);
    let mut loan = engine.lend_route_tool().expect("a routing tool lends");
    std::thread::spawn(move || {
        loan.run("route.move", &json!({}));
        loan.run("route.fix", &json!({ "at": mm(30.0, 20.0) }));
        loan.give_back();
    })
    .join()
    .unwrap();
    assert!(engine.wait_route_back().expect("the job came back").is_err(), "the move's error comes back");
    assert_eq!(segments(&engine), before, "the fix after the failed move did not run");

    let mut idle = board("route-loan-draft", &layout);
    let draft = idle.begin_draft().unwrap();
    assert!(idle.lend_route_start().is_none() && idle.lend_route_tool().is_none(), "a plugin draft lends no tool");
    assert!(idle.route_step("route.start", &json!({ "at": mm(10.0, 10.0) })).is_err(), "the direct step refuses too");
    idle.abort_draft(draft);
    assert!(idle.lend_route_start().is_some(), "after the draft the tool lends again");
}

#[path = "route_drag_tests.rs"]
mod drag;
