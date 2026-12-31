use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::layer::{B_CU, F_CU};
use crate::pcb::track::{BoardTrack, Track, Via};
use crate::router::pns_kicad_iface::BoardChange;

use super::super::pcb_route_auto::{Connection, Entry};
use super::super::pcb_route_limits::CopperIds;
use super::super::pcb_route_plan::end_name;
use super::negotiate::Mesh;
use super::web::Joints;
use super::nets::{Net, Path};

fn track(net: &Net, mesh: &Mesh<'_>, layer: usize, start: V2, end: V2, thin: bool) -> BoardTrack {
    let style = &mesh.styles[net.style];
    let width = style.width_at(layer, thin);
    BoardTrack::Track(Track { start, mid: None, end, width, layer: mesh.lattice.layers[layer], has_solder_mask: false, local_solder_mask_margin: None, net: net.code, locked: false, uuid: Kiid::NIL })
}

pub(super) fn through(at: V2, net: i32, (diameter, drill): (i32, i32)) -> BoardTrack {
    let mut via = Via { pos: at, net, ..Via::new() };
    via.padstack.copper_layer_mut(F_CU).shape.size = V2::new(diameter, diameter);
    via.padstack.drill.start = F_CU;
    via.padstack.drill.end = B_CU;
    via.padstack.drill.size = V2::new(drill, drill);
    BoardTrack::Via(via)
}

fn copper(mesh: &Mesh<'_>, net: &Net, path: &Path, exits: &mut BTreeSet<(usize, i32, V2, V2)>) -> Vec<BoardTrack> {
    let lattice = mesh.lattice;
    let place = |(x, y): (i32, i32)| lattice.place(x, y);
    let mut items: Vec<BoardTrack> = path.runs(lattice).into_iter().map(|run| track(net, mesh, run.layer, place(run.a), place(run.b), run.thin)).collect();
    for stub in path.stubs.iter().map(|&stub| &net.stubs[stub]) {
        let width = mesh.styles[net.style].width_at(stub.layer, stub.thin);
        for ends in stub.points.windows(2) {
            let (a, b) = (ends[0], ends[1]);
            if exits.insert((stub.layer, width, a.min(b), a.max(b))) {
                items.push(track(net, mesh, stub.layer, a, b, stub.thin));
            }
        }
    }
    let style = &mesh.styles[net.style];
    items.extend(path.holes(lattice).map(|((x, y), hole)| {
        let at = lattice.place(x, y);
        lattice.blind(hole).map_or_else(|| through(at, net.code, style.via_at(hole == 1)), |blind| BoardTrack::Via(blind.via(&lattice.layers, at, net.code)))
    }));
    items
}

#[derive(Clone)]
pub(super) struct Laid {
    pub(super) net: usize,
    pub(super) path: usize,
    pub(super) changes: Vec<BoardChange>,
}

pub(super) fn lay(mesh: &Mesh<'_>, board: &Board) -> Vec<Laid> {
    relayout(mesh, board, &[])
}

pub(super) fn relayout(mesh: &Mesh<'_>, board: &Board, previous: &[Laid]) -> Vec<Laid> {
    let extra = previous.iter().filter(|path| path.path == usize::MAX);
    let mut ids = CopperIds::new(board, extra.clone().flat_map(|path| &path.changes));
    let mut laid = Vec::new();
    for (index, net) in mesh.nets.iter().enumerate() {
        let mut exits = BTreeSet::new();
        for (slot, path) in net.paths.iter().enumerate() {
            let changes = copper(mesh, net, path, &mut exits)
                .into_iter()
                .map(|mut item| {
                    ids.assign(&mut item);
                    BoardChange::Add { item, group: None }
                })
                .collect();
            laid.push(Laid { net: index, path: slot, changes });
        }
    }
    laid.extend(extra.cloned());
    laid
}

pub(in crate::core) fn laid_narrower(board: &Board, thin: &[&Track]) -> Option<(i32, String)> {
    let least = thin.iter().min_by_key(|track| track.width)?;
    let mm = |nm: f64| nm / 1e6;
    let length = mm(thin.iter().map(|track| (track.end - track.start).euclidean_norm() as f64).sum());
    let because = format!("{length:.3} mm of it laid narrower, at ({:.3}, {:.3}) on {}", mm(least.start.x.into()), mm(least.start.y.into()), board.layer_name(least.layer));
    Some((least.width, because))
}

pub(super) fn narrowed(mesh: &Mesh<'_>, board: &Board, laid: &Laid, connection: Option<&Connection>) -> Option<Value> {
    let net = &mesh.nets[laid.net];
    let class = |layer| mesh.lattice.layer_index(layer).map_or(0, |layer| mesh.styles[net.style].width[layer]);
    let thin: Vec<&Track> = laid.changes.iter().filter_map(|change| match change {
        BoardChange::Add { item: BoardTrack::Track(track), .. } if track.width < class(track.layer) => Some(track),
        _ => None,
    }).collect();
    let least = thin.iter().min_by_key(|track| track.width)?;
    let (_, because) = laid_narrower(board, &thin)?;
    let name = &board.nets[net.code as usize];
    let end = |item: fn(&Connection) -> ItemRef| connection.map_or_else(|| format!("track of {name}"), |connection| end_name(board, item(connection)));
    Some(json!({ "net": name, "from": end(|c| c.source), "to": end(|c| c.target), "width_nm": least.width, "class_width_nm": class(least.layer), "because": because }))
}

fn claim(path: usize, wants: &[Vec<usize>], seen: &mut [bool], owner: &mut BTreeMap<usize, usize>) -> bool {
    for &connection in &wants[path] {
        if std::mem::replace(&mut seen[connection], true) {
            continue;
        }
        let free = match owner.get(&connection).copied() {
            None => true,
            Some(other) => claim(other, wants, seen, owner),
        };
        if free {
            owner.insert(connection, path);
            return true;
        }
    }
    false
}

fn assigned(mesh: &Mesh<'_>, net: &Net, connections: &[(usize, &Connection)]) -> Vec<Vec<usize>> {
    let group = |item: ItemRef| match item {
        ItemRef::Zone(zone) => net.zones.get(&zone).copied(),
        _ => net.terminals.iter().find(|terminal| terminal.item == item).map(|terminal| terminal.group),
    };
    let ends: Vec<Option<(usize, usize)>> = connections.iter().map(|(_, c)| group(c.source).zip(group(c.target))).collect();
    let joints = Joints::of(net, mesh.lattice);
    let whole = joints.links(None);
    let joined: Vec<bool> = ends.iter().map(|ends| ends.is_some_and(|(a, b)| whole[a] == whole[b])).collect();
    let wants: Vec<Vec<usize>> = (0..net.paths.len())
        .map(|path| {
            let links = joints.links(Some(path));
            (0..ends.len()).filter(|&at| joined[at] && ends[at].is_some_and(|(a, b)| links[a] != links[b])).collect()
        })
        .collect();
    let mut owner = BTreeMap::new();
    for path in 0..net.paths.len() {
        claim(path, &wants, &mut vec![false; ends.len()], &mut owner);
    }
    let mut of = vec![Vec::new(); net.paths.len()];
    for at in (0..ends.len()).filter(|&at| joined[at]) {
        if let Some(path) = owner.get(&at).copied().or_else(|| wants.iter().position(|wants| wants.contains(&at))) {
            of[path].push(connections[at].0);
        }
    }
    of
}

pub(super) fn entries(mesh: &Mesh<'_>, laid: &[Laid], connections: &[Connection]) -> Vec<Entry> {
    let mut by_net: BTreeMap<i32, Vec<(usize, &Connection)>> = BTreeMap::new();
    for (index, connection) in connections.iter().enumerate() {
        by_net.entry(connection.net).or_default().push((index, connection));
    }
    let of: Vec<Vec<Vec<usize>>> = mesh.nets.iter().map(|net| assigned(mesh, net, by_net.get(&net.code).map_or(&[], Vec::as_slice))).collect();
    laid.iter().map(|laid| Entry { of: if laid.path == usize::MAX { Vec::new() } else { of[laid.net][laid.path].clone() }, changes: laid.changes.clone(), narrowed: None }).collect()
}
