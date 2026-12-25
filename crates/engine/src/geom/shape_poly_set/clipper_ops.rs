// Port of KiCad 10.0.8 libs/kimath/src/geometry/shape_poly_set.cpp (operations that use Clipper2).

use std::f64::consts::PI;

use super::{Polygon, ShapePolySet};
use crate::geom::clipper::{
    ClipType, Clipper64, ClipperOffset, EndType, FillRule, JoinType, Path64, Paths64, Point64, PolyTree64,
};
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::eda_angle::FULL_CIRCLE;
use crate::geom::geometry_utils::get_arc_to_segment_count;
use crate::geom::op_trace;
use crate::geom::seg::Seg;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::{ClipperZValue, ShapeLineChain};

struct ClipperBuffers {
    z_values: Vec<ClipperZValue>,
    arc_buffer: Vec<ShapeArc>,
}

impl ClipperBuffers {
    fn new() -> ClipperBuffers {
        ClipperBuffers { z_values: Vec::new(), arc_buffer: Vec::new() }
    }

    fn convert_polygon(&mut self, poly: &Polygon) -> Paths64 {
        poly.iter()
            .enumerate()
            .map(|(i, chain)| chain.convert_to_clipper2(i == 0, &mut self.z_values, &mut self.arc_buffer))
            .collect()
    }

    fn convert_polys(&mut self, polys: &[Polygon]) -> Paths64 {
        polys.iter().flat_map(|poly| self.convert_polygon(poly)).collect()
    }
}

fn arc_index(z_values: &[ClipperZValue], z_value: i64, compare_val: isize) -> isize {
    let mut retval = z_values[z_value as usize].second_arc_idx;
    if retval == -1 || (compare_val > 0 && retval != compare_val) {
        retval = z_values[z_value as usize].first_arc_idx;
    }
    retval
}

fn arc_segment(z_values: &[ClipperZValue], bottom_z: i64, top_z: i64) -> isize {
    let retval = arc_index(z_values, bottom_z, -1);
    if retval != -1 && retval != arc_index(z_values, top_z, retval) {
        return -1;
    }
    retval
}

fn intersection_z_value(z_values: &mut Vec<ClipperZValue>, e1bot: &Point64, e1top: &Point64, e2bot: &Point64, e2top: &Point64, pt: &mut Point64) {
    let e1_arc_segment_index = arc_segment(z_values, e1bot.z, e1top.z);
    let e2_arc_segment_index = arc_segment(z_values, e2bot.z, e2top.z);
    let new_zval = if e1_arc_segment_index != -1 {
        ClipperZValue { first_arc_idx: e1_arc_segment_index, second_arc_idx: e2_arc_segment_index }
    } else {
        ClipperZValue { first_arc_idx: e2_arc_segment_index, second_arc_idx: -1 }
    };
    pt.z = z_values.len() as i64;
    z_values.push(new_zval);
}

fn join_type_and_miter_limit(corner_strategy: CornerStrategy) -> (JoinType, f64) {
    match corner_strategy {
        CornerStrategy::AllowAcuteCorners => (JoinType::Miter, 10.0),
        CornerStrategy::ChamferAcuteCorners | CornerStrategy::RoundAcuteCorners => (JoinType::Miter, 2.0),
        CornerStrategy::ChamferAllCorners => (JoinType::Square, 2.0),
        CornerStrategy::RoundAllCorners => (JoinType::Round, 2.0),
    }
}

fn execute_offset(mut c: ClipperOffset<'_>, amount: i32, circle_seg_count: i32, miter_limit: f64, simplify: bool) -> PolyTree64 {
    let circle_seg_count = circle_seg_count.max(6);
    let coeff = 1.0 - (PI / f64::from(circle_seg_count)).cos();
    c.set_arc_tolerance(f64::from(amount.wrapping_abs()) * coeff);
    c.set_miter_limit(miter_limit);
    let mut tree = PolyTree64::new();
    if simplify {
        let mut paths = Paths64::new();
        c.execute(f64::from(amount), &mut paths);
        let mut c2 = Clipper64::new();
        c2.set_preserve_collinear(false);
        c2.set_reverse_solution(false);
        c2.add_subject(&paths);
        c2.execute_tree(ClipType::Union, FillRule::Positive, &mut tree, &mut Paths64::new());
    } else {
        c.execute_tree(f64::from(amount), &mut tree);
    }
    tree
}

#[cfg(feature = "kernel-oracle")]
fn shadow_offset(inputs: &[(crate::geom::kernel_diff::NeutralPaths, u8, u8)], amount: i32, circle_seg_count: i32, miter_limit: f64, simplify: bool, tree: &PolyTree64) {
    if !crate::geom::kernel_diff::enabled() {
        return;
    }
    let coeff = 1.0 - (PI / circle_seg_count.max(6) as f64).cos();
    let case = crate::geom::kernel_diff::OffsetCase { delta: amount as f64, arc_tolerance: amount.wrapping_abs() as f64 * coeff, miter_limit, simplify };
    crate::geom::kernel_diff::check_offset(inputs, &case, tree);
}

fn clip_type_name(clip_type: ClipType) -> &'static str {
    match clip_type {
        ClipType::Union => "union",
        ClipType::Difference => "difference",
        ClipType::Intersection => "intersection",
        _ => "xor",
    }
}

impl ShapePolySet {
    fn boolean_op(&mut self, clip_type: ClipType, other_shape: &ShapePolySet) {
        self.boolean_op_named(clip_type_name(clip_type), clip_type, other_shape);
    }

    fn boolean_op_named(&mut self, name: &'static str, clip_type: ClipType, other_shape: &ShapePolySet) {
        let probe = op_trace::start(name, || (self.total_vertices() + other_shape.total_vertices()) as u64);
        let (tree, buffers) = boolean_op_tree(clip_type, self, other_shape);
        self.import_tree(&tree, &buffers);
        if let Some(probe) = probe {
            probe.finish(self.total_vertices() as u64);
        }
    }

    fn boolean_op_from(&mut self, clip_type: ClipType, shape: &ShapePolySet, other_shape: &ShapePolySet) {
        let probe = op_trace::start(clip_type_name(clip_type), || (shape.total_vertices() + other_shape.total_vertices()) as u64);
        let (tree, buffers) = boolean_op_tree(clip_type, shape, other_shape);
        self.import_tree(&tree, &buffers);
        if let Some(probe) = probe {
            probe.finish(self.total_vertices() as u64);
        }
    }

    pub fn boolean_add(&mut self, b: &ShapePolySet) {
        self.boolean_op(ClipType::Union, b);
    }

    pub fn boolean_subtract(&mut self, b: &ShapePolySet) {
        self.boolean_op(ClipType::Difference, b);
    }

    pub fn boolean_intersection(&mut self, b: &ShapePolySet) {
        self.boolean_op(ClipType::Intersection, b);
    }

    pub fn boolean_xor(&mut self, b: &ShapePolySet) {
        self.boolean_op(ClipType::Xor, b);
    }

    pub fn boolean_add_from(&mut self, a: &ShapePolySet, b: &ShapePolySet) {
        self.boolean_op_from(ClipType::Union, a, b);
    }

    pub fn boolean_subtract_from(&mut self, a: &ShapePolySet, b: &ShapePolySet) {
        self.boolean_op_from(ClipType::Difference, a, b);
    }

    pub fn boolean_intersection_from(&mut self, a: &ShapePolySet, b: &ShapePolySet) {
        self.boolean_op_from(ClipType::Intersection, a, b);
    }

    pub fn boolean_xor_from(&mut self, a: &ShapePolySet, b: &ShapePolySet) {
        self.boolean_op_from(ClipType::Xor, a, b);
    }

    pub fn inflate_with_linked_holes(&mut self, factor: i32, corner_strategy: CornerStrategy, max_error: i32) {
        self.unfracture();
        self.inflate(factor, corner_strategy, max_error, false);
        self.fracture(true);
    }

    fn inflate2(&mut self, amount: i32, circle_seg_count: i32, corner_strategy: CornerStrategy, simplify: bool) {
        let name = match (amount < 0, simplify) {
            (false, false) => "inflate",
            (false, true) => "inflate_simplify",
            (true, false) => "deflate",
            (true, true) => "deflate_simplify",
        };
        let probe = op_trace::start(name, || self.total_vertices() as u64);
        let (join_type, miter_limit) = join_type_and_miter_limit(corner_strategy);
        let mut buffers = ClipperBuffers::new();
        let mut c = ClipperOffset::default();
        #[cfg(feature = "kernel-oracle")]
        let mut shadow_inputs = Vec::new();
        for poly in &self.polys {
            let paths = buffers.convert_polygon(poly);
            #[cfg(feature = "kernel-oracle")]
            shadow_inputs.push((crate::geom::kernel_diff::neutral_from_shipped(&paths), crate::geom::kernel_diff::join_index(join_type), crate::geom::kernel_diff::end_index(EndType::Polygon)));
            c.add_paths(&paths, join_type, EndType::Polygon);
        }
        let tree = execute_offset(c, amount, circle_seg_count, miter_limit, simplify);
        #[cfg(feature = "kernel-oracle")]
        shadow_offset(&shadow_inputs, amount, circle_seg_count, miter_limit, simplify, &tree);
        self.import_tree(&tree, &buffers);
        if let Some(probe) = probe {
            probe.finish(self.total_vertices() as u64);
        }
    }

    fn inflate_line2(&mut self, line: &ShapeLineChain, amount: i32, circle_seg_count: i32, corner_strategy: CornerStrategy, simplify: bool) {
        let (join_type, miter_limit) = join_type_and_miter_limit(corner_strategy);
        let mut buffers = ClipperBuffers::new();
        let mut c = ClipperOffset::default();
        let path = line.convert_to_clipper2(true, &mut buffers.z_values, &mut buffers.arc_buffer);
        c.add_path(&path, join_type, EndType::Butt);
        let tree = execute_offset(c, amount, circle_seg_count, miter_limit, simplify);
        #[cfg(feature = "kernel-oracle")]
        shadow_offset(&[(crate::geom::kernel_diff::neutral_from_shipped(&vec![path]), crate::geom::kernel_diff::join_index(join_type), crate::geom::kernel_diff::end_index(EndType::Butt))], amount, circle_seg_count, miter_limit, simplify, &tree);
        self.import_tree(&tree, &buffers);
    }

    pub fn inflate(&mut self, amount: i32, corner_strategy: CornerStrategy, max_error: i32, simplify: bool) {
        let seg_count = get_arc_to_segment_count(amount.wrapping_abs(), max_error, FULL_CIRCLE);
        self.inflate2(amount, seg_count, corner_strategy, simplify);
    }

    pub fn deflate(&mut self, amount: i32, corner_strategy: CornerStrategy, max_error: i32) {
        self.inflate(amount.wrapping_neg(), corner_strategy, max_error, false);
    }

    pub fn offset_line_chain(&mut self, line: &ShapeLineChain, amount: i32, corner_strategy: CornerStrategy, max_error: i32, simplify: bool) {
        let seg_count = get_arc_to_segment_count(amount.wrapping_abs(), max_error, FULL_CIRCLE);
        self.inflate_line2(line, amount, seg_count, corner_strategy, simplify);
    }

    fn import_poly_path(&mut self, tree: &PolyTree64, poly_path: usize, buffers: &ClipperBuffers) {
        if tree.is_hole(poly_path) {
            return;
        }
        let chain = |path: &Path64| ShapeLineChain::from_clipper_path(path, &buffers.z_values, &buffers.arc_buffer);
        let mut paths = Polygon::with_capacity(tree.count(poly_path) + 1);
        paths.push(chain(tree.polygon(poly_path)));
        for &child in tree.childs(poly_path) {
            paths.push(chain(tree.polygon(child)));
            for &grandchild in tree.childs(child) {
                self.import_poly_path(tree, grandchild, buffers);
            }
        }
        self.polys.push(paths);
    }

    fn import_tree(&mut self, tree: &PolyTree64, buffers: &ClipperBuffers) {
        self.polys.clear();
        for &n in tree.childs(PolyTree64::ROOT) {
            self.import_poly_path(tree, n, buffers);
        }
    }

    pub fn simplify(&mut self) {
        let probe = op_trace::start("split_collinear", || self.total_vertices() as u64);
        self.split_collinear_outlines();
        if let Some(probe) = probe {
            probe.finish(self.total_vertices() as u64);
        }
        let empty = ShapePolySet::new();
        self.boolean_op_named("simplify_union", ClipType::Union, &empty);
    }

    pub fn normalize_area_outlines(&mut self) -> i32 {
        let mut holes_buffer = ShapePolySet::new();
        let outline = &mut self.polys[0];
        while outline.len() > 1 {
            holes_buffer.add_outline(outline.last().unwrap());
            outline.pop();
        }
        self.simplify();
        if holes_buffer.outline_count() > 0 {
            holes_buffer.simplify();
            self.boolean_subtract(&holes_buffer);
        }
        if self.outline_count() > 0 {
            self.remove_null_segments();
        }
        self.outline_count()
    }

    pub fn build_polyset_from_oriented_paths(&mut self, paths: &[ShapeLineChain], even_odd: bool) {
        let mut clipper = Clipper64::new();
        let mut tree = PolyTree64::new();
        let paths: Paths64 = paths
            .iter()
            .map(|path| (0..path.point_count()).map(|i| Point64::new(i64::from(path.cpoint(i).x), i64::from(path.cpoint(i).y))).collect())
            .collect();
        clipper.add_subject(&paths);
        let fill_rule = if even_odd { FillRule::EvenOdd } else { FillRule::NonZero };
        let _accepted = clipper.execute_tree(ClipType::Union, fill_rule, &mut tree, &mut Paths64::new());
        #[cfg(feature = "kernel-oracle")]
        if crate::geom::kernel_diff::enabled() {
            let case = crate::geom::kernel_diff::BooleanCase { clip_type: 0, fill_rule: even_odd as u8, preserve_collinear: true, reverse_solution: false };
            crate::geom::kernel_diff::check_boolean(&case, &paths, &Paths64::new(), None, None, &tree, _accepted);
        }
        self.import_tree(&tree, &ClipperBuffers::new());
    }
}

impl ShapeLineChain {
    pub fn offset_line(
        &self,
        amount: i32,
        corner_strategy: CornerStrategy,
        max_error: i32,
        left: &mut ShapeLineChain,
        right: &mut ShapeLineChain,
        simplify: bool,
    ) -> bool {
        if self.point_count() < 2 {
            return false;
        }
        let mut poly = ShapePolySet::new();
        poly.offset_line_chain(self, amount, corner_strategy, max_error, simplify);
        if poly.outline_count() != 1 || poly.coutline(0).point_count() < 3 || poly.has_holes() {
            return false;
        }
        let mut outline = poly.coutline(0).clone();
        let start = self.cpoint(0);
        let end = self.clast_point();
        outline.split_at(start, true);
        outline.split_at(end, true);
        let id_a = outline.find(start, 0);
        let id_b = outline.find(end, 0);
        if id_a == -1 || id_b == -1 {
            return false;
        }
        left.clear();
        right.clear();
        if !walk_ring(&outline, id_a, id_b, left) || left.point_count() < 2 {
            return false;
        }
        if !walk_ring(&outline, id_b, id_a, right) || right.point_count() < 2 {
            return false;
        }
        if left.cpoint(0) != start {
            *left = left.reverse();
        }
        if right.cpoint(0) != start {
            *right = right.reverse();
        }
        let base = Seg::new(self.cpoint(0), self.cpoint(1));
        let side_left = base.side(left.cpoint(1));
        let side_right = base.side(right.cpoint(1));
        if side_left == 0 || side_right == 0 || side_left == side_right {
            return false;
        }
        if side_left > 0 && side_right < 0 {
            std::mem::swap(left, right);
        }
        if left.point_count() < 4 || right.point_count() < 4 {
            return false;
        }
        left.remove_one(0);
        left.remove_one(left.point_count() - 1);
        right.remove_one(0);
        right.remove_one(right.point_count() - 1);
        true
    }
}

fn walk_ring(outline: &ShapeLineChain, from: i32, to: i32, out: &mut ShapeLineChain) -> bool {
    let mut i = from;
    loop {
        out.append(outline.cpoint(i), false);
        i = (i + 1) % outline.point_count();
        if i == to {
            out.append(outline.cpoint(i), false);
            return true;
        }
        if i == from {
            return false;
        }
    }
}

fn boolean_op_tree(clip_type: ClipType, shape: &ShapePolySet, other_shape: &ShapePolySet) -> (PolyTree64, ClipperBuffers) {
    let mut buffers = ClipperBuffers::new();
    let paths = buffers.convert_polys(&shape.polys);
    let clips = buffers.convert_polys(&other_shape.polys);
    let mut solution = PolyTree64::new();
    #[cfg(feature = "kernel-oracle")]
    let z_before = crate::geom::kernel_diff::enabled().then(|| buffers.z_values.clone());
    let _accepted = {
        let z_values = &mut buffers.z_values;
        let mut c = Clipper64::new();
        c.add_subject(&paths);
        c.add_clip(&clips);
        c.set_z_callback(Some(Box::new(move |e1bot, e1top, e2bot, e2top, pt| {
            intersection_z_value(z_values, e1bot, e1top, e2bot, e2top, pt)
        })));
        c.execute_tree(clip_type, FillRule::NonZero, &mut solution, &mut Paths64::new())
    };
    #[cfg(feature = "kernel-oracle")]
    if let Some(z_before) = z_before {
        let clip_index = match clip_type {
            ClipType::Union => 0,
            ClipType::Difference => 1,
            ClipType::Intersection => 2,
            _ => 3,
        };
        let case = crate::geom::kernel_diff::BooleanCase { clip_type: clip_index, fill_rule: 0, preserve_collinear: true, reverse_solution: false };
        crate::geom::kernel_diff::check_boolean(&case, &paths, &clips, Some((&z_before, &intersection_z_value)), Some(&buffers.z_values), &solution, _accepted);
    }
    (solution, buffers)
}
