
use bytemuck::{Pod, Zeroable};
use kelvin_engine::geom::V2;

use crate::scene::{Corners, Shape};

pub(crate) const KIND_SEGMENT: u32 = 1;
pub(crate) const KIND_EDGE: u32 = 2;
pub(crate) const KIND_ARC: u32 = 3;
pub(crate) const KIND_DISC: u32 = 4;
pub(crate) const KIND_RECT: u32 = 5;
pub(crate) const KIND_CROSS: u32 = 6;
pub(crate) const CORNERS_SHIFT: u32 = 8;
pub(crate) const AXIS_ALIGNED: u32 = 1 << 12;
pub(crate) const ARC_WIDE: u32 = 1 << 13;
const PARALLEL_POLYGON_POINTS: usize = 20_000;
pub static PRIMS_ALL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static PRIMS_HIDDEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static EARCUT_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static EARCUT_POINTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static EARCUT_CALLS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub(crate) struct GpuPrim {
    pub p0: [i32; 2],
    pub p1: [i32; 2],
    pub p2: [i32; 2],
    pub i0: i32,
    pub i1: i32,
    pub kind: u32,
    pub shape: u32,
}

impl GpuPrim {
    pub(crate) fn rotation(&self) -> (f32, f32) {
        (f32::from_bits(self.p2[0] as u32), f32::from_bits(self.p2[1] as u32))
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub(crate) struct GpuTri {
    pub v: [[i32; 2]; 3],
    pub edges: u32,
    pub shape: u32,
}

pub(crate) fn encodes_to_one_primitive(shape: &Shape) -> bool {
    match shape {
        Shape::Segment { .. }
        | Shape::Arc { .. }
        | Shape::Cross { .. }
        | Shape::Hairline { .. }
        | Shape::HairlineArc { .. }
        | Shape::Circle { .. }
        | Shape::Ring { .. }
        | Shape::Rect { .. }
        | Shape::RoundRect { .. }
        | Shape::Oval { .. }
        | Shape::ChamferRect { .. }
        | Shape::Image { .. } => true,
        Shape::Polygon { .. } | Shape::Polyline { .. } => false,
    }
}

pub(crate) fn encode(shape: &Shape, id: u32, prims: &mut Vec<GpuPrim>, tris: &mut Vec<GpuTri>) {
    match *shape {
        Shape::Segment { a, b, width } => prims.push(segment(a, b, width, id)),
        Shape::Cross { center } => prims.push(GpuPrim { p0: [center.x, center.y], kind: KIND_CROSS, shape: id, ..GpuPrim::default() }),
        Shape::Hairline { a, b } => prims.push(segment(a, b, 0, id)),
        Shape::Arc { center, radius, start, end, width } => prims.push(arc(center, radius, start, end, width, id)),
        Shape::HairlineArc { center, radius, start, end } => prims.push(arc(center, radius, start, end, 0, id)),
        Shape::Circle { center, radius } => prims.push(disc(center, radius, 0, id)),
        Shape::Ring { center, radius, width } => {
            prims.push(disc(center, radius + width / 2, (radius - width / 2).max(0), id))
        }
        Shape::Rect { center, size, rotation } => prims.push(rect(center, size, 0, 0, Corners(0), rotation, id)),
        Shape::RoundRect { center, size, radius, rotation } => {
            prims.push(rect(center, size, radius, 0, Corners(0), rotation, id))
        }
        Shape::Oval { center, size, rotation } => {
            prims.push(rect(center, size, size.x.min(size.y) / 2, 0, Corners(0), rotation, id))
        }
        Shape::ChamferRect { center, size, chamfer, corners, radius, rotation } => {
            prims.push(rect(center, size, radius, chamfer, corners, rotation, id))
        }
        Shape::Polygon { ref outline, ref holes } => polygon(outline, holes, id, prims, tris),
        Shape::Polyline { ref points, width } => {
            prims.extend(points.windows(2).map(|p| segment(p[0], p[1], width, id)));
        }
        Shape::Image { min, max, .. } => {
            let center = V2::new(min.x + (max.x - min.x) / 2, min.y + (max.y - min.y) / 2);
            prims.push(rect(center, max - min, 0, 0, Corners(0), 0.0, id))
        }
    }
}

fn arc(center: V2, radius: i32, start: V2, end: V2, width: i32, id: u32) -> GpuPrim {
    let from_center = |p: V2| (i128::from(p.x) - i128::from(center.x), i128::from(p.y) - i128::from(center.y));
    let (s, e) = (from_center(start), from_center(end));
    let cross = s.0 * e.1 - s.1 * e.0;
    let dot = s.0 * e.0 + s.1 * e.1;
    let wide = cross < 0 || (cross == 0 && dot > 0);
    GpuPrim {
        p0: [start.x, start.y],
        p1: [end.x, end.y],
        p2: [center.x, center.y],
        i0: width,
        i1: radius,
        kind: KIND_ARC | if wide { ARC_WIDE } else { 0 },
        shape: id,
        ..GpuPrim::default()
    }
}

fn segment(a: V2, b: V2, width: i32, id: u32) -> GpuPrim {
    GpuPrim { p0: [a.x, a.y], p1: [b.x, b.y], i0: width, kind: KIND_SEGMENT, shape: id, ..GpuPrim::default() }
}

fn disc(center: V2, outer: i32, inner: i32, id: u32) -> GpuPrim {
    GpuPrim { p0: [center.x, center.y], i0: outer, i1: inner, kind: KIND_DISC, shape: id, ..GpuPrim::default() }
}

fn rect(center: V2, size: V2, radius: i32, chamfer: i32, corners: Corners, rotation: f64, id: u32) -> GpuPrim {
    let half = [size.x / 2, size.y / 2];
    let quarter = rotation / std::f64::consts::FRAC_PI_2;
    let (cos, sin, aligned) = if (quarter - quarter.round()).abs() < 1e-12 {
        let (c, s) = [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)][quarter.round().rem_euclid(4.0) as usize];
        (c, s, AXIS_ALIGNED)
    } else {
        (rotation.cos() as f32, rotation.sin() as f32, 0)
    };
    GpuPrim {
        p0: [center.x, center.y],
        p1: half,
        i0: radius.clamp(0, half[0].min(half[1])),
        i1: chamfer.clamp(0, half[0].min(half[1])),
        p2: [cos.to_bits() as i32, sin.to_bits() as i32],
        kind: KIND_RECT | aligned | (u32::from(corners.0 & 15) << CORNERS_SHIFT),
        shape: id,
        ..GpuPrim::default()
    }
}

fn polygon(outline: &[V2], holes: &[Vec<V2>], id: u32, prims: &mut Vec<GpuPrim>, tris: &mut Vec<GpuTri>) {
    let mut rings: Vec<Vec<V2>> = Vec::with_capacity(1 + holes.len());
    for (i, ring) in std::iter::once(outline).chain(holes.iter().map(Vec::as_slice)).enumerate() {
        let mut ring = simplify(ring);
        if ring.len() < 3 {
            if i == 0 {
                return;
            }
            continue;
        }
        if (signed_area(&ring) > 0) != (i == 0) {
            ring.reverse();
        }
        rings.push(ring);
    }
    let mut points: Vec<[f64; 2]> = Vec::new();
    let mut starts: Vec<u32> = Vec::new();
    let mut ring_of: Vec<(u32, u32)> = Vec::new();
    for ring in &rings {
        let start = points.len() as u32;
        if start > 0 {
            starts.push(start);
        }
        points.extend(ring.iter().map(|p| [f64::from(p.x), f64::from(p.y)]));
        ring_of.extend(std::iter::repeat_n((start, ring.len() as u32), ring.len()));
    }
    let flat: Vec<V2> = rings.concat();
    let next = |k: u32| {
        let (start, len) = ring_of[k as usize];
        start + (k - start + 1) % len
    };
    let slits = || {
        let mut directed: Vec<(V2, V2)> = (0..flat.len() as u32).map(|k| (flat[k as usize], flat[next(k) as usize])).collect();
        directed.sort_unstable();
        (0..flat.len() as u32).map(|k| directed.binary_search(&(flat[next(k) as usize], flat[k as usize])).is_ok()).collect::<Vec<bool>>()
    };
    let cut = || {
        let mut indices: Vec<u32> = Vec::new();
        let started = kelvin_engine::trace::enabled().then(std::time::Instant::now);
        earcut::Earcut::new().earcut(points, &starts, &mut indices);
        if let Some(started) = started {
            EARCUT_NS.fetch_add(started.elapsed().as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
            EARCUT_POINTS.fetch_add(flat.len() as u64, std::sync::atomic::Ordering::Relaxed);
            EARCUT_CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        indices
    };
    let (indices, slit_after) = if flat.len() >= PARALLEL_POLYGON_POINTS { rayon::join(cut, slits) } else { (cut(), slits()) };
    for k in 0..flat.len() as u32 {
        if !slit_after[k as usize] {
            let (a, b) = (flat[k as usize], flat[next(k) as usize]);
            prims.push(GpuPrim { p0: [a.x, a.y], p1: [b.x, b.y], kind: KIND_EDGE, shape: id, ..GpuPrim::default() });
        }
    }
    let boundary = |i: u32, j: u32| {
        if ring_of[i as usize].0 != ring_of[j as usize].0 {
            false
        } else if next(i) == j {
            !slit_after[i as usize]
        } else {
            next(j) == i && !slit_after[j as usize]
        }
    };
    for t in indices.chunks_exact(3) {
        let mut edges = 0;
        for k in 0..3 {
            if boundary(t[k], t[(k + 1) % 3]) {
                edges |= 1 << k;
            }
        }
        let v = |k: usize| [flat[t[k] as usize].x, flat[t[k] as usize].y];
        tris.push(GpuTri { v: [v(0), v(1), v(2)], edges, shape: id });
    }
}

fn ring_edges(ring: &[V2]) -> impl Iterator<Item = (V2, V2)> + '_ {
    ring.iter().copied().zip(ring.iter().copied().cycle().skip(1))
}

fn simplify(ring: &[V2]) -> Vec<V2> {
    let mut out: Vec<V2> = Vec::with_capacity(ring.len());
    for &p in ring {
        if out.last() != Some(&p) {
            out.push(p);
        }
    }
    while out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    let n = out.len();
    if n < 3 {
        return out;
    }
    (0..n).filter(|&i| !collinear_between(out[(i + n - 1) % n], out[i], out[(i + 1) % n])).map(|i| out[i]).collect()
}

fn collinear_between(a: V2, b: V2, c: V2) -> bool {
    let (ab, bc) = (b - a, c - b);
    let cross = i64::from(ab.x) * i64::from(bc.y) - i64::from(ab.y) * i64::from(bc.x);
    let dot = i64::from(ab.x) * i64::from(bc.x) + i64::from(ab.y) * i64::from(bc.y);
    cross == 0 && dot > 0
}

fn signed_area(ring: &[V2]) -> i128 {
    ring_edges(ring).map(|(a, b)| i128::from(a.x) * i128::from(b.y) - i128::from(b.x) * i128::from(a.y)).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encoded(outline: Vec<V2>) -> (Vec<GpuPrim>, Vec<GpuTri>) {
        let (mut prims, mut tris) = (Vec::new(), Vec::new());
        encode(&Shape::Polygon { outline, holes: vec![] }, 0, &mut prims, &mut tris);
        (prims, tris)
    }

    #[test]
    fn a_shape_that_encodes_to_one_primitive_is_one_primitive_and_no_triangle() {
        let (a, b, c) = (V2::new(0, 0), V2::new(40, 0), V2::new(40, 30));
        let size = V2::new(20, 10);
        let image = std::sync::Arc::new(crate::scene::Image { width: 1, height: 1, rgba: vec![0; 4] });
        let shapes = vec![
            Shape::Segment { a, b, width: 3 },
            Shape::Arc { center: a, radius: 5, start: b, end: c, width: 2 },
            Shape::Cross { center: a },
            Shape::Hairline { a, b },
            Shape::HairlineArc { center: a, radius: 5, start: b, end: c },
            Shape::Circle { center: a, radius: 4 },
            Shape::Ring { center: a, radius: 8, width: 2 },
            Shape::Rect { center: a, size, rotation: 0.3 },
            Shape::RoundRect { center: a, size, radius: 2, rotation: 0.0 },
            Shape::Oval { center: a, size, rotation: 0.0 },
            Shape::ChamferRect { center: a, size, chamfer: 2, corners: Corners::ALL, radius: 1, rotation: 0.0 },
            Shape::Image { min: a, max: c, image },
            Shape::Polygon { outline: vec![a, b, c], holes: vec![] },
            Shape::Polyline { points: vec![a, b, c], width: 2 },
        ];
        for shape in shapes {
            let (mut prims, mut tris) = (Vec::new(), Vec::new());
            encode(&shape, 0, &mut prims, &mut tris);
            assert_eq!(encodes_to_one_primitive(&shape), prims.len() == 1 && tris.is_empty(), "{shape:?}");
        }
    }

    #[test]
    fn a_fractured_slit_is_neither_band_nor_boundary() {
        let outline = vec![
            V2::new(0, 0), V2::new(30, 0), V2::new(30, 30), V2::new(0, 30), V2::new(0, 15), V2::new(10, 15),
            V2::new(10, 20), V2::new(20, 20), V2::new(20, 10), V2::new(10, 10), V2::new(10, 15), V2::new(0, 15),
        ];
        let (prims, tris) = encoded(outline);
        assert_eq!(prims.len(), 10);
        assert_eq!(tris.iter().map(|t| t.edges.count_ones()).sum::<u32>(), 10);
    }
}
