use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde_json::json;

use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::layer::{PcbLayerId, B_CU, F_CU};
use crate::project::project_file::ProjectFile;

use super::*;

struct Corpus {
    board: Board,
    file: PathBuf,
    project: Option<ProjectFile>,
}

impl Corpus {
    fn read(relative: &str) -> Corpus {
        let file = crate::test_ref::reference("kicad").join(relative);
        let board = crate::pcb::parse_board(&std::fs::read_to_string(&file).unwrap()).unwrap();
        let project = std::fs::read_to_string(file.with_extension("kicad_pro")).ok().map(|text| ProjectFile::parse(&text).unwrap());
        Corpus { board, file, project }
    }

    fn net(&self, name: &str) -> i32 {
        self.board.find_net_by_name(name).unwrap_or_else(|| panic!("no net {name}"))
    }

    fn spec(&self, nets: &BTreeSet<i32>) -> Spec {
        let dru = self.file.with_extension("kicad_dru");
        let rules = crate::core::design::RulesText {
            text: std::fs::read(&dru).ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned()),
            name: dru.to_string_lossy().into_owned(),
        };
        Spec::read(&self.board, &self.file, self.project.as_ref(), Some(&rules), nets, None)
    }

    fn layer(&self, name: &str) -> PcbLayerId {
        self.board.enabled_layers.cu_stack().into_iter().find(|&layer| self.board.layer_name(layer) == name || layer.standard_name() == name).unwrap_or_else(|| panic!("no layer {name}"))
    }

    fn all_nets(&self) -> BTreeSet<i32> {
        (1..self.board.nets.len() as i32).filter(|&net| pads_of(&self.board, net).count() > 1).collect()
    }
}

fn limits(min: i64, max: i64, rule: &str) -> Window {
    Window { min: Some(min), max: Some(max), rule: rule.to_string() }
}

const VME: &str = "demos/vme-wren/vme-wren.kicad_pcb";

#[test]
#[ignore = "release: VME/jetson corpus boards read into route specs, exact limits/sizes per layer"]
fn a_from_to_length_rule_applies_to_a_net_that_has_no_copper_yet() {
    let mut corpus = Corpus::read(VME);
    let (byte, command, strobe) = (corpus.net("/DDR4-PS.DQ0"), corpus.net("/DDR4-PS.A0"), corpus.net("/DDR4-PS.DQS_P0"));
    let nets = BTreeSet::from([byte, command, strobe]);
    corpus.board.tracks.retain(|track| !nets.contains(&track.net()));
    let spec = corpus.spec(&nets);
    let byte = spec.net(byte).unwrap();
    assert_eq!(byte.class, "DDR4_BYTE0");
    assert_eq!(byte.length, [limits(29_500_000, 30_500_000, "length_DDR_Byte0")]);
    assert_eq!((byte.partner, byte.skew.clone(), byte.via_count_max, byte.uncoupled_max), (None, None, None, None));
    let command = spec.net(command).unwrap();
    let segments = [limits(42_500_000, 43_500_000, "length_DDR_CMD_FPGA_To_IC13"), limits(16_500_000, 17_500_000, "length_DDR_CMD_IC13_To_IC5")];
    assert_eq!(command.length, segments, "a command net has one window per fromTo rule, in file order");
    let strobe = spec.net(strobe).unwrap();
    assert_eq!(strobe.partner, Some(corpus.net("/DDR4-PS.DQS_N0")));
    assert_eq!(strobe.uncoupled_max, Some(5_000_000));
}

#[test]
#[ignore = "release: VME/jetson corpus boards read into route specs, exact limits/sizes per layer"]
fn sizes_follow_the_layer_and_the_rule_area() {
    let corpus = Corpus::read(VME);
    let (byte, strobe) = (corpus.net("/DDR4-PS.DQ0"), corpus.net("/DDR4-PS.DQS_P0"));
    let mut spec = corpus.spec(&BTreeSet::from([byte, strobe]));
    let (under_fpga, open) = (V2::new(151_000_000, 218_000_000), V2::new(110_000_000, 260_000_000));
    let inner = corpus.layer("In4.Cu");

    let inside = spec.sizes(byte, F_CU, under_fpga);
    assert_eq!((inside.clearance, inside.via_diameter, inside.via_drill), (100_000, 400_000, 200_000));
    let outside = spec.sizes(byte, F_CU, open);
    assert_eq!((outside.clearance, outside.via_diameter, outside.via_drill, outside.width, outside.pair_gap), (125_000, 600_000, 300_000, 100_000, None));

    let outer = spec.sizes(strobe, F_CU, open);
    assert_eq!((outer.width, outer.pair_gap), (115_000, Some(125_000)));
    let deeper = spec.sizes(strobe, inner, open);
    assert_eq!((deeper.width, deeper.pair_gap), (100_000, Some(160_000)));
}

#[test]
fn skew_rules_and_partners_are_read_from_the_corpus_boards() {
    let corpus = Corpus::read("qa/data/pcbnew/issue18045/test_proj.kicad_pcb");
    let (p, n, other) = (corpus.net("/TEST1_P"), corpus.net("/TEST1_N"), corpus.net("/TEST2_P"));
    let spec = corpus.spec(&BTreeSet::from([p, n, other]));
    let first = spec.net(p).unwrap();
    assert_eq!(first.partner, Some(n));
    assert_eq!(first.skew.as_ref().map(|skew| &skew.window), Some(&limits(-1_000_000, 1_000_000, "Skew")));
    assert_eq!(first.length, [limits(40_000_000, 50_000_000, "Length")]);
    assert_eq!(spec.net(other).unwrap().length, []);

    let corpus = Corpus::read("qa/data/pcbnew/skew_within_diff_pairs_drc.kicad_pcb");
    let spec = corpus.spec(&corpus.all_nets());
    let skewed: Vec<&NetSpec> = corpus.all_nets().iter().filter_map(|&net| spec.net(net)).filter(|spec| spec.skew.is_some()).collect();
    assert!(skewed.len() >= 2, "{skewed:?}");
    let within = Skew { window: Window { min: None, max: Some(76_200), rule: "diff_skew".to_string() }, within_pair: true };
    assert!(skewed.iter().all(|spec| spec.skew.as_ref() == Some(&within) && spec.partner.is_some()), "{skewed:?}");
    let alone = spec.net(corpus.net("/NET_1")).unwrap();
    assert_eq!((alone.partner, &alone.skew), (None, &None), "a skew rule within pairs does not time a net without a partner");

    let corpus = Corpus::read("demos/stickhub/StickHub.kicad_pcb");
    let (plus, minus) = (corpus.net("/D+"), corpus.net("/D-"));
    let mut spec = corpus.spec(&BTreeSet::from([plus, minus]));
    assert_eq!(spec.net(plus).unwrap().partner, Some(minus));
    assert!(spec.sizes(plus, F_CU, V2::new(146_000_000, 110_000_000)).pair_gap.is_some());
}

const FIXTURE: &str = r#"(kicad_pcb (version 20260206) (generator "pcbnew") (generator_version "10.0")
	(paper "A4")
	(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
	(setup)
	(net 0 "")
	(net 1 "N1")
	(net 2 "N2")
	(footprint "R" (layer "F.Cu") (at 100 100) (property "Reference" "R1" (at 0 0 0) (layer "F.SilkS") (effects (font (size 1 1))))
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net "N1"))
		(pad "2" smd rect (at 0 3) (size 1 1) (layers "F.Cu") (net "N2")))
	(footprint "R" (layer "F.Cu") (at 130 100) (property "Reference" "R2" (at 0 0 0) (layer "F.SilkS") (effects (font (size 1 1))))
		(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net "N1"))
		(pad "2" smd rect (at 0 3) (size 1 1) (layers "F.Cu") (net "N2")))
	(zone (net 0) (net_name "") (layers "F.Cu") (uuid "00000000-0000-0000-0000-0000000000a1") (hatch edge 0.5) (connect_pads (clearance 0))
		(min_thickness 0.25) (filled_areas_thickness no) (keepout (tracks not_allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed))
		(fill (thermal_gap 0.5) (thermal_bridge_width 0.5))
		(polygon (pts (xy 110 90) (xy 120 90) (xy 120 110) (xy 110 110))))
	(zone (net 0) (net_name "") (layers "F.Cu" "B.Cu") (uuid "00000000-0000-0000-0000-0000000000a2") (name "narrow") (hatch edge 0.5) (connect_pads (clearance 0))
		(min_thickness 0.25) (filled_areas_thickness no) (keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed))
		(fill (thermal_gap 0.5) (thermal_bridge_width 0.5))
		(polygon (pts (xy 102 92) (xy 108 92) (xy 108 108) (xy 102 108))))
)"#;

const FIXTURE_RULES: &str = r#"(version 1)
(rule "few_vias" (constraint via_count (max 2)) (condition "A.NetName == 'N1'"))
(rule "no_vias_here" (constraint disallow via) (condition "A.intersectsArea('narrow') && A.NetName == 'N2'"))
(rule "thin" (constraint track_width (min 0.12mm)) (condition "A.intersectsArea('narrow')"))
"#;

fn fixture() -> (Board, PathBuf) {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let index = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = crate::test_ref::scratch(&format!("spec-{index}"));
    let file = dir.join("spec.kicad_pcb");
    std::fs::write(file.with_extension("kicad_dru"), FIXTURE_RULES).unwrap();
    (crate::pcb::parse_board(FIXTURE).unwrap(), file)
}

fn mm(x: f64, y: f64) -> V2 {
    V2::new((x * 1e6) as i32, (y * 1e6) as i32)
}

#[test]
fn a_board_keepout_alone_activates_the_track_and_via_checks() {
    let (mut board, file) = fixture();
    for tracks in [true, false] {
        board.zones[0].do_not_allow_tracks = tracks;
        board.zones[0].do_not_allow_vias = !tracks;
        let mut spec = Spec::read(&board, &file, None, None, &BTreeSet::from([1]), None);
        let at = mm(115.0, 100.0);
        assert_eq!(spec.has_disallows() && !spec.allows_track(1, F_CU, at), tracks);
        assert_eq!(spec.has_disallows() && !spec.allows_via(1, at), !tracks);
        assert!(spec.allows_track(1, B_CU, at));
        assert!(spec.allows_via(1, mm(125.0, 100.0)));
    }
}

#[test]
fn via_counts_keepouts_and_disallow_rules_are_kept() {
    let (board, file) = fixture();
    let rules = crate::core::design::RulesText { text: Some(FIXTURE_RULES.to_string()), name: file.with_extension("kicad_dru").to_string_lossy().into_owned() };
    let mut spec = Spec::read(&board, &file, None, Some(&rules), &BTreeSet::from([1, 2]), None);
    assert_eq!((spec.net(1).unwrap().via_count_max, spec.net(2).unwrap().via_count_max), (Some(2), None));
    assert!(!spec.allows_track(1, F_CU, mm(115.0, 100.0)), "inside the keepout");
    assert!(spec.allows_track(1, B_CU, mm(115.0, 100.0)), "the keepout is on F.Cu only");
    assert!(spec.allows_track(1, F_CU, mm(125.0, 100.0)));
    assert!(!spec.allows_track(1, F_CU, mm(109.95, 100.0)), "the track's edge reaches the keepout");
    assert!(spec.allows_via(1, mm(115.0, 100.0)), "the keepout takes vias");
    assert!(!spec.allows_via(2, mm(105.0, 100.0)));
    assert!(spec.allows_via(1, mm(105.0, 100.0)));
    assert!(spec.allows_via(2, mm(125.0, 100.0)));
    assert_eq!(spec.sizes(1, F_CU, mm(105.0, 100.0)).width, 120_000, "an area rule with only a minimum lets the track narrow there");
    assert_eq!(spec.sizes(1, F_CU, mm(125.0, 100.0)).width, 200_000);
    assert_eq!(spec.json()["nets"][0]["via_count_max"], json!(2));
}

fn sample_points(corpus_board: &Board, nets: &BTreeSet<i32>) -> Vec<V2> {
    let mut points: Vec<V2> = nets.iter().flat_map(|&net| pads_of(corpus_board, net).map(|(_, at)| at)).take(60).collect();
    for zone in corpus_board.zones.iter().filter(|zone| zone.is_rule_area).take(6) {
        for corner in zone.outline.iter().flat_map(|chain| chain.points.iter()).take(4) {
            for step in [-2_000_000, -300_000, -110_000, -60_000, -5_000, 0, 5_000, 60_000, 110_000, 300_000, 2_000_000] {
                points.push(V2::new(corner.x + step, corner.y + step));
                points.push(V2::new(corner.x + step, corner.y + 1_000_000));
            }
        }
    }
    points
}

fn cached_equals_uncached(spec: &mut Spec, nets: &[i32], layers: &[PcbLayerId], points: &[V2]) -> (u64, usize) {
    let mut queries = 0;
    let before = spec.evaluations;
    let mut answers = Vec::new();
    for &net in nets {
        for &layer in layers {
            for &at in points {
                answers.push((net, layer, at, spec.sizes(net, layer, at), spec.allows_track(net, layer, at), spec.allows_via(net, at)));
                queries += 3;
            }
        }
    }
    let spent = spec.evaluations - before;
    for &(net, layer, at, sizes, track, via) in &answers {
        assert_eq!(spec.evaluate_sizes(net, layer, at), sizes, "sizes of net {net} on {layer:?} at {at:?}");
        assert_eq!(spec.evaluate_track(net, layer, at, sizes.width), track, "track of net {net} on {layer:?} at {at:?}");
        let top = spec.evaluate_sizes(net, F_CU, at);
        assert_eq!(spec.evaluate_via(net, at, top.via_diameter, top.via_drill), via, "via of net {net} at {at:?}");
    }
    let again = spec.evaluations;
    for &(net, layer, at, sizes, track, via) in &answers {
        assert_eq!((spec.sizes(net, layer, at), spec.allows_track(net, layer, at), spec.allows_via(net, at)), (sizes, track, via));
    }
    assert_eq!(spec.evaluations, again, "a repeated question ran the rule engine");
    (spent, queries)
}

#[test]
#[ignore = "release: VME/jetson corpus boards read into route specs, exact limits/sizes per layer"]
fn a_cached_answer_equals_a_fresh_one_on_corpus_boards() {
    for (relative, names) in [
        (VME, ["/DDR4-PS.DQ0", "/DDR4-PS.DQS_P0"]),
        ("demos/jetson-agx-thor-baseboard/jetson-agx-thor-baseboard.kicad_pcb", ["/CSI/CAM0.CSI2_D1+", "/Expansion connector/CAN3.DOUT"]),
        ("demos/stickhub/StickHub.kicad_pcb", ["/D+", "/D-"]),
        ("qa/data/pcbnew/issue18045/test_proj.kicad_pcb", ["/TEST1_P", "/TEST2_N"]),
    ] {
        let corpus = Corpus::read(relative);
        let nets: Vec<i32> = names.iter().map(|name| corpus.net(name)).collect();
        let set: BTreeSet<i32> = nets.iter().copied().collect();
        let mut spec = corpus.spec(&set);
        let points = sample_points(&corpus.board, &set);
        let (spent, queries) = cached_equals_uncached(&mut spec, &nets, &[F_CU, B_CU], &points);
        println!("{relative}: {queries} questions, {spent} rule engine runs");
        assert!(spent * 2 < queries as u64, "{relative}: {spent} runs for {queries} questions");
    }
    let (board, file) = fixture();
    let rules = crate::core::design::RulesText { text: Some(FIXTURE_RULES.to_string()), name: file.with_extension("kicad_dru").to_string_lossy().into_owned() };
    let mut spec = Spec::read(&board, &file, None, Some(&rules), &BTreeSet::from([1, 2]), None);
    let points: Vec<V2> = (0..60).flat_map(|x| (0..12).map(move |y| mm(100.0 + 0.5 * f64::from(x) + 0.013, 91.0 + 1.7 * f64::from(y)))).collect();
    let (spent, queries) = cached_equals_uncached(&mut spec, &[1, 2], &[F_CU, B_CU], &points);
    println!("fixture: {queries} questions, {spent} rule engine runs");
    assert!(spent * 5 < queries as u64);
}

fn spec_of(net: i32, partner: Option<i32>, rule: Option<&str>) -> (i32, NetSpec) {
    let length = rule.into_iter().map(|rule| Window { min: Some(1), max: Some(2), rule: rule.to_string() }).collect();
    (net, NetSpec { net, class: String::new(), partner, length, skew: None, uncoupled_max: None, via_count_max: None, counted: false })
}

#[test]
fn timed_pairs_go_first_then_pairs_then_length_groups_then_short_singles() {
    let nets = BTreeMap::from([
        spec_of(1, None, None),
        spec_of(2, None, None),
        spec_of(3, Some(4), None),
        spec_of(4, Some(3), None),
        spec_of(5, Some(6), Some("pair_length")),
        spec_of(6, Some(5), None),
        spec_of(7, None, Some("a")),
        spec_of(8, None, Some("a")),
        spec_of(9, None, Some("b")),
    ]);
    let ways = [(1, 50), (2, 10), (3, 70), (7, 20), (5, 5), (4, 70), (9, 300), (8, 400), (6, 6), (2, 10), (7, 90)];
    let order: Vec<i32> = rank(&nets, &ways).into_iter().map(|index| ways[index].0).collect();
    assert_eq!(order, [5, 6, 3, 4, 8, 7, 7, 9, 2, 2, 1]);
    assert_eq!(rank(&nets, &[(2, 10), (2, 10)]), [0, 1], "equal keys keep their input order");
}

#[test]
fn the_timed_nets_of_the_corpus_all_read() {
    for relative in [
        "qa/data/pcbnew/diff_pair_uncoupled_tuning_drc.kicad_pcb",
        "qa/data/pcbnew/length_calculations.kicad_pcb",
        "qa/data/pcbnew/via_off_center.kicad_pcb",
        "qa/data/pcbnew/issue22536.kicad_pcb",
        "qa/data/pcbnew/skew_group_matched_drc.kicad_pcb",
        "qa/data/pcbnew/drc_skew/drc_skew.kicad_pcb",
        "qa/data/pcbnew/time_calculations.kicad_pcb",
        "qa/data/pcbnew/issue17967/issue17967.kicad_pcb",
    ] {
        let corpus = Corpus::read(relative);
        let nets = corpus.all_nets();
        let spec = corpus.spec(&nets);
        let of = |read: fn(&NetSpec) -> bool| nets.iter().filter_map(|&net| spec.net(net)).filter(|spec| read(spec)).count();
        let counts = (nets.len(), of(|spec| !spec.length.is_empty()), of(|spec| spec.skew.is_some()), of(|spec| spec.partner.is_some()), of(|spec| spec.uncoupled_max.is_some()));
        println!("{relative}: nets, length, skew, partner, uncoupled = {counts:?}");
        match relative {
            "qa/data/pcbnew/diff_pair_uncoupled_tuning_drc.kicad_pcb" => assert!(counts.4 >= 2),
            "qa/data/pcbnew/time_calculations.kicad_pcb" => assert_eq!((counts.1, counts.2), (0, 0), "a time rule is no length window"),
            "qa/data/pcbnew/issue17967/issue17967.kicad_pcb" => assert!(counts.3 >= 2 && counts.4 >= 2),
            "qa/data/pcbnew/drc_skew/drc_skew.kicad_pcb" | "qa/data/pcbnew/skew_group_matched_drc.kicad_pcb" => assert!(counts.2 >= 2),
            _ => assert!(counts.1 >= 1),
        }
        let skew_kinds: BTreeSet<bool> = nets.iter().filter_map(|&net| spec.net(net)?.skew.as_ref().map(|skew| skew.within_pair)).collect();
        if relative.contains("skew_group_matched") {
            assert!(skew_kinds.contains(&false), "{relative}: {skew_kinds:?}");
        }
        assert!(nets.iter().all(|&net| spec.net(net).is_some_and(|spec| spec.net == net)));
    }
}
