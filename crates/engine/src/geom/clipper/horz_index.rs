// Port of KiCad 10.0.8 thirdparty/clipper2/Clipper2Lib/src/clipper.engine.cpp (ProcessHorzJoins and PointInPolygon over the output rings).
// Clipper2 is copyright Angus Johnson 2010-2026 and is under the Boost Software License 1.0 (https://www.boost.org/LICENSE_1_0.txt).

use super::core::{Point64, PointInPolygonResult, cross_product_sign};
use super::engine::OutPt;

#[derive(Clone, Copy)]
pub(super) struct StripeThresholds {
    pub(super) min_ops: usize,
    pub(super) min_ring: u32,
    pub(super) min_stripes: i32,
    pub(super) tall: i32,
}

impl StripeThresholds {
    const SHIPPED: StripeThresholds = StripeThresholds { min_ops: 2048, min_ring: 64, min_stripes: 16, tall: 16 };
    #[cfg(any(test, feature = "kernel-oracle"))]
    const LOWERED: StripeThresholds = StripeThresholds { min_ops: 4, min_ring: 0, min_stripes: 1, tall: 1 };

    pub(super) fn current() -> StripeThresholds {
        #[cfg(any(test, feature = "kernel-oracle"))]
        if LOWERED_ON_THIS_THREAD.with(std::cell::Cell::get) {
            return StripeThresholds::LOWERED;
        }
        StripeThresholds::SHIPPED
    }
}

#[cfg(any(test, feature = "kernel-oracle"))]
thread_local! {
    static LOWERED_ON_THIS_THREAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static BUILDS_ON_THIS_THREAD: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(any(test, feature = "kernel-oracle"))]
pub(super) fn thresholds_are_lowered() -> bool {
    LOWERED_ON_THIS_THREAD.with(std::cell::Cell::get)
}

#[cfg(any(test, feature = "kernel-oracle"))]
pub fn take_stripe_builds_on_this_thread() -> u64 {
    BUILDS_ON_THIS_THREAD.with(|cell| cell.replace(0))
}

#[cfg(any(test, feature = "kernel-oracle"))]
pub fn lower_stripe_thresholds_on_this_thread(lowered: bool) {
    LOWERED_ON_THIS_THREAD.with(|cell| cell.set(lowered));
}

pub(super) struct RingTags {
    uf_parent: Vec<u32>,
    root_to_outrec: Vec<u32>,
    outrec_root: Vec<u32>,
    ring_len: Vec<u32>,
}

impl RingTags {
    pub(super) fn new(outrec_count: usize, mut get_real: impl FnMut(u32) -> u32) -> Self {
        let mut uf_parent = Vec::with_capacity(outrec_count + 64);
        let mut root_to_outrec = Vec::with_capacity(outrec_count + 64);
        let mut outrec_root = Vec::with_capacity(outrec_count + 64);
        let ring_len = vec![0u32; outrec_count];
        for o in 0..outrec_count as u32 {
            let real = get_real(o);
            uf_parent.push(real);
            root_to_outrec.push(o);
            outrec_root.push(o);
        }
        RingTags { uf_parent, root_to_outrec, outrec_root, ring_len }
    }

    #[inline]
    pub(super) fn add_len(&mut self, root: u32) {
        self.ring_len[root as usize] += 1;
    }

    #[inline]
    pub(super) fn len_of_root(&self, root: u32) -> u32 {
        self.ring_len[root as usize]
    }

    #[inline]
    pub(super) fn find_root(&mut self, mut tag: u32) -> u32 {
        let mut root = tag;
        while self.uf_parent[root as usize] != root {
            root = self.uf_parent[root as usize];
        }
        while self.uf_parent[tag as usize] != root {
            let next = self.uf_parent[tag as usize];
            self.uf_parent[tag as usize] = root;
            tag = next;
        }
        root
    }

    #[inline]
    pub(super) fn outrec_of(&mut self, tag: u32) -> u32 {
        let r = self.find_root(tag);
        self.root_to_outrec[r as usize]
    }

    #[inline]
    pub(super) fn root_of_outrec(&self, outrec: u32) -> u32 {
        self.outrec_root[outrec as usize]
    }

    pub(super) fn merge(&mut self, or1: u32, or2: u32) {
        let r1 = self.outrec_root[or1 as usize];
        let r2 = self.outrec_root[or2 as usize];
        if r1 != r2 {
            self.uf_parent[r2 as usize] = r1;
            self.root_to_outrec[r1 as usize] = or1;
            self.ring_len[r1 as usize] += self.ring_len[r2 as usize];
            self.ring_len[r2 as usize] = 0;
        }
    }

    pub(super) fn swap_outrecs(&mut self, or1: u32, or2: u32) {
        let r1 = self.outrec_root[or1 as usize];
        let r2 = self.outrec_root[or2 as usize];
        self.outrec_root[or1 as usize] = r2;
        self.outrec_root[or2 as usize] = r1;
        self.root_to_outrec[r2 as usize] = or1;
        self.root_to_outrec[r1 as usize] = or2;
    }
    pub(super) fn split(&mut self, ops: &mut [OutPt], or1: u32, or2: u32, op_a: u32, op_b: u32) {
        while self.outrec_root.len() <= or2 as usize {
            let idx = self.outrec_root.len() as u32;
            self.outrec_root.push(idx);
        }
        let mut a = op_a;
        let mut b = op_b;
        let a_smaller = loop {
            a = ops[a as usize].next;
            b = ops[b as usize].next;
            if a == op_a {
                break true;
            }
            if b == op_b {
                break false;
            }
        };

        let new_tag = self.uf_parent.len() as u32;
        self.uf_parent.push(new_tag);
        self.ring_len.push(0);
        let r_old = self.outrec_root[or1 as usize];

        let mut cnt = 0u32;
        if a_smaller {
            self.root_to_outrec.push(or1);
            self.outrec_root[or1 as usize] = new_tag;
            self.root_to_outrec[r_old as usize] = or2;
            self.outrec_root[or2 as usize] = r_old;
            let mut cur = op_a;
            loop {
                ops[cur as usize].outrec = new_tag;
                cnt += 1;
                cur = ops[cur as usize].next;
                if cur == op_a {
                    break;
                }
            }
        } else {
            self.root_to_outrec.push(or2);
            self.outrec_root[or2 as usize] = new_tag;
            let mut cur = op_b;
            loop {
                ops[cur as usize].outrec = new_tag;
                cnt += 1;
                cur = ops[cur as usize].next;
                if cur == op_b {
                    break;
                }
            }
        }
        self.ring_len[new_tag as usize] = cnt;
        self.ring_len[r_old as usize] = self.ring_len[r_old as usize].saturating_sub(cnt);
    }
}

pub(super) struct DynamicStripeIndex {
    stripes: Vec<Vec<(u32, u32)>>,
    tall_edges: Vec<(u32, u32)>,
    y_min: i64,
    stripe_height: i64,
    stripe_count: i32,
    tall: i32,
}

impl DynamicStripeIndex {
    pub(super) fn build(ops: &[OutPt], tags: &mut RingTags, thresholds: StripeThresholds) -> Option<Self> {
        if ops.len() < thresholds.min_ops {
            return None;
        }
        let mut y_min = i64::MAX;
        let mut y_max = i64::MIN;
        let mut edge_count = 0usize;
        for (u, o) in ops.iter().enumerate() {
            let v = o.next as usize;
            if v != u {
                let root = tags.find_root(o.outrec);
                tags.add_len(root);
                let py = o.pt.y;
                if py < y_min { y_min = py; }
                if py > y_max { y_max = py; }
                edge_count += 1;
            }
        }
        if edge_count < thresholds.min_ops || y_max <= y_min {
            return None;
        }
        #[cfg(any(test, feature = "kernel-oracle"))]
        BUILDS_ON_THIS_THREAD.with(|cell| cell.set(cell.get() + 1));
        let stripe_count = ((edge_count as f64).sqrt() as i32).clamp(thresholds.min_stripes, 4096);
        let y_range = y_max - y_min;
        let stripe_height = ((y_range + i64::from(stripe_count) - 1) / i64::from(stripe_count)).max(1);
        let mut idx = DynamicStripeIndex {
            stripes: vec![Vec::new(); stripe_count as usize],
            tall_edges: Vec::new(),
            y_min,
            stripe_height,
            stripe_count,
            tall: thresholds.tall,
        };
        for u in 0..ops.len() as u32 {
            let v = ops[u as usize].next;
            if v != u {
                idx.insert_edge(ops, u, v);
            }
        }
        Some(idx)
    }

    #[inline]
    fn y_to_stripe(&self, y: i64) -> i32 {
        let s = (y - self.y_min) / self.stripe_height;
        if s < 0 { 0 } else if s >= i64::from(self.stripe_count) { self.stripe_count - 1 } else { s as i32 }
    }

    #[inline]
    pub(super) fn insert_edge(&mut self, ops: &[OutPt], u: u32, v: u32) {
        let a = ops[u as usize].pt;
        let b = ops[v as usize].pt;
        if a.x == b.x && a.y == b.y {
            return;
        }
        let s_min = self.y_to_stripe(a.y.min(b.y));
        let s_max = self.y_to_stripe(a.y.max(b.y));
        if s_max - s_min > self.tall {
            self.tall_edges.push((u, v));
        } else {
            for s in s_min..=s_max {
                self.stripes[s as usize].push((u, v));
            }
        }
    }

    pub(super) fn point_in_ring(
        &self,
        ops: &[OutPt],
        tags: &mut RingTags,
        pt: Point64,
        target_root: u32,
    ) -> PointInPolygonResult {
        let stripe = &self.stripes[self.y_to_stripe(pt.y) as usize];
        let mut inside = false;
        for &(u, v) in stripe.iter().chain(self.tall_edges.iter()) {
            let ou = &ops[u as usize];
            if ou.next != v {
                continue;
            }
            if tags.find_root(ou.outrec) != target_root {
                continue;
            }
            let a = ou.pt;
            let b = ops[v as usize].pt;
            let cross = cross_product_sign(a, b, pt);
            if cross == 0
                && pt.x >= a.x.min(b.x)
                && pt.x <= a.x.max(b.x)
                && pt.y >= a.y.min(b.y)
                && pt.y <= a.y.max(b.y)
            {
                if a.y == pt.y && b.y == pt.y && !ring_leaves_the_line(ops, u, pt.y) {
                    return PointInPolygonResult::IsOutside;
                }
                return PointInPolygonResult::IsOn;
            }
            if (a.y > pt.y) != (b.y > pt.y) && (if b.y > pt.y { cross > 0 } else { cross < 0 }) {
                inside = !inside;
            }
        }
        if inside { PointInPolygonResult::IsInside } else { PointInPolygonResult::IsOutside }
    }
}

fn ring_leaves_the_line(ops: &[OutPt], start: u32, y: i64) -> bool {
    let mut at = start;
    loop {
        if ops[at as usize].pt.y != y {
            return true;
        }
        at = ops[at as usize].next;
        if at == start {
            return false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::clipper::stripe::point_in_op_polygon;

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn range(&mut self, lo: i64, hi: i64) -> i64 {
            lo + (self.next() % ((hi - lo + 1) as u64)) as i64
        }
    }

    fn push_ring(ops: &mut Vec<OutPt>, points: &[(i64, i64)], label: u32) -> u32 {
        let start = ops.len() as u32;
        let n = points.len() as u32;
        for (i, &(x, y)) in points.iter().enumerate() {
            let i = i as u32;
            ops.push(OutPt { pt: Point64::new(x, y), next: start + (i + 1) % n, prev: start + (i + n - 1) % n, outrec: label, horz: false });
        }
        start
    }

    fn agree_on_random_rings(thresholds: StripeThresholds, filler_points: usize, cases: usize) -> usize {
        let mut rng = Rng(0xDEAD_BEEF_1234_5678);
        let mut compared = 0;
        for _ in 0..cases {
            let grid = [2, 3, 5, 8, 20][rng.range(0, 4) as usize];
            let cap = [6, 12, 40, 100][rng.range(0, 3) as usize];
            let mode = rng.range(0, 4);
            let mut ring: Vec<(i64, i64)> = Vec::new();
            let mut at = (rng.range(0, grid), rng.range(0, grid));
            for _ in 0..rng.range(3, cap) {
                match mode {
                    0 => at = (rng.range(0, grid), rng.range(0, grid)),
                    1 => {
                        if rng.range(0, 1) == 0 { at.0 = rng.range(0, grid) } else { at.1 = rng.range(0, grid) }
                    }
                    2 => {
                        if rng.range(0, 2) == 0 { at.1 = rng.range(0, 1) } else { at.0 = rng.range(0, grid) }
                    }
                    3 => at = (at.0 + rng.range(-1, 1), at.1 + rng.range(-1, 1)),
                    _ => at.0 = rng.range(0, grid),
                }
                ring.push(at);
                if rng.range(0, 7) == 0 {
                    ring.push(at);
                }
            }
            let mut ops = Vec::new();
            let start = push_ring(&mut ops, &ring, 0);
            let filler: Vec<(i64, i64)> = (0..filler_points).map(|_| (rng.range(-2, grid + 2), rng.range(-2, grid + 2))).collect();
            push_ring(&mut ops, &filler, 1);
            let mut tags = RingTags::new(2, |o| o);
            let Some(index) = DynamicStripeIndex::build(&ops, &mut tags, thresholds) else { continue };
            let root = tags.root_of_outrec(0);
            let first = ops[start as usize];
            if first.next == start || first.prev == first.next {
                continue;
            }
            for _ in 0..30 {
                let pt = Point64::new(rng.range(-1, grid + 1), rng.range(-1, grid + 1));
                assert_eq!(point_in_op_polygon(&ops, pt, start), index.point_in_ring(&ops, &mut tags, pt, root), "point ({}, {}) in ring {ring:?}", pt.x, pt.y);
                compared += 1;
            }
        }
        compared
    }

    #[test]
    fn the_stripe_test_equals_the_ring_test_at_the_lowered_thresholds_on_rings_of_every_shape() {
        assert!(agree_on_random_rings(StripeThresholds::LOWERED, 8, 20_000) > 100_000);
    }

    #[test]
    fn a_ring_whose_every_vertex_lies_on_the_query_line_holds_no_point() {
        let ring = [(0, 0), (0, 0), (1, 0), (2, 0), (1, 0), (2, 0)];
        let mut ops = Vec::new();
        let start = push_ring(&mut ops, &ring, 0);
        push_ring(&mut ops, &[(0, 5), (4, 5), (4, 9), (0, 9)], 1);
        let mut tags = RingTags::new(2, |o| o);
        let index = DynamicStripeIndex::build(&ops, &mut tags, StripeThresholds::LOWERED).expect("the lowered thresholds build the index");
        let root = tags.root_of_outrec(0);
        let pt = Point64::new(1, 0);
        assert_eq!(point_in_op_polygon(&ops, pt, start), PointInPolygonResult::IsOutside);
        assert_eq!(index.point_in_ring(&ops, &mut tags, pt, root), PointInPolygonResult::IsOutside);
    }
}
