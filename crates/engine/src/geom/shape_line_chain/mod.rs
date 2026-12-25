// Port of KiCad 10.0.8 libs/kimath/src/geometry/shape_line_chain.cpp.

mod query;
mod simplify;

use std::collections::BTreeSet;

pub use simplify::{PointInsideTracker, simplify_points};

use super::box2::Box2I;
use super::clipper::{Path64, Point64};
use super::eda_angle::EdaAngle;
use super::point_shapes::PointShapes;
use super::seg::Seg;
use super::shape::FlipDirection;
use super::shape_arc::ShapeArc;
use super::trigo::rotate_point_around;
use super::vector2d::V2;

pub const SHAPE_IS_PT: isize = -1;
pub const SHAPES_ARE_PT: (isize, isize) = (SHAPE_IS_PT, SHAPE_IS_PT);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ClipperZValue {
    pub first_arc_idx: isize,
    pub second_arc_idx: isize,
}

impl ClipperZValue {
    pub fn new(shape_indices: (isize, isize), offset: isize) -> ClipperZValue {
        let off = |v: isize| if v >= 0 { v + offset } else { v };
        ClipperZValue { first_arc_idx: off(shape_indices.0), second_arc_idx: off(shape_indices.1) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Intersection {
    pub p: V2,
    pub index_our: i32,
    pub index_their: i32,
    pub is_corner_our: bool,
    pub is_corner_their: bool,
    pub valid: bool,
}

impl Default for Intersection {
    fn default() -> Intersection {
        Intersection {
            p: V2::ZERO,
            index_our: -1,
            index_their: -1,
            is_corner_our: false,
            is_corner_their: false,
            valid: false,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ShapeLineChain {
    points: Vec<V2>,
    shapes: PointShapes,
    arcs: Vec<ShapeArc>,
    closed: bool,
    width: i32,
    bbox: Box2I,
}

pub(crate) fn get_arc_polygonization_max_error() -> i32 {
    ShapeArc::default_accuracy_for_pcb() / 5
}

fn run_on_pair(p: &mut (isize, isize), mut f: impl FnMut(&mut isize)) {
    f(&mut p.0);
    f(&mut p.1);
}

impl ShapeLineChain {
    pub fn heap_bytes(&self) -> usize {
        self.points.capacity() * std::mem::size_of::<V2>()
            + self.shapes.heap_bytes()
            + self.arcs.capacity() * std::mem::size_of::<ShapeArc>()
    }

    pub fn new() -> ShapeLineChain {
        ShapeLineChain::default()
    }

    pub fn from_coords(v: &[i32]) -> ShapeLineChain {
        let mut c = ShapeLineChain::new();
        for pair in v.chunks(2) {
            c.append(V2::new(pair[0], pair[1]), false);
        }
        c
    }

    pub fn from_points(v: &[V2], closed: bool) -> ShapeLineChain {
        let mut c = ShapeLineChain {
            points: v.to_vec(),
            shapes: PointShapes::plain(v.len()),
            ..ShapeLineChain::default()
        };
        c.set_closed(closed);
        c
    }

    pub fn from_parts(points: Vec<V2>, shapes: impl Into<PointShapes>, arcs: Vec<ShapeArc>, closed: bool, width: i32, bbox: Box2I) -> ShapeLineChain {
        ShapeLineChain { points, shapes: shapes.into(), arcs, closed, width, bbox }
    }

    pub fn from_arc(arc: &ShapeArc, closed: bool, max_error: Option<i32>) -> ShapeLineChain {
        let mut c = ShapeLineChain { width: arc.width(), ..ShapeLineChain::default() };
        match max_error {
            Some(e) => c.append_arc_with_error(arc, e),
            None => c.append_arc(arc),
        }
        c.set_closed(closed);
        c
    }

    pub fn from_clipper_path(path: &[Point64], z_value_buffer: &[ClipperZValue], arc_buffer: &[ShapeArc]) -> ShapeLineChain {
        let mut c = ShapeLineChain { closed: true, ..ShapeLineChain::default() };
        let mut loaded_arcs: std::collections::BTreeMap<isize, isize> = Default::default();
        c.points.reserve(path.len());
        c.shapes.reserve(path.len());
        for (ii, p) in path.iter().enumerate() {
            c.append(V2::new(p.x as i32, p.y as i32), false);
            let idx_z = p.z as i32;
            if idx_z < 0 || idx_z >= z_value_buffer.len() as i32 {
                continue;
            }
            let mut load_arc = |arc_index: isize, arcs: &mut Vec<ShapeArc>| -> isize {
                if arc_index == SHAPE_IS_PT {
                    return SHAPE_IS_PT;
                }
                *loaded_arcs.entry(arc_index).or_insert_with(|| {
                    arcs.push(arc_buffer[arc_index as usize].clone());
                    arcs.len() as isize - 1
                })
            };
            let zv = z_value_buffer[idx_z as usize];
            let first = load_arc(zv.first_arc_idx, &mut c.arcs);
            let second = load_arc(zv.second_arc_idx, &mut c.arcs);
            c.shapes.set(ii, (first, second));
        }
        c.fix_indices_rotation();
        c
    }

    pub fn convert_to_clipper2(
        &self,
        required_orientation: bool,
        z_value_buffer: &mut Vec<ClipperZValue>,
        arc_buffer: &mut Vec<ShapeArc>,
    ) -> Path64 {
        let orientation = self.area(false) >= 0.0;
        let shape_offset = arc_buffer.len() as isize;
        let input = if orientation != required_orientation { self.reverse() } else { self.clone() };
        let mut c_path = Path64::with_capacity(input.point_count() as usize);
        for i in 0..input.point_count() {
            let vertex = input.cpoint(i);
            let z_value = ClipperZValue::new(input.shapes[i as usize], shape_offset);
            let z_value_ptr = z_value_buffer.len();
            z_value_buffer.push(z_value);
            c_path.push(Point64::new_z(i64::from(vertex.x), i64::from(vertex.y), z_value_ptr as i64));
        }
        arc_buffer.extend(input.arcs.iter().cloned());
        c_path
    }

    pub(crate) fn fix_indices_rotation(&mut self) {
        if self.shapes.len() != self.points.len() || self.shapes.len() <= 1 {
            return;
        }
        let mut rotations = 0;
        while self.arc_index(0) != SHAPE_IS_PT && !self.is_arc_start(0) {
            self.points.rotate_right(1);
            self.shapes.rotate_right(1);
            let r = rotations;
            rotations += 1;
            if r > self.shapes.len() {
                return;
            }
        }
    }

    pub(crate) fn merge_first_last_point_if_needed(&mut self) {
        if self.closed {
            if self.points.len() > 1 && self.points.first() == self.points.last() {
                let last = self.shapes.len() - 1;
                if self.arc_index(last) != SHAPE_IS_PT {
                    self.shapes[0].1 = self.shapes[0].0;
                    self.shapes[0].0 = self.arc_index(last);
                }
                self.points.pop();
                self.shapes.pop();
                self.fix_indices_rotation();
            }
        } else if self.points.len() > 1 && self.is_shared_pt(0) {
            self.points.push(self.points[0]);
            self.shapes.push((self.shapes[0].0, SHAPE_IS_PT));
            self.shapes[0].0 = self.shapes[0].1;
            self.shapes[0].1 = SHAPE_IS_PT;
        }
    }

    pub(crate) fn convert_arc(&mut self, arc_index: isize) {
        let mut arc_index = arc_index;
        if arc_index < 0 {
            arc_index += self.arcs.len() as isize;
        }
        if arc_index >= self.arcs.len() as isize {
            return;
        }
        for sh in self.shapes.arc_entries_mut() {
            run_on_pair(sh, |i| {
                if *i == arc_index {
                    *i = SHAPE_IS_PT;
                }
                if *i > arc_index {
                    *i -= 1;
                }
            });
            if sh.1 != SHAPE_IS_PT && sh.0 == SHAPE_IS_PT {
                std::mem::swap(&mut sh.0, &mut sh.1);
            }
        }
        self.arcs.remove(arc_index as usize);
        if self.arcs.is_empty() {
            self.shapes.compact();
        }
    }

    pub(crate) fn amend_arc(&mut self, arc_index: usize, new_start: V2, new_end: V2) {
        if arc_index >= self.arcs.len() {
            return;
        }
        let the_arc = &self.arcs[arc_index];
        let mut new_arc = ShapeArc::default();
        new_arc.construct_from_start_end_center(new_start, new_end, the_arc.center(), the_arc.is_clockwise(), 0.0);
        self.arcs[arc_index] = new_arc;
    }

    pub(crate) fn split_arc(&mut self, pt_index: isize, coincident: bool) {
        let mut pt_index = pt_index;
        if pt_index < 0 {
            pt_index += self.shapes.len() as isize;
        }
        let idx = pt_index as usize;
        if !self.is_shared_pt(idx) && self.is_arc_start(idx) {
            return;
        }
        if !self.is_pt_on_arc(idx) {
            return;
        }
        if pt_index >= self.shapes.len() as isize {
            return;
        }
        if self.is_shared_pt(idx) || self.is_arc_end(idx) {
            if coincident || pt_index == 0 {
                return;
            }
            let first_arc_index = self.shapes[idx].0 as usize;
            let new_start = self.arcs[first_arc_index].p0();
            let new_end = self.points[idx - 1];
            self.amend_arc(first_arc_index, new_start, new_end);
            if self.is_shared_pt(idx) {
                self.shapes[idx].0 = self.shapes[idx].1;
                self.shapes[idx].1 = SHAPE_IS_PT;
            } else {
                self.shapes[idx] = SHAPES_ARE_PT;
            }
            return;
        }
        let curr_arc_idx = self.arc_index(idx);
        let current_arc = self.arcs[curr_arc_idx as usize].clone();
        let mut new_arc1 = ShapeArc::default();
        let mut new_arc2 = ShapeArc::default();
        let arc1_end = if coincident { self.points[idx] } else { self.points[idx - 1] };
        let arc2_start = self.points[idx];
        new_arc1.construct_from_start_end_center(
            current_arc.p0(),
            arc1_end,
            current_arc.center(),
            current_arc.is_clockwise(),
            0.0,
        );
        new_arc2.construct_from_start_end_center(
            arc2_start,
            current_arc.p1(),
            current_arc.center(),
            current_arc.is_clockwise(),
            0.0,
        );
        if !coincident && self.arc_index(idx - 1) != curr_arc_idx {
            self.arcs[curr_arc_idx as usize] = new_arc2;
        } else {
            self.arcs[curr_arc_idx as usize] = new_arc1;
            self.arcs.insert(curr_arc_idx as usize + 1, new_arc2);
            let mut pt_index = pt_index;
            if coincident {
                self.shapes[pt_index as usize].1 = curr_arc_idx + 1;
                pt_index += 1;
            }
            for i in pt_index..self.point_count() as isize {
                run_on_pair(&mut self.shapes[i as usize], |x| {
                    if *x != SHAPE_IS_PT {
                        *x += 1;
                    }
                });
            }
        }
    }

    pub fn clear(&mut self) {
        self.points.clear();
        self.arcs.clear();
        self.shapes.clear();
        self.closed = false;
    }

    pub fn set_closed(&mut self, closed: bool) {
        self.closed = closed;
        self.merge_first_last_point_if_needed();
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }

    pub fn set_width(&mut self, width: i32) {
        self.width = width;
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn segment_count(&self) -> i32 {
        let mut c = self.points.len() as i32 - 1;
        if self.closed {
            c += 1;
        }
        0.max(c)
    }

    pub fn shape_count(&self) -> i32 {
        if self.points.len() != self.shapes.len() || self.points.len() < 2 {
            return 0;
        }
        let mut num_shapes = 1;
        let mut i = self.next_shape(0);
        while i != -1 {
            num_shapes += 1;
            i = self.next_shape(i);
        }
        num_shapes
    }

    pub fn point_count(&self) -> i32 {
        self.points.len() as i32
    }

    pub fn segment(&self, index: i32) -> Seg {
        let seg_count = self.segment_count();
        let mut index = index;
        if index < 0 {
            index += seg_count;
        }
        if !(index < seg_count && index >= 0) {
            return match self.points.last() {
                Some(&p) => Seg::new(p, p),
                None => Seg::from_coords(0, 0, 0, 0),
            };
        }
        let i = index as usize;
        if i == self.points.len() - 1 && self.closed {
            Seg::with_index(self.points[i], self.points[0], index)
        } else {
            Seg::with_index(self.points[i], self.points[i + 1], index)
        }
    }

    pub fn csegment(&self, index: i32) -> Seg {
        self.segment(index)
    }

    pub fn next_shape(&self, point_index: i32) -> i32 {
        let mut point_index = point_index;
        if point_index < 0 {
            point_index += self.point_count();
        }
        if point_index < 0 {
            return -1;
        }
        let last_index = self.point_count() - 1;
        if point_index >= last_index {
            return -1;
        }
        if self.shapes[point_index as usize] == SHAPES_ARE_PT {
            if point_index == last_index - 1 {
                return if self.closed { last_index } else { -1 };
            }
            return point_index + 1;
        }
        let arc_start = point_index;
        if self.shapes[point_index as usize].0 == SHAPE_IS_PT {
            return -1;
        }
        let current_arc_idx = self.arc_index(point_index as usize);
        while point_index < last_index && self.arc_index(point_index as usize) == current_arc_idx {
            point_index += 1;
        }
        let s = self.shapes[point_index as usize];
        let index_still_on_arc = s.0 == current_arc_idx || s.1 == current_arc_idx;
        if point_index - arc_start > 1 && !index_still_on_arc {
            point_index -= 1;
        }
        if point_index == last_index {
            if !self.closed || self.is_arc_segment(point_index as usize) {
                return -1;
            }
            return last_index;
        }
        point_index
    }

    pub fn set_point(&mut self, index: i32, pos: V2) {
        let mut index = index;
        if index < 0 {
            index += self.point_count();
        } else if index >= self.point_count() {
            index -= self.point_count();
        }
        let i = index as usize;
        self.points[i] = pos;
        let (first, _) = self.shapes[i];
        if first != SHAPE_IS_PT {
            self.convert_arc(first);
        }
        let (_, second) = self.shapes[i];
        if second != SHAPE_IS_PT {
            self.convert_arc(second);
        }
    }

    pub fn cpoint(&self, index: i32) -> V2 {
        let mut index = index;
        if index < 0 {
            index += self.point_count();
        } else if index >= self.point_count() {
            index -= self.point_count();
        }
        self.points[index as usize]
    }

    pub fn cpoints(&self) -> &[V2] {
        &self.points
    }

    pub fn clast_point(&self) -> V2 {
        self.points[self.points.len() - 1]
    }

    pub fn carcs(&self) -> &[ShapeArc] {
        &self.arcs
    }

    pub fn cshapes(&self) -> &PointShapes {
        &self.shapes
    }

    pub fn bbox(&self, clearance: i32) -> Box2I {
        let mut bbox = Box2I::default();
        bbox.compute(&self.points);
        if clearance != 0 || self.width != 0 {
            bbox.inflate_by(clearance + self.width);
        }
        bbox
    }

    pub fn generate_bbox_cache(&mut self) {
        self.bbox.compute(&self.points);
        if self.width != 0 {
            self.bbox.inflate_by(self.width);
        }
    }

    pub fn cached_bbox(&self) -> &Box2I {
        &self.bbox
    }

    pub fn reverse(&self) -> ShapeLineChain {
        let mut a = self.clone();
        a.points.reverse();
        a.shapes.reverse();
        a.arcs.reverse();
        let n = a.arcs.len() as isize;
        for sh in a.shapes.arc_entries_mut() {
            if *sh != SHAPES_ARE_PT {
                run_on_pair(sh, |i| {
                    if *i != SHAPE_IS_PT {
                        *i = n - *i - 1;
                    }
                });
                if sh.1 != SHAPE_IS_PT {
                    std::mem::swap(&mut sh.0, &mut sh.1);
                }
            }
        }
        for arc in a.arcs.iter_mut() {
            arc.reverse();
        }
        a.closed = self.closed;
        a
    }

    pub fn clear_arcs(&mut self) {
        if !self.arcs.is_empty() {
            self.arcs.clear();
            self.shapes = PointShapes::plain(self.shapes.len());
        }
    }

    pub fn length(&self) -> i64 {
        let mut l: i64 = 0;
        for i in 0..self.segment_count() {
            if !self.is_arc_segment(i as usize) {
                l += i64::from(self.csegment(i).length());
            }
        }
        for arc in &self.arcs {
            l = (l as f64 + arc.length()) as i64;
        }
        l
    }

    pub fn reserve_points(&mut self, size: usize) {
        self.points.reserve(size);
        self.shapes.reserve(size);
    }

    pub fn append_xy(&mut self, x: i32, y: i32) {
        self.append(V2::new(x, y), false);
    }

    pub fn append(&mut self, p: V2, allow_duplication: bool) {
        if self.points.is_empty() {
            self.bbox = Box2I::from_size(p, V2::ZERO);
        }
        if self.points.is_empty() || allow_duplication || self.clast_point() != p {
            self.points.push(p);
            self.shapes.push(SHAPES_ARE_PT);
            self.bbox.merge_point(p);
        }
    }

    pub fn append_chain(&mut self, other: &ShapeLineChain) {
        if other.point_count() == 0 {
            return;
        }
        let num_arcs = self.arcs.len() as isize;
        self.arcs.extend(other.arcs.iter().cloned());
        let fix = |s: (isize, isize)| {
            let mut r = s;
            run_on_pair(&mut r, |i| {
                if *i != SHAPE_IS_PT {
                    *i += num_arcs;
                }
            });
            r
        };
        if self.point_count() == 0 || other.cpoint(0) != self.clast_point() {
            let p = other.cpoint(0);
            self.points.push(p);
            self.shapes.push(fix(other.shapes[0]));
            self.bbox.merge_point(p);
        } else if other.is_arc_segment(0) {
            let last = self.shapes.len() - 1;
            if self.shapes[last] == SHAPES_ARE_PT {
                self.shapes[last].0 = other.shapes[0].0 + num_arcs;
            } else {
                self.shapes[last].1 = other.shapes[0].0 + num_arcs;
            }
        }
        for i in 1..other.point_count() {
            let p = other.cpoint(i);
            self.points.push(p);
            if other.arc_index(i as usize) != SHAPE_IS_PT {
                self.shapes.push(fix(other.shapes[i as usize]));
            } else {
                self.shapes.push(SHAPES_ARE_PT);
            }
            self.bbox.merge_point(p);
        }
        self.merge_first_last_point_if_needed();
    }

    pub fn append_arc(&mut self, arc: &ShapeArc) {
        self.append_arc_with_error(arc, get_arc_polygonization_max_error());
    }

    pub fn append_arc_with_error(&mut self, arc: &ShapeArc, max_error: i32) {
        let mut chain = arc.convert_to_polyline(max_error, None);
        if chain.point_count() > 2 {
            let mut a = arc.clone();
            a.set_width(0);
            chain.arcs.push(a);
            for sh in chain.shapes.all_mut() {
                sh.0 = 0;
            }
        }
        self.append_chain(&chain);
    }

    pub fn insert(&mut self, vertex: usize, p: V2) {
        if vertex == self.points.len() {
            self.append(p, false);
            return;
        }
        if vertex >= self.points.len() {
            return;
        }
        if vertex > 0 && self.is_pt_on_arc(vertex) {
            self.split_arc(vertex as isize, false);
        }
        self.points.insert(vertex, p);
        self.shapes.insert(vertex, SHAPES_ARE_PT);
    }

    pub fn insert_after_vertices(&mut self, mut pairs: &[(usize, V2)]) {
        debug_assert!(pairs.is_sorted_by(|a, b| a.0 >= b.0), "the pairs run from the highest vertex down");
        let len = self.points.len();
        if len == 0 || !self.arcs.is_empty() || pairs.first().is_some_and(|&(vertex, _)| vertex >= len) {
            for &(vertex, p) in pairs {
                self.insert(vertex + 1, p);
            }
            return;
        }
        let last = self.points[len - 1];
        let at_end = pairs.iter().take_while(|&&(vertex, _)| vertex == len - 1).count();
        let repeats = pairs[..at_end].iter().take_while(|&&(_, p)| p == last).count();
        pairs = &pairs[repeats..];
        if repeats < at_end {
            self.bbox.merge_point(pairs[0].1);
        }
        let mut points = Vec::with_capacity(len + pairs.len());
        let mut shapes = PointShapes::default();
        let mut next = pairs.iter().rev().peekable();
        for (index, (&point, &shape)) in self.points.iter().zip(self.shapes.iter()).enumerate() {
            points.push(point);
            shapes.push(shape);
            while let Some(&(_, p)) = next.next_if(|&&(vertex, _)| vertex == index) {
                points.push(p);
                shapes.push(SHAPES_ARE_PT);
            }
        }
        self.points = points;
        self.shapes = shapes;
    }

    pub fn insert_arc(&mut self, vertex: usize, arc: &ShapeArc) {
        self.insert_arc_with_error(vertex, arc, get_arc_polygonization_max_error());
    }

    pub fn insert_arc_with_error(&mut self, vertex: usize, arc: &ShapeArc, max_error: i32) {
        if vertex >= self.points.len() {
            return;
        }
        if vertex > 0 && self.is_pt_on_arc(vertex) {
            self.split_arc(vertex as isize, false);
        }
        let mut arc_pos = self.arcs.len() as isize;
        for sh in self.shapes.iter().rev() {
            if *sh != SHAPES_ARE_PT {
                arc_pos = sh.0.max(sh.1) + 1;
            }
        }
        for sh in self.shapes.arc_entries_mut() {
            run_on_pair(sh, |i| {
                if *i >= arc_pos {
                    *i += 1;
                }
            });
        }
        let mut arc_copy = arc.clone();
        arc_copy.set_width(0);
        self.arcs.insert(arc_pos as usize, arc_copy);
        let chain = arc.convert_to_polyline(max_error, None);
        let n = chain.points.len();
        self.points.splice(vertex..vertex, chain.points.iter().copied());
        self.shapes.insert_all(vertex, std::iter::repeat_n((arc_pos, SHAPE_IS_PT), n));
    }

    pub fn replace_with_point(&mut self, start_index: i32, end_index: i32, p: V2) {
        self.remove(start_index, end_index);
        self.insert(start_index as usize, p);
    }

    pub fn replace(&mut self, start_index: i32, end_index: i32, line: &ShapeLineChain) {
        let mut start_index = start_index;
        let mut end_index = end_index;
        if end_index < 0 {
            end_index += self.point_count();
        }
        if start_index < 0 {
            start_index += self.point_count();
        }
        let mut new_line = line.clone();
        if new_line.point_count() == 0 {
            self.remove(start_index, end_index);
            return;
        }
        if new_line.points[0] == self.points[start_index as usize] {
            start_index += 1;
            new_line.remove_one(0);
            if new_line.point_count() == 0 {
                self.remove(start_index, end_index);
                return;
            }
        }
        if *new_line.points.last().unwrap() == self.points[end_index as usize] && end_index > 0 {
            end_index -= 1;
            new_line.remove_one(-1);
        }
        self.remove(start_index, end_index);
        if new_line.point_count() == 0 {
            return;
        }
        let prev_arc_count = self.arcs.len() as isize;
        let mut new_shapes = new_line.shapes.clone();
        for sp in new_shapes.arc_entries_mut() {
            run_on_pair(sp, |s| {
                if *s != SHAPE_IS_PT {
                    *s += prev_arc_count;
                }
            });
        }
        let si = start_index as usize;
        self.shapes.insert_all(si, new_shapes.iter().copied());
        self.points.splice(si..si, new_line.points.iter().copied());
        self.arcs.extend(new_line.arcs.iter().cloned());
    }

    pub fn remove(&mut self, start_index: i32, end_index: i32) {
        if self.shapes.len() != self.points.len() {
            return;
        }
        let closed_state = self.is_closed();
        self.set_closed(false);
        let mut start_index = start_index;
        let mut end_index = end_index;
        if end_index < 0 {
            end_index += self.point_count();
        }
        if start_index < 0 {
            start_index += self.point_count();
        }
        if start_index >= self.point_count() || end_index >= self.point_count() || start_index > end_index {
            self.set_closed(closed_state);
            return;
        }
        if !self.is_arc_start(start_index as usize) && self.is_pt_on_arc(start_index as usize) {
            self.split_arc(start_index as isize, false);
        }
        if self.is_shared_pt(start_index as usize) {
            start_index += 1;
        }
        if !self.is_arc_end(end_index as usize)
            && self.is_pt_on_arc(end_index as usize)
            && end_index < self.point_count() - 1
        {
            self.split_arc(end_index as isize + 1, true);
        }
        if self.is_shared_pt(end_index as usize) {
            end_index -= 1;
        }
        if start_index > end_index {
            self.set_closed(closed_state);
            return;
        }
        let mut extra_arcs: BTreeSet<isize> = BTreeSet::new();
        let mut log = |i: isize| {
            if i != SHAPE_IS_PT {
                extra_arcs.insert(i);
            }
        };
        for i in start_index..=end_index {
            let iu = i as usize;
            if self.is_shared_pt(iu) {
                if i == start_index {
                    log(self.shapes[iu].1);
                    continue;
                } else if i == end_index {
                    log(self.shapes[iu].0);
                    continue;
                }
            } else {
                log(self.shapes[iu].0);
                log(self.shapes[iu].1);
            }
        }
        for arc in extra_arcs {
            self.convert_arc(arc);
        }
        let (s, e) = (start_index as usize, end_index as usize + 1);
        self.shapes.remove_range(s..e);
        self.points.drain(s..e);
        self.set_closed(closed_state);
    }

    pub fn remove_one(&mut self, index: i32) {
        self.remove(index, index);
    }

    pub fn remove_shape(&mut self, point_index: i32) {
        let mut point_index = point_index;
        if point_index < 0 {
            point_index += self.point_count();
        }
        if point_index >= self.point_count() || point_index < 0 {
            return;
        }
        if self.shapes[point_index as usize] == SHAPES_ARE_PT {
            self.remove_one(point_index);
            return;
        }
        let mut start = point_index;
        let mut end = point_index;
        let arc_idx = self.arc_index(point_index as usize);
        if !self.is_arc_start(start as usize) {
            while start > 0 && self.arc_index(start as usize - 1) == arc_idx {
                start -= 1;
            }
        }
        if !self.is_arc_end(end as usize) || start == end {
            end = self.next_shape(end);
        }
        self.remove(start, end);
    }

    pub fn slice(&self, start_index: i32, end_index: i32) -> ShapeLineChain {
        self.slice_with_error(start_index, end_index, get_arc_polygonization_max_error())
    }

    pub fn slice_with_error(&self, start_index: i32, end_index: i32, max_error: i32) -> ShapeLineChain {
        let mut rv = ShapeLineChain::new();
        let mut start_index = start_index;
        let mut end_index = end_index;
        if end_index < 0 {
            end_index += self.point_count();
        }
        if start_index < 0 {
            start_index += self.point_count();
        }
        if start_index < 0
            || end_index < 0
            || start_index >= self.point_count()
            || end_index >= self.point_count()
            || end_index < start_index
        {
            return ShapeLineChain::new();
        }
        let num_points = self.points.len() as i32;
        if self.is_arc_segment(start_index as usize) && !self.is_arc_start(start_index as usize) {
            let arc_to_split_index = self.arc_index(start_index as usize);
            let arc_to_split = &self.arcs[arc_to_split_index as usize];
            let mut i = start_index as usize;
            while i < self.points.len() && arc_to_split_index == self.arc_index(i) {
                rv.points.push(self.points[i]);
                rv.shapes.push((rv.arcs.len() as isize, SHAPE_IS_PT));
                rv.bbox.merge_point(self.points[i]);
                i += 1;
            }
            let mut new_arc = ShapeArc::default();
            new_arc.construct_from_start_end_center(
                self.points[start_index as usize],
                arc_to_split.p1(),
                arc_to_split.center(),
                arc_to_split.is_clockwise(),
                0.0,
            );
            rv.arcs.push(new_arc);
            start_index += rv.point_count();
        }
        let mut i = start_index;
        while i <= end_index && i < num_points {
            if i == -1 {
                return rv;
            }
            let next_shape = self.next_shape(i);
            let is_last_shape = next_shape < 0;
            if self.is_arc_start(i as usize) {
                if (is_last_shape && end_index != num_points - 1) || next_shape > end_index {
                    if i == end_index {
                        rv.append(self.points[i as usize], false);
                        return rv;
                    }
                    let arc_index = self.arc_index(i as usize);
                    let current_arc = &self.arcs[arc_index as usize];
                    while i <= end_index && i < num_points {
                        if arc_index != self.arc_index(i as usize) {
                            break;
                        }
                        rv.points.push(self.points[i as usize]);
                        rv.shapes.push((rv.arcs.len() as isize, SHAPE_IS_PT));
                        rv.bbox.merge_point(self.points[i as usize]);
                        i += 1;
                    }
                    let mut new_arc = ShapeArc::default();
                    new_arc.construct_from_start_end_center(
                        current_arc.p0(),
                        self.points[end_index as usize],
                        current_arc.center(),
                        current_arc.is_clockwise(),
                        0.0,
                    );
                    rv.arcs.push(new_arc);
                    return rv;
                }
                let current_arc = self.arcs[self.arc_index(i as usize) as usize].clone();
                rv.append_arc_with_error(&current_arc, max_error);
                if is_last_shape {
                    return rv;
                }
            } else {
                if i == start_index {
                    rv.append(self.points[i as usize], false);
                }
                let next_point_is_arc = if is_last_shape { false } else { self.is_arc_segment(next_shape as usize) };
                if !next_point_is_arc && i < self.segment_count() && i < end_index {
                    rv.append(self.segment(i).b, false);
                }
            }
            i = self.next_shape(i);
        }
        rv
    }

    pub fn move_by(&mut self, v: V2) {
        for pt in self.points.iter_mut() {
            *pt += v;
        }
        for arc in self.arcs.iter_mut() {
            arc.move_by(v);
        }
        self.bbox.move_by(v);
    }

    pub fn mirror(&mut self, r: V2, flip_direction: FlipDirection) {
        for pt in self.points.iter_mut() {
            match flip_direction {
                FlipDirection::LeftRight => pt.x = pt.x.wrapping_neg().wrapping_add(r.x.wrapping_mul(2)),
                FlipDirection::TopBottom => pt.y = pt.y.wrapping_neg().wrapping_add(r.y.wrapping_mul(2)),
            }
        }
        for arc in self.arcs.iter_mut() {
            arc.mirror(r, flip_direction);
        }
    }

    pub fn mirror_seg(&mut self, axis: &Seg) {
        for pt in self.points.iter_mut() {
            *pt = axis.reflect_point(*pt);
        }
        for arc in self.arcs.iter_mut() {
            arc.mirror_seg(axis);
        }
    }

    pub fn rotate(&mut self, angle: EdaAngle, center: V2) {
        for pt in self.points.iter_mut() {
            rotate_point_around(pt, center, angle);
        }
        for arc in self.arcs.iter_mut() {
            arc.rotate(angle, center);
        }
    }

    pub fn arc_count(&self) -> usize {
        self.arcs.len()
    }

    pub fn arc_index(&self, segment: usize) -> isize {
        if self.is_shared_pt(segment) { self.shapes[segment].1 } else { self.shapes[segment].0 }
    }

    pub fn arc(&self, arc: usize) -> &ShapeArc {
        &self.arcs[arc]
    }

    pub fn is_shared_pt(&self, index: usize) -> bool {
        index < self.shapes.len() && self.shapes[index].0 != SHAPE_IS_PT && self.shapes[index].1 != SHAPE_IS_PT
    }

    pub fn is_pt_on_arc(&self, pt_index: usize) -> bool {
        pt_index < self.shapes.len() && self.shapes[pt_index] != SHAPES_ARE_PT
    }

    pub fn is_arc_segment(&self, segment: usize) -> bool {
        let mut next_idx = segment.wrapping_add(1);
        if next_idx > self.shapes.len().wrapping_sub(1) {
            if next_idx == self.shapes.len() && self.closed && self.is_shared_pt(0) {
                next_idx = 0;
            } else {
                return false;
            }
        }
        self.is_pt_on_arc(segment) && self.arc_index(segment) == self.shapes[next_idx].0
    }

    pub fn is_arc_start(&self, index: usize) -> bool {
        if !self.is_arc_segment(index) {
            return false;
        }
        if self.is_shared_pt(index) {
            return true;
        }
        self.arcs[self.arc_index(index) as usize].p0() == self.points[index]
    }

    pub fn is_arc_end(&self, index: usize) -> bool {
        let prev_index = if index == 0 {
            self.points.len().wrapping_sub(1)
        } else if index > self.points.len().wrapping_sub(1) {
            return false;
        } else {
            index - 1
        };
        if !self.is_arc_segment(prev_index) {
            return false;
        }
        if self.is_shared_pt(index) {
            return true;
        }
        self.arcs[self.arc_index(index) as usize].p1() == self.points[index]
    }
}

impl PartialEq for ShapeLineChain {
    fn eq(&self, rhs: &ShapeLineChain) -> bool {
        self.points == rhs.points
    }
}
