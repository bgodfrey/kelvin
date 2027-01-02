use std::collections::BTreeMap;

use super::{Entry, Plan, Spec, written};
use crate::ax::review::ground_named;
use crate::core::pcb_escape::outline::point_to_segment;
use crate::geom::V2;
use crate::pcb::drc::describe::track_length;
use crate::pcb::track::{BoardTrack, Track};

#[derive(Clone, Copy, Default, Eq, PartialEq, Ord, PartialOrd)]
pub(super) struct Quality {
    wrong_width: i64,
    unsupported: i64,
    uneven_vias: usize,
    worst_skew: i64,
    total_skew: i64,
    uncoupled: i64,
}

#[derive(Default)]
struct Leg<'a> {
    tracks: Vec<&'a Track>,
    length: i64,
    vias: usize,
}

fn beside(track: &Track, at: V2, mate: &[&Track], gap: i32) -> bool {
    mate.iter().any(|other| {
        if other.layer != track.layer {
            return false;
        }
        let pitch = (f64::from(track.width) + f64::from(other.width)) / 2.0 + f64::from(gap);
        let distance = point_to_segment(at, other.start, other.end);
        (distance - pitch).abs() <= 50_000.0
    })
}

pub(super) fn measure(plan: &Plan, spec: &mut Spec, log: &[Entry]) -> Quality {
    let mut quality = Quality::default();
    let mut legs = BTreeMap::<i32, Leg>::new();
    for item in log.iter().flat_map(|entry| entry.changes.iter().filter_map(written)) {
        let net = item.net();
        if spec.net(net).is_none_or(|n| n.partner.is_none()) {
            continue;
        }
        let leg = legs.entry(net).or_default();
        match item {
            BoardTrack::Track(track) => {
                leg.length += track_length(track).round() as i64;
                leg.tracks.push(track);
            }
            BoardTrack::Via(_) => leg.vias += 1,
        }
    }
    for (&net, leg) in &legs {
        let Some(partner) = spec.net(net).and_then(|n| n.partner) else { continue };
        let Some(mate) = legs.get(&partner) else { continue };
        if net < partner {
            quality.uneven_vias += leg.vias.abs_diff(mate.vias);
            let skew = (leg.length - mate.length).abs();
            quality.worst_skew = quality.worst_skew.max(skew);
            quality.total_skew += skew;
        }
        for track in &leg.tracks {
            let sizes = spec.sizes(net, track.layer, track.start);
            let length = track_length(track);
            let width = plan.net_intent(net).map_or(sizes.width, |intent| intent.width(sizes.width));
            if track.width != width {
                quality.wrong_width += length.round() as i64;
            }
            let steps = (length / 250_000.0).ceil() as i64;
            for i in 0..steps {
                let sample = |a: i32, b: i32| (i64::from(a) + (i64::from(b) - i64::from(a)) * (2 * i + 1) / (2 * steps)) as i32;
                let at = V2::new(sample(track.start.x, track.end.x), sample(track.start.y, track.end.y));
                let portion = (length / steps as f64).round() as i64;
                if plan.plane_cost {
                    let reference = plan.map.reference(track.layer, at);
                    if reference < 0 || reference > 0 && !ground_named(&plan.net_names[reference as usize]) {
                        quality.unsupported += portion;
                    }
                }
                if !beside(track, at, &mate.tracks, sizes.pair_gap.unwrap_or(sizes.clearance)) {
                    quality.uncoupled += portion;
                }
            }
        }
    }
    quality
}
