use super::*;

#[test]
#[ignore = "release: Scoped box on a corpus board keeps clearance violations of crossing tracks"]
fn a_track_that_crosses_the_box_keeps_its_violation() {
    let engine = Engine::open(&copied("jetson-agx-thor-baseboard", "jetson-agx-thor-baseboard")).unwrap();
    let report = checked(&engine, CheckArgs { area: Some([62.0, 92.0, 68.0, 96.0]), ..CheckArgs::default() });
    let clearance = items_of(&report, "clearance");
    for net in ["/CSI/CAM1.CSI0_D0-", "/CSI/CAM1.CSI0_D1-", "/CSI/CAM1.CSI0_D0+"] {
        assert!(clearance.iter().any(|items| items.contains(&format!("track {net} In2.Cu")) && items.contains("zone +3V3")), "{net}: {clearance:#?}");
    }
}

#[test]
#[ignore = "release: Scoped box keeps the violation whose marker lies inside although the track is beside it"]
fn a_track_beside_the_box_keeps_the_violation_its_marker_puts_inside() {
    let engine = Engine::open(&copied("jetson-agx-thor-baseboard", "jetson-agx-thor-baseboard")).unwrap();
    let report = checked(&engine, CheckArgs { area: Some([60.0, 100.0, 70.0, 110.0]), ..CheckArgs::default() });
    let pair = "track /CSI/CAM0.CSI2_D1+ In2.Cu, zone +3V3 In2.Cu";
    let clearance = items_of(&report, "clearance");
    assert!(clearance.iter().filter(|items| *items == pair).count() >= 2, "{clearance:#?}");
}

#[test]
#[ignore = "release: Scoped box invents no dangling ends from its own cut through tracks"]
fn a_box_reports_no_dangling_end_that_its_cut_makes() {
    let engine = Engine::open(&copied("jetson-agx-thor-baseboard", "jetson-agx-thor-baseboard")).unwrap();
    let dangling = ["track_dangling", "via_dangling", "track_not_centered_on_via"];
    let whole = spots(&checked(&engine, CheckArgs::default()), &dangling);
    let region = spots(&checked(&engine, CheckArgs { area: Some([152.711, 65.518, 157.081, 84.734]), ..CheckArgs::default() }), &dangling);
    let invented: Vec<_> = region.iter().filter(|spot| !whole.contains(spot)).collect();
    assert!(invented.is_empty(), "{invented:?}");
}

#[test]
fn a_box_keeps_a_dangling_end_whose_other_end_lies_outside() {
    let engine = Engine::open(&qa("issue16182")).unwrap();
    for area in [[175.9, 113.25, 176.5, 113.85], [174.0, 111.0, 178.0, 116.0]] {
        let report = checked(&engine, CheckArgs { area: Some(area), ..CheckArgs::default() });
        assert!(spots(&report, &["track_dangling"]).iter().any(|(_, _, x, y)| (*x, *y) == (1_762_000, 1_135_500)), "{area:?}: {:#?}", report.rules);
    }
}

#[test]
fn a_box_keeps_the_rules_that_name_a_group() {
    let board = qa("severities");
    let engine = Engine::open(&board).unwrap();
    let area = [111.975, 133.025, 162.025, 141.025];
    let whole = inside(&spots(&checked(&engine, CheckArgs::default()), &["copper_edge_clearance", "clearance"]), area);
    let region = spots(&checked(&engine, CheckArgs { area: Some(area), ..CheckArgs::default() }), &["copper_edge_clearance", "clearance"]);
    assert_eq!(inside(&region, area), whole);
    let tight = changed(&board, "groups-tight", "", "(version 1)\n(rule board_edge\n\t(constraint clearance (min 3mm))\n\t(condition \"A.memberOf('board_edge')\"))\n");
    let engine = Engine::open(&tight).unwrap();
    let area = [115.975, 96.975, 158.025, 137.025];
    let whole = inside(&spots(&checked(&engine, CheckArgs::default()), &["clearance"]), area);
    let region = spots(&checked(&engine, CheckArgs { area: Some(area), ..CheckArgs::default() }), &["clearance"]);
    assert!(whole.len() > 100, "{}", whole.len());
    assert_eq!(inside(&region, area), whole);
}

#[test]
fn a_box_keeps_a_disallow_whose_rule_area_lies_far_away() {
    let area = "\t(zone (net 0) (net_name \"\") (layers \"F.Cu\" \"B.Cu\") (uuid \"7ecf5a8d-7053-4645-8dde-8ebe3d86d300\") (name \"KEEP\") (hatch full 0.508)\n\t\t(connect_pads (clearance 0))\n\t\t(min_thickness 0.254) (filled_areas_thickness no)\n\t\t(keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed))\n\t\t(fill (thermal_gap 0.508) (thermal_bridge_width 0.508))\n\t\t(polygon (pts (xy 168 125) (xy 171 125) (xy 171 129) (xy 168 129)))\n\t)";
    let board = changed(&copied("pic_programmer", "pic_programmer"), "keep-pic", area, "(version 1)\n(rule notrack\n\t(constraint disallow track)\n\t(condition \"A.intersectsArea('KEEP')\"))\n");
    let engine = Engine::open(&board).unwrap();
    let report = checked(&engine, CheckArgs { area: Some([144.5, 126.7, 145.1, 127.3]), ..CheckArgs::default() });
    assert_eq!(spots(&report, &["items_not_allowed"]).len(), 1, "{:#?}", report.rules);
}

#[test]
#[ignore = "release: Scoped box counts findings past the neighbourhood cap without capping"]
fn a_box_counts_past_the_limit_of_its_neighbourhood() {
    let engine = Engine::open(&copied("vme-wren", "vme-wren")).unwrap();
    let report = checked(&engine, CheckArgs { area: Some([113.1611, 132.1222, 113.7611, 132.7222]), ..CheckArgs::default() });
    assert!(spots(&report, &["silk_overlap"]).len() >= 4, "{:#?}", report.rules);
    assert!(report.rules.iter().all(|group| !group.capped), "{:#?}", report.rules);
}

#[test]
#[ignore = "release: Scoped box reports no copper-edge finding for an item that does not cross it"]
fn a_box_reports_only_items_that_cross_it() {
    let engine = Engine::open(&copied("cm5_minima", "CM5_MINIMA_3")).unwrap();
    let area = [79.909, 29.692, 89.551, 46.575];
    let report = checked(&engine, CheckArgs { area: Some(area), ..CheckArgs::default() });
    assert!(!items_of(&report, "copper_edge_clearance").iter().any(|items| items.contains("J1.16")), "{:#?}", report.rules);
}

#[test]
fn a_clipped_zone_fill_adds_no_clearance_error() {
    let engine = Engine::open(&qa("issue11814")).unwrap();
    let whole = spots(&checked(&engine, CheckArgs::default()), &["clearance", "shorting_items"]);
    for area in [[121.5, 134.0, 122.2, 134.7], [122.05, 113.95, 130.05, 148.05]] {
        let region = spots(&checked(&engine, CheckArgs { area: Some(area), ..CheckArgs::default() }), &["clearance", "shorting_items"]);
        let invented: Vec<_> = region.iter().filter(|spot| !whole.contains(spot)).collect();
        assert!(invented.is_empty(), "{area:?}: {invented:?}");
    }
}

#[test]
#[ignore = "release: Scoped box invents no via-centring error from its cut"]
fn a_box_reports_no_via_centring_its_cut_makes() {
    let engine = Engine::open(&copied("video", "video")).unwrap();
    let report = checked(&engine, CheckArgs { area: Some([105.465, 94.167, 115.487, 97.255]), ..CheckArgs::default() });
    assert!(spots(&report, &["track_not_centered_on_via"]).is_empty(), "{:#?}", report.rules);
}

#[test]
#[ignore = "release: Box by a large part keeps its solder-mask and silk violations and no invented dangling"]
fn a_box_by_a_part_with_a_dimension_keeps_its_violations() {
    let engine = Engine::open(&copied("cm5_minima", "CM5_MINIMA_3")).unwrap();
    let connector = checked(&engine, CheckArgs { area: Some([119.7, 26.795, 135.371, 35.402]), ..CheckArgs::default() });
    assert!(items_of(&connector, "solder_mask_bridge").contains(&"J701.68, J701.70".to_owned()), "{:#?}", connector.rules);
    assert!(items_of(&connector, "track_dangling").is_empty(), "{:#?}", connector.rules);
    let logo = checked(&engine, CheckArgs { area: Some([89.59, 51.499, 104.476, 62.34]), ..CheckArgs::default() });
    assert!(items_of(&logo, "silk_overlap").contains(&"J701 F.Silkscreen line, kibuzzard-6773B9CA F.Silkscreen polygon".to_owned()), "{:#?}", logo.rules);
}

#[test]
fn a_sub_board_keeps_the_whole_board_outline() {
    use crate::pcb::board_outline::update_board_outline;
    let engine = Engine::open(&copied("tiny_tapeout", "tinytapeout-demo")).unwrap();
    let ax = engine.ax();
    let board = ax.board().unwrap();
    let area = crate::geom::box2::Box2I::by_corners(crate::geom::V2::new(140_000_000, 110_000_000), crate::geom::V2::new(150_000_000, 120_000_000));
    let frame = super::region::frame(board);
    let named = super::region::RuleReach::of(None).named(board);
    let (sub, _) = super::region::Region::around(board, ax.names(), area).sub_board(board, &frame, &named, ax.names(), super::region::EXACT_REACH);
    let rings = |board| {
        let outline = update_board_outline(board);
        outline.cpolygons().iter().map(|polygon| polygon.iter().map(|ring| ring.cpoints().to_vec()).collect::<Vec<_>>()).collect::<Vec<_>>()
    };
    assert_eq!(rings(&sub), rings(board));
}

#[test]
fn a_reference_away_from_its_part_is_checked_with_its_box_and_its_part() {
    let engine = Engine::open(&copied("openair-max", "One-Air-Max")).unwrap();
    let area = checked(&engine, CheckArgs { area: Some([124.0, 82.0, 127.0, 85.0]), ..CheckArgs::default() });
    assert!(items_of(&area, "silk_overlap").iter().any(|items| items.contains("C67 reference")), "{:#?}", area.rules);
    let part = checked(&engine, CheckArgs { parts: vec!["C67".to_owned()], ..CheckArgs::default() });
    assert!(items_of(&part, "silk_overlap").iter().any(|items| items.contains("C67 reference") && items.contains("R7")), "{:#?}", part.rules);
}

#[test]
fn a_window_through_a_zone_fill_adds_no_violation() {
    let engine = Engine::open(&copied("pic_programmer", "pic_programmer")).unwrap();
    let whole = checked(&engine, CheckArgs::default());
    for area in [[175.0, 105.0, 191.0, 121.0], [176.0, 106.0, 190.0, 120.0], [177.0, 107.0, 189.0, 119.0]] {
        let region = checked(&engine, CheckArgs { area: Some(area), ..CheckArgs::default() });
        assert_eq!((region.errors, whole.errors), (0, 0), "{}", region.scope);
    }
}

#[test]
fn rule_reach_parse_cases() {
    let cases: [(&str, fn()); 2] = [("the_rules_decide_where_a_scoped_check_runs", || {
                use super::region::RuleReach;
                assert!(RuleReach::of(Some("# a rule area(s) comment\n(rule a (condition \"A.memberOf('g') && A.insideArea('KEEP')\"))")).local);
                assert!(!RuleReach::of(Some("(rule a (condition \"A.fromTo('U1-1', 'U2-1')\"))")).local);
                assert!(!RuleReach::of(Some("(rule a (constraint solder_mask_expansion (opt 0.1mm)))")).local);
                assert!(!RuleReach::of(Some("(rule a (condition \"A.noSuchFunction()\"))")).local);
                        }),
        ("a_space_before_the_parenthesis_of_a_rule_function_reads_the_same_as_none", || {
                use super::region::RuleReach;
                let rule = |call: &str| format!("(version 1)\n(rule r (condition \"A.{call}\") (constraint clearance (min 1mm)))\n");
                let tight = RuleReach::of(Some(&rule("intersectsCourtyard('U1')")));
                let spaced = RuleReach::of(Some(&rule("intersectsCourtyard ('U1')")));
                assert!(tight.reads_places() && spaced.reads_places());
                assert!(tight.local && spaced.local);
                assert!(!RuleReach::of(Some(&rule("someUnknownFunction ('U1')"))).local);
                assert!(RuleReach::of(Some(&rule("insideArea ('KEEP')"))).reads_places());
                        }),
    ];
    crate::test_ref::run_cases(&cases);
}
