use std::ops::Range;

use super::*;
use crate::camera::Turn;
use crate::encode::{KIND_ARC, KIND_CROSS, KIND_DISC};

const CHUNK: usize = CULL_GROUP as usize;
const GROUP: usize = 64;
const NO_BOUND: [i32; 4] = [1, 1, 0, 0];
const EMPTY_BOUND: [i32; 4] = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
const NEAR_PAD_PX: f64 = 16.0;

#[derive(Default)]
pub(super) struct Chunks {
    bounds: [Vec<[i32; 4]>; 2],
    groups: [Vec<[i32; 4]>; 2],
    items: [usize; 2],
    clear: Option<[f64; 4]>,
}

pub(super) trait Bounded {
    fn bound(&self) -> Option<[i64; 4]>;
}

impl Bounded for GpuPrim {
    fn bound(&self) -> Option<[i64; 4]> {
        let kind = self.kind & 0xFF;
        let at = |p: [i32; 2], r: i64| {
            let [x, y] = p.map(i64::from);
            [x - r, y - r, x + r, y + r]
        };
        let half_width = i64::from(self.i0).abs() / 2 + 1;
        match kind {
            0 => None,
            KIND_SEGMENT | KIND_EDGE => Some(union(at(self.p0, half_width), at(self.p1, half_width))),
            KIND_ARC => Some(at(self.p2, i64::from(self.i1).abs() + half_width)),
            KIND_DISC => Some(at(self.p0, i64::from(self.i0).abs() + 1)),
            KIND_CROSS => Some(at(self.p0, 0)),
            _ => Some(at(self.p0, f64::from(self.p1[0]).hypot(f64::from(self.p1[1])).ceil() as i64 + 1)),
        }
    }
}

impl Bounded for GpuTri {
    fn bound(&self) -> Option<[i64; 4]> {
        self.v
            .map(|corner| {
                let [x, y] = corner.map(i64::from);
                [x, y, x, y]
            })
            .into_iter()
            .reduce(union)
    }
}

pub(super) fn union<T: Ord>([ax0, ay0, ax1, ay1]: [T; 4], [bx0, by0, bx1, by1]: [T; 4]) -> [T; 4] {
    [ax0.min(bx0), ay0.min(by0), ax1.max(bx1), ay1.max(by1)]
}

fn chunk_bound<T: Bounded>(items: &[T]) -> [i32; 4] {
    let wide = items.iter().filter_map(Bounded::bound).reduce(union);
    wide.map_or(EMPTY_BOUND, narrowed)
}

fn group_bound(bounds: &[[i32; 4]]) -> [i32; 4] {
    if bounds.contains(&NO_BOUND) {
        return NO_BOUND;
    }
    bounds.iter().copied().fold(EMPTY_BOUND, union)
}

fn update<T: Bounded>(bounds: &mut Vec<[i32; 4]>, groups: &mut Vec<[i32; 4]>, before: usize, items: &[T], dirty: Option<&[Range<u32>]>) {
    let count = items.len().div_ceil(CHUNK);
    let changed: Vec<Range<usize>> = match dirty {
        None => vec![0..count],
        Some(ranges) => {
            let mut changed: Vec<Range<usize>> = ranges
                .iter()
                .map(|r| (r.start as usize).min(items.len())..(r.end as usize).min(items.len()))
                .filter(|r| r.start < r.end)
                .map(|r| r.start / CHUNK..r.end.div_ceil(CHUNK))
                .collect();
            let tail = before.min(items.len()) / CHUNK;
            if before != items.len() && tail < count {
                changed.push(tail..count);
            }
            changed
        }
    };
    bounds.resize(count, EMPTY_BOUND);
    for k in changed.iter().flat_map(Clone::clone) {
        bounds[k] = chunk_bound(&items[k * CHUNK..((k + 1) * CHUNK).min(items.len())]);
    }
    let group_count = count.div_ceil(GROUP);
    groups.resize(group_count, EMPTY_BOUND);
    let mut last = usize::MAX;
    for g in changed.iter().flat_map(|r| r.start / GROUP..r.end.div_ceil(GROUP)).chain(group_count.saturating_sub(1)..group_count) {
        if g != last {
            groups[g] = group_bound(&bounds[g * GROUP..((g + 1) * GROUP).min(count)]);
            last = g;
        }
    }
}

impl Chunks {
    pub(super) fn write(&mut self, prims: &[GpuPrim], tris: &[GpuTri], dirty: Option<(&[Range<u32>], &[Range<u32>])>) {
        update(&mut self.bounds[0], &mut self.groups[0], self.items[0], prims, dirty.map(|d| d.0));
        update(&mut self.bounds[1], &mut self.groups[1], self.items[1], tris, dirty.map(|d| d.1));
        self.items = [prims.len(), tris.len()];
        self.clear = None;
    }

    pub(super) fn count(&self, kind: usize) -> usize {
        self.bounds[kind].len()
    }

    pub(super) fn near(&self, kind: usize, views: &[View], into: &mut Vec<u32>) {
        let view = views[0];
        let scale = f64::from(view.scale);
        let point_px = scale / (f64::from(view.lod_scale) * POINTS_PER_VIEW_SCALE);
        let pad = NEAR_PAD_PX + CROSS_ARM * point_px;
        let [anchor_x, anchor_y] = view.anchor.map(f64::from);
        let turn = Turn { cos: f64::from(view.turn[0]), sin: f64::from(view.turn[1]) };
        let inverse = Turn { sin: -turn.sin, ..turn };
        let screens: Vec<[f64; 4]> = views
            .iter()
            .map(|v| v.clip.map(f64::from))
            .map(|[x0, y0, x1, y1]| {
                if turn == Turn::NONE {
                    return [x0 - anchor_x, y0 - anchor_y, x1 - anchor_x, y1 - anchor_y];
                }
                let [x, y] = turn.undo([(x0 + x1) / 2.0 - anchor_x, (y0 + y1) / 2.0 - anchor_y]);
                let [w, h] = inverse.span([x1 - x0, y1 - y0]);
                [x - w / 2.0, y - h / 2.0, x + w / 2.0, y + h / 2.0]
            })
            .collect();
        let [center_x, center_y] = view.center.map(i64::from);
        let near = |b: &[i32; 4]| {
            if *b == NO_BOUND {
                return true;
            }
            let [x0, y0, x1, y1] = *b;
            if x0 > x1 {
                return false;
            }
            let on_screen = |v: i32, center: i64| (i64::from(v) - center) as f64 * scale;
            let (ax, ay, bx, by) = (on_screen(x0, center_x), on_screen(y0, center_y), on_screen(x1, center_x), on_screen(y1, center_y));
            let (left, top, right, bottom) = (ax.min(bx), ay.min(by), ax.max(bx), ay.max(by));
            let pad = pad + [left, top, right, bottom].into_iter().fold(0.0f64, |m, v| m.max(v.abs())) * 1e-5;
            screens.iter().any(|&[sx0, sy0, sx1, sy1]| !(right + pad < sx0 || bottom + pad < sy0 || left - pad > sx1 || top - pad > sy1))
        };
        let bounds = &self.bounds[kind];
        for (g, group) in self.groups[kind].iter().enumerate() {
            if near(group) {
                let chunks = g * GROUP..((g + 1) * GROUP).min(bounds.len());
                into.extend(chunks.filter(|&k| near(&bounds[k])).map(|k| k as u32));
            }
        }
    }

    pub(super) fn reaches(&mut self, prims: &[GpuPrim], tris: &[GpuTri], reach: &Reach) -> bool {
        if self.items != [prims.len(), tris.len()] {
            return true;
        }
        let need = reach.need;
        let moving = reach.moved != [0.0; 2];
        let ([need_x0, need_y0, need_x1, need_y1], [moved_x, moved_y]) = (need, reach.moved);
        let from = [need_x0 - moved_x, need_y0 - moved_y, need_x1 - moved_x, need_y1 - moved_y];
        if self.clear.is_some_and(|clear| inside(need, clear) && inside(from, clear)) {
            return false;
        }
        let gap = |b: &[i32; 4]| {
            if *b == NO_BOUND {
                return f64::NEG_INFINITY;
            }
            let [x0, y0, x1, y1] = b.map(f64::from);
            if x0 > x1 {
                return f64::INFINITY;
            }
            let to = |[rx0, ry0, rx1, ry1]: [f64; 4]| (x0 - rx1).max(rx0 - x1).max(y0 - ry1).max(ry0 - y1);
            if moving { to(need).min(to(from)) } else { to(need) }
        };
        let mut free = reach.margin;
        if self.touched(0, prims, &gap, &mut free) || self.touched(1, tris, &gap, &mut free) {
            return true;
        }
        if !moving {
            self.clear = Some([need_x0 - free, need_y0 - free, need_x1 + free, need_y1 + free]);
        }
        false
    }

    fn touched<T: Bounded>(&self, kind: usize, items: &[T], gap: &impl Fn(&[i32; 4]) -> f64, free: &mut f64) -> bool {
        let bounds = &self.bounds[kind];
        for (g, group) in self.groups[kind].iter().enumerate() {
            if gap(group) >= *free {
                continue;
            }
            for k in g * GROUP..((g + 1) * GROUP).min(bounds.len()) {
                if gap(&bounds[k]) >= *free {
                    continue;
                }
                for item in &items[k * CHUNK..((k + 1) * CHUNK).min(items.len())] {
                    let Some(bound) = item.bound() else { continue };
                    let away = gap(&narrowed(bound));
                    if away <= 0.0 {
                        return true;
                    }
                    *free = free.min(away);
                }
            }
        }
        false
    }
}

pub(super) struct Reach {
    need: [f64; 4],
    margin: f64,
    moved: [f64; 2],
}

impl Reach {
    pub(super) fn new(camera: &Camera, size: (u32, u32), view: &View, moved: [i32; 2]) -> Reach {
        let nm_per_px = 1.0 / camera.pixels_per_nm;
        let point_px = f64::from(view.scale) / (f64::from(view.lod_scale) * POINTS_PER_VIEW_SCALE);
        let turn = camera.turn();
        let inverse = Turn { sin: -turn.sin, ..turn };
        let [half_w, half_h] = inverse.span([size.0, size.1].map(|n| (f64::from(n) / 2.0 + NEAR_PAD_PX + CROSS_ARM * point_px + 1.0) * nm_per_px));
        let [x, y] = camera.center;
        Reach { need: [x - half_w, y - half_h, x + half_w, y + half_h], margin: half_w.min(half_h), moved: moved.map(f64::from) }
    }
}

fn inside([x0, y0, x1, y1]: [f64; 4], [clear_x0, clear_y0, clear_x1, clear_y1]: [f64; 4]) -> bool {
    x0 > clear_x0 && y0 > clear_y0 && x1 < clear_x1 && y1 < clear_y1
}

fn narrowed(bound: [i64; 4]) -> [i32; 4] {
    match bound.map(i32::try_from) {
        [Ok(x0), Ok(y0), Ok(x1), Ok(y1)] => [x0, y0, x1, y1],
        _ => NO_BOUND,
    }
}
