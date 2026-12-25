use serde_json::json;

use super::pcb_tests::{board_with_project, call};
use super::*;
use crate::pcb::track::BoardTrack;

const SEED: u64 = 0x5eed_2026_1220;
const RUNS: u64 = 2;
const STEPS: usize = 80;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, count: usize) -> usize {
        (self.next() % count as u64) as usize
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }

    fn mm(&mut self, low: i32, high: i32) -> f64 {
        f64::from(low) + self.below((high - low + 1) as usize) as f64
    }
}

struct Run {
    engine: Engine,
    rng: Rng,
    next_id: u64,
    pending: Vec<String>,
    t_zones: usize,
}

impl Run {
    fn id(&mut self) -> String {
        self.next_id += 1;
        format!("dddddddd-0000-4000-8000-{:012x}", self.next_id)
    }

    fn net(&mut self) -> &'static str {
        ["N1", "N1", "N2", "N3"][self.rng.below(4)]
    }

    fn live(&self) -> Vec<String> {
        let board = self.engine.design().pcb();
        let mut ids: Vec<String> = board.tracks.iter().map(|track| track.uuid().to_string()).collect();
        ids.extend(board.footprints.iter().map(|footprint| footprint.uuid.to_string()));
        ids.extend(board.zones.iter().filter(|zone| !zone.is_teardrop_area()).map(|zone| zone.uuid.to_string()));
        ids.extend(board.drawings.iter().map(|drawing| drawing.uuid().to_string()));
        ids.extend(self.pending.iter().cloned());
        ids
    }

    fn pick(&mut self) -> Option<String> {
        let live = self.live();
        (!live.is_empty()).then(|| live[self.rng.below(live.len())].clone())
    }

    fn lattice(&mut self) -> (f64, f64) {
        (self.rng.mm(8, 16), self.rng.mm(8, 16))
    }

    fn near_existing(&mut self) -> (f64, f64) {
        let board = self.engine.design().pcb();
        let mut points: Vec<(f64, f64)> = Vec::new();
        for track in &board.tracks {
            match track {
                BoardTrack::Track(track) => {
                    let (a, b) = ((track.start.x as f64 / 1e6, track.start.y as f64 / 1e6), (track.end.x as f64 / 1e6, track.end.y as f64 / 1e6));
                    points.push(a);
                    points.push(b);
                    points.push(((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0));
                }
                BoardTrack::Via(via) => points.push((via.pos.x as f64 / 1e6, via.pos.y as f64 / 1e6)),
            }
        }
        for footprint in &board.footprints {
            points.push((footprint.pos.x as f64 / 1e6, footprint.pos.y as f64 / 1e6));
        }
        if points.is_empty() {
            return self.lattice();
        }
        let (x, y) = points[self.rng.below(points.len())];
        (x.clamp(1.0, 30.0), y.clamp(1.0, 30.0))
    }

    fn beside_existing(&mut self) -> (f64, f64) {
        let (x, y) = self.near_existing();
        let jitter = |rng: &mut Rng| [-0.9, -0.6, -0.3, 0.0, 0.3, 0.6, 0.9][rng.below(7)];
        (x + jitter(&mut self.rng), y + jitter(&mut self.rng))
    }

    fn zone_text(&mut self, body: &str, rect: (f64, f64, f64, f64)) -> String {
        let id = self.id();
        let (x, y, w, h) = rect;
        format!("(zone (net 0) (net_name \"\") (layers \"F.Cu\") (uuid \"{id}\") {body} (polygon (pts (xy {x} {y}) (xy {} {y}) (xy {} {}) (xy {x} {}))))", x + w, x + w, y + h, y + h)
    }

    fn add_text(&mut self) -> String {
        let id = self.id();
        self.pending.push(id.clone());
        match self.rng.below(100) {
            0..=54 => {
                let (x, y) = if self.rng.chance(75) { self.near_existing() } else { self.lattice() };
                let net = self.net();
                let length = self.rng.mm(2, 4) * if self.rng.chance(50) { 1.0 } else { -1.0 };
                let (dx, dy) = [(1.0, 0.0), (0.0, 1.0), (1.0, 1.0), (1.0, -1.0)][self.rng.below(4)];
                let width = if self.rng.chance(50) { 0.4 } else { 0.2 };
                format!("(segment (start {x} {y}) (end {} {}) (width {width}) (layer \"F.Cu\") (net \"{net}\") (uuid \"{id}\"))", x + length * dx, y + length * dy)
            }
            55..=62 => {
                let (x, y) = if self.rng.chance(75) { self.beside_existing() } else { self.lattice() };
                let net = self.net();
                format!("(via (at {x} {y}) (size 1) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net \"{net}\") (uuid \"{id}\"))")
            }
            63..=72 => {
                let (x, y) = if self.rng.chance(75) { self.beside_existing() } else { self.lattice() };
                let net = self.net();
                let (shape, size) = if self.rng.chance(50) { ("circle", "0.9 0.9") } else { ("rect", "2 2") };
                let (property_a, property_b, pad) = (self.id(), self.id(), self.id());
                format!(
                    "(footprint \"R\" (layer \"F.Cu\") (uuid \"{id}\") (at {x} {y}) (property \"Reference\" \"R{}\" (at 0 -2 0) (layer \"F.Fab\") (uuid \"{property_a}\") (effects (font (size 1 1) (thickness 0.15)))) (property \"Value\" \"1k\" (at 0 2 0) (layer \"F.Fab\") (uuid \"{property_b}\") (effects (font (size 1 1) (thickness 0.15)))) (pad \"1\" smd {shape} (at 0 0) (size {size}) (layers \"F.Cu\" \"F.Mask\") (net \"{net}\") (uuid \"{pad}\")))",
                    self.next_id
                )
            }
            73..=79 => {
                let (x, y) = self.beside_existing();
                let (w, h) = (self.rng.mm(1, 4), self.rng.mm(1, 4));
                self.zone_text("(hatch edge 0.5) (keepout (tracks not_allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed))", (x, y, w, h))
            }
            _ => {
                let (x, y) = self.beside_existing();
                let length = self.rng.mm(3, 10);
                let layer = if self.rng.chance(70) { "Edge.Cuts" } else { "Margin" };
                format!("(gr_line (start {x} {y}) (end {} {y}) (stroke (width 0.1) (type default)) (layer \"{layer}\") (uuid \"{id}\"))", x + length)
            }
        }
    }

    fn operation(&mut self) -> Option<(String, Call)> {
        let delta = |rng: &mut Rng| [-2.0, -1.0, -0.5, 0.5, 1.0, 2.0][rng.below(6)];
        match self.rng.below(100) {
            0..=51 => Some(("add".to_string(), call("item.add", json!({ "document": "b.kicad_pcb", "text": self.add_text() })))),
            52..=71 => match self.pick() {
                Some(id) => {
                    let (dx, dy) = (delta(&mut self.rng), if self.rng.chance(50) { 0.0 } else { delta(&mut self.rng) });
                    Some((format!("move {id}"), call("item.move", json!({ "ids": [id], "dx": (dx * 1e6) as i64, "dy": (dy * 1e6) as i64 }))))
                }
                None => None,
            },
            72..=83 => match self.pick() {
                Some(id) => {
                    self.pending.retain(|pending| *pending != id);
                    Some((format!("delete {id}"), call("item.delete", json!({ "ids": [id] }))))
                }
                None => None,
            },
            84..=86 => Some(("unfill".to_string(), call("zone.unfill", json!({})))),
            87..=89 => Some(("fill".to_string(), call("zone.fill", json!({})))),
            90..=93 => match self.pick() {
                Some(id) => Some((format!("lock {id}"), call("item.set", json!({ "id": id, "property": "locked", "value": self.rng.chance(50) })))),
                None => None,
            },
            94..=96 => Some(("t on".to_string(), call("board.edit_teardrops", json!({ "action": "add", "vias": false, "smd_pads": false, "pth_pads": false, "track_to_track": false, "t_junctions": true })))),
            97 => Some(("t off".to_string(), call("board.edit_teardrops", json!({ "action": "remove_all" })))),
            _ => {
                let texts = ["(version 1)\n", "(version 1)\n(rule \"wide\" (constraint edge_clearance (min 0.7mm)))\n", "(version 1)\n(rule \"far\" (constraint clearance (min 0.6mm)))\n"];
                let text = texts[self.rng.below(3)];
                Some(("rules".to_string(), call("drc_rules.set", json!({ "text": text }))))
            }
        }
    }
}

fn full_rebuild(engine: &Engine) -> crate::pcb::board::Board {
    let mut rebuilt = engine.design().pcb().clone();
    let project = engine.project.as_ref().map_or_else(|| crate::project::project_file::ProjectFile::parse("{}").unwrap(), |project| project.file.clone());
    let rules = engine.design().rules_source();
    let other_ids = super::pcb_teardrops::foreign_ids(engine.design().reader_ids(DocId::Board), engine.design().pcb());
    crate::pcb::zone_fill::update_board_teardrops(&mut rebuilt, std::path::Path::new("none.kicad_pcb"), &project, rules.text, &rules.name, &other_ids).expect("the rules compile");
    super::pcb_teardrops::free_teardrop_ids(&mut rebuilt, other_ids);
    rebuilt
}

fn saved(board: &crate::pcb::board::Board, drop_fills: bool) -> String {
    let mut board = board.clone();
    if drop_fills {
        for zone in board.zones.iter_mut().filter(|zone| zone.is_teardrop_area()) {
            zone.un_fill();
        }
    }
    crate::pcb::write_board(&board)
}

fn assert_equals_a_full_rebuild(engine: &Engine, seed: u64, step: usize, what: &str, drop_fills: bool) {
    let (now, expected) = (saved(engine.design().pcb(), drop_fills), saved(&full_rebuild(engine), drop_fills));
    if now != expected {
        let (a, b): (Vec<&str>, Vec<&str>) = (now.lines().collect(), expected.lines().collect());
        let at = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
        let window = |lines: &[&str]| lines.iter().skip(at.saturating_sub(6)).take(14).copied().collect::<Vec<_>>().join("\n");
        panic!("seed {seed} step {step} after {what}: the saved boards differ at line {at} ({} and {} lines)\nincremental:\n{}\nrebuild:\n{}", a.len(), b.len(), window(&a), window(&b));
    }
}

fn run_one(seed: u64) -> (usize, usize) {
    let mut run = Run { engine: board_with_project(&format!("teardrop-property-{seed}"), ""), rng: Rng(seed | 1), next_id: 0x1000, pending: Vec::new(), t_zones: 0 };
    run.engine.apply_batch(&[call("board.edit_teardrops", json!({ "action": "add", "vias": false, "smd_pads": false, "pth_pads": false, "track_to_track": false, "t_junctions": true }))]).unwrap();
    let mut changed = 0;
    let mut filler_state = false;
    for step in 0..STEPS {
        run.pending.clear();
        let count = if run.rng.chance(25) { 3 } else if run.rng.chance(40) { 2 } else { 1 };
        let operations: Vec<(String, Call)> = (0..count).filter_map(|_| run.operation()).collect();
        if operations.is_empty() {
            continue;
        }
        let label = operations.iter().map(|(label, _)| label.clone()).collect::<Vec<_>>().join(" + ");
        let last_fills = operations.last().is_some_and(|(label, _)| label == "fill" || label == "unfill");
        let before = saved(run.engine.design().pcb(), false);
        if run.engine.undo_depth() > 0 && run.rng.chance(8) {
            run.engine.undo().unwrap_or_else(|| panic!("seed {seed} step {step}: undo found nothing to undo"));
            filler_state = true;
            assert_equals_a_full_rebuild(&run.engine, seed, step, "undo", true);
        } else {
            let batch: Vec<Call> = operations.into_iter().map(|(_, call)| call).collect();
            if run.engine.apply_batch(&batch).is_ok() {
                filler_state = last_fills;
            }
            assert_equals_a_full_rebuild(&run.engine, seed, step, &label, filler_state);
        }
        changed += usize::from(before != saved(run.engine.design().pcb(), false));
        run.t_zones += run.engine.design().pcb().zones.iter().filter(|zone| zone.is_teardrop_area() && zone.is_on_copper_layer()).count();
    }
    (changed, run.t_zones)
}

#[test]
fn the_t_junction_fillets_after_random_edit_sequences_are_the_bytes_of_a_full_rebuild() {
    let (mut changed, mut fillets) = (0, 0);
    for run in 1..=RUNS {
        let (c, f) = run_one(SEED.wrapping_add(run * 0x9e37_79b9));
        changed += c;
        fillets += f;
    }
    let steps = RUNS as usize * STEPS;
    assert!(changed >= steps / 2, "the edits changed the board in {changed} of {steps} steps");
    assert!(fillets >= steps / 2, "the boards held {fillets} fillets over {steps} steps");
}
