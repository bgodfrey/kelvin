// Port of KiCad 10.0.8 and 11.0.0-rc1 libs/kimath/src/geometry/shape_poly_set.cpp (cacheTriangulation, partitionPolyIntoRegularCellGrid).

use rayon::prelude::*;

use super::{ShapePolySet, TriangulatedPolygon};
use crate::geom::polygon_triangulation::{PolygonTriangulation, TRIANGULATESIMPLIFICATIONLEVEL};
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::vector2d::V2;

fn partition_poly_into_regular_cell_grid(poly: &ShapePolySet, size: i32) -> ShapePolySet {
    let bb = poly.bbox(0);
    let w = bb.width() as f64;
    let h = bb.height() as f64;
    if w == 0.0 || h == 0.0 {
        return poly.clone();
    }
    let (n_cells_x, n_cells_y) = if w > h {
        let n_cells_x = (w / f64::from(size)) as i32;
        (n_cells_x, ((h / w * f64::from(n_cells_x)).floor() + 1.0) as i32)
    } else {
        let n_cells_y = (h / f64::from(size)) as i32;
        (((w / h * f64::from(n_cells_y)).floor() + 1.0) as i32, n_cells_y)
    };
    let mut ps1 = poly.clone();
    let mut ps2 = poly.clone();
    let mut mask_set_odd = ShapePolySet::new();
    let mut mask_set_even = ShapePolySet::new();
    let cell_x = |xx: i32| (f64::from(bb.x()) + w * f64::from(xx) / f64::from(n_cells_x)) as i32;
    let cell_y = |yy: i32| (f64::from(bb.y()) + h * f64::from(yy) / f64::from(n_cells_y)) as i32;
    for yy in 0..n_cells_y {
        for xx in 0..n_cells_x {
            let p = V2::new(cell_x(xx), cell_y(yy));
            let p2 = V2::new(cell_x(xx + 1), cell_y(yy + 1));
            let mut mask = ShapeLineChain::new();
            mask.append(V2::new(p.x, p.y), false);
            mask.append(V2::new(p2.x, p.y), false);
            mask.append(V2::new(p2.x, p2.y), false);
            mask.append(V2::new(p.x, p2.y), false);
            mask.set_closed(true);
            if (xx ^ yy) & 1 != 0 {
                mask_set_odd.add_outline(&mask);
            } else {
                mask_set_even.add_outline(&mask);
            }
        }
    }
    let cut = |ps: &mut ShapePolySet, mask: &ShapePolySet| {
        ps.boolean_intersection(mask);
        ps.fracture(true);
    };
    if poly.total_vertices() >= PARALLEL_PARTITION_POINTS {
        std::thread::scope(|scope| {
            scope.spawn(|| cut(&mut ps2, &mask_set_even));
            cut(&mut ps1, &mask_set_odd);
        });
    } else {
        cut(&mut ps1, &mask_set_odd);
        cut(&mut ps2, &mask_set_even);
    }
    for i in 0..ps2.outline_count() {
        ps1.add_outline(ps2.coutline(i));
    }
    if ps1.outline_count() > 0 { ps1 } else { poly.clone() }
}

const PARALLEL_POINTS: i32 = 4_096;
const PARALLEL_PARTITION_POINTS: i32 = 4_096;

fn tesselate(polygon: &[ShapeLineChain], for_outline: i32) -> Option<TriangulatedPolygon> {
    let mut result = TriangulatedPolygon::new(for_outline);
    PolygonTriangulation::new(&mut result).tesselate_polygon(&polygon[0], None).then_some(result)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Threads {
    Pool,
    Caller,
}

fn tesselate_each(polys: &[Vec<ShapeLineChain>], for_outline: i32, threads: Threads) -> Vec<Option<TriangulatedPolygon>> {
    match threads {
        Threads::Pool => polys.par_iter().map(|p| tesselate(p, for_outline)).collect(),
        Threads::Caller => polys.iter().map(|p| tesselate(p, for_outline)).collect(),
    }
}

fn triangulate_cells(poly_set: &mut ShapePolySet, for_outline: i32, dest: &mut Vec<TriangulatedPolygon>, threads: Threads) -> bool {
    if poly_set.total_vertices() < PARALLEL_POINTS {
        return triangulate(poly_set, for_outline, dest);
    }
    let results = tesselate_each(&poly_set.polys, for_outline, threads);
    let mut done = 0;
    for result in results {
        let Some(result) = result else {
            break;
        };
        if dest.last().is_some_and(|t| t.get_triangle_count() == 0) {
            dest.pop();
        }
        dest.push(result);
        done += 1;
    }
    if done == poly_set.polys.len() {
        poly_set.polys.clear();
        return done > 0;
    }
    poly_set.polys.drain(..done);
    triangulate(poly_set, for_outline, dest)
}

fn triangulate(poly_set: &mut ShapePolySet, for_outline: i32, dest: &mut Vec<TriangulatedPolygon>) -> bool {
    let mut triangulation_valid = false;
    let mut pass = 0;
    while poly_set.outline_count() > 0 {
        if dest.last().is_some_and(|t| t.get_triangle_count() == 0) {
            dest.pop();
        }
        dest.push(TriangulatedPolygon::new(for_outline));
        let mut tess = PolygonTriangulation::new(dest.last_mut().unwrap());
        if !tess.tesselate_polygon(&poly_set.polys[0][0], None) {
            pass += 1;
            if pass == 1 {
                poly_set.simplify_outlines(TRIANGULATESIMPLIFICATIONLEVEL);
            } else {
                break;
            }
            triangulation_valid = false;
            continue;
        }
        poly_set.delete_polygon(0);
        triangulation_valid = true;
    }
    triangulation_valid
}

fn triangulate_each_outline(poly_set: &ShapePolySet, for_outline: i32, threads: Threads) -> Option<Vec<TriangulatedPolygon>> {
    let tessellated = tesselate_each(&poly_set.polys, for_outline, threads);
    let mut dest: Vec<TriangulatedPolygon> = Vec::with_capacity(tessellated.len());
    for result in tessellated {
        if dest.last().is_some_and(|t| t.get_triangle_count() == 0) {
            dest.pop();
        }
        dest.push(result?);
    }
    Some(dest)
}

impl ShapePolySet {
    pub(crate) fn triangulate_11(&mut self) -> bool {
        let mut results = Vec::new();
        for i in 0..self.outline_count() {
            let outline = self.coutline(i);
            if self.hole_count(i) > 0 || outline.point_count() > 50_000 {
                return false;
            }
            let mut triangles = TriangulatedPolygon::new(i);
            if !PolygonTriangulation::for_11(&mut triangles).tesselate_polygon(outline, None) {
                return false;
            }
            if triangles.get_triangle_count() > 0 {
                triangles.refine();
                results.push(triangles);
            }
        }
        if results.is_empty() { return false; }
        self.install_triangulation(results);
        true
    }

    pub fn cache_triangulation(&mut self, partition: bool, simplify: bool) {
        self.cache_triangulation_with(partition, simplify, Threads::Pool);
    }

    pub fn cache_triangulation_with(&mut self, partition: bool, simplify: bool, threads: Threads) {
        self.cache_triangulation_memo(partition, simplify, threads, None);
    }

    pub fn cache_triangulation_memo(&mut self, partition: bool, simplify: bool, threads: Threads, memo: Option<&crate::geom::memo::Memo>) {
        if self.triangulation_valid && self.hash_valid && self.hash == self.checksum() {
            return;
        }
        if self.failed_hash_valid && self.failed_hash == self.checksum() {
            return;
        }
        let key = memo.and_then(|memo| memo.poly_key(7, &[self], &[i64::from(partition), i64::from(simplify)]));
        if let Some(done) = key.and_then(|key| memo?.get::<Vec<TriangulatedPolygon>>(key)) {
            self.triangulated_polys = (*done).clone();
            self.triangulation_valid = true;
            self.hash = self.checksum();
            self.hash_valid = true;
            self.failed_hash_valid = false;
            return;
        }
        let started = std::time::Instant::now();
        let probe = crate::geom::op_trace::start("triangulate", || self.total_vertices() as u64);
        self.triangulation_valid = false;
        self.hash_valid = false;
        self.failed_hash_valid = false;
        let mut triangulated_polys = Vec::new();
        if partition {
            let outline = |ii: i32| {
                let mut flattened = ShapePolySet::from_outline(self.coutline(ii));
                for jj in 0..self.hole_count(ii) {
                    flattened.add_hole(self.chole(ii, jj), -1);
                }
                flattened.clear_arcs();
                if flattened.has_holes() || flattened.is_self_intersecting() {
                    flattened.fracture(true);
                    flattened.split_self_touching_outlines();
                } else if simplify {
                    flattened.simplify();
                }
                let mut partitions = partition_poly_into_regular_cell_grid(&flattened, 10_000_000);
                let mut local = Vec::new();
                let valid = triangulate_cells(&mut partitions, ii, &mut local, threads);
                (local, valid)
            };
            let count = self.outline_count();
            let results: Vec<(Vec<TriangulatedPolygon>, bool)> = match threads {
                Threads::Pool if count > 1 => (0..count).into_par_iter().map(outline).collect(),
                _ => (0..count).map(outline).collect(),
            };
            for (local, valid) in results {
                if !local.is_empty() && triangulated_polys.last().is_some_and(|t: &TriangulatedPolygon| t.get_triangle_count() == 0) {
                    triangulated_polys.pop();
                }
                triangulated_polys.extend(local);
                if valid {
                    self.triangulation_valid = true;
                }
            }
        } else {
            let mut tmp_set = self.clone();
            tmp_set.clear_arcs();
            tmp_set.fracture(true);
            tmp_set.split_self_touching_outlines();
            match triangulate_each_outline(&tmp_set, -1, threads) {
                Some(each) => {
                    self.triangulation_valid = !each.is_empty();
                    triangulated_polys = each;
                }
                None => {
                    if triangulate(&mut tmp_set, -1, &mut triangulated_polys) {
                        self.triangulation_valid = true;
                    }
                }
            }
        }
        super::triangulated::shrink_triangulation(&mut triangulated_polys);
        self.triangulated_polys = triangulated_polys;
        if let Some(probe) = probe {
            probe.finish(self.total_vertices() as u64);
        }
        if self.triangulation_valid {
            self.hash = self.checksum();
            self.hash_valid = true;
            if let (Some(key), Some(memo)) = (key, memo) {
                let stored = self.triangulated_polys.clone();
                let bytes = super::triangulated::triangulation_heap_bytes(&stored);
                memo.put(key, stored, bytes, started.elapsed());
            }
        } else {
            self.failed_hash = self.checksum();
            self.failed_hash_valid = true;
        }
    }
}
