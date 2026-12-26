// Port of KiCad 10.0.8 libs/kimath/src/geometry/shape_poly_set.cpp (Unfracture).

use std::collections::BTreeSet;

use super::{Polygon, ShapePolySet};
use crate::geom::seg::Seg;
use crate::geom::shape_line_chain::ShapeLineChain;

fn msvc_hash_int(v: i32) -> u64 {
    let mut h: u64 = 14695981039346656037;
    for byte in v.to_le_bytes() {
        h ^= u64::from(byte);
        h = h.wrapping_mul(1099511628211);
    }
    h
}

fn edge_hash(a: &Seg) -> u64 {
    let mut seed: u64 = 0xa82de1c0;
    for v in [a.a.x, a.b.x, a.a.y, a.b.y] {
        seed ^= msvc_hash_int(v).wrapping_add(0x9e3779b9).wrapping_add(seed << 6).wrapping_add(seed >> 2);
    }
    seed
}

fn compare_segs(s1: &Seg, s2: &Seg) -> bool {
    s1.a == s2.b && s1.b == s2.a
}

const MIN_BUCKETS: usize = 8;

struct MsvcEdgeSet<'a> {
    lc: &'a ShapeLineChain,
    buckets: Vec<Vec<i32>>,
    bucket_order: Vec<usize>,
    size: usize,
}

impl<'a> MsvcEdgeSet<'a> {
    fn new(lc: &'a ShapeLineChain) -> MsvcEdgeSet<'a> {
        MsvcEdgeSet { lc, buckets: vec![Vec::new(); MIN_BUCKETS], bucket_order: Vec::new(), size: 0 }
    }

    fn bucket(&self, index: i32) -> usize {
        edge_hash(&self.lc.csegment(index)) as usize & (self.buckets.len() - 1)
    }

    fn find(&self, index: i32) -> Option<i32> {
        let seg = self.lc.csegment(index);
        self.buckets[self.bucket(index)].iter().rev().copied().find(|&j| compare_segs(&seg, &self.lc.csegment(j)))
    }

    fn desired_grow_bucket_count(&self, for_size: usize) -> usize {
        let old_buckets = self.buckets.len();
        let req_buckets = for_size.max(old_buckets);
        if old_buckets >= req_buckets {
            return old_buckets;
        }
        if old_buckets < 512 && old_buckets * 8 >= req_buckets {
            return old_buckets * 8;
        }
        req_buckets.next_power_of_two()
    }

    fn rehash(&mut self, bucket_count: usize) {
        let order: Vec<i32> = self.bucket_order.iter().flat_map(|&b| self.buckets[b].iter().copied()).collect();
        self.buckets = vec![Vec::new(); bucket_count];
        self.bucket_order.clear();
        for index in order {
            self.place(index);
        }
    }

    fn place(&mut self, index: i32) {
        let b = self.bucket(index);
        if self.buckets[b].is_empty() {
            self.bucket_order.push(b);
        }
        self.buckets[b].push(index);
    }

    fn insert(&mut self, index: i32) {
        if self.find(index).is_some() {
            return;
        }
        if 1.0f32 < (self.size + 1) as f32 / self.buckets.len() as f32 {
            let bucket_count = self.desired_grow_bucket_count(self.size + 1);
            self.rehash(bucket_count);
        }
        self.place(index);
        self.size += 1;
    }
}

fn unfracture_single(poly: &mut Polygon) {
    let mut lc = poly[0].clone();
    lc.simplify(0);
    let seg_count = lc.segment_count();
    let mut edge_list: Vec<Option<i32>> = (0..seg_count).map(|i| Some(if i != seg_count - 1 { i + 1 } else { 0 })).collect();
    let mut unique_edges = MsvcEdgeSet::new(&lc);
    for i in 0..seg_count {
        unique_edges.insert(i);
    }
    for i in 0..seg_count {
        let Some(it) = unique_edges.find(i) else {
            continue;
        };
        if it == i {
            continue;
        }
        let (e1, e2) = if it > i { (i, it) } else { (it, i) };
        let e1_prev = if e1 - 1 < 0 { seg_count - 1 } else { e1 - 1 };
        let e2_prev = if e2 - 1 < 0 { seg_count - 1 } else { e2 - 1 };
        let e1_next = if e1 + 1 == seg_count { 0 } else { e1 + 1 };
        let e2_next = if e2 + 1 == seg_count { 0 } else { e2 + 1 };
        edge_list[e1_prev as usize] = Some(e2_next);
        edge_list[e2_prev as usize] = Some(e1_next);
        edge_list[i as usize] = None;
        edge_list[it as usize] = None;
    }
    let mut queue: BTreeSet<i32> = (0..seg_count).filter(|&i| edge_list[i as usize].is_some()).collect();
    let mut n = 0;
    let mut outline = -1;
    let mut result = Polygon::new();
    let mut max_poly = 0.0;
    while let Some(&e_first) = queue.first() {
        let mut e = Some(e_first);
        let mut edge_buf = Vec::new();
        while let Some(cur) = e {
            edge_buf.push(cur);
            e = edge_list[cur as usize];
            if e == Some(e_first) {
                break;
            }
        }
        let mut outl = ShapeLineChain::new();
        for &index in &edge_buf {
            outl.append(lc.cpoint(index), false);
            queue.remove(&index);
        }
        outl.set_closed(true);
        let area = outl.area(true).abs();
        if area > max_poly {
            outline = n;
            max_poly = area;
        }
        result.push(outl);
        n += 1;
    }
    if outline > 0 {
        result.swap(0, outline as usize);
    }
    *poly = result;
}

impl ShapePolySet {
    pub fn unfracture(&mut self) {
        for path in &mut self.polys {
            unfracture_single(path);
        }
        self.polys.retain(|path| !path.is_empty());
        self.simplify();
    }
}
