// Port of KiCad 11.0.0-rc1 libs/kimath/src/geometry/shape_poly_set.cpp and include/geometry/geometry_predicates.h.

use super::{Tri, TriangulatedPolygon};
use crate::geom::vector2d::V2;
use std::collections::HashMap;

fn relative(a: V2, p: V2) -> (i128, i128) {
    (
        i128::from(a.x) - i128::from(p.x),
        i128::from(a.y) - i128::from(p.y),
    )
}

fn positive(a: V2, b: V2, c: V2) -> bool {
    let (bx, by) = relative(b, a);
    let (cx, cy) = relative(c, a);
    bx * cy > by * cx
}

fn legal(a: V2, b: V2, c: V2, p: V2) -> bool {
    let diff = [a, b, c].map(|pt| relative(pt, p));
    if diff
        .iter()
        .any(|(x, y)| x.abs().max(y.abs()) > 1_500_000_000)
    {
        let [(x, y), (u, v), (w, z)] = diff.map(|(x, y)| (x as f64, y as f64));
        let (aa, bb, cc) = (x * x + y * y, u * u + v * v, w * w + z * z);
        let sum = aa + bb + cc;
        return x * (v * cc - bb * z) - y * (u * cc - bb * w) + aa * (u * z - v * w)
            <= 1e-13 * sum * sum;
    }
    let [(x, y), (u, v), (w, z)] = diff;
    let (aa, bb, cc) = (x * x + y * y, u * u + v * v, w * w + z * z);
    x * (v * cc - bb * z) - y * (u * cc - bb * w) + aa * (u * z - v * w) <= 0
}

fn sliver(a: V2, b: V2, c: V2) -> u8 {
    let [a, b, c] = [(a, b), (b, c), (c, a)].map(|(a, b)| {
        let (x, y) = relative(a, b);
        let (x, y) = (x as f64, y as f64);
        x * x + y * y
    });
    let shortest = a.min(b).min(c);
    u8::from(shortest > 0.0 && a.max(b).max(c) > 100.0 * shortest)
}

fn next(e: usize) -> usize {
    e - e % 3 + (e + 1) % 3
}

impl TriangulatedPolygon {
    pub(super) fn refine(&mut self) {
        let n = self.get_triangle_count();
        if n < 2 || n > i32::MAX as usize / 6 {
            return;
        }
        let mut vertex: Vec<_> = self.triangles().flat_map(|t| [t.a, t.b, t.c]).collect();
        let mut twin = vec![None; vertex.len()];
        let mut queued = vec![false; vertex.len()];
        let mut visit = Vec::new();
        let mut edges = HashMap::new();
        for e in 0..vertex.len() {
            let (a, b) = (vertex[e], vertex[next(e)]);
            let slot = edges.entry((a.min(b), a.max(b))).or_insert(Some(e));
            let Some(other) = *slot else { continue };
            if other == e {
                continue;
            }
            if let Some(mate) = twin[other] {
                twin[mate] = None;
                twin[other] = None;
                *slot = None;
            } else {
                twin[e] = Some(other);
                twin[other] = Some(e);
                queued[other] = true;
                visit.push(other);
            }
        }
        while let Some(e) = visit.pop() {
            queued[e] = false;
            let Some(t) = twin[e] else { continue };
            let (end, other) = (next(e), next(t));
            let (i, j) = (next(end), next(other));
            let [a, b, c, d] = [i, e, end, j].map(|k| self.vertices()[vertex[k] as usize]);
            if !positive(a, b, d) || !positive(a, d, c) {
                continue;
            }
            let current = sliver(a, b, c) + sliver(d, c, b);
            let flipped = sliver(a, b, d) + sliver(a, d, c);
            if flipped > current || (flipped == current && legal(a, b, c, d)) {
                continue;
            }
            vertex[e] = vertex[j];
            vertex[t] = vertex[i];
            for (k, mate) in [(e, twin[j]), (t, twin[i]), (i, Some(j))] {
                twin[k] = mate;
                if let Some(m) = mate {
                    twin[m] = Some(k);
                }
            }
            for k in [e, t, end, other] {
                if twin[k].is_some() && !queued[k] {
                    visit.push(k);
                    queued[k] = true;
                }
            }
        }
        let result: Vec<_> = vertex
            .chunks_exact(3)
            .map(|p| Tri {
                a: p[0],
                b: p[1],
                c: p[2],
            })
            .collect();
        self.set_triangles(&result);
    }
}
