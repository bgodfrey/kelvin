use crate::ax::geometry::arc_points;
use crate::pcb::drc::describe::track_length;

use super::*;

fn attached(board: &Board, glob: &Glob) -> HashMap<i32, Vec<Box2I>> {
    let mut pads: HashMap<i32, Vec<Box2I>> = HashMap::new();
    for footprint in board.footprints.iter().filter(|footprint| glob.matches(footprint.reference())) {
        for pad in footprint.pads.iter().filter(|pad| pad.net > 0) {
            pads.entry(pad.net).or_default().push(pad_bbox(pad, board.design.max_error));
        }
    }
    pads
}

pub(super) fn tracks(board: &Board, filter: &Filter, kind: Kind, items: &[BoardTrack], mut include: impl FnMut() -> bool) -> Vec<Candidate> {
    let targets = track_targets::index(filter);
    let ends = filter.reference.as_ref().map(|glob| attached(board, glob));
    let on_pad = |net: i32, points: &[V2]| ends.as_ref().is_none_or(|ends| ends.get(&net).is_some_and(|boxes| boxes.iter().any(|bbox| points.iter().any(|&p| bbox.contains(p)))));
    items
        .iter()
        .filter(|track| matches!((kind, track), (Kind::Track, BoardTrack::Track(_)) | (Kind::Via, BoardTrack::Via(_))))
        .filter(|track| filter.net.as_ref().is_none_or(|glob| net_matches(glob, board.net_name(net_of(track)))))
        .filter_map(|track| {
            let bbox = track_bbox(board, track);
            match track {
                BoardTrack::Track(segment) => {
                    if filter.layer.is_some_and(|layer| segment.layer != layer) || !on_pad(segment.net, &[segment.start, segment.end]) || !filter.keeps_area(|area| track_box_distance(segment, area)) {
                        return None;
                    }
                    let measure = |target: &Box2I| track_box_distance(segment, target);
                    let distance = match &targets {
                        Some(index) => {
                            let arc = segment.mid.map(|mid| arc_points(segment.start, mid, segment.end));
                            let ends = [segment.start, segment.end];
                            index.keep(filter, &bbox, arc.as_deref().unwrap_or(&ends), segment.width, measure)
                        }
                        None => filter.keep(&bbox, measure),
                    }?;
                    if filter.near.is_none() && !include() { return None; }
                    let mid = |pick: fn(V2) -> i32| segment.mid.map_or(Cell::Empty, |mid| Cell::Number(mm(pick(mid).into())));
                    let row = vec![
                        ("id", Cell::Text(segment.uuid.to_string())),
                        ("net", Cell::Text(shown_net(board.net_name(segment.net)).into_owned())),
                        ("layer", Cell::Text(segment.layer.standard_name())),
                        ("width", Cell::Number(mm(segment.width.into()))),
                        ("x1", Cell::Number(mm(segment.start.x.into()))),
                        ("y1", Cell::Number(mm(segment.start.y.into()))),
                        ("x2", Cell::Number(mm(segment.end.x.into()))),
                        ("y2", Cell::Number(mm(segment.end.y.into()))),
                        ("xm", mid(|p| p.x)),
                        ("ym", mid(|p| p.y)),
                        ("length", Cell::Number(mm(track_length(segment).round() as i64))),
                        ("locked", Cell::Flag(segment.locked)),
                    ];
                    Some(Candidate { distance, uuid: segment.uuid, part: None, net: Some(segment.net), row })
                }
                BoardTrack::Via(via) => {
                    if filter.layer.is_some_and(|layer| !via.is_on_layer(layer, board)) || !on_pad(via.net, &[via.pos]) {
                        return None;
                    }
                    let size = via.width(F_CU);
                    let measure = |target: &Box2I| (point_box_distance(via.pos, target) - i64::from(size / 2)).max(0);
                    let distance = match &targets {
                        Some(index) => index.keep(filter, &bbox, &[via.pos], size, measure),
                        None => filter.keep(&bbox, measure),
                    }?;
                    if filter.near.is_none() && !include() { return None; }
                    let layers = crate::pcb::layer::Lset::all_cu().cu_stack().into_iter().filter(|&layer| via.is_on_layer(layer, board));
                    let row = vec![
                        ("id", Cell::Text(via.uuid.to_string())),
                        ("net", Cell::Text(shown_net(board.net_name(via.net)).into_owned())),
                        ("x", Cell::Number(mm(via.pos.x.into()))),
                        ("y", Cell::Number(mm(via.pos.y.into()))),
                        ("size", Cell::Number(mm(size.into()))),
                        ("drill", Cell::Number(mm(via.padstack.drill.size.x.into()))),
                        ("layers", Cell::Text(copper_layers(board, layers).join(" "))),
                        ("locked", Cell::Flag(via.locked)),
                    ];
                    Some(Candidate { distance, uuid: via.uuid, part: None, net: Some(via.net), row })
                }
            }
        })
        .collect()
}
