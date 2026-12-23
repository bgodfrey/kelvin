use std::hash::{DefaultHasher, Hash, Hasher};

use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::track::BoardTrack;

pub(super) fn fingerprint(board: &Board) -> u64 {
    let mut h = DefaultHasher::new();
    for track in board.tracks.iter() {
        match track {
            BoardTrack::Track(t) => (t.start.x, t.start.y, t.end.x, t.end.y, t.mid.map(|mid| (mid.x, mid.y)), t.width, t.layer.0, t.net).hash(&mut h),
            BoardTrack::Via(v) => {
                (v.pos.x, v.pos.y, v.net).hash(&mut h);
                format!("{:?}", v.padstack).hash(&mut h);
            }
        }
    }
    for footprint in &board.footprints {
        footprint.reference().hash(&mut h);
        for pad in &footprint.pads {
            (&pad.number, pad.pos.x, pad.pos.y, pad.net).hash(&mut h);
            format!("{:?}", pad.padstack).hash(&mut h);
        }
    }
    for zone in &board.zones {
        (zone.net, zone.is_filled, zone.is_rule_area).hash(&mut h);
        for (layer, fill) in &zone.fills {
            layer.0.hash(&mut h);
            for outline in &fill.outlines {
                for at in &outline.points {
                    (at.x, at.y).hash(&mut h);
                }
            }
        }
    }
    h.finish()
}

pub(super) fn unfilled_zones(board: &Board) -> usize {
    board.zones.iter().filter(|zone| !zone.is_rule_area && zone.layers.seq().iter().any(|layer| layer.is_copper()) && !zone.is_filled).count()
}
