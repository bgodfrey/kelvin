use std::ops::Range;

use kelvin_engine::geom::V2;
use rayon::prelude::*;

use crate::encode::{GpuPrim, GpuTri, KIND_ARC, KIND_CROSS, KIND_DISC, KIND_EDGE, KIND_RECT, KIND_SEGMENT};
use crate::scene::TRIS;

type Point = [f64; 2];

fn point(p: [i32; 2]) -> Point {
    p.map(f64::from)
}

fn place(at: V2) -> Point {
    [f64::from(at.x), f64::from(at.y)]
}

fn distance([px, py]: Point, [qx, qy]: Point) -> f64 {
    (px - qx).hypot(py - qy)
}

fn in_frame(prim: &GpuPrim, [px, py]: Point) -> Point {
    let [x, y] = point(prim.p0);
    let (dx, dy) = (px - x, py - y);
    let (cos, sin) = prim.rotation();
    let (cos, sin) = (f64::from(cos), f64::from(sin));
    [dx * cos + dy * sin, -dx * sin + dy * cos]
}

fn distance_to_segment([px, py]: Point, [ax, ay]: Point, [bx, by]: Point) -> f64 {
    let (dx, dy) = (bx - ax, by - ay);
    let length = dx * dx + dy * dy;
    let t = if length > 0.0 { (((px - ax) * dx + (py - ay) * dy) / length).clamp(0.0, 1.0) } else { 0.0 };
    (px - ax - t * dx).hypot(py - ay - t * dy)
}

fn on_sweep(p: Point, [cx, cy]: Point, s: Point, e: Point) -> bool {
    let angle = |[x, y]: Point| (y - cy).atan2(x - cx);
    let turn = |from: f64, to: f64| (to - from).rem_euclid(std::f64::consts::TAU);
    let sweep = turn(angle(s), angle(e));
    sweep == 0.0 || turn(angle(s), angle(p)) <= sweep
}

pub(crate) fn prim_hit(prim: &GpuPrim, at: V2, slop: f64) -> bool {
    let p = place(at);
    match prim.kind & 0xFF {
        KIND_SEGMENT => distance_to_segment(p, point(prim.p0), point(prim.p1)) <= f64::from(prim.i0) / 2.0 + slop,
        KIND_EDGE => distance_to_segment(p, point(prim.p0), point(prim.p1)) <= slop,
        KIND_DISC => {
            let d = distance(p, point(prim.p0));
            d <= f64::from(prim.i0) + slop && d >= f64::from(prim.i1) - slop
        }
        KIND_ARC => {
            let (s, e, c) = (point(prim.p0), point(prim.p1), point(prim.p2));
            let half = f64::from(prim.i0) / 2.0 + slop;
            let ring = (distance(p, c) - f64::from(prim.i1)).abs() <= half;
            let caps = distance(p, s) <= half || distance(p, e) <= half;
            caps || (ring && on_sweep(p, c, s, e))
        }
        KIND_RECT => {
            let ([x, y], [half_w, half_h]) = (in_frame(prim, p), point(prim.p1));
            x.abs() <= half_w + slop && y.abs() <= half_h + slop
        }
        KIND_CROSS => distance(p, point(prim.p0)) <= slop,
        _ => false,
    }
}

pub(crate) fn tri_hit(tri: &GpuTri, at: V2) -> bool {
    let p = place(at);
    let [a, b, c] = tri.v.map(point);
    let [px, py] = p;
    let side = |[ux, uy]: Point, [vx, vy]: Point| (vx - ux) * (py - uy) - (vy - uy) * (px - ux);
    let (d1, d2, d3) = (side(a, b), side(b, c), side(c, a));
    !((d1 < 0.0 || d2 < 0.0 || d3 < 0.0) && (d1 > 0.0 || d2 > 0.0 || d3 > 0.0))
}

pub(crate) fn join((a0, a1): (V2, V2), (b0, b1): (V2, V2)) -> (V2, V2) {
    (V2::new(a0.x.min(b0.x), a0.y.min(b0.y)), V2::new(a1.x.max(b1.x), a1.y.max(b1.y)))
}

pub(crate) fn overlap((a0, a1): (V2, V2), (b0, b1): (V2, V2)) -> bool {
    a0.x <= b1.x && a1.x >= b0.x && a0.y <= b1.y && a1.y >= b0.y
}

pub(crate) fn prim_bounds(prim: &GpuPrim) -> (V2, V2) {
    let around = |[ax, ay]: [i32; 2], [bx, by]: [i32; 2], rx: i32, ry: i32| {
        (V2::new(ax.min(bx).saturating_sub(rx), ay.min(by).saturating_sub(ry)), V2::new(ax.max(bx).saturating_add(rx), ay.max(by).saturating_add(ry)))
    };
    let grow = |a, b, r| around(a, b, r, r);
    match prim.kind & 0xFF {
        KIND_SEGMENT => grow(prim.p0, prim.p1, prim.i0 / 2),
        KIND_DISC => grow(prim.p0, prim.p0, prim.i0),
        KIND_CROSS => grow(prim.p0, prim.p0, 0),
        KIND_ARC => grow(prim.p2, prim.p2, prim.i1.saturating_add(prim.i0 / 2)),
        KIND_RECT => {
            let (cos, sin) = prim.rotation();
            let (cos, sin) = (f64::from(cos).abs(), f64::from(sin).abs());
            let [hx, hy] = point(prim.p1);
            around(prim.p0, prim.p0, (hx * cos + hy * sin).ceil() as i32, (hx * sin + hy * cos).ceil() as i32)
        }
        _ => grow(prim.p0, prim.p1, 0),
    }
}

pub(crate) fn tri_bounds(tri: &GpuTri) -> (V2, V2) {
    let [a, b, c] = tri.v.map(|[x, y]| V2::new(x, y));
    join(join((a, a), (b, b)), (c, c))
}

pub(crate) fn prim_distance(prim: &GpuPrim, at: V2) -> f64 {
    let p = place(at);
    match prim.kind & 0xFF {
        KIND_SEGMENT => (distance_to_segment(p, point(prim.p0), point(prim.p1)) - f64::from(prim.i0) / 2.0).max(0.0),
        KIND_EDGE => distance_to_segment(p, point(prim.p0), point(prim.p1)),
        KIND_DISC => {
            let d = distance(p, point(prim.p0));
            (d - f64::from(prim.i0)).max(f64::from(prim.i1) - d).max(0.0)
        }
        KIND_ARC => {
            let (s, e, c) = (point(prim.p0), point(prim.p1), point(prim.p2));
            let half = f64::from(prim.i0) / 2.0;
            let caps = distance(p, s).min(distance(p, e));
            let ring = if on_sweep(p, c, s, e) { (distance(p, c) - f64::from(prim.i1)).abs() } else { f64::INFINITY };
            (ring.min(caps) - half).max(0.0)
        }
        KIND_RECT => {
            let ([x, y], [half_w, half_h]) = (in_frame(prim, p), point(prim.p1));
            (x.abs() - half_w).max(0.0).hypot((y.abs() - half_h).max(0.0))
        }
        KIND_CROSS => distance(p, point(prim.p0)),
        _ => f64::INFINITY,
    }
}

pub(crate) fn tri_distance(tri: &GpuTri, at: V2) -> f64 {
    if tri_hit(tri, at) {
        return 0.0;
    }
    let p = place(at);
    let [a, b, c] = tri.v.map(point);
    distance_to_segment(p, a, b).min(distance_to_segment(p, b, c)).min(distance_to_segment(p, c, a))
}

const MAX_CELLS_PER_SIDE: i64 = 512;
const BIG_ITEM_CELLS: usize = 256;
const BUILD_BANDS: usize = 64;
const FRESH_LIMIT: usize = 1 << 14;

pub(crate) type Entry = (u32, u32);

fn is_first((_, chunk): Entry) -> bool {
    chunk & !TRIS == 0
}

fn band_slices<'a, 'c, T>(mut rest: &'a mut [T], counts: impl Iterator<Item = &'c Vec<u32>>) -> Vec<&'a mut [T]> {
    let mut out = Vec::new();
    for band in counts {
        let (head, tail) = rest.split_at_mut(band.iter().map(|&c| c as usize).sum());
        out.push(head);
        rest = tail;
    }
    out
}

#[derive(Clone)]
struct CellSpan {
    columns: Range<u16>,
    rows: Range<u16>,
}

impl CellSpan {
    fn is_big(&self) -> bool {
        self.columns.len() * self.rows.len() > BIG_ITEM_CELLS
    }

    fn meets(&self, other: &CellSpan) -> bool {
        self.columns.start < other.columns.end && other.columns.start < self.columns.end && self.rows.start < other.rows.end && other.rows.start < self.rows.end
    }

    fn cells(&self, width: usize) -> impl Iterator<Item = usize> + '_ {
        self.rows.clone().flat_map(move |y| self.columns.clone().map(move |x| usize::from(y) * width + usize::from(x)))
    }

    fn cells_in(&self, band: &Range<usize>, width: usize) -> impl Iterator<Item = usize> {
        let CellSpan { columns, rows } = self.clone();
        let first = band.start;
        (usize::from(rows.start).max(first)..usize::from(rows.end).min(band.end)).flat_map(move |y| columns.clone().map(move |x| (y - first) * width + usize::from(x)))
    }
}

#[derive(Default)]
struct Buckets<T> {
    offsets: Vec<u32>,
    items: Vec<T>,
}

impl<T: Clone + Default> Buckets<T> {
    fn sized<'c>(cells: usize, counts: impl Iterator<Item = &'c Vec<u32>>) -> Buckets<T> {
        let mut offsets = Vec::with_capacity(cells + 1);
        let mut end = 0u32;
        offsets.push(end);
        offsets.extend(counts.flatten().map(|count| {
            end += count;
            end
        }));
        Buckets { offsets, items: vec![T::default(); end as usize] }
    }

    fn cursor(&self, first_cell: usize, cells: usize) -> Vec<u32> {
        let starts = &self.offsets[first_cell..first_cell + cells];
        starts.iter().map(|&start| start - starts[0]).collect()
    }

    fn of(&self, cell: usize) -> &[T] {
        &self.items[self.offsets[cell] as usize..self.offsets[cell + 1] as usize]
    }
}

fn put<T>(slice: &mut [T], next: &mut u32, item: T) {
    slice[*next as usize] = item;
    *next += 1;
}

pub(crate) struct HitIndex {
    origin: V2,
    cell: i64,
    width: usize,
    height: usize,
    firsts: Buckets<u32>,
    rest: Buckets<Entry>,
    extra: Vec<Vec<Entry>>,
    big: Vec<(Entry, (V2, V2))>,
    fresh: Vec<(Entry, (V2, V2))>,
    built: usize,
    added: usize,
}

impl HitIndex {
    pub(crate) fn build(boxes: Vec<(Entry, (V2, V2))>) -> HitIndex {
        let (lo, hi) = boxes.par_iter().map(|&(_, b)| b).reduce_with(join).unwrap_or((V2::ZERO, V2::ZERO));
        let (across, down) = (i64::from(hi.x) - i64::from(lo.x), i64::from(hi.y) - i64::from(lo.y));
        let side = ((boxes.len() as f64).sqrt().ceil() as i64).clamp(1, MAX_CELLS_PER_SIDE);
        let cell = (across.max(down).max(1) / side).max(1) + 1;
        let (width, height) = ((across / cell + 1) as usize, (down / cell + 1) as usize);
        let mut index = HitIndex { origin: lo, cell, width, height, firsts: Buckets::default(), rest: Buckets::default(), extra: Vec::new(), big: Vec::new(), fresh: Vec::new(), built: boxes.len(), added: 0 };
        let spans: Vec<(Entry, CellSpan)> = boxes.par_iter().map(|&(entry, b)| (entry, index.span(b))).collect();
        index.big = boxes.iter().zip(&spans).filter(|(_, (_, span))| span.is_big()).map(|(&placed, _)| placed).collect();
        let rows_per_band = index.rows_per_band();
        let mut bands: Vec<Vec<&(Entry, CellSpan)>> = vec![Vec::new(); BUILD_BANDS];
        for member in spans.iter().filter(|(_, span)| !span.is_big()) {
            let rows = &member.1.rows;
            for band in &mut bands[usize::from(rows.start) / rows_per_band..=usize::from(rows.end - 1) / rows_per_band] {
                band.push(member);
            }
        }
        let rows_of = |band: usize| (band * rows_per_band).min(height)..((band + 1) * rows_per_band).min(height);
        let counted: Vec<[Vec<u32>; 2]> = bands
            .par_iter()
            .enumerate()
            .map(|(band, members)| {
                let rows = rows_of(band);
                let [mut firsts, mut rest] = [vec![0u32; rows.len() * width], vec![0u32; rows.len() * width]];
                for (entry, span) in members {
                    let counts = if is_first(*entry) { &mut firsts } else { &mut rest };
                    span.cells_in(&rows, width).for_each(|cell| counts[cell] += 1);
                }
                [firsts, rest]
            })
            .collect();
        let first_counts = || counted.iter().map(|[firsts, _]| firsts);
        let rest_counts = || counted.iter().map(|[_, rest]| rest);
        let mut firsts = Buckets::<u32>::sized(width * height, first_counts());
        let mut rest = Buckets::<Entry>::sized(width * height, rest_counts());
        let cursors: Vec<_> = (0..bands.len())
            .map(|band| {
                let rows = rows_of(band);
                let cells = rows.len() * width;
                (firsts.cursor(rows.start * width, cells), rest.cursor(rows.start * width, cells))
            })
            .collect();
        let slices = band_slices(&mut firsts.items, first_counts()).into_par_iter().zip(band_slices(&mut rest.items, rest_counts()));
        slices.zip(cursors).zip(&bands).enumerate().for_each(|(band, (((firsts, rest), (mut first_cursor, mut cursor)), members))| {
            let rows = rows_of(band);
            for (entry, span) in members {
                if is_first(*entry) {
                    span.cells_in(&rows, width).for_each(|cell| put(firsts, &mut first_cursor[cell], entry.0 | entry.1));
                } else {
                    span.cells_in(&rows, width).for_each(|cell| put(rest, &mut cursor[cell], *entry));
                }
            }
        });
        index.firsts = firsts;
        index.rest = rest;
        index
    }

    fn rows_per_band(&self) -> usize {
        self.height.div_ceil(BUILD_BANDS)
    }

    fn span(&self, (lo, hi): (V2, V2)) -> CellSpan {
        let at = |v: i32, origin: i32, cells: usize| ((i64::from(v) - i64::from(origin)) / self.cell).clamp(0, cells as i64 - 1) as u16;
        let columns = at(lo.x, self.origin.x, self.width)..at(hi.x, self.origin.x, self.width) + 1;
        let rows = at(lo.y, self.origin.y, self.height)..at(hi.y, self.origin.y, self.height) + 1;
        CellSpan { columns, rows }
    }

    pub(crate) fn add(&mut self, entry: Entry, b: (V2, V2)) -> bool {
        self.fresh.push((entry, b));
        if self.fresh.len() >= FRESH_LIMIT {
            self.flush();
        }
        self.added += 1;
        self.added <= self.built.max(1024)
    }

    fn flush(&mut self) {
        let fresh = std::mem::take(&mut self.fresh);
        let (big, small): (Vec<_>, Vec<_>) = fresh.into_iter().map(|placed| (placed, self.span(placed.1))).partition(|(_, span)| span.is_big());
        self.big.extend(big.into_iter().map(|(placed, _)| placed));
        let (width, rows_per_band) = (self.width, self.rows_per_band());
        if self.extra.is_empty() {
            self.extra = vec![Vec::new(); width * self.height];
        }
        self.extra.par_chunks_mut(rows_per_band * width).enumerate().for_each(|(band, cells)| {
            let first = band * rows_per_band;
            let rows = first..first + cells.len() / width;
            for ((entry, _), span) in &small {
                span.cells_in(&rows, width).for_each(|cell| cells[cell].push(*entry));
            }
        });
    }

    pub(crate) fn admits(&self, b: (V2, V2), lo: V2, hi: V2) -> bool {
        let span = self.span(b);
        if span.is_big() { overlap(b, (lo, hi)) } else { span.meets(&self.span((lo, hi))) }
    }

    pub(crate) fn query(&self, lo: V2, hi: V2) -> Vec<Entry> {
        let mut out: Vec<Entry> = self.big.iter().filter(|&&(_, b)| overlap(b, (lo, hi))).map(|&(entry, _)| entry).collect();
        out.extend(self.fresh.iter().filter(|&&(_, b)| self.admits(b, lo, hi)).map(|&(entry, _)| entry));
        for cell in self.span((lo, hi)).cells(self.width) {
            out.extend(self.firsts.of(cell).iter().map(|&packed| (packed & !TRIS, packed & TRIS)));
            out.extend_from_slice(self.rest.of(cell));
            if let Some(more) = self.extra.get(cell) {
                out.extend_from_slice(more);
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}
