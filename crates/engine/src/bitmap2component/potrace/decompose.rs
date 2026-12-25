// Port of KiCad 10.0.8 thirdparty/potrace/src/decompose.cpp (bm_to_pathlist: the decomposition of a bitmap into paths and their tree).

use super::{Bitmap, Params, PrivPath, Sign, TurnPolicy};

const WORDBITS: i32 = 64;

const DETRAND_TABLE: [u8; 256] = [
    0, 1, 1, 0, 1, 0, 1, 1, 0, 1, 1, 0, 0, 1, 1, 1, 0, 0, 0, 1, 1, 1, 0, 1, 0, 1, 1, 0, 1, 0, 0, 0, 0, 0, 0, 1, 1, 1, 0, 1, 1, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0, 0, 1, 1, 0, 0, 0, 1, 0, 1, 1, 1, 1, 1,
    1, 0, 1, 1, 1, 1, 1, 1, 1, 0, 1, 1, 0, 1, 1, 1, 1, 0, 1, 0, 0, 0, 1, 1, 0, 0, 0, 0, 1, 0, 1, 1, 0, 0, 1, 1, 1, 0, 0, 1, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 1, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0,
    1, 0, 1, 0, 0, 1, 0, 0, 1, 0, 1, 1, 1, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 1, 0, 1, 0, 0, 1, 1, 0, 1, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 1, 1, 1, 0, 1, 1, 0, 0, 1, 1, 0, 0, 1,
    1, 0, 1, 1, 0, 0, 0, 1, 1, 1, 1, 0, 1, 0, 0, 0, 0, 1, 0, 1, 1, 1, 0, 0, 0, 1, 0, 1, 1, 0, 0, 1, 1, 1, 0, 1, 0, 0, 1, 1, 0, 0, 1, 1, 1, 0, 0, 1, 1, 1, 0, 0, 0, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0,
];

fn detrand(x: i32, y: i32) -> u8 {
    let z = 0x04b3e375i32.wrapping_mul(x) ^ y;
    z.wrapping_mul(0x05a8ef93).to_le_bytes().iter().fold(0, |parity, &byte| parity ^ DETRAND_TABLE[usize::from(byte)])
}

struct BBox {
    x0: i32,
    x1: i32,
    y0: i32,
    y1: i32,
}

fn clear_bm_with_bbox(bm: &mut Bitmap, bbox: &BBox) {
    let imin = bbox.x0 / WORDBITS;
    let imax = (bbox.x1 + WORDBITS - 1) / WORDBITS;
    for y in bbox.y0..bbox.y1 {
        for x in (imin * WORDBITS)..(imax * WORDBITS).min(bm.w) {
            bm.set(x, y, false);
        }
    }
}

fn majority(bm: &Bitmap, x: i32, y: i32) -> bool {
    for i in 2..5 {
        let mut ct = 0;
        for a in (-i + 1)..i {
            ct += if bm.get(x + a, y + i - 1) { 1 } else { -1 };
            ct += if bm.get(x + i - 1, y + a - 1) { 1 } else { -1 };
            ct += if bm.get(x + a - 1, y - i) { 1 } else { -1 };
            ct += if bm.get(x - i, y + a) { 1 } else { -1 };
        }
        if ct > 0 {
            return true;
        } else if ct < 0 {
            return false;
        }
    }
    false
}

fn xor_to_ref(bm: &mut Bitmap, x: i32, y: i32, xa: i32) {
    for i in x.min(xa)..x.max(xa) {
        let value = bm.get(i, y);
        bm.set(i, y, !value);
    }
}

fn xor_path(bm: &mut Bitmap, p: &PrivPath) {
    let (Some(first), Some(last)) = (p.pt.first(), p.pt.last()) else { return };
    let mut y1 = last.1;
    let xa = first.0 & -WORDBITS;
    for &(x, y) in &p.pt {
        if y != y1 {
            xor_to_ref(bm, x, y.min(y1), xa);
            y1 = y;
        }
    }
}

fn setbbox_path(p: &PrivPath) -> BBox {
    let mut bbox = BBox { y0: i32::MAX, y1: 0, x0: i32::MAX, x1: 0 };
    for &(x, y) in &p.pt {
        bbox.x0 = bbox.x0.min(x);
        bbox.x1 = bbox.x1.max(x);
        bbox.y0 = bbox.y0.min(y);
        bbox.y1 = bbox.y1.max(y);
    }
    bbox
}

fn findpath(bm: &Bitmap, x0: i32, y0: i32, sign: Sign, turnpolicy: TurnPolicy) -> PrivPath {
    let (mut x, mut y) = (x0, y0);
    let (mut dirx, mut diry) = (0i32, -1i32);
    let mut pt: Vec<(i32, i32)> = Vec::new();
    let mut area: u64 = 0;
    loop {
        pt.push((x, y));
        x += dirx;
        y += diry;
        area = area.wrapping_add_signed(i64::from(x) * i64::from(diry));
        if x == x0 && y == y0 {
            break;
        }
        let c = bm.get(x + (dirx + diry - 1) / 2, y + (diry - dirx - 1) / 2);
        let d = bm.get(x + (dirx - diry - 1) / 2, y + (diry + dirx - 1) / 2);
        if c && !d {
            let right = turnpolicy == TurnPolicy::Right
                || (turnpolicy == TurnPolicy::Black && sign == Sign::Plus)
                || (turnpolicy == TurnPolicy::White && sign == Sign::Minus)
                || (turnpolicy == TurnPolicy::Random && detrand(x, y) != 0)
                || (turnpolicy == TurnPolicy::Majority && majority(bm, x, y))
                || (turnpolicy == TurnPolicy::Minority && !majority(bm, x, y));
            if right {
                (dirx, diry) = (diry, -dirx);
            } else {
                (dirx, diry) = (-diry, dirx);
            }
        } else if c {
            (dirx, diry) = (diry, -dirx);
        } else if !d {
            (dirx, diry) = (-diry, dirx);
        }
    }
    PrivPath { pt, area: i32::try_from(area).unwrap_or(i32::MAX), sign }
}

#[derive(Clone, Copy, Default)]
struct Links {
    next: Option<usize>,
    sibling: Option<usize>,
    childlist: Option<usize>,
}

struct Chain {
    head: Option<usize>,
    tail: Option<usize>,
}

impl Chain {
    fn new() -> Chain {
        Chain { head: None, tail: None }
    }

    fn push(&mut self, links: &mut [Links], p: usize) {
        links[p].next = None;
        match self.tail {
            Some(tail) => links[tail].next = Some(p),
            None => self.head = Some(p),
        }
        self.tail = Some(p);
    }

    fn append_rest(&mut self, links: &mut [Links], rest: Option<usize>) {
        if rest.is_none() {
            return;
        }
        match self.tail {
            Some(tail) => links[tail].next = rest,
            None => self.head = rest,
        }
    }
}

fn pathlist_to_tree(paths: &[PrivPath], bm: &mut Bitmap) -> Vec<usize> {
    let first = if paths.is_empty() { None } else { Some(0) };
    let mut links: Vec<Links> = (0..paths.len()).map(|i| Links { next: (i + 1 < paths.len()).then_some(i + 1), ..Links::default() }).collect();
    bm.clear();
    let mut walk = first;
    while let Some(p) = walk {
        let next = links[p].next;
        links[p].sibling = next;
        links[p].childlist = None;
        walk = next;
    }
    let mut heap = first;
    while let Some(cur_head) = heap {
        heap = links[cur_head].childlist;
        links[cur_head].childlist = None;
        let head = cur_head;
        let mut cur = links[head].next;
        links[head].next = None;
        xor_path(bm, &paths[head]);
        let bbox = setbbox_path(&paths[head]);
        let mut inside = Chain::new();
        let mut outside = Chain::new();
        while let Some(p) = cur {
            cur = links[p].next;
            links[p].next = None;
            if paths[p].pt[0].1 <= bbox.y0 {
                outside.push(&mut links, p);
                outside.append_rest(&mut links, cur);
                break;
            }
            let (px, py) = paths[p].pt[0];
            if bm.get(px, py - 1) {
                inside.push(&mut links, p);
            } else {
                outside.push(&mut links, p);
            }
        }
        links[head].childlist = inside.head;
        links[head].next = outside.head;
        clear_bm_with_bbox(bm, &bbox);
        if let Some(next) = links[head].next {
            links[next].childlist = heap;
            heap = Some(next);
        }
        if let Some(child) = links[head].childlist {
            links[child].childlist = heap;
            heap = Some(child);
        }
    }
    let mut p = first;
    while let Some(pi) = p {
        let p1 = links[pi].sibling;
        links[pi].sibling = links[pi].next;
        p = p1;
    }
    let mut heap = first;
    if let Some(h) = heap {
        links[h].next = None;
    }
    let mut out = Chain::new();
    let mut order = Vec::new();
    while let Some(h) = heap {
        let mut heap1 = links[h].next;
        let mut p = Some(h);
        while let Some(pi) = p {
            out.push(&mut links, pi);
            order.push(pi);
            let mut p1 = links[pi].childlist;
            while let Some(child) = p1 {
                out.push(&mut links, child);
                order.push(child);
                if let Some(grand) = links[child].childlist {
                    let mut tail = heap1;
                    while let Some(t) = tail {
                        match links[t].next {
                            Some(n) => tail = Some(n),
                            None => break,
                        }
                    }
                    links[grand].next = None;
                    match tail {
                        Some(t) => links[t].next = Some(grand),
                        None => heap1 = Some(grand),
                    }
                }
                p1 = links[child].sibling;
            }
            p = links[pi].sibling;
        }
        heap = heap1;
    }
    order
}

fn findnext(bm: &Bitmap, xp: i32, yp: i32) -> Option<(i32, i32)> {
    let mut x0 = xp & !(WORDBITS - 1);
    let mut y = yp;
    while y >= 0 {
        let mut x = x0;
        while x < bm.w && x >= 0 {
            for xx in x..(x + WORDBITS).min(bm.w) {
                if bm.get(xx, y) {
                    return Some((xx, y));
                }
            }
            x += WORDBITS;
        }
        x0 = 0;
        y -= 1;
    }
    None
}

pub(super) fn bm_to_pathlist(bm: &Bitmap, params: &Params) -> Vec<PrivPath> {
    let mut bm1 = bm.clone();
    let mut paths: Vec<PrivPath> = Vec::new();
    let mut x = 0;
    let mut y = bm1.h - 1;
    while let Some((fx, fy)) = findnext(&bm1, x, y) {
        x = fx;
        y = fy;
        let sign = if bm.get(x, y) { Sign::Plus } else { Sign::Minus };
        let p = findpath(&bm1, x, y + 1, sign, params.turnpolicy);
        xor_path(&mut bm1, &p);
        if p.area > params.turdsize {
            paths.push(p);
        }
    }
    let order = pathlist_to_tree(&paths, &mut bm1);
    let mut taken: Vec<Option<PrivPath>> = paths.into_iter().map(Some).collect();
    order.into_iter().filter_map(|index| taken[index].take()).collect()
}
