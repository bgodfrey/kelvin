use crate::ax::geometry::TrackReach;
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

pub(super) fn tracks(board: &Board, filter: &Filter, targets: Option<&track_targets::Targets<'_>>, kind: Kind, items: &[BoardTrack], mut include: impl FnMut() -> bool) -> Vec<Candidate> {
    let ends = filter.reference.as_ref().map(|glob| attached(board, glob));
    let on_pad = |net: i32, points: &[V2]| ends.as_ref().is_none_or(|ends| ends.get(&net).is_some_and(|boxes| boxes.iter().any(|bbox| points.iter().any(|&p| bbox.contains(p)))));
    items
        .iter()
        .filter(|track| matches!((kind, track), (Kind::Track, BoardTrack::Track(_)) | (Kind::Via, BoardTrack::Via(_))))
        .filter(|track| filter.net.as_ref().is_none_or(|glob| net_matches(glob, board.net_name(net_of(track)))))
        .filter_map(|track| {
            match track {
                BoardTrack::Track(segment) => {
                    if filter.layer.is_some_and(|layer| segment.layer != layer)
                        || filter.near.as_ref().is_some_and(|(target, _)| target.owns_item(segment.uuid, None, Some(segment.net)))
                        || !on_pad(segment.net, &[segment.start, segment.end])
                    {
                        return None;
                    }
                    let distance = if filter.area.is_none() && targets.is_none() {
                        if !include() {
                            return None;
                        }
                        None
                    } else {
                        if let Some(area) = filter.area
                            && !area.intersects(&track_bbox(board, track))
                        {
                            return None;
                        }
                        let reach = TrackReach::new(segment);
                        if !filter.keeps_area(|area| reach.distance(segment.width, area)) {
                            return None;
                        }
                        let found = match targets {
                            Some(targets) => Some(targets.distance_within(&reach.bounds(), i64::from(segment.width / 2), targets.radius(), |target| reach.distance(segment.width, target))?),
                            None => None,
                        };
                        if filter.near.is_none() && !include() {
                            return None;
                        }
                        found
                    };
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
                    if filter.layer.is_some_and(|layer| !via.is_on_layer(layer, board))
                        || filter.near.as_ref().is_some_and(|(target, _)| target.owns_item(via.uuid, None, Some(via.net)))
                        || !on_pad(via.net, &[via.pos])
                    {
                        return None;
                    }
                    let size = via.width(F_CU);
                    let distance = if filter.area.is_none() && targets.is_none() {
                        if !include() {
                            return None;
                        }
                        None
                    } else {
                        if let Some(area) = filter.area
                            && !area.intersects(&track_bbox(board, track))
                        {
                            return None;
                        }
                        let found = match targets {
                            Some(targets) => {
                                let point = Box2I::by_corners(via.pos, via.pos);
                                Some(targets.distance_within(&point, i64::from(size.max(0) / 2), targets.radius(), |target| (point_box_distance(via.pos, target) - i64::from(size / 2)).max(0))?)
                            }
                            None => None,
                        };
                        if filter.near.is_none() && !include() {
                            return None;
                        }
                        found
                    };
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
