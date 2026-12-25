use std::collections::{BTreeMap, BTreeSet};

use rustc_hash::FxHashMap;

use crate::pcb::board_connected_item::ItemRef;

use crate::geom::V2;
use super::lattice::Lattice;
use super::nets::{Net, Path};
use super::search::Bounds;

struct Forest {
    parent: Vec<usize>,
}

impl Forest {
    fn new(count: usize) -> Forest {
        Forest { parent: (0..count).collect() }
    }

    fn grow(&mut self) -> usize {
        self.parent.push(self.parent.len());
        self.parent.len() - 1
    }

    fn root(&self, mut at: usize) -> usize {
        while self.parent[at] != at {
            at = self.parent[at];
        }
        at
    }

    fn find(&mut self, mut at: usize) -> usize {
        while self.parent[at] != at {
            self.parent[at] = self.parent[self.parent[at]];
            at = self.parent[at];
        }
        at
    }

    fn join(&mut self, a: usize, b: usize) -> Option<(usize, usize)> {
        let (a, b) = (self.find(a), self.find(b));
        let (low, high) = (a.min(b), a.max(b));
        self.parent[high] = low;
        (low != high).then_some((low, high))
    }
}

pub(super) struct Part {
    pub(super) root: usize,
    pub(super) nodes: Vec<u32>,
    pub(super) stubs: Vec<usize>,
    pub(super) bounds: Option<Bounds>,
    pub(super) grounded: bool,
    pinned: bool,
    tips: Vec<V2>,
}

impl Part {
    fn alone(root: usize) -> Part {
        Part { root, nodes: Vec::new(), stubs: Vec::new(), bounds: None, grounded: false, pinned: false, tips: Vec::new() }
    }

    fn reach(&mut self, lattice: &Lattice, node: u32) {
        let (_, x, y) = lattice.split(node);
        let at = Bounds::at(x, y);
        self.bounds = Some(self.bounds.map_or(at, |bounds| bounds.with(at)));
    }

    pub(super) fn open_nodes(&self) -> &[u32] {
        if self.tips.is_empty() { &self.nodes } else { &[] }
    }

    pub(super) fn open_stubs<'a>(&'a self, net: &'a Net) -> impl Iterator<Item = usize> + 'a {
        self.stubs.iter().copied().filter(|&stub| self.tips.is_empty() || net.stubs[stub].tip().is_some_and(|tip| self.tips.contains(&tip)))
    }

    fn absorb(&mut self, mut other: Part) {
        if other.nodes.len() > self.nodes.len() {
            std::mem::swap(&mut self.nodes, &mut other.nodes);
        }
        self.nodes.append(&mut other.nodes);
        self.stubs.append(&mut other.stubs);
        self.bounds = self.bounds.into_iter().chain(other.bounds).reduce(Bounds::with);
        self.grounded |= other.grounded;
        self.pinned |= other.pinned;
        self.tips.append(&mut other.tips);
    }
}

pub(super) struct Web<'n> {
    net: &'n Net,
    lattice: &'n Lattice,
    forest: Forest,
    owner: FxHashMap<u32, usize>,
    groups_of: FxHashMap<ItemRef, Vec<usize>>,
    parts: BTreeMap<usize, Part>,
}

impl<'n> Web<'n> {
    pub(super) fn of(net: &'n Net, lattice: &'n Lattice, paths: &[Path]) -> Web<'n> {
        let mut web = Web {
            net,
            lattice,
            forest: Forest::new(net.groups),
            owner: FxHashMap::default(),
            groups_of: FxHashMap::default(),
            parts: (0..net.groups).map(|group| (group, Part::alone(group))).collect(),
        };
        for &group in net.zones.values() {
            web.part(group).grounded = true;
        }
        for terminal in &net.terminals {
            web.groups_of.entry(terminal.item).or_default().push(terminal.group);
            web.part(terminal.group).pinned |= !terminal.nodes.is_empty();
            terminal.nodes.iter().for_each(|&node| web.touch(terminal.group, node));
        }
        for (index, stub) in net.stubs.iter().enumerate() {
            for group in web.groups_of.get(&stub.item).cloned().unwrap_or_default() {
                let part = web.part(group);
                part.stubs.push(index);
                if let Some(tip) = stub.tip().filter(|tip| !part.tips.contains(tip)) {
                    part.pinned = true;
                    part.tips.push(tip);
                }
                part.reach(lattice, stub.node);
            }
        }
        paths.iter().for_each(|path| web.add(path));
        web
    }

    fn part(&mut self, member: usize) -> &mut Part {
        let root = self.forest.find(member);
        self.parts.get_mut(&root).expect("each root has its part")
    }

    fn join(&mut self, a: usize, b: usize) {
        if let Some((low, high)) = self.forest.join(a, b)
            && let Some(other) = self.parts.remove(&high)
        {
            self.part(low).absorb(other);
        }
    }

    fn touch(&mut self, member: usize, node: u32) {
        let first = *self.owner.entry(node).or_insert(member);
        self.join(first, member);
        let lattice = self.lattice;
        let part = self.part(member);
        part.reach(lattice, node);
        part.nodes.push(node);
    }

    pub(super) fn add(&mut self, path: &Path) {
        let own = self.forest.grow();
        self.parts.insert(own, Part::alone(own));
        let (net, lattice) = (self.net, self.lattice);
        for &stub in &path.stubs {
            if let Some(tip) = net.stubs[stub].tip() {
                self.parts.values_mut().for_each(|part| part.tips.retain(|other| *other != tip));
            }
            for group in self.groups_of.get(&net.stubs[stub].item).cloned().unwrap_or_default() {
                self.join(group, own);
            }
        }
        let mut last = None;
        path.reached(lattice, |node| {
            self.touch(own, node);
            let island = net.cover.as_ref().and_then(|cover| cover.group(lattice, node));
            if let Some(group) = island.filter(|_| island != last) {
                self.join(group, own);
            }
            last = island;
        });
    }

    pub(super) fn parts(&self) -> Vec<&Part> {
        self.parts.values().filter(|part| part.pinned).collect()
    }

    pub(super) fn open(&self) -> usize {
        self.parts().len().saturating_sub(1).max(self.parts.values().map(|part| part.tips.len()).sum())
    }

    pub(super) fn roots(&self) -> Vec<usize> {
        (0..self.net.groups).map(|group| self.forest.root(group)).collect()
    }
}

pub(super) struct Joints {
    groups: usize,
    paths: usize,
    shared: BTreeSet<Vec<usize>>,
}

impl Joints {
    pub(super) fn of(net: &Net, lattice: &Lattice) -> Joints {
        let mut at_node: FxHashMap<u32, Vec<usize>> = FxHashMap::default();
        let mut touch = |node: u32, member: usize| {
            let members = at_node.entry(node).or_default();
            if members.last() != Some(&member) {
                members.push(member);
            }
        };
        let mut groups_of: FxHashMap<ItemRef, Vec<usize>> = FxHashMap::default();
        for terminal in &net.terminals {
            groups_of.entry(terminal.item).or_default().push(terminal.group);
            terminal.nodes.iter().for_each(|&node| touch(node, terminal.group));
        }
        let mut shared = BTreeSet::new();
        for (index, path) in net.paths.iter().enumerate() {
            let own = net.groups + index;
            let ends = path.stubs.iter().filter_map(|&stub| groups_of.get(&net.stubs[stub].item)).flatten();
            shared.extend(ends.map(|&group| vec![group, own]));
            path.reached(lattice, |node| {
                touch(node, own);
                shared.extend(net.cover.as_ref().and_then(|cover| cover.group(lattice, node)).map(|group| vec![group, own]));
            });
        }
        shared.extend(at_node.into_values().filter(|members| members.len() > 1));
        Joints { groups: net.groups, paths: net.paths.len(), shared }
    }

    pub(super) fn links(&self, without: Option<usize>) -> Vec<usize> {
        let mut forest = Forest::new(self.groups + self.paths);
        let gone = without.map(|path| self.groups + path);
        for members in &self.shared {
            let mut members = members.iter().copied().filter(|&member| Some(member) != gone);
            if let Some(first) = members.next() {
                members.for_each(|member| {
                    forest.join(first, member);
                });
            }
        }
        (0..self.groups).map(|group| forest.root(group)).collect()
    }
}
