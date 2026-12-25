use serde_json::{json, Value};

use super::pcb_tests::board;

const MOVING: &str = "bbbbbbbb-0000-4000-8000-000000000001";
const NEIGHBOUR: &str = "bbbbbbbb-0000-4000-8000-000000000002";
const FAR: &str = "bbbbbbbb-0000-4000-8000-000000000003";

fn part(uuid: &str, number: u32, at: (i32, i32)) -> String {
    format!(
        "(footprint \"R\" (layer \"F.Cu\") (uuid \"{uuid}\") (at {} {}) \
         (property \"Reference\" \"R{number}\" (at 0 -3 0) (layer \"F.Fab\") (uuid \"bbbbbbbb-1000-4000-8000-00000000000{number}\") (effects (font (size 1 1) (thickness 0.15)))) \
         (fp_rect (start -2 -2) (end 2 2) (stroke (width 0.05) (type solid)) (fill none) (layer \"F.CrtYd\") (uuid \"bbbbbbbb-3000-4000-8000-00000000000{number}\")))",
        at.0, at.1
    )
}

fn query(engine: &super::Engine, offset: Value, highlight_moved: bool) -> Vec<Value> {
    let output = engine.query("pcb.courtyard_conflicts", &json!({ "items": [MOVING], "offset": offset, "highlight_moved": highlight_moved })).unwrap();
    output["conflicts"].as_array().unwrap().clone()
}

fn items(conflicts: &[Value]) -> Vec<&str> {
    conflicts.iter().map(|conflict| conflict["item"].as_str().unwrap()).collect()
}

#[test]
fn a_footprint_that_moves_onto_another_courtyard_puts_both_in_conflict_at_the_moved_position() {
    let engine = board("courtyard-conflicts", &format!("{}\n{}\n{}", part(MOVING, 1, (10, 10)), part(NEIGHBOUR, 2, (20, 10)), part(FAR, 3, (40, 10))));
    assert!(query(&engine, json!([0, 0]), true).is_empty(), "the courtyards do not touch where the footprints are");
    let onto = query(&engine, json!([10_000_000, 0]), true);
    assert_eq!(items(&onto), [MOVING, NEIGHBOUR]);
    let outline = &onto[1]["outlines"][0];
    let xs: Vec<i64> = outline.as_array().unwrap().iter().map(|point| point[0].as_i64().unwrap()).collect();
    assert_eq!((xs.iter().min().copied(), xs.iter().max().copied()), (Some(18_005_000), Some(21_995_000)), "the outline is the courtyard of the footprint that stays");
    let moved_outline = &onto[0]["outlines"][0];
    let moved_xs: Vec<i64> = moved_outline.as_array().unwrap().iter().map(|point| point[0].as_i64().unwrap()).collect();
    assert_eq!((moved_xs.iter().min().copied(), moved_xs.iter().max().copied()), (Some(18_005_000), Some(21_995_000)), "the outline of the moving footprint is where it will be");
}

#[test]
fn the_conflicts_of_one_move_are_cached_and_an_edit_of_the_board_drops_the_cache() {
    use super::pcb_tests::call;
    let text = format!("{}\n{}\n{}", part(MOVING, 1, (10, 10)), part(NEIGHBOUR, 2, (20, 10)), part(FAR, 3, (40, 10)));
    let mut engine = board("courtyard-conflicts-cache", &text);
    let onto = json!([10_000_000, 0]);
    let fresh = items(&query(&board("courtyard-conflicts-fresh", &text), onto.clone(), true)).iter().map(ToString::to_string).collect::<Vec<_>>();
    for offset in [json!([0, 0]), onto.clone(), json!([0, 0]), onto.clone()] {
        let shown = query(&engine, offset.clone(), true);
        assert_eq!(items(&shown).len(), if offset == onto { fresh.len() } else { 0 }, "{offset}: the cached rules and courtyards give what a fresh engine gives");
    }
    let revision = engine.revision();
    {
        let cache = engine.courtyard_cache.0.lock().unwrap();
        let cached = cache.as_ref().expect("a query fills the cache");
        assert_eq!(cached.revision, revision);
        assert_eq!(cached.last.as_ref().map(|(items, at, _, _)| (items.len(), at.x)), Some((1, 10_000_000)), "the last answer is kept for the same footprints and offset");
    }
    engine.apply_batch(&[call("item.move", json!({ "ids": [NEIGHBOUR], "dx": 0, "dy": 30_000_000 }))]).unwrap();
    assert!(query(&engine, onto, true).is_empty(), "the footprint that moved away no longer collides: the edit made the cache stale");
}

fn conflicts_on_a_fresh_board(engine: &super::Engine, moving: &[usize], offset: crate::geom::V2, highlight_moved: bool) -> Value {
    use crate::pcb::component_class::{combined_component_classes, ComponentClassSettings};
    use crate::pcb::connectivity::ConnectivityData;
    use crate::pcb::design_settings::BoardDesignSettings;
    use crate::pcb::drc::engine::DrcEngine;
    use crate::pcb::drc::interactive_courtyard_clearance::interactive_courtyard_conflicts;
    use crate::pcb::expr::item::ItemId;
    use crate::pcb::expr::ExprBoard;
    use crate::pcb::layer::{B_CRTYD, F_CRTYD};
    use crate::pcb::net_settings::NetSettings;
    let rules_path = engine.design().file(super::design::DocId::Board).with_extension("kicad_dru");
    let mut board = engine.design().pcb().clone();
    for &index in moving {
        super::pcb_item::move_footprint(&mut board.footprints[index], offset);
    }
    let file = engine.project.as_ref().map(|project| &project.file);
    let design = BoardDesignSettings::load(file, &board);
    let net_settings = NetSettings::load(file, &board.legacy);
    let connectivity = ConnectivityData::default();
    let mut expr = ExprBoard::new(&board, &design, &net_settings, &connectivity);
    let classes = combined_component_classes(&expr, &ComponentClassSettings::load(file));
    expr.set_component_classes(classes);
    let (drc, _) = DrcEngine::new(&expr, rules_path.is_file().then_some(rules_path.as_path()));
    let points = |chain: &[crate::geom::V2]| chain.iter().map(|point| [point.x, point.y]).collect::<Vec<_>>();
    let mut conflicts = Vec::new();
    for item in interactive_courtyard_conflicts(&drc, &expr, moving) {
        match item {
            ItemId::Footprint(index) if highlight_moved || !moving.contains(&(index as usize)) => {
                let outlines: Vec<Vec<[i32; 2]>> = [F_CRTYD, B_CRTYD]
                    .into_iter()
                    .flat_map(|layer| {
                        let courtyard = expr.courtyard(index as usize, layer);
                        (0..courtyard.outline_count()).map(|outline| points(courtyard.coutline(outline).cpoints())).collect::<Vec<_>>()
                    })
                    .collect();
                conflicts.push(json!({ "item": board.footprints[index as usize].uuid.to_string(), "kind": "footprint", "outlines": outlines }));
            }
            ItemId::Zone(index) => {
                let outline = expr.zone_outline(item);
                let outlines = if outline.outline_count() > 0 { vec![points(outline.coutline(0).cpoints())] } else { Vec::new() };
                conflicts.push(json!({ "item": board.zones[index as usize].uuid.to_string(), "kind": "zone", "outlines": outlines }));
            }
            _ => {}
        }
    }
    json!({ "conflicts": conflicts })
}

#[test]
#[ignore = "release: corpus boards with per-frame drag queries against fresh engines"]
fn a_drag_of_three_footprints_gives_the_conflicts_and_snaps_of_a_fresh_board_on_each_frame() {
    let boards = ["jetson-agx-thor-baseboard/jetson-agx-thor-baseboard.kicad_pcb", "openair-max/One-Air-Max.kicad_pcb"].map(|name| crate::test_ref::reference(&format!("kicad/demos/{name}")));
    let (mut frames, mut with_conflicts) = (0, 0);
    for path in &boards {
        let name = path.display();
        let engine = super::Engine::open(path).unwrap();
        let board = engine.design().pcb();
        let mut by_pads: Vec<usize> = (0..board.footprints.len()).collect();
        by_pads.sort_by_key(|&index| std::cmp::Reverse(board.footprints[index].pads.len()));
        let layer = board.layer_name(crate::pcb::layer::F_CU);
        for &index in by_pads.iter().take(3) {
            let footprint = &board.footprints[index];
            let id = footprint.uuid.to_string();
            for step in 0..32 {
                let angle = f64::from(step) * 0.7;
                let reach = 400_000.0 * f64::from(step);
                let offset = crate::geom::V2::new((reach * angle.cos()) as i32, (reach * angle.sin()) as i32);
                for highlight_moved in [true, false] {
                    let args = json!({ "items": [id], "offset": [offset.x, offset.y], "highlight_moved": highlight_moved });
                    let shown = engine.query("pcb.courtyard_conflicts", &args).unwrap();
                    assert_eq!(shown, conflicts_on_a_fresh_board(&engine, &[index], offset, highlight_moved), "{name} {id} step {step}");
                    with_conflicts += usize::from(!shown["conflicts"].as_array().unwrap().is_empty());
                }
                let cursor = footprint.pos + offset;
                for use_grid in [true, false] {
                    let args = json!({
                        "point": [cursor.x, cursor.y], "layers": [layer], "pixel": 20_000.0, "grid": [500_000, 500_000],
                        "use_grid": use_grid, "magnetic_pads": true, "magnetic_tracks": true, "skip": [id],
                    });
                    assert_eq!(engine.query("board.snap", &args).unwrap(), super::snap_board(board, &args).unwrap(), "{name} {id} step {step} grid {use_grid}");
                }
                frames += 1;
            }
        }
    }
    assert_eq!(frames, 96 * boards.len());
    assert!(with_conflicts > 0, "the drags cross other courtyards");
}
