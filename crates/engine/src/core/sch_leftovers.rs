use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::connectivity::items::{is_point_on_segment, test_segment_hit};
use crate::sch::field::FieldId;
use crate::sch::label::LabelKind;
use crate::sch::lib_symbol::{LibSymbol, PinType, PowerKind};
use crate::sch::screen::SchItem;
use crate::sch::wires::{connection_points, symbol_pins};

use super::CommandError;
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::sch_item::move_item;
use super::sch_pin_connect::{is_power, is_wire, on, same_name};

type Point = (i32, i32);

fn key(point: V2) -> Point {
    (point.x, point.y)
}

#[derive(Default)]
struct Node {
    anchor: bool,
    names: Vec<SchItem>,
    dots: Vec<Kiid>,
    flags: Vec<Kiid>,
    edges: Vec<usize>,
}

struct Edge {
    wire: Kiid,
    ends: [V2; 2],
    live: bool,
}

struct Net {
    nodes: HashMap<Point, Node>,
    edges: Vec<Edge>,
}

impl Net {
    fn new(design: &Design, doc: DocId, spots: &[V2]) -> Self {
        let screen = design.screen(doc);
        let mut nodes: HashMap<Point, Node> = HashMap::new();
        for spot in spots {
            nodes.entry(key(*spot)).or_default();
        }
        let (mut wires, mut lines) = (Vec::new(), Vec::new());
        let (mut junctions, mut labels, mut sheet_pins, mut closed) = (Vec::new(), Vec::new(), Vec::new(), HashSet::new());
        for item in &screen.items {
            if let SchItem::Line(line) = item {
                lines.push((line.start, line.end));
            }
            if let Some((start, end)) = is_wire(item) {
                nodes.entry(key(start)).or_default();
                nodes.entry(key(end)).or_default();
                wires.push((item.uuid(), start, end));
                continue;
            }
            if matches!(item, SchItem::Line(_)) {
                continue;
            }
            for point in connection_points(item, &screen.lib_symbols) {
                match item {
                    SchItem::Junction(_) => junctions.push(point),
                    SchItem::Label(_) => labels.push(point),
                    SchItem::Sheet(_) => sheet_pins.push(point),
                    SchItem::Symbol(_) | SchItem::NoConnect(_) => _ = closed.insert(key(point)),
                    _ => {}
                }
                let node = nodes.entry(key(point)).or_default();
                match item {
                    SchItem::Junction(_) => node.dots.push(item.uuid()),
                    SchItem::NoConnect(_) => node.flags.push(item.uuid()),
                    SchItem::Label(label) if label.kind != LabelKind::Hierarchical => node.names.push(item.clone()),
                    SchItem::Symbol(symbol) if is_power(symbol, &screen.lib_symbols) && !symbol.fields.iter().any(|field| field.id == FieldId::Reference && field.text.text.starts_with("#FLG")) => node.names.push(item.clone()),
                    _ => node.anchor = true,
                }
            }
        }
        labels.retain(|point| !closed.contains(&key(*point)) || lines.iter().filter(|(start, end)| test_segment_hit(*point, *start, *end, 1)).nth(1).is_some());
        let mut edges = Vec::new();
        for (wire, start, end) in wires {
            let mut along = vec![start, end];
            along.extend(junctions.iter().copied().filter(|point| is_point_on_segment(start, end, *point)));
            along.extend(labels.iter().copied().filter(|point| test_segment_hit(*point, start, end, 1)));
            sheet_pins.retain(|point| {
                let hit = test_segment_hit(*point, start, end, 1);
                if hit {
                    along.push(*point);
                }
                !hit
            });
            along.sort_by_key(|point| ((i64::from(point.x) - i64::from(start.x)).abs() + (i64::from(point.y) - i64::from(start.y)).abs(), key(*point)));
            along.dedup();
            for pair in along.windows(2) {
                for point in pair {
                    nodes.entry(key(*point)).or_default().edges.push(edges.len());
                }
                edges.push(Edge { wire, ends: [pair[0], pair[1]], live: true });
            }
        }
        Net { nodes, edges }
    }

    fn live(&self, at: V2) -> Vec<usize> {
        self.nodes[&key(at)].edges.iter().copied().filter(|&edge| self.edges[edge].live).collect()
    }

    fn across(&self, edge: usize, from: V2) -> V2 {
        let [a, b] = self.edges[edge].ends;
        if a == from { b } else { a }
    }

    fn prune_dead(&mut self, spot: V2, gone: &mut BTreeSet<Kiid>) {
        let mut beside = self.live(spot);
        if beside.len() < 2 {
            return;
        }
        for &edge in &beside {
            self.edges[edge].live = false;
        }
        beside.retain(|&edge| {
            let branch = self.reached(self.across(edge, spot));
            let dead = !branch.iter().any(|point| self.nodes[&key(*point)].anchor || !self.nodes[&key(*point)].names.is_empty());
            if dead {
                for point in branch {
                    for inner in self.live(point) {
                        self.edges[inner].live = false;
                    }
                    let node = &self.nodes[&key(point)];
                    gone.extend(node.dots.iter().chain(&node.flags).copied());
                }
            }
            !dead
        });
        for edge in beside {
            self.edges[edge].live = true;
        }
    }

    fn trim(&mut self, island: &[V2], gone: &mut BTreeSet<Kiid>) {
        let mut open = island.to_vec();
        while let Some(point) = open.pop() {
            let node = &self.nodes[&key(point)];
            gone.extend(node.flags.iter().copied());
            let live = self.live(point);
            if node.names.is_empty() && live.len() == 1 {
                self.edges[live[0]].live = false;
                open.push(self.across(live[0], point));
            }
        }
    }

    fn reached(&self, from: V2) -> Vec<V2> {
        let mut found = vec![from];
        let mut seen = HashSet::from([key(from)]);
        let mut next = 0;
        while next < found.len() {
            for edge in self.live(found[next]) {
                let far = self.across(edge, found[next]);
                if seen.insert(key(far)) {
                    found.push(far);
                }
            }
            next += 1;
        }
        found
    }
}

fn net_names(item: &SchItem, libs: &BTreeMap<String, LibSymbol>) -> Vec<(bool, String)> {
    match item {
        SchItem::Label(label) if label.kind != LabelKind::Directive => vec![(label.kind == LabelKind::Global, label.text.text.clone())],
        SchItem::Symbol(symbol) => {
            let Some(lib) = libs.get(&symbol.sch_symbol_library_name()) else { return Vec::new() };
            if lib.power == PowerKind::Normal {
                return symbol_pins(symbol, Some(lib)).into_iter().filter(|pin| pin.kind == PinType::PowerIn && !pin.visible).map(|pin| (true, pin.name)).collect();
            }
            symbol.fields.iter().filter(|field| field.id == FieldId::Value).map(|field| (lib.power == PowerKind::Global, field.text.text.clone())).collect()
        }
        _ => Vec::new(),
    }
}

fn may_match(a: &(bool, String), b: &(bool, String)) -> bool {
    a == b || (a.0 == b.0 && (a.1.contains("${") || b.1.contains("${")))
}

fn ties_used_names(design: &Design, doc: DocId, net: &Net, island: &[V2]) -> bool {
    let held: Vec<&SchItem> = island.iter().flat_map(|point| &net.nodes[&key(*point)].names).collect();
    let ids: HashSet<Kiid> = held.iter().map(|item| item.uuid()).collect();
    let libs = &design.screen(doc).lib_symbols;
    let mut names: BTreeSet<(bool, String)> = held.iter().flat_map(|item| net_names(item, libs)).collect();
    names.retain(|name| {
        design.documents().into_iter().filter(|&other| matches!(other, DocId::Screen(_)) && (name.0 || other == doc)).any(|other| {
            let screen = design.screen(other);
            screen.items.iter().any(|item| !ids.contains(&item.uuid()) && net_names(item, &screen.lib_symbols).iter().any(|other| may_match(other, name)))
        })
    });
    names.len() > 1
}

pub(super) fn pin_spots(design: &Design, ids: &[Kiid]) -> BTreeMap<usize, Vec<V2>> {
    let mut wanted: HashSet<Kiid> = ids.iter().copied().collect();
    let mut spots: BTreeMap<usize, Vec<V2>> = BTreeMap::new();
    for doc in design.documents() {
        let DocId::Screen(index) = doc else { continue };
        let screen = design.screen(doc);
        let groups = || screen.items.iter().filter_map(|item| if let SchItem::Group(group) = item { Some(group) } else { None });
        while let Some(group) = groups().find(|group| wanted.contains(&group.uuid) && !group.members.iter().all(|member| wanted.contains(member))) {
            wanted.extend(group.members.iter().copied());
        }
        for item in &screen.items {
            if let SchItem::Symbol(symbol) = item
                && wanted.contains(&symbol.uuid)
            {
                let lib = screen.lib_symbols.get(&symbol.sch_symbol_library_name());
                spots.entry(index).or_default().extend(symbol_pins(symbol, lib).into_iter().map(|pin| pin.position));
            }
        }
    }
    spots
}

pub(super) fn drop_leftovers(commit: &mut Commit, doc: DocId, spots: &[V2]) -> Result<(), CommandError> {
    let mut net = Net::new(commit.design(), doc, spots);
    let mut gone: BTreeSet<Kiid> = BTreeSet::new();
    let mut moved: BTreeMap<Kiid, [V2; 2]> = BTreeMap::new();
    for &spot in spots {
        if net.nodes[&key(spot)].anchor {
            continue;
        }
        let reached = net.reached(spot);
        if !reached.iter().any(|point| net.nodes[&key(*point)].anchor) {
            if ties_used_names(commit.design(), doc, &net, &reached) {
                net.trim(&reached, &mut gone);
                continue;
            }
            for point in reached {
                for edge in net.live(point) {
                    net.edges[edge].live = false;
                }
                let node = net.nodes.get_mut(&key(point)).expect("a reached point is a node");
                gone.extend(node.names.drain(..).map(|item| item.uuid()).chain(node.dots.drain(..)).chain(node.flags.drain(..)));
            }
            continue;
        }
        net.prune_dead(spot, &mut gone);
        let edges = net.live(spot);
        if edges.len() > 1 {
            continue;
        }
        let node = net.nodes.get_mut(&key(spot)).expect("a spot is a node");
        gone.extend(node.flags.drain(..));
        let Some(&first) = edges.first() else { continue };
        let carried = std::mem::take(&mut node.names);
        let mut here = spot;
        let mut edge = first;
        loop {
            net.edges[edge].live = false;
            here = net.across(edge, here);
            let node = &net.nodes[&key(here)];
            let onward = net.live(here);
            if node.anchor || !node.names.is_empty() || onward.len() != 1 {
                break;
            }
            edge = onward[0];
        }
        for name in carried {
            let held = net.reached(here).iter().any(|point| net.nodes[&key(*point)].names.iter().any(|other| same_name(other, &name)));
            if held {
                gone.insert(name.uuid());
                continue;
            }
            moved.entry(name.uuid()).or_insert([spot, spot])[1] = here;
            net.nodes.get_mut(&key(here)).expect("the walk ends on a node").names.push(name);
        }
    }
    gone.extend(net.nodes.values().filter(|node| node.edges.iter().all(|&edge| !net.edges[edge].live) && !node.edges.is_empty()).flat_map(|node| node.dots.iter().copied()));
    for (&id, &[from, to]) in moved.iter().filter(|(id, _)| !gone.contains(id)) {
        commit.modify(doc, id, |item| {
            if let Item::Sch(item) = item {
                move_item(item, to - from);
            }
        })?;
    }
    sweep(commit, doc, &net, gone)?;
    Ok(())
}

fn sweep(commit: &mut Commit, doc: DocId, net: &Net, mut gone: BTreeSet<Kiid>) -> Result<usize, CommandError> {
    let mut kept: BTreeMap<Kiid, Option<[V2; 2]>> = BTreeMap::new();
    let mut cut: BTreeSet<Kiid> = BTreeSet::new();
    for edge in &net.edges {
        let span = kept.entry(edge.wire).or_default();
        if edge.live {
            *span = Some([span.map_or(edge.ends[0], |span| span[0]), edge.ends[1]]);
        } else {
            cut.insert(edge.wire);
        }
    }
    let cut_count = cut.len();
    for id in cut {
        match kept[&id] {
            Some([start, end]) => commit.modify(doc, id, |item| {
                if let Item::Sch(SchItem::Line(line)) = item {
                    (line.start, line.end) = (start, end);
                }
            })?,
            None => _ = gone.insert(id),
        }
    }
    for id in gone {
        commit.remove(doc, id)?;
    }
    Ok(cut_count)
}

pub(super) fn drop_dead_branches(commit: &mut Commit, doc: DocId, spot: V2) -> Result<usize, CommandError> {
    let wires: Vec<(V2, V2)> = commit.design().screen(doc).items.iter().filter_map(is_wire).filter(|&ends| on(spot, ends)).collect();
    if wires.len() < 2 && wires.iter().all(|&(start, end)| start == spot || end == spot) {
        return Ok(0);
    }
    let mut net = Net::new(commit.design(), doc, &[spot]);
    let mut gone = BTreeSet::new();
    net.prune_dead(spot, &mut gone);
    sweep(commit, doc, &net, gone)
}
