use super::*;
use crate::core::pcb_tests::{board, call};
use crate::core::route_tests::{footprint, pair_pad};
use crate::pcb::layer::F_CU;
use crate::pcb::track::Track;

const ORDER: Strategy = STRATEGIES[0];
const PLANES: Strategy = STRATEGIES[1];
const SHOVE: Strategy = STRATEGIES[2];
const BOTH: Strategy = STRATEGIES[3];

fn lanes(name: &str, extra: &str) -> Engine {
    let pads: Vec<String> = [("NA", 10.0), ("NB", 20.0), ("NC", 30.0)]
        .iter()
        .enumerate()
        .flat_map(|(row, &(net, y))| [(10.0, 1), (40.0, 2)].map(|(x, end)| footprint(row as u32 * 2 + end, (x, y), &pair_pad(row as u32 * 2 + end, net))))
        .collect();
    board(name, &format!("{} {extra}", pads.join(" ")))
}

fn track(engine: &Engine, net: &str, from: (i32, i32), to: (i32, i32)) -> BoardTrack {
    let net = engine.design().pcb().find_net_by_name(net).unwrap();
    let point = |(x, y): (i32, i32)| V2::new(x * 1_000_000, y * 1_000_000);
    BoardTrack::Track(Track { start: point(from), mid: None, end: point(to), width: 200_000, layer: F_CU, has_solder_mask: false, local_solder_mask_margin: None, net, locked: false, uuid: Kiid::random() })
}

fn add(item: &BoardTrack) -> BoardChange {
    BoardChange::Add { item: item.clone(), group: None }
}

fn judged(engine: &Engine, first: &[BoardChange], second: &[BoardChange]) -> Result<usize, String> {
    let base = engine.design().pcb();
    let file = engine.design().file(DocId::Board);
    let plan = Plan::read(base, file, &Args::parse(AUTOROUTE.args, &json!({})).unwrap()).unwrap();
    safer(&plan, base, &RouterInputs::of(engine.design(), engine.project.as_ref(), None, None), first, second, &Job::default())
}

#[test]
fn a_retry_cannot_replace_the_first_route_if_its_pour_cannot_be_verified() {
    let engine = lanes("retry-invalid-fill", "");
    let base = engine.design().pcb();
    let plan = Plan::read(base, engine.design().file(DocId::Board), &Args::parse(AUTOROUTE.args, &json!({})).unwrap()).unwrap();
    let inputs = RouterInputs::of(engine.design(), engine.project.as_ref(), None, None);
    let mut trial = base.clone();
    trial.tracks.push(track(&engine, "NA", (10, 10), (40, 10)));
    assert_eq!(judge(&plan, base, &inputs, base.clone(), trial.clone(), &Job::default()), Ok(1));
    let mut bad = crate::pcb::zone::Zone::new();
    bad.layers.set(F_CU);
    trial.zones.push(bad.into());
    assert_eq!(judge(&plan, base, &inputs, base.clone(), trial, &Job::default()), Err(Refusal::Check("invalid zone outline".into())));
}

fn failed_first(engine: &Engine, args: &Args, changes: Vec<BoardChange>, net: &str) -> (Plan, Routed) {
    let base = engine.design().pcb();
    let plan = Plan::read(base, engine.design().file(DocId::Board), args).unwrap();
    let net = base.find_net_by_name(net).unwrap();
    let retriable = plan.connections.iter().filter(|connection| connection.net == net).map(|connection| Want::of(base, connection)).collect();
    let open = Open { retriable, ..Open::default() };
    (plan, Routed { open, repair: None, changes, entries: Vec::new(), shoved: false, output: json!({}) })
}

#[test]
fn a_second_attempt_is_taken_only_when_it_gains_and_loses_and_breaks_nothing() {
    let engine = lanes("route-safer", "");
    let na = track(&engine, "NA", (10, 10), (40, 10));
    let nb = track(&engine, "NB", (10, 20), (40, 20));
    let nc = track(&engine, "NC", (10, 30), (40, 30));
    let first = [add(&na)];
    assert_eq!(judged(&engine, &first, &[add(&nb)]), Ok(1));
    assert_eq!(judged(&engine, &first, &[add(&nb), add(&nc)]), Ok(2));
    let more_but_loses_na = [BoardChange::Remove(na.uuid()), add(&nb), add(&nc)];
    assert_eq!(judged(&engine, &first, &more_but_loses_na), Err("the second attempt loses a connection the first one made".to_string()));
    let gains_nothing = [add(&track(&engine, "NA", (10, 10), (40, 10)))];
    assert_eq!(judged(&engine, &first, &gains_nothing), Err("the second attempt connects no more of the requested connections".to_string()));
    let shorts_nb_to_nc = [add(&nb), add(&track(&engine, "NB", (10, 20), (10, 30)))];
    let refused = judged(&engine, &first, &shorts_nb_to_nc).unwrap_err();
    assert!(refused.contains("would add a design rule violation"), "{refused}");
}

#[test]
fn a_second_attempt_may_not_touch_locked_or_unopened_copper() {
    for (name, locked) in [("route-safer-locked", "(locked yes)"), ("route-safer-unopened", "")] {
        let rail = format!("(segment (start 10 30) (end 40 30) (width 0.2) {locked} (layer \"F.Cu\") (net \"NC\") (uuid \"dddddddd-0000-4000-8000-000000000601\"))");
        let engine = lanes(name, &rail);
        let rail = engine.design().pcb().tracks[0].uuid();
        let nb = track(&engine, "NB", (10, 20), (40, 20));
        assert_eq!(judged(&engine, &[], &[BoardChange::Remove(rail), add(&nb)]), Err("the second attempt changes protected copper".to_string()), "{name}");
    }
}

#[test]
fn a_shove_retry_opens_the_copper_this_run_laid_and_nothing_the_caller_did_not_open() {
    let rail = "(segment (start 10 30) (end 40 30) (width 0.2) (layer \"F.Cu\") (net \"NC\") (uuid \"dddddddd-0000-4000-8000-000000000601\"))";
    let engine = lanes("route-rung-shove", rail);
    let base = engine.design().pcb();
    let laid = track(&engine, "NB", (10, 20), (40, 20));
    let opened = |args: Value, strategy: Strategy| -> Option<(bool, bool, usize)> {
        let args = parse(&args).unwrap();
        let (plan, first) = failed_first(&engine, &args, vec![add(&laid)], "NA");
        let built = rung(&plan, base, &first, &args, strategy)?;
        let movable = |id: Kiid| built.plan.movable(&built.world, built.world.tracks.iter().find(|item| item.uuid() == id).unwrap());
        Some((movable(laid.uuid()), movable(base.tracks[0].uuid()), built.wants.len()))
    };
    assert_eq!(opened(json!({}), ORDER), Some((false, false, 1)));
    assert_eq!(opened(json!({}), SHOVE), Some((true, false, 1)));
    assert_eq!(opened(json!({"keep_nets":["NB"]}), SHOVE), Some((false, false, 1)));
    assert_eq!(opened(json!({"unlock_nets":["NC"]}), SHOVE), Some((true, true, 1)));
    assert_eq!(opened(json!({"shove":false}), SHOVE), None);
    assert_eq!(opened(json!({"shove":false}), BOTH), None);
}

#[test]
fn a_plane_retry_keeps_the_callers_plane_settings_and_plane_split_bans() {
    let ground = "eeeeeeee-0000-4000-8000-0000000000e1";
    let plane = format!("(gr_rect (start 0 0) (end 50 40) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\") (uuid \"eeeeeeee-0000-4000-8000-0000000000e2\")) (zone (net \"GND\") (layers \"B.Cu\") (uuid \"{ground}\") (hatch edge 0.5) (connect_pads (clearance 0.5)) (min_thickness 0.25) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy 1 1) (xy 49 1) (xy 49 39) (xy 1 39))))");
    let mut engine = lanes("route-rung-planes", &plane);
    engine.apply_batch(&[call("zone.fill_selected", json!({ "zones": [ground] }))]).unwrap();
    let crossing = |args: Value| {
        let input = engine.autoroute_input(&args).unwrap();
        let (base, plan) = input.prepare(&Job::default()).unwrap();
        assert!(!plan.planes().is_empty(), "the board has a reference plane");
        let retriable = plan.connections.iter().map(|connection| Want::of(&base, connection)).collect();
        let first = Routed { open: Open { retriable, ..Open::default() }, repair: None, changes: Vec::new(), entries: Vec::new(), shoved: false, output: json!({}) };
        rung(&plan, &base, &first, &input.args, PLANES).map(|rung| {
            assert!(!rung.plan.plane_cost);
            assert_eq!(rung.plan.connections.len(), rung.plan.layers_for.len());
            rung.plan.connections.iter().map(|connection| base.net_name(connection.net).to_string()).collect::<BTreeSet<_>>()
        })
    };
    let nets = |names: &[&str]| Some(names.iter().map(|name| name.to_string()).collect::<BTreeSet<_>>());
    assert_eq!(crossing(json!({})), nets(&["NA", "NB", "NC"]));
    assert_eq!(crossing(json!({"intent_overrides":[{"net":"NB","role":"clock"}]})), nets(&["NA", "NC"]));
    assert_eq!(crossing(json!({"plane_cost":true})), None);
}

#[test]
fn a_track_under_a_clock_line_costs_more_unless_it_belongs_to_the_pour() {
    let ground = "eeeeeeee-0000-4000-8000-0000000000e1";
    let extra = format!(
        "(segment (start 10 10) (end 40 10) (width 0.2) (layer \"F.Cu\") (net \"NA\") (uuid \"dddddddd-0000-4000-8000-000000000601\")) \
         (gr_rect (start 0 0) (end 50 40) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\") (uuid \"eeeeeeee-0000-4000-8000-0000000000e2\")) \
         (zone (net \"GND\") (layers \"B.Cu\") (uuid \"{ground}\") (hatch edge 0.5) (connect_pads (clearance 0.5)) (min_thickness 0.25) \
         (fill (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy 1 1) (xy 49 1) (xy 49 39) (xy 1 39))))"
    );
    let mut engine = lanes("route-under-clock", &extra);
    engine.apply_batch(&[call("zone.fill_selected", json!({ "zones": [ground] }))]).unwrap();
    let step = |role: &str, net: &str, y: i32| {
        let input = engine.autoroute_input(&json!({"intent_overrides":[{"net":"NA","role":role}]})).unwrap();
        let (base, plan) = input.prepare(&Job::default()).unwrap();
        let net = base.find_net_by_name(net).unwrap();
        plan.map.penalty(&plan, net, false, None).unwrap().step(crate::pcb::layer::B_CU, V2::new(25_000_000, y), V2::new(25_300_000, y))
    };
    let dear = Some(if crate::backplane::compatible() { crate::core::pcb_route_auto::planes::CUTS_A_RETURN_PATH * 5 } else { 0 });
    assert_eq!(step("clock", "NB", 10_000_000), dear, "along the clock line");
    assert_eq!(step("clock", "GND", 10_000_000), Some(0), "the pour's own net cuts nothing");
    assert_eq!(step("clock", "NB", 12_000_000), Some(0), "2 mm beside it");
    assert_eq!(step("signal", "NB", 10_000_000), Some(0), "under a slow line");
}

#[test]
fn a_clock_line_pays_for_every_bit_of_missing_copper_beside_a_small_pour() {
    let ground = "eeeeeeee-0000-4000-8000-0000000000e1";
    let extra = format!(
        "(gr_rect (start 0 0) (end 50 40) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\") (uuid \"eeeeeeee-0000-4000-8000-0000000000e2\")) \
         (zone (net \"GND\") (layers \"B.Cu\") (uuid \"{ground}\") (hatch edge 0.5) (connect_pads (clearance 0.5)) (min_thickness 0.25) \
         (fill (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy 1 1) (xy 20.5 1) (xy 20.5 39) (xy 1 39))))"
    );
    let mut engine = lanes("route-clock-gap", &extra);
    engine.apply_batch(&[call("zone.fill_selected", json!({ "zones": [ground] }))]).unwrap();
    let step = |role: &str, x: i32| {
        let input = engine.autoroute_input(&json!({"intent_overrides":[{"net":"NB","role":role}]})).unwrap();
        let (base, plan) = input.prepare(&Job::default()).unwrap();
        let net = base.find_net_by_name("NB").unwrap();
        plan.map.penalty(&plan, net, false, None).map_or(Some(0), |plane| plane.step(F_CU, V2::new(x, 15_000_000), V2::new(x + 300_000, 15_000_000)))
    };
    let dear = |cost| Some(if crate::backplane::compatible() { cost } else { 0 });
    assert_eq!(step("clock", 10_000_000), Some(0), "over the pour");
    assert_eq!(step("clock", 20_300_000), dear(110), "over its edge");
    assert_eq!(step("clock", 30_000_000), dear(10), "beside it");
    assert_eq!(step("signal", 20_300_000), Some(0), "a slow line");
}

#[test]
fn the_planner_takes_a_clock_line_around_a_slot_in_the_pour() {
    let ground = "eeeeeeee-0000-4000-8000-0000000000e3";
    let extra = format!(
        "(gr_rect (start 0 0) (end 50 40) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\") (uuid \"eeeeeeee-0000-4000-8000-0000000000e4\")) \
         (zone (net \"GND\") (layers \"B.Cu\") (uuid \"{ground}\") (hatch edge 0.5) (connect_pads (clearance 0.5)) (min_thickness 0.25) \
         (fill (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy 1 1) (xy 49 1) (xy 49 39) (xy 28 39) (xy 28 17) (xy 22 17) (xy 22 39) (xy 1 39))))"
    );
    let mut engine = lanes("route-clock-slot", &extra);
    engine.apply_batch(&[call("zone.fill_selected", json!({ "zones": [ground] }))]).unwrap();
    engine.apply_batch(&[call("board.autoroute", json!({"intent_overrides":[{"net":"NB","role":"clock"}]}))]).unwrap();
    let board = engine.design().pcb();
    let over_the_slot = |net: &str| {
        let net = board.find_net_by_name(net).unwrap();
        board.tracks.iter().any(|item| matches!(item, BoardTrack::Track(track) if track.net == net && track.layer == F_CU
            && track.start.x.min(track.end.x) < 25_000_000 && track.start.x.max(track.end.x) > 25_000_000 && track.start.y.max(track.end.y) > 17_000_000))
    };
    assert_eq!(over_the_slot("NB"), !crate::backplane::compatible(), "the clock line");
    assert!(over_the_slot("NC"), "a slow line");
}

#[test]
fn the_planner_keeps_a_track_in_the_pour_out_from_under_a_clock_line_it_lays_at_the_same_time() {
    let ground = "eeeeeeee-0000-4000-8000-0000000000e5";
    let below = |number: u32, x: f64| footprint(number, (x, 20.0), &pair_pad(number, "ND").replace("\"F.Cu\"", "\"B.Cu\""));
    let extra = format!(
        "{} {} (gr_rect (start 0 0) (end 50 40) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\") (uuid \"eeeeeeee-0000-4000-8000-0000000000e6\")) \
         (zone (net \"GND\") (layers \"B.Cu\") (uuid \"{ground}\") (hatch edge 0.5) (connect_pads (clearance 0.5)) (min_thickness 0.25) \
         (fill (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy 1 1) (xy 49 1) (xy 49 39) (xy 1 39))))",
        below(7, 13.0), below(8, 37.0)
    );
    let mut engine = lanes("route-clock-shared", &extra);
    engine.apply_batch(&[call("zone.fill_selected", json!({ "zones": [ground] }))]).unwrap();
    engine.apply_batch(&[call("board.autoroute", json!({"intent_overrides":[{"net":"NB","role":"clock"}]}))]).unwrap();
    let board = engine.design().pcb();
    let middle = |net: &str| {
        let net = board.find_net_by_name(net).unwrap();
        board.tracks.iter().find_map(|item| match item {
            BoardTrack::Track(track) if track.net == net && track.start.x.min(track.end.x) <= 25_000_000 && track.start.x.max(track.end.x) >= 25_000_000 => Some(track.start.y),
            _ => None,
        }).unwrap()
    };
    let apart = (middle("NB") - middle("ND")).abs();
    assert_eq!(apart >= 1_300_000, crate::backplane::compatible(), "{apart}");
}

#[test]
fn a_gap_beside_a_small_pour_counts_when_nets_make_room_for_ground_vias() {
    let ground = "eeeeeeee-0000-4000-8000-0000000000e7";
    let extra = format!(
        "(gr_rect (start 0 0) (end 50 40) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\") (uuid \"eeeeeeee-0000-4000-8000-0000000000e8\")) \
         (zone (net \"GND\") (layers \"B.Cu\") (uuid \"{ground}\") (hatch edge 0.5) (connect_pads (clearance 0.5)) (min_thickness 0.25) \
         (fill (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy 1 1) (xy 20.5 1) (xy 20.5 39) (xy 1 39))))"
    );
    let mut engine = lanes("route-small-pour", &extra);
    engine.apply_batch(&[call("zone.fill_selected", json!({ "zones": [ground] }))]).unwrap();
    let map = crate::core::pcb_route_auto::planes::PlaneMap::with_small_pours(engine.design().pcb());
    assert_eq!([10_000_000, 30_000_000].map(|x| map.has_gap(F_CU, V2::new(x, 15_000_000))), [false, true]);
}

#[test]
fn a_retry_also_lays_the_clock_lines_without_regard_to_the_tracks_in_their_pour() {
    let ground = "eeeeeeee-0000-4000-8000-0000000000e9";
    let extra = format!(
        "(gr_rect (start 0 0) (end 50 40) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\") (uuid \"eeeeeeee-0000-4000-8000-0000000000ea\")) \
         (zone (net \"GND\") (layers \"B.Cu\") (uuid \"{ground}\") (hatch edge 0.5) (connect_pads (clearance 0.5)) (min_thickness 0.25) \
         (fill (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy 1 1) (xy 49 1) (xy 49 39) (xy 1 39))))"
    );
    let engine = lanes("route-clock-apart", &extra);
    let starts = |role: &str| {
        let args = Args::parse(AUTOROUTE.args, &json!({"retry":true,"intent_overrides":[{"net":"NB","role":role}]})).unwrap();
        let input = engine.autoroute_input(&json!({"intent_overrides":[{"net":"NB","role":role}]})).unwrap();
        let (base, plan) = input.prepare(&Job::default()).unwrap();
        let inputs = RouterInputs::of(engine.design(), engine.project.as_ref(), None, None);
        let run = chain::Run { plan: &plan, base: &base, inputs: &inputs, args: &args, limit: None, job: &Job::default(), clock_room: plan.clock_room };
        [ClockRoom::Narrow, ClockRoom::Ignored].map(|room| saved::with_clock_room(&run, room).map(|(_, again)| again.clock_room))
    };
    let on = crate::backplane::compatible();
    assert_eq!(starts("clock"), [ClockRoom::Narrow, ClockRoom::Ignored].map(|room| on.then_some(room)));
    assert_eq!(starts("signal"), [None; 2]);
}

#[test]
fn the_best_attempt_wins_a_tie_goes_to_the_earlier_one_and_a_full_result_ends_the_search() {
    let run = |gains: [Result<usize, &str>; 4], wanted| {
        let rungs = STRATEGIES.into_iter().zip(gains);
        let climbed = climb(rungs, wanted, &Job::default(), None, Duration::ZERO, |gain| gain.map(|gain| (gain, ())).map_err(str::to_string));
        (climbed.best.map(|(gain, strategy, ())| (gain, strategy)), climbed.rows.len())
    };
    assert_eq!(run([Err("short"), Ok(1), Ok(1), Ok(2)], 3), (Some((2, BOTH)), 4));
    assert_eq!(run([Ok(1), Ok(2), Ok(2), Err("short")], 3), (Some((2, PLANES)), 4));
    assert_eq!(run([Err("short"), Ok(2), Ok(2), Ok(2)], 2), (Some((2, PLANES)), 2));
    assert_eq!(run([Err("a"), Err("b"), Err("c"), Err("d")], 1), (None, 4));
}

#[test]
fn a_stop_keeps_the_best_checked_attempt_and_runs_no_more() {
    let job = Job::default();
    let rungs = STRATEGIES.into_iter().zip([1, 2, 3, 4]);
    let climbed = climb(rungs, 4, &job, None, Duration::ZERO, |&gain| {
        if gain == 2 {
            job.cancel();
        }
        Ok((gain, ()))
    });
    assert_eq!(climbed.best.map(|(gain, strategy, ())| (gain, strategy)), Some((1, ORDER)));
    assert_eq!(climbed.rows[1]["because"], "the second attempt was stopped");
    assert_eq!(climbed.not_run, [SHOVE.options(), BOTH.options()]);
    assert_eq!(climbed.halted, Some("the second attempt was stopped"));
}

fn replaced(engine: &Engine, first: &[BoardChange], replacement: &[BoardChange]) -> Result<usize, Refusal> {
    let base = engine.design().pcb();
    let file = engine.design().file(DocId::Board);
    let plan = Plan::read(base, file, &Args::parse(AUTOROUTE.args, &json!({})).unwrap()).unwrap();
    let (mut kept, mut tried) = (base.clone(), base.clone());
    apply_to_board(&mut kept, first);
    apply_to_board(&mut tried, replacement);
    judge(&plan, base, &RouterInputs::of(engine.design(), engine.project.as_ref(), None, None), kept, tried, &Job::default())
}

#[test]
fn a_retry_cannot_trade_an_existing_pad_pair_for_a_different_pair_on_the_same_net() {
    let pads = [10., 25., 40.].into_iter().zip(1..=3).map(|(x, i)| footprint(i, (x, 10.), &pair_pad(i, "NA"))).collect::<String>();
    let joined = r#"(segment (start 10 10) (end 25 10) (width 0.2) (layer "F.Cu") (net "NA") (uuid "da5c481c-dd78-445e-aeb9-3998e895df3b"))"#;
    let engine = board("retry-pad-pairs", &format!("{pads} {joined}"));
    let existing = engine.design().pcb().tracks[0].uuid();
    let next = track(&engine, "NA", (25, 10), (40, 10));
    assert_eq!(replaced(&engine, &[], &[add(&next)]), Ok(1));
    assert_eq!(replaced(&engine, &[], &[BoardChange::Remove(existing), add(&next)]), Err(Refusal::Lost));
}

fn refused_run(engine: &Engine, refused: &[(&str, &str)], neck: Value) -> (Plan, Board, Routed) {
    let args = parse(&json!({"intent": false})).unwrap();
    let base = engine.design().pcb().clone();
    let plan = Plan::read(&base, engine.design().file(DocId::Board), &args).unwrap();
    let mut routed = Routed { open: Open::default(), repair: None, changes: Vec::new(), entries: Vec::new(), shoved: false, output: json!({"routed": 1, "failed": []}) };
    for &(net, kind) in refused {
        let net = base.find_net_by_name(net).unwrap();
        for connection in plan.connections.iter().filter(|connection| connection.net == net) {
            let want = Want::of(&base, connection);
            routed.open.retriable.push(want);
            let row = json!({"net": base.net_name(net), "kind": kind, "at": [want.from.x, want.from.y], "to": [want.to.x, want.to.y], "neck": neck});
            routed.output["failed"].as_array_mut().unwrap().push(row);
        }
    }
    (plan, base, routed)
}

#[test]
fn a_reordered_attempt_that_connects_what_the_first_pass_refused_replaces_it_and_one_that_cannot_is_left_out() {
    let engine = lanes("route-reorder-attempt", "");
    let input = engine.autoroute_input(&json!({"intent": false, "vias": false})).unwrap();
    let (base, plan) = input.prepare(&Job::default()).unwrap();
    let na = track(&engine, "NA", (10, 10), (40, 10));
    let (_, _, mut stuck) = refused_run(&engine, &[("NB", "plane_split"), ("NC", "plane_split")], Value::Null);
    stuck.changes = vec![add(&na)];
    stuck.output["routed"] = json!(1);
    let rungs = reorder::rungs(&plan, &base, &stuck, &[]);
    assert_eq!(rungs.len(), 2);
    let job = Job::default();
    let (gain, found) = reorder::attempt(&plan, &base, &input.inputs, &stuck, &rungs[0].1, &job).unwrap();
    assert_eq!(gain, 2, "NB and NC join NA");
    assert_eq!(found.moved, 0);
    let adopted = reorder::adopt(&stuck, found);
    assert_eq!(adopted.output["routed"], 3, "{}", adopted.output);
    assert!(adopted.output["failed"].as_array().unwrap().is_empty(), "{}", adopted.output);
    let mut full = adopted.clone();
    full.output["routed"] = json!(3);
    let nothing_left = reorder::attempt(&plan, &base, &input.inputs, &full, &rungs[0].1, &job).map(|(gain, _)| gain);
    assert_eq!(nothing_left, Err("the reordered attempt routes no more connections".to_string()), "a full result is not searched again");
}

#[test]
fn a_net_fenced_in_by_another_takes_its_place_unless_the_fence_was_there_before() {
    let engine = lanes("route-in-turn", "");
    let args = parse(&json!({"intent": false, "vias": false, "retry": true})).unwrap();
    let input = engine.autoroute_input(&json!({"intent": false, "vias": false, "retry": true})).unwrap();
    let (base, plan) = input.prepare(&Job::default()).unwrap();
    let ring = [((9, 9), (11, 9)), ((11, 9), (11, 11)), ((11, 11), (9, 11)), ((9, 11), (9, 9)), ((9, 11), (10, 20)), ((10, 20), (40, 20))].map(|(from, to)| add(&track(&engine, "NB", from, to)));
    let na = base.find_net_by_name("NA").unwrap();
    let nb = base.find_net_by_name("NB").unwrap();
    let job = Job::default();
    let run = chain::Run { plan: &plan, base: &base, inputs: &input.inputs, args: &args, limit: None, job: &job, clock_room: plan.clock_room };
    let (found, tries) = run.from(&ring, na);
    let found = found.unwrap();
    assert_eq!((found.gain, found.path.as_slice(), tries), (1, [na, nb].as_slice(), 1));
    let (_, _, mut stuck) = refused_run(&engine, &[("NA", "blocked_channel")], Value::Null);
    stuck.changes = ring.to_vec();
    let adopted = chain::adopt(&plan, &base, &stuck, &found);
    assert_eq!(adopted.output["routed"], 2, "{}", adopted.output);
    assert!(adopted.open.retriable.is_empty() && adopted.output["failed"].as_array().unwrap().is_empty(), "{}", adopted.output);
    let mut fenced = base.clone();
    apply_to_board(&mut fenced, &ring);
    let run = chain::Run { base: &fenced, ..run };
    assert!(run.from(&[], na).0.is_none(), "copper that was there before stays");
}

#[test]
fn a_net_that_has_to_cut_a_pour_gets_through_if_the_pour_can_be_joined_again() {
    let tracks = [("NB", "10 20", "40 20"), ("NB", "25 0.6", "25 39.4"), ("NC", "10 30", "22 37"), ("NC", "40 30", "45 30"), ("NC", "45 30", "45 3"), ("NC", "45 3", "28 3")];
    let tracks: Vec<String> = tracks.iter().enumerate().map(|(row, (net, from, to))| format!("(segment (start {from}) (end {to}) (width 0.2) (layer \"F.Cu\") (net \"{net}\") (uuid \"dddddddd-0000-4000-8000-0000000007{row:02}\"))")).collect();
    let vias = [("22 37", 1), ("28 3", 2)].map(|(at, row)| format!("(via (at {at}) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net \"NC\") (uuid \"dddddddd-0000-4000-8000-0000000008{row:02}\"))"));
    let extra = format!(
        "{} {} (gr_rect (start 0 0) (end 50 40) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\") (uuid \"eeeeeeee-0000-4000-8000-0000000000eb\")) \
         (zone (net \"NC\") (layers \"B.Cu\") (uuid \"eeeeeeee-0000-4000-8000-0000000000ec\") (hatch edge 0.5) (connect_pads yes (clearance 0.2)) (min_thickness 0.25) \
         (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy 21 0.6) (xy 29 0.6) (xy 29 6) (xy 26 6) (xy 26 34) (xy 29 34) (xy 29 39.4) (xy 21 39.4) (xy 21 34) (xy 24 34) (xy 24 6) (xy 21 6))))",
        tracks.join(" "), vias.join(" ")
    );
    let engine = lanes("route-cut-and-mend", &extra);
    let request = json!({"intent": false, "retry": true});
    let args = parse(&request).unwrap();
    let input = engine.autoroute_input(&request).unwrap();
    let (base, plan) = input.prepare(&Job::default()).unwrap();
    let [na, nc] = ["NA", "NC"].map(|net| base.find_net_by_name(net).unwrap());
    let job = Job::default();
    let run = chain::Run { plan: &plan, base: &base, inputs: &input.inputs, args: &args, limit: None, job: &job, clock_room: plan.clock_room };
    let (found, tries) = run.from(&[], na);
    let found = found.unwrap();
    assert_eq!((found.gain, found.path.as_slice(), tries), (1, [na, nc].as_slice(), 1));
    let link = found.changes.iter().any(|change| matches!(change, BoardChange::Add { item, .. } if item.net() == nc));
    assert!(link, "the two parts of the pour are joined by a track");
}

#[test]
fn a_retry_also_starts_from_the_pours_as_saved_if_they_are_not_the_fresh_ones() {
    let pour = r#"(zone (net "NC") (layer "B.Cu") (uuid "5b7f2c1e-0000-4000-8000-000000000001") (hatch edge 0.5) (connect_pads (clearance 0.2)) (min_thickness 0.25) (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy 5 25) (xy 45 25) (xy 45 35) (xy 5 35))))"#;
    let engine = lanes("route-pours-as-saved", pour);
    let request = json!({"intent": false, "retry": true});
    let args = parse(&request).unwrap();
    let input = engine.autoroute_input(&request).unwrap();
    let (base, plan) = input.prepare(&Job::default()).unwrap();
    let (_, _, mut stuck) = refused_run(&engine, &[("NA", "plane_split"), ("NB", "plane_split")], Value::Null);
    stuck.output["routed"] = json!(0);
    let job = Job::default();
    let run = chain::Run { plan: &plan, base: &base, inputs: &input.inputs, args: &args, limit: None, job: &job, clock_room: plan.clock_room };
    assert!(saved::from_saved(&run, &base).is_none(), "the same pours give the same routes");
    let mut old = base.clone();
    for fill in old.zones[0].fills.values_mut() {
        fill.outlines.clear();
    }
    let (start, again) = saved::from_saved(&run, &old).unwrap();
    let (gain, found) = saved::better(&run, &start, &again, &stuck).unwrap();
    assert!(gain >= 2 && found.output["failed"].as_array().unwrap().is_empty(), "{gain} {}", found.output);
}
