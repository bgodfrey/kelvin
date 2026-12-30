use crate::core::pcb_route_limits::CopperIds;
use crate::kiid::Kiid;
use crate::pcb::pad::PadAttrib;
use crate::pcb::track::Track;

use super::{Board, BoardChange, BoardTrack, Connection, FieldStats, Item, Layers, PAD_ERROR, Plan, V2, Worlds, field_attempt, net_handle};

pub(super) fn at_edge(worlds: &mut Worlds, board: &Board, connection: &Connection, layers: &Layers, plan: &Plan, stats: &mut FieldStats) -> Result<Option<Vec<BoardChange>>, String> {
    let width = stats.attempt_width;
    let net = connection.net;
    let ends = [(connection.source, &layers.source, connection.from), (connection.target, &layers.target, connection.to)];
    for (item, on, centre) in ends {
        let (Item::Pad(pad), &[layer]) = (board.item(item), on.as_slice()) else { continue };
        let size = pad.size(layer);
        if pad.attribute != PadAttrib::Smd || pad.pos != centre || size.x.min(size.y) >= width / 2 {
            continue;
        }
        let handle = net_handle(net);
        if worlds.tool.segment_free(centre, centre, layer, handle, width / 2) {
            continue;
        }
        let (sin, cos) = pad.padstack.orientation.as_radians().sin_cos();
        for (dx, dy, span) in [(cos, -sin, size.x), (-cos, sin, size.x), (sin, cos, size.y), (-sin, -cos, size.y)] {
            let at = |d: i32| centre + V2::new((dx * f64::from(d)).round() as i32, (dy * f64::from(d)).round() as i32);
            let end = at(span / 2 + width / 4);
            if !worlds.tool.segment_free(end, end, layer, handle, width) {
                continue;
            }
            let (mut low, mut high) = (0, span / 2 + width / 4);
            while high - low > PAD_ERROR {
                let mid = (low + high) / 2;
                if worlds.tool.segment_free(at(mid), end, layer, handle, width) { high = mid } else { low = mid }
            }
            let start = at(high);
            if start == end || !pad.hit_test_on_layer(start, width / 4, layer, PAD_ERROR) {
                continue;
            }
            let mut stub = BoardTrack::Track(Track { start, end, mid: None, width, layer, net, locked: false, has_solder_mask: false, local_solder_mask_margin: None, uuid: Kiid::NIL });
            CopperIds::new(board, &worlds.kept).assign(&mut stub);
            let mut changes = vec![BoardChange::Add { item: stub, group: None }];
            let mut branch = *connection;
            if item == connection.source { branch.from = end } else { branch.to = end }
            let neck = stats.neck.take();
            worlds.kept.extend_from_slice(&changes);
            worlds.rebuild()?;
            match field_attempt(worlds, board, &branch, layers, plan, stats) {
                Ok(path) if stats.narrowing.is_some() || path.iter().any(|change| matches!(change, BoardChange::Add { item: BoardTrack::Track(t), .. } if t.width < width)) => {
                    changes.extend(path);
                    worlds.forget(&changes)?;
                    stats.neck = neck;
                    stats.narrowing = None;
                }
                Ok(path) => {
                    changes.extend(path);
                    return Ok(Some(changes));
                }
                Err(why) => {
                    worlds.forget(&changes)?;
                    stats.neck = neck;
                    if worlds.job.cancelled() {
                        return Err(why);
                    }
                }
            }
        }
    }
    Ok(None)
}
