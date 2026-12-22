use std::collections::BTreeSet;

use super::pcb_tests::board;
use crate::backplane::compatible;
use crate::geom::direction45::CornerMode;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::layer::{B_CU, F_CU};
use crate::pcb::track::BoardTrack;
use crate::router::pns_item::{ItemRef, NetHandle, SOLID_T};
use crate::router::pns_kicad_iface::{net_handle, KicadIface};
use crate::router::pns_layerset::PnsLayerRange;
use crate::router::pns_node::World;
use crate::router::pns_tool_base::ToolBase;
use crate::router::pns_via::{Via, ViaType};
use crate::router::sketch::route_board::{route_on_board, RouteRequest, RouteResult};

const PADS: [&str; 2] = ["aaaaaaaa-2000-4000-8000-000000000001", "aaaaaaaa-2000-4000-8000-000000000002"];

fn part(number: u32, at: (i32, i32)) -> String {
    format!(
        "(footprint \"R\" (layer \"F.Cu\") (uuid \"aaaaaaaa-0000-4000-8000-00000000000{number}\") (at {} {}) \
         (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net 1 \"N\") (uuid \"aaaaaaaa-2000-4000-8000-00000000000{number}\")))",
        at.0, at.1
    )
}

fn wall(from: i32, to: i32) -> String {
    format!("(segment (start 20 {from}) (end 20 {to}) (width 0.5) (layer \"F.Cu\") (net \"W\") (uuid \"aaaaaaaa-3000-4000-8000-000000000001\"))")
}

fn route(name: &str, extra: &str, change: impl FnOnce(&mut RouteRequest<'_>)) -> RouteResult {
    let outline = "(gr_rect (start 0 0) (end 40 30) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\") (uuid \"aaaaaaaa-4000-4000-8000-000000000001\"))";
    let engine = board(name, &format!("{outline}\n{}\n{}\n{extra}", part(1, (10, 10)), part(2, (30, 10))));
    let design = engine.design();
    let mut request = RouteRequest {
        items: PADS.iter().map(|id| Kiid::parse(id).unwrap()).collect::<BTreeSet<_>>(),
        guide: ShapeLineChain::new(),
        preferred_layer: None,
        corner_mode: CornerMode::Mitered45,
        allow_vias: true,
        time_limit: None,
        track_width: 0,
        min_track_width: 0,
        connected_track_width: true,
        progress: None,
    };
    change(&mut request);
    route_on_board(design.pcb(), None, Some(&design.rules_source().to_owned()), request).unwrap()
}

fn shape(result: &RouteResult) -> (usize, usize, usize) {
    let vias = result.added.iter().filter(|item| matches!(item, BoardTrack::Via(_))).count();
    let back = result.added.iter().filter(|item| matches!(item, BoardTrack::Track(track) if track.layer == B_CU)).count();
    (result.stats.routed, vias, back)
}

#[test]
fn two_pads_in_line_get_one_straight_track() {
    let result = route("sketch-direct", "", |_| {});
    assert_eq!((result.connections, result.stats.length), (1, 20_000_000));
    assert_eq!(shape(&result), (1, 0, 0));
    let BoardTrack::Track(track) = &result.added[0] else { panic!("a track") };
    assert_eq!((result.added.len(), track.layer, track.net), (1, F_CU, 1));
}

#[test]
fn a_wall_with_an_open_end_is_walked_around_on_the_same_layer() {
    let result = route("sketch-around", &wall(5, 15), |request| request.allow_vias = false);
    assert_eq!(shape(&result), (1, 0, 0));
    assert!(result.stats.length > 20_000_000);
}

#[test]
fn a_wall_across_the_board_is_passed_on_the_other_layer() {
    let result = route("sketch-under", &wall(0, 30), |_| {});
    let (routed, vias, back) = shape(&result);
    assert_eq!((routed, vias), (1, 2));
    assert!(back > 0);
}

#[test]
fn a_wall_across_the_board_without_vias_is_reported_with_its_reason() {
    let result = route("sketch-blocked", &wall(0, 30), |request| request.allow_vias = false);
    assert_eq!(shape(&result), (0, 0, 0));
    let failure = &result.failures[0];
    assert_eq!((failure.net.as_str(), failure.reason), ("N", "no path keeps every clearance on one layer (vias not allowed)"));
}

#[test]
fn a_guide_leads_the_route_where_it_was_drawn() {
    let result = route("sketch-guide", "", |request| {
        for (x, y) in [(10, 10), (15, 20), (25, 20), (30, 10)] {
            request.guide.append(V2::new(x * 1_000_000, y * 1_000_000), false);
        }
    });
    assert_eq!(shape(&result).0, 1);
    let lowest = result.added.iter().map(|item| if let BoardTrack::Track(track) = item { track.start.y.max(track.end.y) } else { 0 }).max();
    assert!(lowest.is_some_and(|y| y > 18_000_000), "{lowest:?}");
}

#[test]
fn holes_that_backplane_counts_as_drilled_keep_new_holes_away() {
    let pad = |number: u32, x: i32, drill: &str| {
        format!(
            "(pad \"{number}\" thru_hole oval (at {x} 0) (size 2 3) (drill {drill}) (layers \"*.Cu\") (net 1 \"N\") \
             (uuid \"aaaaaaaa-2000-4000-8000-00000000000{number}\"))"
        )
    };
    let pads = format!("{}{}", pad(1, 0, "1"), pad(2, 9, "oval 1 2"));
    let engine = board("sketch-holes", &format!("(footprint \"S\" (layer \"F.Cu\") (uuid \"aaaaaaaa-0000-4000-8000-000000000001\") (at 10 10) {pads})"));
    let design = engine.design();
    let rules = design.rules_source().to_owned();
    let mut tool = ToolBase::new(design.pcb(), None, Some(&rules), |board, rules| KicadIface::new(board, rules, None, true)).unwrap();
    tool.with(|_, router| {
        let world = router.get_world();
        let resolver = world.get_rule_resolver().unwrap();
        let drilled_at = |x| {
            let pads = world.all_items_in_net(World::ROOT, net_handle(1), SOLID_T);
            let pad = pads.into_iter().map(|id| world.item(id)).find(|pad| pad.anchor(0).x == x).unwrap();
            resolver.is_drilled_hole(pad.hole().unwrap())
        };
        assert_eq!([drilled_at(10_000_000), drilled_at(19_000_000)], [true, compatible()]);

        let drilled = |via_type| {
            let via = Via::new(V2::ZERO, PnsLayerRange::new(0, 1), 600_000, 300_000, NetHandle::NULL, via_type);
            resolver.is_drilled_hole(ItemRef::from(&via).hole().unwrap())
        };
        assert_eq!(drilled(ViaType::Through), compatible());
        assert!(!drilled(ViaType::Microvia));
    });
}
