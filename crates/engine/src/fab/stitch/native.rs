// Port of KiCad 11.0.0-rc1 pcbnew/generators/pcb_via_stitch.cpp and libs/kimath/src/geometry/poisson_disk.cpp.
use super::{Board, BoardTrack, F_CU, FabError, Obstacles, ShapePolySet, V2};
use crate::geom::convert_basic_shapes_to_polygon::{transform_arc_to_polygon, transform_circle_to_polygon, transform_oval_to_polygon};
use crate::geom::seg::Seg;
use crate::geom::shape::ErrorLoc;
use crate::kicad11::stitch::Area;
use std::collections::BTreeMap;

pub(super) const LIMIT: usize = 20_000;

fn excessive() -> FabError {
    FabError::Invalid("stitch area exceeds the candidate limit".into())
}

struct Mt19937 {
    words: [u32; 624],
    cursor: usize,
}

impl Mt19937 {
    fn new(seed: u32) -> Self {
        let mut words = [seed; 624];
        for i in 1..624 {
            let x = words[i - 1];
            words[i] = 1812433253u32.wrapping_mul(x ^ (x >> 30)).wrapping_add(i as u32);
        }
        Self { words, cursor: 0 }
    }

    fn next(&mut self) -> u32 {
        let i = self.cursor;
        self.cursor = (i + 1) % 624;
        let pair = (self.words[i] & 0x80000000) | (self.words[self.cursor] & 0x7fffffff);
        let mut word = self.words[(i + 397) % 624] ^ (pair >> 1) ^ ((pair & 1) * 0x9908b0df);
        self.words[i] = word;
        word ^= word >> 11;
        word ^= (word << 7) & 0x9d2c5680;
        word ^= (word << 15) & 0xefc60000;
        word ^ (word >> 18)
    }

    fn uniform(&mut self) -> f64 {
        f64::from(self.next()) / 4294967296.0
    }

    fn pick(&mut self, n: usize) -> usize {
        if n == 1 {
            return 0;
        }
        let bucket = (1u64 << 32) / n as u64;
        loop {
            let i = (u64::from(self.next()) / bucket) as usize;
            if i < n {
                return i;
            }
        }
    }
}

fn baked_poisson_tile() -> Vec<(f64, f64)> {
    let mut rng = Mt19937::new(0x542c21fc);
    let y = rng.uniform();
    let mut samples = vec![(rng.uniform(), y)];
    let mut active = samples.clone();
    while !active.is_empty() {
        let i = rng.pick(active.len());
        let (x, y) = active[i];
        let next = (0..30).find_map(|_| {
            let theta = rng.uniform() * std::f64::consts::TAU;
            let rho = 0.125 + rng.uniform() * 0.125;
            let wrap = |v: f64| v - v.floor();
            let a = wrap(x + rho * theta.cos());
            let b = wrap(y + rho * theta.sin());
            let square = |d: f64| (d - d.round()).powi(2);
            samples.iter().all(|&(u, v)| square(u - a) + square(v - b) >= 0.015625).then_some((a, b))
        });
        if let Some(point) = next {
            samples.push(point);
            active.push(point);
        } else {
            active.swap_remove(i);
        }
    }
    samples
}

fn poisson(area: &Area, polygon: &ShapePolySet, seed: u32) -> Result<Vec<V2>, FabError> {
    let tile = baked_poisson_tile();
    let size = f64::from(area.pitch) * 8.0;
    let mut rng = Mt19937::new(seed);
    let (x, y) = (rng.uniform() * size, rng.uniform() * size);
    let bounds = polygon.bbox(0);
    let index = |p: i32, shift: f64| ((f64::from(p) - shift) / size).floor() as i64;
    let (left, right) = (index(bounds.x(), x), index(bounds.right(), x));
    let (top, bottom) = (index(bounds.y(), y), index(bounds.bottom(), y));
    if (right - left + 1) * (bottom - top + 1) > (LIMIT / tile.len()) as i64 {
        return Err(excessive());
    }
    let mut points = Vec::new();
    for j in top..=bottom {
        for i in left..=right {
            for &(u, v) in &tile {
                let p = V2::new((x + (i as f64 + u) * size).round() as i32, (y + (j as f64 + v) * size).round() as i32);
                if polygon.contains(p, -1, 0, false) && !area.positions.contains(&p) {
                    points.push(p);
                }
            }
        }
    }
    Ok(points)
}

fn guard(board: &Board, net: &str, area: &Area, polygon: &ShapePolySet, radius: i32, obstacles: &Obstacles) -> Result<Vec<V2>, FabError> {
    let mut envelope = ShapePolySet::new();
    let mut guarded = ShapePolySet::new();
    let bounds = polygon.bbox(0);
    let mut vertices = 0;
    for item in board.tracks.iter().filter(|item| board.net_name(item.net()) == net) {
        let item_bounds = match item {
            BoardTrack::Track(track) => track.bounding_box(board),
            BoardTrack::Via(via) => via.bounding_box(),
        };
        if !bounds.intersects(&item_bounds) {
            continue;
        }
        let margin = radius + obstacles.clearance(item.net()) + 7_000;
        for (target, extra) in [(&mut envelope, margin), (&mut guarded, 0)] {
            let mut shape = ShapePolySet::new();
            match item {
                BoardTrack::Via(v) => transform_circle_to_polygon(&mut shape, v.pos, v.width(F_CU) / 2 + extra, 5_000, ErrorLoc::Outside),
                BoardTrack::Track(t) => {
                    let width = t.width + 2 * extra;
                    match t.mid {
                        Some(mid) => transform_arc_to_polygon(&mut shape, t.start, mid, t.end, width, 5_000, ErrorLoc::Outside),
                        None => transform_oval_to_polygon(&mut shape, t.start, t.end, width, 5_000, ErrorLoc::Outside, 0),
                    }
                }
            }
            vertices += shape.total_vertices();
            if vertices > LIMIT as i32 * 20 {
                return Err(excessive());
            }
            target.boolean_add(&shape);
        }
    }
    envelope.simplify();
    guarded.simplify();
    let pitch = f64::from(area.pitch);
    let min_dist = (pitch * 0.7).floor();
    let mut points: Vec<V2> = Vec::new();
    let mut count = 0;
    for o in 0..envelope.outline_count() {
        let chain = envelope.coutline(o);
        let mut cursor = 0.0;
        let mut next = pitch / 2.0;
        for i in 0..chain.segment_count() {
            let seg = chain.csegment(i);
            let dx = f64::from(seg.b.x) - f64::from(seg.a.x);
            let dy = f64::from(seg.b.y) - f64::from(seg.a.y);
            let length = dx.hypot(dy);
            if length < 1.0 {
                continue;
            }
            while next <= cursor + length {
                count += 1;
                if count > LIMIT {
                    return Err(excessive());
                }
                let t = (next - cursor) / length;
                next += pitch;
                let p = V2::new((f64::from(seg.a.x) + t * dx).round() as i32, (f64::from(seg.a.y) + t * dy).round() as i32);
                if polygon.contains(p, -1, 0, false)
                    && obstacles.blocked(p).is_none()
                    && points.iter().all(|&q| p.distance(q) >= min_dist || guarded.collide_seg(&Seg::new(p, q), 0, None, None))
                {
                    points.push(p);
                }
            }
            cursor += length;
        }
    }
    points.retain(|&p| area.positions.iter().all(|&q| p.distance(q) >= f64::from(area.pitch / 4)));
    Ok(points)
}

pub(super) fn places(board: &Board, area: &Area, radius: i32, obstacles: &Obstacles) -> Result<Vec<V2>, FabError> {
    let mut polygon = area.polygon();
    if let Some(net) = &area.guarded {
        return guard(board, net, area, &polygon, radius, obstacles);
    }
    let mut layers = BTreeMap::new();
    for zone in board.zones.iter().filter(|z| !z.is_rule_area && board.net_name(z.net) == area.net) {
        for layer in zone.layers.copper_only().seq() {
            let mut fill = zone.fill_poly_set(layer);
            fill.unfracture();
            layers.entry(layer).or_insert_with(ShapePolySet::new).boolean_add(&fill);
        }
    }
    let mut covered = ShapePolySet::new();
    let mut overlap = ShapePolySet::new();
    for fill in layers.into_values() {
        let mut both = fill.clone();
        both.boolean_intersection(&covered);
        overlap.boolean_add(&both);
        covered.boolean_add(&fill);
    }
    polygon.boolean_intersection(&overlap);
    if polygon.outline_count() == 0 {
        return Ok(Vec::new());
    }
    if let Some(seed) = area.poisson_seed {
        return poisson(area, &polygon, seed);
    }
    area.grid(&polygon, LIMIT).ok_or_else(excessive)
}
