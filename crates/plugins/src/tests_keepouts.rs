use kelvin_engine::core::Engine;

use super::{Mode, go, project, value};

const SPEC: &str = r##"return kelvin.build({
  parts: [{ref: "R1", pick: "res 10k 0603"}, {ref: "R2", pick: "res 1k 0603"}],
  board: {place: "auto", size_mm: [20, 20], keepouts: [{name: "ANT", box_mm: [100, 100, 120, 108], layers: ["F.Cu", "B.Cu"], forbids: ["tracks", "vias", "pads", "copperpour", "footprints"]}]},
})"##;

fn centres_below(engine: &Engine, y: i32) -> bool {
    let footprints = &engine.design().pcb().footprints;
    footprints.len() == 2 && footprints.iter().all(|footprint| footprint.pos.y > y)
}

#[test]
fn auto_placement_does_not_put_a_part_where_no_track_may_run() {
    let (_dir, mut engine) = project("keepout-tracks");
    let reply = value(go(&mut engine, &SPEC.replace(r#""vias", "pads", "copperpour", "footprints""#, r#""vias""#), Mode::Apply));
    assert!(centres_below(&engine, 108_000_000), "{reply}");
}
