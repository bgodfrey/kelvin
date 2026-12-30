use std::cmp::Reverse;
use std::collections::BinaryHeap;

use super::levels::{Levels, Spot};
use super::open::{Entry, Open};
use super::grid::{Grid, Window};
use super::{stamp, Field, Request, TileStore, Work, CAP, PITCH, TILE};
use crate::core::job::Job;
use crate::core::pcb_route::RouterInputs;
use crate::core::pcb_route_auto::Worlds;
use crate::core::route_critic_tests::on_disk;
use crate::kiid::Kiid;
use crate::pcb::layer::{B_CU, F_CU, PcbLayerId};
use crate::pcb::track::{BoardTrack, Track, Via};
use crate::router::pns_kicad_iface::{net_handle, BoardChange};
use crate::router::router_tool::{FieldProbe, RouterTool};
use crate::geom::seg::Seg;
use crate::geom::shape::ShapeRef;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::V2;

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % u64::from(sides)) as u32
    }
}

#[test]
fn the_bucket_open_list_gives_the_entries_in_the_order_of_one_heap() {
    for seed in 1..200u64 {
        let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let spread = [3, 700, 90_000][dice.roll(3) as usize];
        let mut open = Open::default();
        let mut model: BinaryHeap<Reverse<Entry>> = BinaryHeap::new();
        let mut floor = dice.roll(100_000);
        for _ in 0..600 {
            if dice.roll(5) < 3 {
                let priority = floor.saturating_sub(if dice.roll(8) == 0 { dice.roll(spread) } else { 0 }) + dice.roll(spread);
                let entry = Entry { priority, estimate: dice.roll(4), layer: dice.roll(32) as u8, x: dice.roll(20_000) as i32 - 10_000, y: dice.roll(3) as i32 - 1 };
                open.push(entry);
                model.push(Reverse(entry));
            } else {
                let expected = model.pop().map(|Reverse(entry)| entry);
                assert_eq!(open.pop(), expected, "seed {seed}");
                floor = expected.map_or(floor, |entry| entry.priority);
            }
        }
        while let Some(Reverse(expected)) = model.pop() {
            assert_eq!(open.pop(), Some(expected), "seed {seed}");
        }
        assert_eq!(open.pop(), None);
    }
}

fn one_cell_at_a_time(shape: &ShapeRef<'_>, corner: V2, pitch: i32, reach: i32) -> (Vec<i32>, usize) {
    let mut cells = vec![CAP; (TILE * TILE) as usize];
    let mut touched = 0;
    let bbox = shape.bbox(reach + CAP);
    for iy in 0..TILE {
        for ix in 0..TILE {
            let at = V2::new(corner.x + ix * pitch, corner.y + iy * pitch);
            let near = |value: i32, low: i32, high: i32, origin: i32| value >= (low - origin).div_euclid(pitch) && value <= (high - origin).div_euclid(pitch);
            if !(near(ix, bbox.left(), bbox.right(), corner.x) && near(iy, bbox.top(), bbox.bottom(), corner.y)) {
                continue;
            }
            let mut actual = 0;
            if shape.collide_seg(&Seg::new(at, at), reach + CAP, Some(&mut actual), None) {
                let cell = &mut cells[(iy * TILE + ix) as usize];
                *cell = (*cell).min(actual - reach);
                touched += 1;
            }
        }
    }
    (cells, touched)
}

fn same_as_one_cell_at_a_time(shape: &ShapeRef<'_>, corner: V2, pitch: i32, reach: i32, what: &str) -> usize {
    let mut cells = vec![CAP; (TILE * TILE) as usize];
    let touched = stamp(&mut cells, corner, pitch, shape, reach);
    let (expected, expected_touched) = one_cell_at_a_time(shape, corner, pitch, reach);
    assert_eq!((cells, touched), (expected, expected_touched), "{what}");
    touched
}

#[test]
fn an_arc_stamp_is_the_distance_of_every_cell_to_the_arc() {
    let mut dice = Dice(0x2545_f491_4f6c_dd1d);
    let mut touched = 0;
    for trial in 0..500 {
        let mut point = |sides: u32| V2::new(dice.roll(sides) as i32 - sides as i32 / 2, dice.roll(sides) as i32 - sides as i32 / 2);
        let sides = [200_000, 2_000_000, 20_000_000][trial % 3];
        let (start, mid, end) = (point(sides), point(sides), point(sides));
        let end = if trial % 17 == 0 { start } else if trial % 11 == 0 { V2::new(start.x + 3_000, start.y) } else { end };
        let mid = if trial % 13 == 0 { V2::new((start.x + end.x) / 2, (start.y + end.y) / 2 + 1) } else { mid };
        let arc = ShapeArc::new(start, mid, end, [0, 100_000, 800_000][dice.roll(3) as usize]);
        let near = [start, mid, end][dice.roll(3) as usize];
        let corner = V2::new(near.x - dice.roll(1_600_000) as i32, near.y - dice.roll(1_600_000) as i32);
        let reach = dice.roll(600_000) as i32;
        touched += same_as_one_cell_at_a_time(&ShapeRef::Arc(&arc), corner, 50_000, reach, &format!("trial {trial}: {arc:?} {corner:?} {reach}"));
    }
    assert!(touched > 15_000, "{touched}");
}

#[test]
fn the_levels_of_the_neck_search_give_the_spots_in_the_order_of_one_heap() {
    for seed in 1..300u64 {
        let mut dice = Dice(seed.wrapping_mul(0xd6e8_feb8_6659_fd93));
        let mut open = Levels::default();
        let mut model: BinaryHeap<Reverse<(u32, u32, Spot)>> = BinaryHeap::new();
        let start = (dice.roll(5), 0, (dice.roll(3) as u8, 0, 0));
        open.push(start.0, start.1, start.2);
        model.push(Reverse(start));
        let mut pushed = 1;
        loop {
            let expected = model.pop().map(|Reverse(entry)| entry);
            assert_eq!(open.pop(), expected, "seed {seed}");
            let Some((worst, steps, _)) = expected else { break };
            for _ in 0..dice.roll(4) {
                if pushed < 500 {
                    let worse = worst + if dice.roll(4) == 0 { dice.roll(4) } else { 0 };
                    let spot = (dice.roll(3) as u8, dice.roll(40) as i32 - 20, dice.roll(40) as i32 - 20);
                    open.push(worse, steps + 1, spot);
                    model.push(Reverse((worse, steps + 1, spot)));
                    pushed += 1;
                }
            }
        }
    }
}

const SPOT: i32 = 1_000_000;

fn pads(seed: u64) -> String {
    let mut dice = Dice(seed);
    (0..30)
        .map(|index| {
            let (x, y) = (90 + dice.roll(30), 90 + dice.roll(30));
            format!(
                "(footprint \"P\" (layer \"F.Cu\") (uuid \"cccccccc-0001-4000-8000-{index:012}\") (at {x} {y}) (pad \"1\" smd rect (at 0 0) (size 0.4 0.4) (layers \"F.Cu\") (net \"N{}\") (uuid \"cccccccc-0002-4000-8000-{index:012}\"))) ",
                index % 6
            )
        })
        .collect()
}

fn walked(dice: &mut Dice, net: i32) -> BoardChange {
    let at = |dice: &mut Dice| V2::new((90 + dice.roll(30) as i32) * SPOT, (90 + dice.roll(30) as i32) * SPOT);
    let start = at(dice);
    if dice.roll(4) == 0 {
        let mut via = Via::new();
        (via.pos, via.net, via.uuid) = (start, net, Kiid::random());
        let stack = via.padstack.copper_layer_mut(F_CU);
        stack.shape.size = V2::new(600_000, 600_000);
        via.padstack.drill.size = V2::new(300_000, 300_000);
        return BoardChange::Add { item: BoardTrack::Via(via), group: None };
    }
    let end = V2::new(start.x + (dice.roll(9) as i32 - 4) * SPOT, start.y + (dice.roll(9) as i32 - 4) * SPOT);
    segment(start, end, net, if dice.roll(2) == 0 { F_CU } else { B_CU })
}

fn segment(start: V2, end: V2, net: i32, layer: PcbLayerId) -> BoardChange {
    let track = Track { start, mid: None, end, width: 200_000, layer, has_solder_mask: false, local_solder_mask_margin: None, net, locked: false, uuid: Kiid::random() };
    BoardChange::Add { item: BoardTrack::Track(track), group: None }
}

fn lay(worlds: &mut Worlds, change: BoardChange) {
    let mut kept = worlds.kept.clone();
    kept.push(change);
    worlds.reset(kept).unwrap();
}

fn tile_of(tool: &mut RouterTool, store: &mut TileStore, reuse: bool, net: i32, probe: FieldProbe, corner: V2) -> (Box<[i32]>, usize) {
    probe_tile(tool, store, reuse, net, probe, corner, None)
}

fn probe_tile(tool: &mut RouterTool, store: &mut TileStore, reuse: bool, net: i32, probe: FieldProbe, corner: V2, own: Option<super::Own<'_>>) -> (Box<[i32]>, usize) {
    let job = Job::default();
    let no_via = |_: V2| false;
    let at_end = |_: V2| false;
    let request = Request { retry_max: None, keepouts:None, experiment: Default::default(), directions: None, plane:None, job: &job, no_via: &no_via, net: net_handle(net), partner: None, from: corner, to: corner, source: vec![F_CU], target: vec![F_CU], layers: vec![F_CU, B_CU], width: 200_000, diameter: 600_000, drill: 300_000, vias: true, via_cost: 0, at_end: &at_end, own, area: None, allows: None, bias: None, guard: None };
    let radius = match probe {
        FieldProbe::Track { width, .. } => width / 2,
        FieldProbe::Via { diameter, .. } | FieldProbe::Blind { diameter, .. } => diameter / 2,
    };
    let window = Window { min_x: 0, max_x: TILE - 1, min_y: 0, max_y: TILE - 1 };
    let clearance = tool.max_clearance().max(tool.hole_to_hole_min());
    let mut field = Field { clearance, tool, request: &request, pitch: PITCH, tiles: Vec::new(), track_grid: Grid::new(window, 2), via_grid: Grid::new(window, 1), via_tiles: Vec::new(), allowed_grid: Grid::new(window, 1), allowed_tiles: Vec::new(), closed: &[], store, reuse, counted: reuse, reads: Vec::new(), asked: Vec::new(), work: Work::default() };
    let cells = field.board_tile(probe, 0, 0, radius);
    (cells, field.work.tile_hits)
}

fn spots(dice: &mut Dice, count: usize) -> Vec<(i32, FieldProbe, V2)> {
    (0..count)
        .map(|_| {
            let probe = match dice.roll(3) {
                0 => FieldProbe::Via { diameter: 600_000, drill: 300_000 },
                1 => FieldProbe::Track { layer: B_CU, width: 250_000 },
                _ => FieldProbe::Track { layer: F_CU, width: 150_000 },
            };
            let corner = V2::new((91 + dice.roll(27) as i32) * SPOT, (91 + dice.roll(27) as i32) * SPOT);
            (1 + dice.roll(6) as i32, probe, corner)
        })
        .collect()
}

#[test]
fn a_cached_tile_equals_a_fresh_tile_after_any_sequence_of_commits_rips_and_resets() {
    let project = r#"{"meta":{"filename":"b.kicad_pro","version":3},"net_settings":{"classes":[{"name":"Default","clearance":0.3,"track_width":0.2,"via_diameter":0.6,"via_drill":0.3,"priority":2147483647}],"meta":{"version":4}}}"#;
    let (engine, _) = on_disk("tile-cache", &pads(7), "", project);
    let board = engine.design().pcb();
    let inputs = RouterInputs::of(engine.design(), engine.project.as_ref(), None, None);
    let job = Job::default();
    let mut worlds = Worlds::new(inputs.build(board).unwrap(), &inputs, board.clone(), &job);
    let mut store = TileStore::default();
    let corner = V2::new(60 * SPOT, 60 * SPOT);
    let probe = FieldProbe::Track { layer: F_CU, width: 200_000 };
    let clearance = worlds.tool.max_clearance().max(worlds.tool.hole_to_hole_min());
    let edge = corner.x - clearance - CAP - 200_000 + 500;
    tile_of(&mut worlds.tool, &mut store, true, 1, probe, corner);
    lay(&mut worlds, segment(V2::new(edge, corner.y), V2::new(edge, corner.y + TILE * PITCH), 2, F_CU));
    store.sync(board, &worlds.kept, true);
    let (cached, hits) = tile_of(&mut worlds.tool, &mut store, true, 1, probe, corner);
    assert_eq!(hits, 0, "a track 500 nm inside the invalidation boundary must evict this tile");
    assert_eq!(cached, tile_of(&mut worlds.tool, &mut store, false, 1, probe, corner).0);
    lay(&mut worlds, segment(V2::new(110 * SPOT, 110 * SPOT), V2::new(112 * SPOT, 110 * SPOT), 2, F_CU));
    store.sync(board, &worlds.kept, false);
    assert_eq!(tile_of(&mut worlds.tool, &mut store, true, 1, probe, corner).1, 0, "with rules that read places, any laid copper drops every tile");
    let area = r#" (zone (net 0) (net_name "") (layers "F.Cu" "B.Cu") (uuid "cccccccc-0003-4000-8000-000000000000") (name "keep") (hatch edge 0.5) (keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed)) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy 97 97) (xy 111 97) (xy 111 111) (xy 97 111))))"#;
    let rule = "(version 1)\n(rule \"keep\" (condition \"A.insideArea('keep')\") (constraint clearance (min 1mm)))\n";
    let (placed, _) = on_disk("tile-cache-places", &(pads(7) + area), rule, project);
    for (engine, class_only, seed) in [(&engine, true, 1), (&engine, true, 2), (&engine, true, 3), (&placed, false, 1), (&placed, false, 2)] {
        let board = engine.design().pcb();
        let inputs = RouterInputs::of(engine.design(), engine.project.as_ref(), None, None);
        let mut dice = Dice(0x9e37_79b9_7f4a_7c15u64.wrapping_mul(seed));
        let mut worlds = Worlds::new(inputs.build(board).unwrap(), &inputs, board.clone(), &job);
        assert_eq!(worlds.tool.clearances_read_only_item_classes(), class_only);
        let mut store = TileStore::default();
        let tiles = spots(&mut dice, 20);
        for step in 0..60 {
            match dice.roll(8) {
                0 if !worlds.kept.is_empty() => {
                    let rest = worlds.kept[..dice.roll(worlds.kept.len() as u32) as usize].to_vec();
                    worlds.reset(rest).unwrap();
                }
                1 if !worlds.kept.is_empty() => {
                    let mut rest = worlds.kept.clone();
                    rest.remove(dice.roll(rest.len() as u32) as usize);
                    worlds.reset(rest).unwrap();
                }
                2 | 3 => {
                    let (net, probe, corner) = tiles[dice.roll(tiles.len() as u32) as usize];
                    let radius = match probe {
                        FieldProbe::Track { width, .. } => width / 2,
                        FieldProbe::Via { diameter, .. } | FieldProbe::Blind { diameter, .. } => diameter / 2,
                    };
                    let layer = match probe {
                        FieldProbe::Track { layer, .. } => layer,
                        FieldProbe::Via { .. } | FieldProbe::Blind { .. } => F_CU,
                    };
                    let edge = corner.x - (radius + 300_000 + CAP - 500) - 100_000;
                    let other = 1 + net % 6;
                    lay(&mut worlds, segment(V2::new(edge, corner.y), V2::new(edge, corner.y + TILE * PITCH), other, layer));
                }
                _ => {
                    let net = 1 + dice.roll(6) as i32;
                    lay(&mut worlds, walked(&mut dice, net));
                }
            }
            for again in [false, true] {
                store.sync(board, &worlds.kept, class_only);
                for (index, &(net, probe, corner)) in tiles.iter().enumerate() {
                    let (kept, hits) = tile_of(&mut worlds.tool, &mut store, true, net, probe, corner);
                    let (fresh, _) = tile_of(&mut worlds.tool, &mut store, false, net, probe, corner);
                    assert_eq!(kept, fresh, "seed {seed} step {step} tile {index} class only {class_only}");
                    assert!(hits == 1 || !again, "seed {seed} step {step} tile {index} is not kept");
                }
            }
        }
    }
}

#[test]
fn a_remote_wider_track_changes_the_cached_same_net_exemption_at_the_source() {
    let (engine, _) = on_disk("tile-own-width", &pads(5), "", "{}");
    let board = engine.design().pcb();
    let inputs = RouterInputs::of(engine.design(), engine.project.as_ref(), None, None);
    let job = Job::default();
    let mut worlds = Worlds::new(inputs.build(board).unwrap(), &inputs, board.clone(), &job);
    let mut store = TileStore::default();
    let corner = V2::new(60 * SPOT, 60 * SPOT);
    let ends = [corner, V2::new(65 * SPOT, corner.y)];
    let probe = FieldProbe::Track { layer: F_CU, width: 200_000 };
    let mut ask = |worlds: &mut Worlds, reuse| {
        store.sync(board, &worlds.kept, true);
        let own = super::OwnEnds::of(board, &worlds.kept, 1, ends, [None; 2], 200_000, 200_000, 400_000).unwrap();
        let free = |at| own.free(at);
        probe_tile(&mut worlds.tool, &mut store, reuse, 1, probe, corner, Some(own.probe(&free)))
    };
    lay(&mut worlds, segment(corner, ends[1], 1, F_CU));
    let (before, _) = ask(&mut worlds, true);
    assert_eq!(ask(&mut worlds, true).1, 1);
    let mut remote = segment(V2::new(80 * SPOT, corner.y), V2::new(81 * SPOT, corner.y), 1, F_CU);
    let BoardChange::Add { item: BoardTrack::Track(track), .. } = &mut remote else { unreachable!() };
    track.width = 2 * SPOT;
    lay(&mut worlds, remote);
    let (cached, hits) = ask(&mut worlds, true);
    let (fresh, _) = ask(&mut worlds, false);
    let cell = (800_000 / PITCH) as usize;
    assert!(before[cell] < CAP);
    assert_eq!(fresh[cell], CAP);
    assert_eq!(cached[cell], fresh[cell], "stale source exemption at 0.8 mm");
    assert_eq!(cached, fresh);
    assert_eq!(hits, 0);
    assert_eq!(ask(&mut worlds, true).1, 1);
    worlds.reset(worlds.kept[..1].to_vec()).unwrap();
    assert_eq!(ask(&mut worlds, true), (before, 1));
}

#[test]
fn simple_polygon_stamps_match_every_point_and_touch_on_both_pitches_and_refinement() {
    use crate::geom::shape_line_chain::ShapeLineChain;
    use crate::geom::shape_simple::ShapeSimple;

    let mut dice = Dice(0xb127_3590_a322_0da7);
    for trial in 0..400 {
        let pitch = [50_000, 25_000, 6_000, 600, 60, 6, 1][trial % 7];
        let corner = if trial % 4 == 1 { V2::new(2_100_000_000, -2_100_000_000) } else { V2::new(-100_000_003, 80_000_011) };
        let reach = if trial % 3 == 0 { 40_000 } else { dice.roll(400_000) as i32 };
        let mut points = vec![V2::new(100_000, 100_000), V2::new(700_000, 100_000), V2::new(700_000, 600_000), V2::new(100_000, 600_000)];
        if trial % 5 != 0 {
            points = (0..3 + dice.roll(25)).map(|_| {
                let axis = |n: u32| (n as i32 - 12) * pitch;
                V2::new(axis(dice.roll(57)) + dice.roll(3) as i32, axis(dice.roll(57)))
            }).collect();
        }
        if trial % 11 == 1 { points.reverse(); }
        if trial % 13 == 2 { points.push(points[0]); }
        if trial % 17 == 3 { points[0].x = 8_000_001; }
        for p in &mut points { *p = *p + corner; }
        let polygon = ShapeSimple::from_line_chain(&ShapeLineChain::from_points(&points, true));
        let shape = ShapeRef::Simple(&polygon);
        let (mut expected, count) = one_cell_at_a_time(&shape, corner, pitch, reach);
        let mut cells = vec![CAP; (TILE * TILE) as usize];
        for i in (0..cells.len()).step_by(3) {
            cells[i] = -500_000;
            expected[i] = expected[i].min(cells[i]);
        }
        assert_eq!(stamp(&mut cells, corner, pitch, &shape, reach), count, "trial {trial}");
        assert_eq!(cells, expected, "trial {trial}");
        if trial == 0 {
            assert_eq!(count, 195);
        }
    }
    let arc = ShapeArc::new(V2::ZERO, V2::new(500_000, 500_000), V2::new(1_000_000, 0), 0);
    let polygon = ShapeSimple::from_line_chain(&ShapeLineChain::from_arc(&arc, true, Some(5_000)));
    same_as_one_cell_at_a_time(&ShapeRef::Simple(&polygon), V2::ZERO, 25_000, 100_000, "arc outline");
}

#[test]
fn a_length_retry_accounts_for_the_via_back_to_the_target_layer() {
    let mut cap = super::cap::LengthCap::new(1_050_000, PITCH, vec![0, 300], &[true, false], (15, 0));
    assert_eq!(cap.settle((0, 0, 0), super::START), 0);
    assert_eq!(cap.settle((0, 1, 0), 0), 100);
    assert_eq!(cap.settle((1, 1, 0), 8), 400);
    assert_eq!(cap.settle((1, 2, 1), 1), 541);
    assert!(cap.fits(295, (0, 0, 5), (0, 1, 5)));
    assert!(!cap.fits(296, (0, 0, 5), (0, 1, 5)));
    assert!(!cap.fits(0, (0, 0, 0), (1, 0, 0)));
    assert!(cap.fits(0, (1, 3, 0), (0, 3, 0)));
}
