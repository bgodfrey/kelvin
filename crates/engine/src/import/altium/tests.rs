// Port of KiCad 10.0.8 qa/tests/pcbnew/pcb_io/altium/test_altium_pcb_import.cpp: the cases with synthetic input.

use super::binary_parser::AltiumBinaryParser;
use super::parser_pcb::*;
use super::parser_pcb_records::AArc6;
use super::pcb::AltiumPcb;
use super::props_utils::Props;
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::layer::{F_CU, Lset};
use crate::pcb::track::BoardTrack;
use crate::pcb::zone::Zone;

#[test]
fn net_code_rejects_id_past_end() {
    let mut board = Board::default();
    let mut importer = AltiumPcb::new(&mut board, true, "", "");
    importer.altium_to_kicad_netcodes = vec![1, 2, 3];
    assert_eq!(importer.get_net_code(2), Ok(3));
    assert!(importer.get_net_code(3).is_err());
    assert_eq!(importer.get_net_code(ALTIUM_NET_UNCONNECTED), Ok(0));
}

#[test]
fn connected_full_circle_arc_preserves_ring_geometry() {
    let subrecord_size = 57u32;
    let mut content = vec![record::ARC as u8];
    content.extend(subrecord_size.to_le_bytes());
    content.extend([layer::TOP_LAYER as u8, 0, 0]);
    content.extend(0u16.to_le_bytes());
    content.extend(ALTIUM_POLYGON_NONE.to_le_bytes());
    content.extend(ALTIUM_COMPONENT_NONE.to_le_bytes());
    content.extend(0u32.to_le_bytes());
    content.extend(0i32.to_le_bytes());
    content.extend(0i32.to_le_bytes());
    content.extend(100_000u32.to_le_bytes());
    content.extend(0f64.to_le_bytes());
    content.extend(360f64.to_le_bytes());
    content.extend(10_000u32.to_le_bytes());
    content.extend(0u16.to_le_bytes());
    content.push(0);
    content.extend(0u32.to_le_bytes());
    content.extend(layer::UNKNOWN.to_le_bytes());
    content.push(0);
    assert_eq!(content.len(), 1 + 4 + subrecord_size as usize);

    let source_arc = AArc6::read(&mut AltiumBinaryParser::new(content)).expect("the record parses");
    let mut board = Board::default();
    let mut importer = AltiumPcb::new(&mut board, true, "", "");
    importer.altium_to_kicad_netcodes = vec![0];
    importer.convert_arcs6_to_board_item_on_layer(&source_arc, F_CU).expect("the arc converts");

    let arcs: Vec<_> = board
        .tracks
        .iter()
        .map(|track| match track {
            BoardTrack::Track(arc) if arc.mid.is_some() => arc,
            _ => panic!("every track is an arc"),
        })
        .collect();
    assert_eq!(arcs.len(), 2);
    let radius = |p: V2| (p.x as f64).hypot(p.y as f64);
    for arc in &arcs {
        assert_eq!(arc.start, V2::new(-arc.end.x, -arc.end.y), "a half circle around the origin");
        for point in [arc.start, arc.mid.expect("an arc"), arc.end] {
            assert!((radius(point) - 254_000.0).abs() <= 1.0, "{point:?}");
        }
        assert_eq!(arc.width, 25_400);
        assert_eq!(arc.layer, F_CU);
    }
    assert_eq!(arcs[0].start, arcs[1].end);
    assert_eq!(arcs[0].end, arcs[1].start);
    assert!(board.drawings.is_empty());
}

#[test]
fn a_poured_arc_fills_its_polygon_with_no_region_before_it() {
    let mut content = vec![record::ARC as u8];
    content.extend(57u32.to_le_bytes());
    content.extend([layer::TOP_LAYER as u8, 0, 0]);
    content.extend(ALTIUM_NET_UNCONNECTED.to_le_bytes());
    content.extend(0u16.to_le_bytes());
    content.extend(ALTIUM_COMPONENT_NONE.to_le_bytes());
    content.extend(0u32.to_le_bytes());
    content.extend(0i32.to_le_bytes());
    content.extend(0i32.to_le_bytes());
    content.extend(100_000u32.to_le_bytes());
    content.extend(0f64.to_le_bytes());
    content.extend(360f64.to_le_bytes());
    content.extend(10_000u32.to_le_bytes());
    content.extend(0u16.to_le_bytes());
    content.push(0);
    content.extend(0u32.to_le_bytes());
    content.extend(layer::UNKNOWN.to_le_bytes());
    content.push(0);

    let mut board = Board::default();
    let mut zone = Zone::new();
    zone.layers = Lset::of(&[F_CU]);
    board.zones.push(zone.into());
    let mut importer = AltiumPcb::new(&mut board, true, "", "");
    importer.polygons = vec![Some(0)];
    importer.parse_arcs6_data(&mut AltiumBinaryParser::new(content)).expect("the record parses");

    assert!(importer.polygon_fills[&(0, F_CU)].outline_count() > 0);
    assert!(board.zones[0].is_filled);
}

#[test]
fn scope_expr_matches_polygon() {
    for expr in ["InPolygon", "InPoly", "IsPolygon", "IsPoly", "inpolygon", "INPOLYGON", "inPOLY", "InPolygon And InNet('GND')", "(InPoly) Or IsVia"] {
        assert!(altium_scope_expr_matches_polygon(expr), "{expr}");
    }
    for expr in ["All", "IsVia", "IsTrack", "InNet('GND')", "InComponent('U1')", ""] {
        assert!(!altium_scope_expr_matches_polygon(expr), "{expr}");
    }
}

#[test]
fn select_altium_polygon_rule_priority_order() {
    let make_rule = |priority, scope1: &str, scope2: &str, clearance_gap| ARule6 {
        priority,
        scope1expr: scope1.to_string(),
        scope2expr: scope2.to_string(),
        clearance_gap,
        ..ARule6::default()
    };
    let mut rules = vec![
        make_rule(1, "InPolygon And InNet('GND')", "All", 100),
        make_rule(2, "InPolygon", "All", 200),
        make_rule(3, "All", "All", 300),
        make_rule(4, "All", "All", 400),
    ];
    let selected = select_altium_polygon_rule(&rules).expect("a polygon rule");
    assert_eq!((selected.priority, selected.clearance_gap), (1, 100));

    rules.remove(0);
    let selected = select_altium_polygon_rule(&rules).expect("a polygon rule");
    assert_eq!((selected.priority, selected.clearance_gap), (2, 200));

    rules.remove(0);
    assert!(select_altium_polygon_rule(&rules).is_none());
    assert!(select_altium_polygon_rule(&[]).is_none());

    let mut rules = vec![make_rule(1, "InPolygon And InNet('GND')", "All", 100), make_rule(2, "InPolygon", "All", 200)];
    rules[0].enabled = false;
    assert_eq!(select_altium_polygon_rule(&rules).expect("a polygon rule").clearance_gap, 200);
}

#[test]
fn via_hole_referenced_mask_tenting() {
    let (hole_size, land_width) = (300_000, 600_000);
    assert!(!altium_via_side_is_tented(false, true, true, hole_size, 500_000, land_width));
    assert!(!altium_via_side_is_tented(false, true, false, hole_size, 30_000, land_width));
    assert!(altium_via_side_is_tented(true, false, false, hole_size, 0, land_width));
    assert!(altium_via_side_is_tented(false, true, true, hole_size, 30_000, land_width));
}

#[test]
fn slot_drill_dimensions_survive_unsupported_rotation() {
    assert_eq!(altium_slot_drill_size(550_000, 850_000, 0.0), (V2::new(850_000, 550_000), true));
    assert_eq!(altium_slot_drill_size(550_000, 850_000, 90.0), (V2::new(550_000, 850_000), true));
    assert_eq!(altium_slot_drill_size(550_000, 850_000, 45.0), (V2::new(850_000, 550_000), false));
}

#[test]
fn polygon_vertex_outside_coordinate_range_is_discarded() {
    let vertices_mil = [
        ("3481.9999mil", "2818.9999mil"),
        ("3506.9999mil", "2843.9999mil"),
        ("-111339.9634mil", "2834mil"),
        ("3756.9998mil", "2834mil"),
        ("3771.9999mil", "2818.9999mil"),
        ("3772mil", "2634mil"),
        ("3757mil", "2619mil"),
        ("3614.5mil", "2619.0001mil"),
        ("3583.0001mil", "2587.5mil"),
        ("3573.9998mil", "2587.4999mil"),
        ("3542.5005mil", "2619.0001mil"),
        ("3522mil", "2619mil"),
        ("3497mil", "2619mil"),
        ("3482mil", "2634mil"),
        ("3481.9999mil", "2818.9999mil"),
    ];
    let mut props = Props::new();
    for (i, (x, y)) in vertices_mil.iter().enumerate() {
        props.insert(format!("VX{i}"), x.to_string());
        props.insert(format!("VY{i}"), y.to_string());
    }
    let mut vertices = Vec::new();
    assert_eq!(altium_parse_polygons(&props, &mut vertices), 1);
    assert_eq!(vertices.len(), 14);

    let xs = vertices.iter().map(|v| i64::from(v.position.x));
    let ys = vertices.iter().map(|v| i64::from(v.position.y));
    let (left, right) = (xs.clone().min().unwrap(), xs.max().unwrap());
    let (top, bottom) = (ys.clone().min().unwrap(), ys.max().unwrap());
    assert_eq!(left, 88_442_800);
    assert_eq!(right - left, 7_366_000);
    assert_eq!(bottom - top, 6_515_100);
    assert_eq!(vertices[1].position, V2::new(89_077_800, -72_237_600));
    assert_eq!(vertices[2].position, V2::new(95_427_800, -71_983_600));
}
