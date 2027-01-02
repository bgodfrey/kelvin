// Port of KiCad 10.0.8 libs/kimath/src/geometry/shape_poly_set.cpp and include/geometry/shape_poly_set.h.

mod clipper_ops;
mod fracture;
mod iterator;
mod query;
mod refine;
mod split;
mod triangulate;
mod triangulated;
mod unfracture;

pub use iterator::{PolyIterator, SegmentIterator};
pub use triangulate::Threads;
pub use triangulated::{Tri, TriRef, TriangulatedPolygon};

use super::eda_angle::EdaAngle;
use super::mmh3_hash::{Hash128, Mmh3Hash};
use super::shape::{ErrorLoc, FlipDirection};
use super::shape_arc::ShapeArc;
use super::shape_line_chain::ShapeLineChain;
use super::util::ki_round;
use super::vector2d::V2;

pub type Polygon = Vec<ShapeLineChain>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VertexIndex {
    pub polygon: i32,
    pub contour: i32,
    pub vertex: i32,
}

impl Default for VertexIndex {
    fn default() -> VertexIndex {
        VertexIndex { polygon: -1, contour: -1, vertex: -1 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VertexOutOfRange;

#[derive(Debug, Default)]
pub struct ShapePolySet {
    polys: Vec<Polygon>,
    triangulated_polys: Vec<TriangulatedPolygon>,
    triangulation_valid: bool,
    hash: Hash128,
    hash_valid: bool,
    failed_hash: Hash128,
    failed_hash_valid: bool,
}

impl Clone for ShapePolySet {
    fn clone(&self) -> ShapePolySet {
        let mut copy = ShapePolySet { polys: self.polys.clone(), ..ShapePolySet::default() };
        if self.is_triangulation_up_to_date() {
            copy.triangulated_polys = self.triangulated_polys.clone();
            copy.hash = self.get_hash();
            copy.hash_valid = true;
            copy.triangulation_valid = true;
        }
        copy.failed_hash = self.failed_hash;
        copy.failed_hash_valid = self.failed_hash_valid;
        copy
    }
}

fn atoi(s: &str) -> i32 {
    let b = s.trim_start().as_bytes();
    let mut i = 0;
    let neg = match b.first() {
        Some(b'-') => {
            i = 1;
            true
        }
        Some(b'+') => {
            i = 1;
            false
        }
        _ => false,
    };
    let mut v: i64 = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        v = (v * 10 + i64::from(b[i] - b'0')).min(i64::from(u32::MAX) + 1);
        i += 1;
    }
    (if neg { -v } else { v }) as i32
}

impl ShapePolySet {
    pub fn heap_bytes(&self) -> usize {
        let chains: usize = self.polys.iter().map(|polygon| polygon.capacity() * std::mem::size_of::<ShapeLineChain>() + polygon.iter().map(ShapeLineChain::heap_bytes).sum::<usize>()).sum();
        self.polys.capacity() * std::mem::size_of::<Polygon>() + chains + triangulated::triangulation_heap_bytes(&self.triangulated_polys)
    }

    pub fn new() -> ShapePolySet {
        ShapePolySet::default()
    }

    pub fn from_outline(outline: &ShapeLineChain) -> ShapePolySet {
        let mut set = ShapePolySet::new();
        set.add_outline(outline);
        set
    }

    pub fn from_polygon(polygon: &Polygon) -> ShapePolySet {
        let mut set = ShapePolySet::new();
        set.add_polygon(polygon);
        set
    }

    pub fn clone_drop_triangulation(&self) -> ShapePolySet {
        ShapePolySet { polys: self.polys.clone(), ..ShapePolySet::default() }
    }

    fn contour_index(&self, outline: i32, hole: i32) -> (usize, usize) {
        let outline = if outline < 0 { outline + self.polys.len() as i32 } else { outline };
        let idx = if hole < 0 { 0 } else { hole + 1 };
        (outline as usize, idx as usize)
    }

    pub fn get_relative_indices(&self, global_idx: i32) -> Option<VertexIndex> {
        let mut current_global_idx = 0;
        for (polygon_idx, current_polygon) in self.polys.iter().enumerate() {
            for (contour_idx, current_contour) in current_polygon.iter().enumerate() {
                for vertex_idx in 0..current_contour.point_count() {
                    if current_global_idx == global_idx {
                        return Some(VertexIndex {
                            polygon: polygon_idx as i32,
                            contour: contour_idx as i32,
                            vertex: vertex_idx,
                        });
                    }
                    current_global_idx += 1;
                }
            }
        }
        None
    }

    pub fn get_global_index(&self, relative_indices: VertexIndex) -> Option<i32> {
        let selected_vertex = relative_indices.vertex;
        let selected_contour = relative_indices.contour as u32 as usize;
        let selected_polygon = relative_indices.polygon as u32 as usize;
        if selected_polygon < self.polys.len()
            && selected_contour < self.polys[selected_polygon].len()
            && selected_vertex < self.polys[selected_polygon][selected_contour].point_count()
        {
            let mut global_idx = 0;
            for polygon in &self.polys[..selected_polygon] {
                for contour in polygon {
                    global_idx += contour.point_count();
                }
            }
            for contour in &self.polys[selected_polygon][..selected_contour] {
                global_idx += contour.point_count();
            }
            return Some(global_idx + selected_vertex);
        }
        None
    }

    pub fn new_outline(&mut self) -> i32 {
        let mut empty_path = ShapeLineChain::new();
        empty_path.set_closed(true);
        self.polys.push(vec![empty_path]);
        self.polys.len() as i32 - 1
    }

    pub fn new_hole(&mut self, outline: i32) -> i32 {
        let mut empty_path = ShapeLineChain::new();
        empty_path.set_closed(true);
        let outline = if outline < 0 { outline + self.polys.len() as i32 } else { outline };
        self.polys[outline as usize].push(empty_path);
        self.polys.last().unwrap().len() as i32 - 2
    }

    pub fn append_xy(&mut self, x: i32, y: i32, outline: i32, hole: i32, allow_duplication: bool) -> i32 {
        let (o, idx) = self.contour_index(outline, hole);
        let chain = &mut self.polys[o][idx];
        chain.append(V2::new(x, y), allow_duplication);
        chain.point_count()
    }

    pub fn append(&mut self, p: V2, outline: i32, hole: i32) {
        self.append_xy(p.x, p.y, outline, hole, false);
    }

    pub fn append_arc(&mut self, arc: &ShapeArc, outline: i32, hole: i32, max_error: Option<i32>) -> i32 {
        let (o, idx) = self.contour_index(outline, hole);
        let chain = &mut self.polys[o][idx];
        match max_error {
            Some(e) => chain.append_arc_with_error(arc, e),
            None => chain.append_arc(arc),
        }
        chain.point_count()
    }

    pub fn append_set(&mut self, set: &ShapePolySet) {
        self.polys.extend(set.polys.iter().cloned());
    }

    pub fn insert_vertex(&mut self, global_index: i32, new_vertex: V2) -> Result<(), VertexOutOfRange> {
        let global_index = global_index.max(0);
        if global_index >= self.total_vertices() {
            self.append(new_vertex, -1, -1);
            return Ok(());
        }
        let index = self.get_relative_indices(global_index).ok_or(VertexOutOfRange)?;
        self.polys[index.polygon as usize][index.contour as usize].insert(index.vertex as usize, new_vertex);
        Ok(())
    }

    pub fn vertex_count(&self, outline: i32, hole: i32) -> i32 {
        if self.polys.is_empty() {
            return 0;
        }
        let outline = if outline < 0 { outline + self.polys.len() as i32 } else { outline };
        let idx = if hole < 0 { 0 } else { hole + 1 };
        if outline >= self.polys.len() as i32 {
            return 0;
        }
        if idx >= self.polys[outline as usize].len() as i32 {
            return 0;
        }
        self.polys[outline as usize][idx as usize].point_count()
    }

    pub fn full_point_count(&self) -> i32 {
        let mut full_count = 0;
        for ii in 0..self.outline_count() {
            for idx in 0..=self.hole_count(ii) {
                full_count += self.polys[ii as usize][idx as usize].point_count();
            }
        }
        full_count
    }

    pub fn subset(&self, first_polygon: i32, last_polygon: i32) -> ShapePolySet {
        let mut new_poly_set = ShapePolySet::new();
        for index in first_polygon..last_polygon {
            new_poly_set.polys.push(self.polys[index as usize].clone());
        }
        new_poly_set
    }

    pub fn unit_set(&self, polygon_index: i32) -> ShapePolySet {
        self.subset(polygon_index, polygon_index + 1)
    }

    pub fn cvertex(&self, index: i32, outline: i32, hole: i32) -> V2 {
        let (o, idx) = self.contour_index(outline, hole);
        self.polys[o][idx].cpoint(index)
    }

    pub fn cvertex_global(&self, global_index: i32) -> Result<V2, VertexOutOfRange> {
        let index = self.get_relative_indices(global_index).ok_or(VertexOutOfRange)?;
        Ok(self.polys[index.polygon as usize][index.contour as usize].cpoint(index.vertex))
    }

    pub fn get_neighbour_indexes(&self, global_index: i32) -> Option<(i32, i32)> {
        let mut index = self.get_relative_indices(global_index)?;
        let mut inext = index;
        let lastpoint = self.polys[index.polygon as usize][index.contour as usize].segment_count();
        if index.vertex == 0 {
            index.vertex = lastpoint - 1;
            inext.vertex = 1;
        } else if index.vertex == lastpoint {
            index.vertex -= 1;
            inext.vertex = 0;
        } else {
            inext.vertex += 1;
            index.vertex -= 1;
            if inext.vertex == lastpoint {
                inext.vertex = 0;
            }
        }
        let previous = self.get_global_index(index).unwrap_or(0);
        let next = self.get_global_index(inext).unwrap_or(0);
        Some((previous, next))
    }

    pub fn add_outline(&mut self, outline: &ShapeLineChain) -> i32 {
        let mut chain = outline.clone();
        if !chain.is_closed() {
            chain.set_closed(true);
        }
        self.polys.push(vec![chain]);
        self.polys.len() as i32 - 1
    }

    pub fn add_hole(&mut self, hole: &ShapeLineChain, outline: i32) -> i32 {
        let outline = if outline < 0 { outline + self.polys.len() as i32 } else { outline };
        let poly = &mut self.polys[outline as usize];
        poly.push(hole.clone());
        poly.len() as i32 - 2
    }

    pub fn add_polygon(&mut self, polygon: &Polygon) -> i32 {
        self.polys.push(polygon.clone());
        self.polys.len() as i32 - 1
    }

    pub fn area(&self) -> f64 {
        let mut area = 0.0;
        for i in 0..self.outline_count() {
            area += self.coutline(i).area(true);
            for j in 0..self.hole_count(i) {
                area -= self.chole(i, j).area(true);
            }
        }
        area
    }

    pub fn arc_count(&self) -> i32 {
        self.polys.iter().flatten().map(|c| c.arc_count() as i32).sum()
    }

    pub fn get_arcs(&self, arc_buffer: &mut Vec<ShapeArc>) {
        for chain in self.polys.iter().flatten() {
            arc_buffer.extend(chain.carcs().iter().cloned());
        }
    }

    pub fn clear_arcs(&mut self) {
        for chain in self.polys.iter_mut().flatten() {
            chain.clear_arcs();
        }
    }

    pub fn triangulated_poly_count(&self) -> u32 {
        self.triangulated_polys.len() as u32
    }

    pub fn outline_count(&self) -> i32 {
        self.polys.len() as i32
    }

    pub fn hole_count(&self, outline: i32) -> i32 {
        if outline < 0 || outline >= self.polys.len() as i32 || self.polys[outline as usize].len() < 2 {
            return 0;
        }
        self.polys[outline as usize].len() as i32 - 1
    }

    pub fn outline_mut(&mut self, index: i32) -> &mut ShapeLineChain {
        &mut self.polys[index as usize][0]
    }

    pub fn coutline(&self, index: i32) -> &ShapeLineChain {
        &self.polys[index as usize][0]
    }

    pub fn hole_mut(&mut self, outline: i32, hole: i32) -> &mut ShapeLineChain {
        &mut self.polys[outline as usize][hole as usize + 1]
    }

    pub fn chole(&self, outline: i32, hole: i32) -> &ShapeLineChain {
        &self.polys[outline as usize][hole as usize + 1]
    }

    pub fn polygon_mut(&mut self, index: i32) -> &mut Polygon {
        &mut self.polys[index as usize]
    }

    pub fn cpolygon(&self, index: i32) -> &Polygon {
        &self.polys[index as usize]
    }

    pub fn cpolygons(&self) -> &[Polygon] {
        &self.polys
    }

    pub fn triangulated_polygon(&self, index: i32) -> &TriangulatedPolygon {
        &self.triangulated_polys[index as usize]
    }

    pub fn is_empty(&self) -> bool {
        self.polys.is_empty()
    }

    pub fn has_holes(&self) -> bool {
        self.polys.iter().any(|p| p.len() > 1)
    }

    pub fn simplify_outlines(&mut self, tolerance: i32) {
        for chain in self.polys.iter_mut().flatten() {
            chain.simplify(tolerance);
        }
    }

    pub fn format(&self) -> String {
        let mut ss = String::from("SHAPE_LINE_CHAIN poly; \n");
        for poly in &self.polys {
            for (j, chain) in poly.iter().enumerate() {
                ss += &format!("{{ auto tmp = {};\n", chain.format());
                if j == 0 {
                    ss += " poly.AddOutline(tmp); } \n";
                } else {
                    ss += " poly.AddHole(tmp); } \n";
                }
            }
        }
        ss
    }

    pub fn parse(&mut self, stream: &str) -> bool {
        let mut it = stream.split_whitespace();
        let mut next = || it.next().unwrap_or("");
        if next() != "polyset" {
            return false;
        }
        let n_polys = atoi(next());
        if n_polys < 0 {
            return false;
        }
        for _ in 0..n_polys {
            let mut paths = Polygon::new();
            if next() != "poly" {
                return false;
            }
            let n_outlines = atoi(next());
            if n_outlines < 0 {
                return false;
            }
            for _ in 0..n_outlines {
                let mut outline = ShapeLineChain::new();
                outline.set_closed(true);
                let n_vertices = atoi(next());
                for _ in 0..n_vertices {
                    let x = atoi(next());
                    let y = atoi(next());
                    outline.append(V2::new(x, y), false);
                }
                paths.push(outline);
            }
            self.polys.push(paths);
        }
        true
    }

    pub fn remove_all_contours(&mut self) {
        self.polys.clear();
        self.triangulated_polys.clear();
        self.triangulation_valid = false;
    }

    pub fn remove_contour(&mut self, contour_idx: i32, polygon_idx: i32) {
        let polygon_idx = if polygon_idx < 0 { polygon_idx + self.polys.len() as i32 } else { polygon_idx };
        self.polys[polygon_idx as usize].remove(contour_idx as usize);
    }

    pub fn remove_outline(&mut self, outline_idx: i32) {
        self.polys.remove(outline_idx as usize);
    }

    pub fn remove_null_segments(&mut self) -> i32 {
        if self.polys.is_empty() {
            return 0;
        }
        let mut removed = 0;
        let mut iterator = self.citerate_with_holes();
        let mut contour_start = iterator.get(self);
        let mut indices_to_remove = Vec::new();
        while iterator.valid(self) {
            let segment_start = iterator.get(self);
            let index_start = iterator.get_index();
            let segment_end;
            if iterator.is_end_contour(self) {
                segment_end = contour_start;
                iterator.advance(self);
                if iterator.valid(self) {
                    contour_start = iterator.get(self);
                }
            } else {
                iterator.advance(self);
                if !iterator.valid(self) {
                    return removed;
                }
                segment_end = iterator.get(self);
            }
            if segment_start == segment_end {
                indices_to_remove.push(index_start);
                removed += 1;
            }
        }
        for index in indices_to_remove.iter().rev() {
            self.remove_vertex(*index);
        }
        removed
    }

    pub fn delete_polygon(&mut self, idx: i32) {
        self.polys.remove(idx as usize);
    }

    pub fn delete_polygon_and_triangulation_data(&mut self, idx: i32, update_hash: bool) {
        self.polys.remove(idx as usize);
        if self.triangulation_valid {
            for ii in (0..self.triangulated_polys.len()).rev() {
                let source = self.triangulated_polys[ii].get_source_outline_index();
                if source == idx {
                    self.triangulated_polys.remove(ii);
                } else if source > idx {
                    self.triangulated_polys[ii].set_source_outline_index(source - 1);
                }
            }
            if update_hash {
                self.hash = self.checksum();
                self.hash_valid = true;
            }
        }
    }

    pub fn update_triangulation_data_hash(&mut self) {
        self.hash = self.checksum();
        self.hash_valid = true;
    }

    pub fn remove_vertex_global(&mut self, global_index: i32) -> Result<(), VertexOutOfRange> {
        let index = self.get_relative_indices(global_index).ok_or(VertexOutOfRange)?;
        self.remove_vertex(index);
        Ok(())
    }

    pub fn remove_vertex(&mut self, index: VertexIndex) {
        self.polys[index.polygon as usize][index.contour as usize].remove_one(index.vertex);
    }

    pub fn set_vertex_global(&mut self, global_index: i32, pos: V2) -> Result<(), VertexOutOfRange> {
        let index = self.get_relative_indices(global_index).ok_or(VertexOutOfRange)?;
        self.set_vertex(index, pos);
        Ok(())
    }

    pub fn set_vertex(&mut self, index: VertexIndex, pos: V2) {
        self.polys[index.polygon as usize][index.contour as usize].set_point(index.vertex, pos);
    }

    pub fn total_vertices(&self) -> i32 {
        self.polys.iter().flatten().map(|c| c.point_count()).sum()
    }

    pub fn is_vertex_in_hole(&self, global_idx: i32) -> bool {
        match self.get_relative_indices(global_idx) {
            Some(index) => index.contour > 0,
            None => false,
        }
    }

    pub fn move_by(&mut self, vector: V2) {
        for chain in self.polys.iter_mut().flatten() {
            chain.move_by(vector);
        }
        for tri in &mut self.triangulated_polys {
            tri.move_by(vector);
        }
        self.hash = self.checksum();
        self.hash_valid = true;
    }

    pub fn mirror(&mut self, r: V2, flip_direction: FlipDirection) {
        for chain in self.polys.iter_mut().flatten() {
            chain.mirror(r, flip_direction);
        }
        if self.triangulation_valid {
            self.cache_triangulation(true, false);
        }
    }

    pub fn rotate(&mut self, angle: EdaAngle, center: V2) {
        for chain in self.polys.iter_mut().flatten() {
            chain.rotate(angle, center);
        }
        if self.triangulation_valid {
            self.cache_triangulation(true, false);
        }
    }

    pub fn scale(&mut self, scale_factor_x: f64, scale_factor_y: f64, center: V2) {
        for path in self.polys.iter_mut().flatten() {
            for i in 0..path.point_count() {
                let mut pt = path.cpoint(i);
                let vx = f64::from(pt.x.wrapping_sub(center.x)) * scale_factor_x;
                let vy = f64::from(pt.y.wrapping_sub(center.y)) * scale_factor_y;
                pt.x = ki_round(f64::from(center.x) + vx);
                pt.y = ki_round(f64::from(center.y) + vy);
                path.set_point(i, pt);
            }
        }
        if self.triangulation_valid {
            self.cache_triangulation(true, false);
        }
    }

    pub fn install_triangulation(&mut self, mut triangulated_polys: Vec<TriangulatedPolygon>) {
        triangulated::shrink_triangulation(&mut triangulated_polys);
        self.triangulated_polys = triangulated_polys;
        self.triangulation_valid = true;
        self.hash = self.checksum();
        self.hash_valid = true;
        self.failed_hash_valid = false;
    }

    pub fn get_hash(&self) -> Hash128 {
        if !self.hash_valid {
            return self.checksum();
        }
        self.hash
    }

    pub fn is_triangulation_up_to_date(&self) -> bool {
        if !self.triangulation_valid || !self.hash_valid {
            return false;
        }
        self.checksum() == self.hash
    }

    fn checksum(&self) -> Hash128 {
        let mut hash = Mmh3Hash::new(0x68AF835D);
        hash.add(self.polys.len() as i32);
        for outline in &self.polys {
            hash.add(outline.len() as i32);
            for lc in outline {
                hash.add(lc.point_count());
                for pt in lc.cpoints() {
                    hash.add(pt.x);
                    hash.add(pt.y);
                }
            }
        }
        hash.digest()
    }

    pub fn has_indexable_subshapes(&self) -> bool {
        self.is_triangulation_up_to_date()
    }

    pub fn get_indexable_subshape_count(&self) -> usize {
        self.triangulated_polys.iter().map(|t| t.get_triangle_count()).sum()
    }

    pub fn get_indexable_subshapes(&self) -> Vec<TriRef<'_>> {
        let mut subshapes = Vec::with_capacity(self.get_indexable_subshape_count());
        for tpoly in &self.triangulated_polys {
            subshapes.extend(tpoly.tri_refs());
        }
        subshapes
    }

    pub fn transform_to_polygon(&self, buffer: &mut ShapePolySet, _error: i32, _error_loc: ErrorLoc) {
        buffer.append_set(self);
    }
}
