// Port of KiCad 11.0.0-rc1 libs/kimath/include/geometry/rtree/packed_rtree.h and rtree_node.h.

use super::{Branch, Link, MAXNODES, Node, RTree, Rect};
use crate::geom::stl_sort;

type Entry = ([i32; 2], [i32; 2], u32);

fn interleave_zero32(value: u32) -> u64 {
    let mut v = u64::from(value);
    v = (v | v << 16) & 0x0000ffff0000ffff;
    v = (v | v << 8) & 0x00ff00ff00ff00ff;
    v = (v | v << 4) & 0x0f0f0f0f0f0f0f0f;
    v = (v | v << 2) & 0x3333333333333333;
    (v | v << 1) & 0x5555555555555555
}

fn hilbert_xy2d(x: u32, y: u32) -> u64 {
    let (a, b, c, d) = (x ^ y, !(x ^ y), !(x | y), x & !y);
    let mut aa = a | (b >> 1);
    let mut bb = (a >> 1) ^ a;
    let mut cc = (c >> 1) ^ (b & (d >> 1)) ^ c;
    let mut dd = (a & (c >> 1)) ^ (d >> 1) ^ d;
    for shift in [2, 4, 8, 16] {
        let (a, b, c, d) = (aa, bb, cc, dd);
        aa = (a & (a >> shift)) ^ (b & (b >> shift));
        bb = (a & (b >> shift)) ^ (b & ((a ^ b) >> shift));
        cc ^= (a & (c >> shift)) ^ (b & (d >> shift));
        dd ^= (b & (c >> shift)) ^ ((a ^ b) & (d >> shift));
    }
    let i0 = x ^ y;
    let i1 = (dd ^ (dd >> 1)) | !(i0 | (cc ^ (cc >> 1)));
    (interleave_zero32(i1) << 1) | interleave_zero32(i0)
}

pub(crate) fn packed_order(entries: &[Entry]) -> Vec<usize> {
    let mut low = [i32::MAX; 2];
    let mut high = [i32::MIN; 2];
    let center = |(min, max, _): &Entry, axis: usize| min[axis] / 2 + max[axis] / 2;
    for entry in entries {
        for axis in 0..2 {
            let value = center(entry, axis);
            low[axis] = low[axis].min(value);
            high[axis] = high[axis].max(value);
        }
    }
    let mut order: Vec<_> = entries.iter().enumerate().map(|(index, entry)| {
        let coord = |axis: usize| {
            let range = f64::from(high[axis]) - f64::from(low[axis]);
            if range <= 0.0 {
                return 0;
            }
            let normalized = (f64::from(center(entry, axis)) - f64::from(low[axis])) / range;
            (normalized * f64::from(u32::MAX)) as u32
        };
        (hilbert_xy2d(coord(0), coord(1)), index)
    }).collect();
    if order.len() < 2048 {
        stl_sort::sort_by(&mut order, |a, b| a.0 < b.0);
    } else {
        order.sort_by_key(|entry| entry.0);
    }
    order.into_iter().map(|(_, index)| index).collect()
}

impl RTree<u32, i32> {
    pub(crate) fn pack_by_index(&mut self) {
        let mut entries = Vec::new();
        self.search_boxes([i32::MIN; 2], [i32::MAX; 2], |id, min, max| {
            entries.push((*min, *max, id));
            true
        });
        if entries.is_empty() {
            return;
        }
        entries.sort_unstable_by_key(|entry| entry.2);
        let order = packed_order(&entries);
        self.nodes.clear();
        for group in order.chunks(MAXNODES) {
            let mut node = Node::new(0);
            for &index in group {
                let (min, max, id) = entries[index];
                node.push(Branch { rect: Rect { min, max }, link: Link::Data(id) });
            }
            self.nodes.push(node);
        }
        let mut first = 0;
        let mut level = 1;
        while self.nodes.len() - first > 1 {
            let end = self.nodes.len();
            for start in (first..end).step_by(MAXNODES) {
                let mut parent = Node::new(level);
                for child in start..(start + MAXNODES).min(end) {
                    parent.push(Branch { rect: self.node_cover(child), link: Link::Child(child as u32) });
                }
                self.nodes.push(parent);
            }
            first = end;
            level += 1;
        }
        self.root = first;
    }
}
