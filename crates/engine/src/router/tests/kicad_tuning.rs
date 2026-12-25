// Port of KiCad 10.0.8 qa/tests/pcbnew/test_pns_tuning_path_through_pad.cpp and test_pns_diff_pair_tuning_width.cpp, on their fixture boards through the board adapter.

use std::collections::BTreeSet;
use std::path::PathBuf;

use crate::geom::shape_arc::ShapeArc;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::layer::{PcbLayerId, B_CU, F_CU};
use crate::pcb::track::BoardTrack;
use crate::project::project_file::ProjectFile;
use crate::router::pns_diff_pair::DiffPair;
use crate::router::pns_item::{BoardItemKind, BoardItemRef, ItemId, LINE_T};
use crate::router::pns_kicad_iface::{BoardRules, KicadIface};
use crate::router::pns_node::World;
use crate::router::pns_router::{Router, RouterIface, RouterMode};
use crate::router::pns_routing_settings::RoutingSettings;
use crate::router::pns_topology::Topology;
use crate::router::pns_via::ViaType;

const IN11_CU: PcbLayerId = PcbLayerId(24);

fn fixture(file: &str) -> String {
    let reference = std::env::var("KELVIN_REF").expect("KELVIN_REF names the reference directory");
    let path: PathBuf = [reference.as_str(), "kicad/qa/data/pcbnew", file].iter().collect();
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn load(name: &str, with_project: bool) -> (Board, ProjectFile) {
    let board = crate::pcb::parse_board(&fixture(&format!("{name}.kicad_pcb"))).expect("the fixture board parses");
    let project = if with_project {
        ProjectFile::parse(&fixture(&format!("{name}.kicad_pro"))).expect("the fixture project parses")
    } else {
        ProjectFile::parse(r#"{"net_settings": {"classes": [{"name": "Default"}]}}"#).unwrap()
    };
    (board, project)
}

fn load_issue23550() -> (Board, ProjectFile) {
    let board = crate::pcb::parse_board(&fixture("issue23550/issue23550.kicad_pcb")).expect("the fixture board parses");
    (board, ProjectFile::parse(&fixture("issue23550/issue23550.kicad_pro")).unwrap())
}

fn rules(board: &Board, project: &ProjectFile) -> BoardRules {
    BoardRules::new(board, Some(project), None)
}

fn new_router<'r>(iface: &'r KicadIface<'r>) -> Router<'r> {
    let mut router = Router::new(iface);
    router.load_settings(RoutingSettings::default());
    router.sync_world();
    router
}

fn find_by_parent(world: &World<'_>, uuid: Kiid) -> ItemId {
    let parent = BoardItemRef {
        uuid,
        kind: BoardItemKind::Other,
        layer: 0,
        net: None,
        has_solder_mask: false,
        local_solder_mask_margin: None,
    };
    *world.find_items_by_parent(World::ROOT, Some(&parent)).first().expect("the board item is in the world")
}

fn track_length(track: &BoardTrack) -> f64 {
    let BoardTrack::Track(t) = track else { return 0.0 };
    match t.mid {
        Some(mid) => ShapeArc::new(t.start, mid, t.end, t.width).length(),
        None => {
            let d = t.end - t.start;
            (d.x as f64).hypot(d.y as f64)
        }
    }
}

fn reference_of(board: &Board, pad: Option<ItemId>, world: &World<'_>) -> String {
    let Some(uuid) = pad.and_then(|id| world.item(id).parent()).map(|p| p.uuid) else { return String::new() };
    board.footprints.iter().find(|f| f.pads.iter().any(|p| p.uuid == uuid)).map_or(String::new(), |f| f.reference().to_string())
}

#[test]
fn tuning_path_walks_through_inline_pad() {
    let (board, project) = load("tuning_path_through_pad", false);
    let net = board.find_net_by_name("Net-(R1-Pad2)").expect("the net exists");
    let r1 = board.footprints.iter().find(|f| f.reference() == "R1").unwrap();
    let inline_pad = r1.pads.iter().find(|p| p.number == "2").unwrap();

    let mut full_net_length: i64 = 0;
    let mut start_track = None;
    for track in &board.tracks {
        let BoardTrack::Track(t) = track else { continue };
        if t.net != net {
            continue;
        }
        full_net_length = (full_net_length as f64 + track_length(track)) as i64;
        if start_track.is_none() && (t.start == inline_pad.pos || t.end == inline_pad.pos) {
            start_track = Some(t.uuid);
        }
    }
    assert!(full_net_length > 0);

    let rules = rules(&board, &project);
    let iface = KicadIface::new(&board, &rules, Some(&project), true).expect("the adapter accepts the board");
    let router = new_router(&iface);
    let world = router.get_world();
    let start = find_by_parent(world, start_track.expect("a track starts on the in-line pad"));

    let topo = Topology::new(World::ROOT, Some(&iface));
    let mut start_pad = None;
    let mut end_pad = None;
    let path = topo.assemble_tuning_path(world, &iface, iface.tuning_board_items(), start, Some(&mut start_pad), Some(&mut end_pad));

    let terminals: BTreeSet<String> = [reference_of(&board, start_pad, world), reference_of(&board, end_pad, world)].into();
    assert!(terminals.contains("TP1"), "{terminals:?}");
    assert!(terminals.contains("R1"), "{terminals:?}");
    assert!(!terminals.contains("TP2"), "{terminals:?}");

    let path_length: i64 = path
        .items
        .iter()
        .map(|e| e.get(world))
        .filter(|item| item.kind() == LINE_T)
        .map(|item| item.as_line().unwrap().line.length())
        .sum();
    assert!(path_length > full_net_length * 9 / 10, "tuned path = {path_length} nm, full net = {full_net_length} nm");

    let solid = |id: Option<ItemId>| id.and_then(|id| world.item(id).as_solid());
    let routed = iface.calculate_routed_path_length(world, &path, solid(start_pad), solid(end_pad), Some("Default"));
    assert!(routed > 0 && routed <= path_length, "routed {routed} path {path_length}");
    assert_eq!(iface.calculate_routed_path_delay(world, &path, solid(start_pad), solid(end_pad), Some("Default")), 0);
}

#[test]
fn diff_pair_tuning_stops_at_track_width_changes() {
    let (board, project) = load_issue23550();
    let rules = rules(&board, &project);
    let iface = KicadIface::new(&board, &rules, Some(&project), true).expect("the adapter accepts the board");
    let router = new_router(&iface);
    let world = router.get_world();
    let start = find_by_parent(world, Kiid::parse("5ca809fb-b7f4-4a3c-b239-272a2b12320f").unwrap());

    let mut pair = DiffPair::default();
    assert!(Topology::new(World::ROOT, Some(&iface)).assemble_diff_pair(world, start, &mut pair));

    for line in [pair.pline().clone(), pair.nline().clone()] {
        assert_eq!(line.width(), 85000);
        assert!(!line.links.is_empty());
        for link in &line.links {
            let item = world.item(*link);
            let width = item.as_segment().map(|s| s.width()).or_else(|| item.as_arc().map(|a| a.width())).expect("a linked item");
            assert_eq!(width, line.width());
        }
    }
}

#[test]
fn diff_pair_through_via_spans_full_stack() {
    let (board, project) = load_issue23550();
    let start_uuid = Kiid::parse("ac8b01c9-e917-4508-be81-bb61731d5b93").unwrap();
    let start_pad = board.footprints.iter().flat_map(|f| f.pads.iter()).find(|p| p.uuid == start_uuid).unwrap();

    let rules = rules(&board, &project);
    let iface = KicadIface::new(&board, &rules, Some(&project), true).unwrap();
    let mut router = new_router(&iface);
    router.set_mode(RouterMode::RouteDiffPair);
    let start_item = find_by_parent(router.get_world(), start_uuid);

    let pns_front = iface.get_pns_layer_from_board_layer(F_CU.0);
    let pns_back = iface.get_pns_layer_from_board_layer(B_CU.0);
    let pns_target = iface.get_pns_layer_from_board_layer(IN11_CU.0);

    assert!(router.start_routing(start_pad.pos, Some(start_item), pns_front), "{}", router.failure_reason());

    let mut sizes = router.sizes().clone();
    sizes.via_type = ViaType::Through;
    sizes.via_diameter = 600000;
    sizes.via_drill = 300000;
    sizes.clear_layer_pairs();
    sizes.add_layer_pair(pns_front, pns_target);
    router.update_sizes(&sizes);

    router.toggle_via_placement();
    assert!(router.is_placing_via());

    router.move_to(start_pad.pos + V2::new(2000000, 2000000), None);

    let traces = router.placer_mut().unwrap().traces();
    let mut vias_checked = 0;

    for entry in &traces.items {
        let item = entry.get(router.get_world());
        let Some(line) = item.as_line() else { continue };
        if !line.ends_with_via() {
            continue;
        }
        let via = line.via();
        vias_checked += 1;

        assert_eq!(via.base.layers.start(), pns_front);
        assert_eq!(via.base.layers.end(), pns_back);
        assert_eq!(via.hole_layers.start(), pns_front);
        assert_eq!(via.hole_layers.end(), pns_back);
    }

    router.stop_routing();
    assert_eq!(vias_checked, 2);
}

#[test]
fn tuning_profiles_are_read_from_the_project_and_accepted_by_the_adapter() {
    let project = ProjectFile::parse(
        r#"{
            "net_settings": {"classes": [{"name": "Default", "tuning_profile": "Stripline"}]},
            "tuning_profiles": {"tuning_profiles_impedance_geometric": [
                {"profile_name": "Stripline", "type": 1, "target_impedance": 90.0, "enable_time_domain_tuning": true,
                 "via_prop_delay": 7, "layer_entries": [
                    {"signal_layer": "F.Cu", "top_reference_layer": "B.Cu", "bottom_reference_layer": "B.Cu",
                     "width": 100000, "diff_pair_gap": 150000, "delay": 6000}, 3],
                 "via_overrides": [{"signal_layer_from": "F.Cu", "signal_layer_to": "B.Cu", "via_layer_from": "F.Cu",
                     "via_layer_to": "B.Cu", "delay": 9}, {"delay": 1}]},
                {"type": 0}
            ]}
        }"#,
    )
    .unwrap();

    let profiles = crate::pcb::length_delay::tuning_profiles::read_tuning_profiles(&project);
    assert_eq!(profiles.len(), 1);
    let profile = &profiles[0];
    assert_eq!(profile.profile_name, "Stripline");
    assert_eq!(profile.type_, crate::pcb::length_delay::tuning_profiles::ProfileType::Differential);
    assert_eq!((profile.target_impedance, profile.enable_time_domain_tuning, profile.via_propagation_delay), (90.0, true, 7));
    assert_eq!(profile.track_propagation_entries.len(), 1);
    let entry = profile.track_propagation_entries[0];
    assert_eq!((entry.signal_layer, entry.bottom_reference_layer, entry.width, entry.diff_pair_gap, entry.delay), (F_CU, B_CU, 100000, 150000, 6000));
    assert!(entry.enable_time_domain_tuning);
    assert_eq!(profile.track_propagation_entries_map.get(&F_CU), Some(&entry));
    assert_eq!(profile.via_overrides.len(), 1);
    assert_eq!(profile.via_overrides[0].delay, 9);

    let board = Board::default();
    assert!(KicadIface::new(&board, &rules(&board, &project), Some(&project), true).is_ok());
}
