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

#[test]
fn an_attempt_that_cannot_fit_the_time_limit_is_not_started() {
    let rungs = STRATEGIES.into_iter().zip([(); 4]);
    let climbed: Climb<()> = climb(rungs, 1, &Job::default(), Some(Duration::from_secs(1)), Duration::from_secs(1), |_| panic!("no time for an attempt"));
    assert_eq!((climbed.rows.len(), climbed.not_run.len(), climbed.halted), (0, 4, Some("not enough time is left for a second attempt")));
}

#[test]
fn copper_that_a_retry_removes_is_not_counted_as_added() {
    let engine = lanes("route-added-copper", "");
    let na = track(&engine, "NA", (10, 10), (40, 10));
    let nb = track(&engine, "NB", (10, 20), (20, 20));
    let changes = [add(&na), add(&nb), BoardChange::Remove(na.uuid())];
    assert_eq!(added_copper(engine.design().pcb(), &changes), (0, 10_000_000));
}

#[test]
fn a_retry_that_cannot_help_reports_each_strategy_and_leaves_the_first_result() {
    let pads = footprint(1, (10.0, 20.0), &pair_pad(1, "NB")) + &footprint(2, (40.0, 20.0), &pair_pad(2, "NB")) + &footprint(3, (60.0, 5.0), &pair_pad(3, "BOXED")) + &footprint(4, (60.0, 12.0), &pair_pad(4, "BOXED"));
    let corners = [(59, 4), (61, 4), (61, 6), (59, 6), (59, 4)];
    let ring: String = corners.windows(2).enumerate().map(|(side, ends)| format!(
        " (segment (start {} {}) (end {} {}) (width 0.5) (layer \"F.Cu\") (net \"VCC\") (uuid \"dddddddd-0000-4000-8000-00000000910{side}\"))",
        ends[0].0, ends[0].1, ends[1].0, ends[1].1
    )).collect();
    let text = pads + &ring;
    let run = |name: &str, extra: Value| {
        let mut engine = board(name, &text);
        let mut args = json!({"vias": false});
        args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let output = engine.apply_batch(&[call("board.autoroute", args)]).unwrap().output.remove(0);
        let tracks: Vec<_> = engine.design().pcb().tracks.iter().map(|item| match item {
            BoardTrack::Track(track) => (item.net(), track.start.x, track.start.y, track.end.x, track.end.y),
            BoardTrack::Via(via) => (item.net(), via.pos.x, via.pos.y, via.pos.x, via.pos.y),
        }).collect();
        (output, tracks)
    };
    let (plain, without) = run("route-ladder-plain", json!({}));
    assert_eq!(plain["failed"][0]["net"], "BOXED", "{plain}");
    let (output, with) = run("route-ladder-retry", json!({"retry": true}));
    assert_eq!(with, without, "{output}");
    assert_eq!(output["retry"]["kept"], false, "{output}");
    assert_eq!(output["retry"]["blocker"]["net"], "BOXED", "{output}");
    let options = |output: &Value| output["retry"]["attempts"].as_array().unwrap().iter().map(|row| row["options"].clone()).filter(|options| options["order"].is_null()).collect::<Vec<_>>();
    assert_eq!(options(&output), [ORDER.options(), SHOVE.options()], "{output}");
    let (refused, _) = run("route-ladder-no-shove", json!({"retry": true, "shove": false}));
    assert_eq!(options(&refused), [ORDER.options()], "{refused}");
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

#[test]
fn a_replacement_from_the_original_board_is_taken_only_when_it_keeps_every_connection_and_gains_one() {
    let engine = lanes("route-reorder-judge", "");
    let na = track(&engine, "NA", (10, 10), (40, 10));
    let nb = track(&engine, "NB", (10, 20), (40, 20));
    let nc = track(&engine, "NC", (10, 30), (40, 30));
    let first = [add(&na)];
    assert_eq!(replaced(&engine, &first, &[add(&na), add(&nb)]), Ok(1));
    assert_eq!(replaced(&engine, &first, &[add(&nb), add(&nc), add(&na)]), Ok(2));
    assert_eq!(replaced(&engine, &first, &[add(&nb), add(&nc)]), Err(Refusal::Lost), "more connections, but the one that was made is gone");
    assert_eq!(replaced(&engine, &first, &[add(&na)]), Err(Refusal::NoGain));
    assert_eq!(replaced(&engine, &first, &[]), Err(Refusal::Lost));
    let short = [add(&na), add(&nb), add(&track(&engine, "NB", (10, 20), (10, 30)))];
    assert!(matches!(replaced(&engine, &first, &short), Err(Refusal::Check(why)) if why.contains("would add a design rule violation")));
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

fn promoted(rungs: &[(Strategy, reorder::Rung)], engine: &Engine) -> Vec<(Strategy, Vec<String>)> {
    let base = engine.design().pcb();
    rungs.iter().map(|(strategy, rung)| (*strategy, rung.plan.first_nets.iter().map(|&net| base.net_name(net).to_string()).collect())).collect()
}

#[test]
fn only_refusals_that_this_runs_own_copper_could_have_caused_are_searched_again_with_those_nets_first() {
    let engine = lanes("route-reorder-rungs", "");
    let names = |names: &[&str]| names.iter().map(|name| name.to_string()).collect::<Vec<_>>();
    let rungs = |refused: &[(&str, &str)], neck: Value| {
        let (plan, base, routed) = refused_run(&engine, refused, neck);
        let built = reorder::rungs(&plan, &base, &routed, &[]);
        assert!(built.iter().all(|(_, rung)| rung.plan.second_pass && rung.plan.connections.len() == plan.connections.len() && rung.plan.prepared == 0));
        promoted(&built, &engine)
    };
    assert_eq!(rungs(&[("NB", "plane_split")], Value::Null), [(REFUSED_FIRST[0], names(&["NB"]))]);
    assert_eq!(rungs(&[("NB", "plane_split"), ("NC", "starved_thermal")], Value::Null), [(REFUSED_FIRST[0], names(&["NB", "NC"])), (REFUSED_FIRST[1], names(&["NB"]))]);
    assert_eq!(rungs(&[("NB", "plane_split"), ("NB", "plane_split")], Value::Null).len(), 1, "two connections of one net are one net");
    assert!(rungs(&[("NB", "no_pad_layer"), ("NC", "rule_forbids"), ("NA", "zone_keeps_pad_out"), ("NB", "length_unsatisfiable")], Value::Null).is_empty(), "an order cannot lift a rule or a missing layer");
    assert_eq!(rungs(&[("NA", "plane_split"), ("NB", "plane_split"), ("NC", "plane_split")], Value::Null), [(REFUSED_FIRST[1], names(&["NA"]))], "every net first is the order it already has, one net first is not");
    let fixed = engine.design().pcb().footprints[0].uuid.to_string();
    let wall = json!({"blocker_uuid": fixed});
    assert!(rungs(&[("NB", "blocked_channel")], wall).is_empty(), "the blocker was on the board before the run");
    let laid = json!({"blocker_uuid": Kiid::random().to_string()});
    assert_eq!(rungs(&[("NB", "blocked_channel")], laid), [(REFUSED_FIRST[0], names(&["NB"]))]);
}

#[test]
fn a_partial_retry_also_tries_the_earlier_refusal_that_displaces_the_fewest_connections() {
    let engine = lanes("route-reorder-partial", "");
    let (mut plan, base, initial) = refused_run(&engine, &[("NA", "plane_split"), ("NC", "plane_split"), ("NB", "blocked_channel")], Value::Null);
    let (_, _, current) = refused_run(&engine, &[("NA", "plane_split")], Value::Null);
    for name in ["NA", "NC"] {
        let index = plan.connections.iter().position(|c| base.net_name(c.net) == name).unwrap();
        plan.connections.push(plan.connections[index].clone());
        plan.layers_for.push(plan.layers_for[index].clone());
    }
    let first = reorder::refused(&initial, &base);
    let rungs = reorder::rungs(&plan, &base, &current, &first);
    assert_eq!(promoted(&rungs, &engine), [(REFUSED_FIRST[1], vec!["NB".to_string()]), (REFUSED_FIRST[0], vec!["NA".to_string()])]);
    assert_eq!(reorder::rungs(&plan, &base, &current, &first[..1]).len(), 1);
    let (_, _, stopped) = refused_run(&engine, &[("NA", "rule_forbids")], Value::Null);
    assert!(reorder::rungs(&plan, &base, &stopped, &first).is_empty());
}

#[test]
fn the_nets_that_were_refused_are_routed_ahead_of_the_rest_and_the_order_of_the_others_is_kept() {
    let engine = lanes("route-reorder-order", "");
    let input = engine.autoroute_input(&json!({"intent": false, "timing": true, "vias": false})).unwrap();
    let (base, plan) = input.prepare(&Job::default()).unwrap();
    let order = |first: &[&str]| -> Vec<String> {
        let mut plan = plan.clone();
        plan.second_pass = true;
        plan.first_nets = first.iter().map(|name| base.find_net_by_name(name).unwrap()).collect();
        let (routed, _) = route(&plan, &base, &input.inputs, None, &Job::default()).unwrap();
        assert_eq!(routed.output["routed"], 3, "{}", routed.output);
        routed.output["timing"]["route_order"].as_array().unwrap().iter().map(|name| name.as_str().unwrap().to_string()).collect()
    };
    let natural = order(&[]);
    for name in ["NA", "NB", "NC"] {
        let mut expected = vec![name.to_string()];
        expected.extend(natural.iter().filter(|other| *other != name).cloned());
        assert_eq!(order(&[name]), expected, "{name} first, the rest as before");
    }
    let mut both = vec!["NC".to_string(), "NB".to_string()];
    both.extend(natural.iter().filter(|other| *other != "NB" && *other != "NC").cloned());
    let mut ranked = order(&["NB", "NC"]);
    ranked[..2].sort();
    both[..2].sort();
    assert_eq!(ranked, both, "two promoted nets keep their rank order among themselves");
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
fn a_reordered_attempt_may_not_change_copper_the_caller_did_not_open() {
    let rail = "(segment (start 10 30) (end 40 30) (width 0.2) (layer \"F.Cu\") (net \"NC\") (uuid \"dddddddd-0000-4000-8000-000000000601\"))";
    let engine = lanes("route-reorder-protected", rail);
    let base = engine.design().pcb();
    let rail = base.tracks[0].uuid();
    let args = parse(&json!({"intent": false})).unwrap();
    let plan = Plan::read(base, engine.design().file(DocId::Board), &args).unwrap();
    assert!(disturbs(&plan, base, &[BoardChange::Remove(rail)]), "unopened copper stays put");
    assert!(!disturbs(&plan, base, &[add(&track(&engine, "NB", (10, 20), (40, 20)))]));
}

#[test]
fn a_time_limit_that_cannot_hold_a_second_whole_pass_leaves_the_reorder_unrun() {
    let rungs = REFUSED_FIRST.into_iter().zip([(); 2]);
    let climbed: Climb<()> = climb(rungs, 1, &Job::default(), Some(Duration::from_secs(10)), Duration::from_secs(6), |_| panic!("no time for a whole pass"));
    assert_eq!((climbed.rows.len(), climbed.not_run.len()), (0, 2));
    assert_eq!(climbed.not_run[0], json!({"order": "refused_first"}));
    assert_eq!(climbed.not_run[1], json!({"order": "first_refused_net"}));
}
