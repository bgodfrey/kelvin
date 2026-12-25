// Port of KiCad 10.0.8 thirdparty/clipper2/Clipper2Lib/src/clipper.engine.cpp (output paths, polytree, horizontal joins)
// and include/clipper2/clipper.engine.h (Clipper64::Execute, ClipperD).
// Clipper2 is copyright Angus Johnson 2010-2026 and is under the Boost Software License 1.0 (https://www.boost.org/LICENSE_1_0.txt).

use super::core::{
    ClipperError, FillRule, Path64, PathD, Paths64, PathsD, Point64, PointD, check_precision_range,
    dot_product, get_bounds, get_line_intersect_pt, is_collinear, scale_path_d_from_64, scale_paths_64_from_d,
    segments_intersect,
};
use super::engine::{ClipType, Clipper64, HorzJoin, HorzSegment, OutPt, ZCallback, ZCallbackD};
use super::horz_index::{DynamicStripeIndex, RingTags, StripeThresholds};
use super::polytree::{PolyTree64, PolyTreeD};
use super::split_scan::SplitScan;
use super::stripe::{StripeIndex, path2_contains_path1_ops, path2_contains_path1_ops_with};

#[inline]
fn pts_really_close(pt1: Point64, pt2: Point64) -> bool {
    (pt1.x - pt2.x).abs() < 2 && (pt1.y - pt2.y).abs() < 2
}

#[inline]
fn is_very_small_triangle(ops: &[OutPt], op: u32) -> bool {
    let o = &ops[op as usize];
    let (next, prev) = (&ops[o.next as usize], &ops[o.prev as usize]);
    next.next == o.prev
        && (pts_really_close(prev.pt, next.pt) || pts_really_close(o.pt, next.pt) || pts_really_close(o.pt, prev.pt))
}

#[inline]
fn is_valid_closed_path(ops: &[OutPt], op: Option<u32>) -> bool {
    match op {
        None => false,
        Some(op) => {
            let o = &ops[op as usize];
            o.next != op && o.next != o.prev && !is_very_small_triangle(ops, op)
        }
    }
}

fn area_op(ops: &[OutPt], op: u32) -> f64 {
    let mut result = 0.0;
    let mut op2 = op;
    loop {
        let o = &ops[op2 as usize];
        let p = &ops[o.prev as usize];
        result += (p.pt.y + o.pt.y) as f64 * (p.pt.x - o.pt.x) as f64;
        op2 = o.next;
        if op2 == op {
            break;
        }
    }
    result * 0.5
}

#[inline]
fn area_triangle(pt1: Point64, pt2: Point64, pt3: Point64) -> f64 {
    (pt3.y + pt1.y) as f64 * (pt3.x - pt1.x) as f64
        + (pt1.y + pt2.y) as f64 * (pt1.x - pt2.x) as f64
        + (pt2.y + pt3.y) as f64 * (pt2.x - pt3.x) as f64
}

fn build_path64(ops: &[OutPt], op: Option<u32>, reverse: bool, is_open: bool, path: &mut Path64) -> bool {
    let Some(mut op) = op else {
        return false;
    };
    let o = &ops[op as usize];
    if o.next == op || (!is_open && o.next == o.prev) {
        return false;
    }

    path.clear();
    let mut last_pt;
    let mut op2;
    if reverse {
        last_pt = ops[op as usize].pt;
        op2 = ops[op as usize].prev;
    } else {
        op = ops[op as usize].next;
        last_pt = ops[op as usize].pt;
        op2 = ops[op as usize].next;
    }
    path.push(last_pt);

    while op2 != op {
        if ops[op2 as usize].pt != last_pt {
            last_pt = ops[op2 as usize].pt;
            path.push(last_pt);
        }
        op2 = if reverse { ops[op2 as usize].prev } else { ops[op2 as usize].next };
    }

    !(!is_open && path.len() == 3 && is_very_small_triangle(ops, op2))
}

fn build_path_d(ops: &[OutPt], op: Option<u32>, reverse: bool, is_open: bool, path: &mut PathD, inv_scale: f64) -> bool {
    let Some(mut op) = op else {
        return false;
    };
    let o = &ops[op as usize];
    if o.next == op || (!is_open && o.next == o.prev) {
        return false;
    }

    path.clear();
    let mut last_pt;
    let mut op2;
    if reverse {
        last_pt = ops[op as usize].pt;
        op2 = ops[op as usize].prev;
    } else {
        op = ops[op as usize].next;
        last_pt = ops[op as usize].pt;
        op2 = ops[op as usize].next;
    }
    path.push(PointD::new_z(last_pt.x as f64 * inv_scale, last_pt.y as f64 * inv_scale, last_pt.z));

    while op2 != op {
        if ops[op2 as usize].pt != last_pt {
            last_pt = ops[op2 as usize].pt;
            path.push(PointD::new_z(last_pt.x as f64 * inv_scale, last_pt.y as f64 * inv_scale, last_pt.z));
        }
        op2 = if reverse { ops[op2 as usize].prev } else { ops[op2 as usize].next };
    }
    !(path.len() == 3 && is_very_small_triangle(ops, op2))
}

impl<'a> Clipper64<'a> {
    pub fn execute(&mut self, clip_type: ClipType, fill_rule: FillRule, closed_paths: &mut Paths64, open_paths: &mut Paths64) -> bool {
        closed_paths.clear();
        open_paths.clear();
        if self.execute_internal(clip_type, fill_rule, false) {
            self.build_paths64(closed_paths, open_paths);
        }
        self.clean_up();
        self.succeeded
    }

    pub fn execute_tree(
        &mut self,
        clip_type: ClipType,
        fill_rule: FillRule,
        polytree: &mut PolyTree64,
        open_paths: &mut Paths64,
    ) -> bool {
        if self.execute_internal(clip_type, fill_rule, true) {
            open_paths.clear();
            polytree.clear();
            self.build_tree64(polytree, open_paths);
        }
        self.clean_up();
        self.succeeded
    }

    fn dispose_out_pts(&mut self, outrec: u32) {
        self.outrec_list[outrec as usize].pts = None;
    }

    fn dispose_out_pt(&mut self, op: u32) -> u32 {
        let o = self.op[op as usize];
        self.op[o.prev as usize].next = o.next;
        self.op[o.next as usize].prev = o.prev;
        o.next
    }

    fn clean_collinear(&mut self, outrec: u32) {
        let Some(outrec) = self.get_real_outrec(Some(outrec)) else {
            return;
        };
        if self.outrec_list[outrec as usize].is_open {
            return;
        }
        if !is_valid_closed_path(&self.op, self.outrec_list[outrec as usize].pts) {
            self.dispose_out_pts(outrec);
            return;
        }

        let mut start_op = self.outrec_list[outrec as usize].pts.unwrap();
        let mut op2 = start_op;
        loop {
            let o = self.op[op2 as usize];
            let (pp, np) = (self.op[o.prev as usize].pt, self.op[o.next as usize].pt);
            if is_collinear(pp, o.pt, np)
                && (o.pt == pp || o.pt == np || !self.preserve_collinear || dot_product(pp, o.pt, np) < 0.0)
            {
                if Some(op2) == self.outrec_list[outrec as usize].pts {
                    self.outrec_list[outrec as usize].pts = Some(o.prev);
                }

                op2 = self.dispose_out_pt(op2);
                if !is_valid_closed_path(&self.op, Some(op2)) {
                    self.dispose_out_pts(outrec);
                    return;
                }
                start_op = op2;
                continue;
            }
            op2 = o.next;
            if op2 == start_op {
                break;
            }
        }
        self.fix_self_intersects(outrec);
    }

    fn do_split_op(&mut self, outrec: u32, split_op: u32) {
        let prev_op = self.op[split_op as usize].prev;
        let split_next = self.op[split_op as usize].next;
        let next_next_op = self.op[split_next as usize].next;
        self.outrec_list[outrec as usize].pts = Some(prev_op);

        let mut ip = Point64::default();
        let (pp, sp, snp, nnp) = (
            self.op[prev_op as usize].pt,
            self.op[split_op as usize].pt,
            self.op[split_next as usize].pt,
            self.op[next_next_op as usize].pt,
        );
        get_line_intersect_pt(pp, sp, snp, nnp, &mut ip);

        if self.has_z_callback() {
            self.call_z(pp, sp, snp, nnp, &mut ip);
        }
        let area1 = area_op(&self.op, prev_op);
        let abs_area1 = area1.abs();
        if abs_area1 < 2.0 {
            self.dispose_out_pts(outrec);
            return;
        }

        let area2 = area_triangle(ip, sp, snp);
        let abs_area2 = area2.abs();

        if ip == pp || ip == nnp {
            self.op[next_next_op as usize].prev = prev_op;
            self.op[prev_op as usize].next = next_next_op;
        } else {
            let new_op2 = self.new_out_pt(ip, outrec);
            self.op[new_op2 as usize].prev = prev_op;
            self.op[new_op2 as usize].next = next_next_op;
            self.op[next_next_op as usize].prev = new_op2;
            self.op[prev_op as usize].next = new_op2;
        }

        if abs_area2 >= 1.0 && (abs_area2 > abs_area1 || (area2 > 0.0) == (area1 > 0.0)) {
            let new_or = self.new_outrec();
            self.outrec_list[new_or as usize].owner = self.outrec_list[outrec as usize].owner;

            self.op[split_op as usize].outrec = new_or;
            self.op[split_next as usize].outrec = new_or;
            let new_op = self.new_out_pt(ip, new_or);
            self.op[new_op as usize].prev = split_next;
            self.op[new_op as usize].next = split_op;
            self.outrec_list[new_or as usize].pts = Some(new_op);
            self.op[split_op as usize].prev = new_op;
            self.op[split_next as usize].next = new_op;

            if self.using_polytree {
                if path2_contains_path1_ops(&self.op, prev_op, new_op) {
                    self.outrec_list[new_or as usize].splits = Some(vec![outrec]);
                } else {
                    self.outrec_list[outrec as usize].splits.get_or_insert_with(Vec::new).push(new_or);
                }
            }
        }
    }

    fn fix_self_intersects(&mut self, outrec: u32) {
        let mut op2 = self.outrec_list[outrec as usize].pts.unwrap();
        if self.op[op2 as usize].prev == self.op[self.op[op2 as usize].next as usize].next {
            return;
        }
        loop {
            let o = self.op[op2 as usize];
            let n = self.op[o.next as usize];
            if segments_intersect(self.op[o.prev as usize].pt, o.pt, n.pt, self.op[n.next as usize].pt) {
                let pts = self.outrec_list[outrec as usize].pts.unwrap();
                if op2 == pts || o.next == pts {
                    self.outrec_list[outrec as usize].pts = Some(self.op[pts as usize].prev);
                }
                self.do_split_op(outrec, op2);
                let Some(pts) = self.outrec_list[outrec as usize].pts else {
                    break;
                };
                op2 = pts;
                if self.op[op2 as usize].prev == self.op[self.op[op2 as usize].next as usize].next {
                    break;
                }
                continue;
            } else {
                op2 = o.next;
            }

            if Some(op2) == self.outrec_list[outrec as usize].pts {
                break;
            }
        }
    }

    fn update_horz_segment(&mut self, hs_idx: usize) -> bool {
        let op = self.horz_seg_list[hs_idx].left_op.unwrap();
        let outrec = self.get_real_outrec(Some(self.op[op as usize].outrec)).unwrap();
        let outrec_has_edges = self.outrec_list[outrec as usize].front_edge.is_some();
        let curr_y = self.op[op as usize].pt.y;
        let mut op_p = op;
        let mut op_n = op;
        let ops = &self.op;
        if outrec_has_edges {
            let op_a = self.outrec_list[outrec as usize].pts.unwrap();
            let op_z = ops[op_a as usize].next;
            while op_p != op_z && ops[ops[op_p as usize].prev as usize].pt.y == curr_y {
                op_p = ops[op_p as usize].prev;
            }
            while op_n != op_a && ops[ops[op_n as usize].next as usize].pt.y == curr_y {
                op_n = ops[op_n as usize].next;
            }
        } else {
            while ops[op_p as usize].prev != op_n && ops[ops[op_p as usize].prev as usize].pt.y == curr_y {
                op_p = ops[op_p as usize].prev;
            }
            while ops[op_n as usize].next != op_p && ops[ops[op_n as usize].next as usize].pt.y == curr_y {
                op_n = ops[op_n as usize].next;
            }
        }

        let hs = &mut self.horz_seg_list[hs_idx];
        let (px, nx) = (self.op[op_p as usize].pt.x, self.op[op_n as usize].pt.x);
        let heading_forward = if px == nx {
            false
        } else {
            if px < nx {
                hs.left_op = Some(op_p);
                hs.right_op = Some(op_n);
                hs.left_to_right = true;
            } else {
                hs.left_op = Some(op_n);
                hs.right_op = Some(op_p);
                hs.left_to_right = false;
            }
            true
        };
        let left_op = hs.left_op.unwrap();
        let result = heading_forward && !self.op[left_op as usize].horz;

        if result {
            self.op[left_op as usize].horz = true;
        } else {
            self.horz_seg_list[hs_idx].right_op = None;
        }
        result
    }

    pub(super) fn convert_horz_segs_to_joins(&mut self) {
        let mut j = 0;
        for i in 0..self.horz_seg_list.len() {
            if self.update_horz_segment(i) {
                j += 1;
            }
        }
        if j < 2 {
            return;
        }

        let ops = &self.op;
        let less = |hs1: &HorzSegment, hs2: &HorzSegment| -> bool {
            match (hs1.right_op, hs2.right_op) {
                (Some(_), Some(_)) => ops[hs2.left_op.unwrap() as usize].pt.x > ops[hs1.left_op.unwrap() as usize].pt.x,
                _ => hs1.right_op.is_some(),
            }
        };
        self.horz_seg_list.sort_by(|a, b| {
            if less(a, b) {
                std::cmp::Ordering::Less
            } else if less(b, a) {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        });

        for i1 in 0..j - 1 {
            for i2 in i1 + 1..j {
                let hs1 = self.horz_seg_list[i1];
                let hs2 = self.horz_seg_list[i2];
                let (h1l, h1r) = (hs1.left_op.unwrap(), hs1.right_op.unwrap());
                let (h2l, h2r) = (hs2.left_op.unwrap(), hs2.right_op.unwrap());
                if self.op[h2l as usize].pt.x >= self.op[h1r as usize].pt.x
                    || hs2.left_to_right == hs1.left_to_right
                    || self.op[h2r as usize].pt.x <= self.op[h1l as usize].pt.x
                {
                    continue;
                }
                let curr_y = self.op[h1l as usize].pt.y;
                let (mut l1, mut l2) = (h1l, h2l);
                let ops = &self.op;
                if hs1.left_to_right {
                    while ops[ops[l1 as usize].next as usize].pt.y == curr_y
                        && ops[ops[l1 as usize].next as usize].pt.x <= ops[l2 as usize].pt.x
                    {
                        l1 = ops[l1 as usize].next;
                    }
                    while ops[ops[l2 as usize].prev as usize].pt.y == curr_y
                        && ops[ops[l2 as usize].prev as usize].pt.x <= ops[l1 as usize].pt.x
                    {
                        l2 = ops[l2 as usize].prev;
                    }
                    self.horz_seg_list[i1].left_op = Some(l1);
                    self.horz_seg_list[i2].left_op = Some(l2);
                    let op1 = self.duplicate_op(l1, true);
                    let op2 = self.duplicate_op(l2, false);
                    self.horz_join_list.push(HorzJoin { op1, op2 });
                } else {
                    while ops[ops[l1 as usize].prev as usize].pt.y == curr_y
                        && ops[ops[l1 as usize].prev as usize].pt.x <= ops[l2 as usize].pt.x
                    {
                        l1 = ops[l1 as usize].prev;
                    }
                    while ops[ops[l2 as usize].next as usize].pt.y == curr_y
                        && ops[ops[l2 as usize].next as usize].pt.x <= ops[l1 as usize].pt.x
                    {
                        l2 = ops[l2 as usize].next;
                    }
                    self.horz_seg_list[i1].left_op = Some(l1);
                    self.horz_seg_list[i2].left_op = Some(l2);
                    let op1 = self.duplicate_op(l2, true);
                    let op2 = self.duplicate_op(l1, false);
                    self.horz_join_list.push(HorzJoin { op1, op2 });
                }
            }
        }
    }

    fn move_splits(&mut self, from_or: u32, to_or: u32) {
        let from = self.outrec_list[from_or as usize].splits.take().unwrap_or_default();
        let to = self.outrec_list[to_or as usize].splits.get_or_insert_with(Vec::new);
        for s in from {
            if s != to_or {
                to.push(s);
            }
        }
        self.outrec_list[from_or as usize].splits = Some(Vec::new());
    }

    pub(super) fn process_horz_joins(&mut self) {
        if self.horz_join_list.is_empty() {
            return;
        }
        let or_len = self.outrec_list.len();
        let mut tags = RingTags::new(or_len, |o| self.get_real_outrec(Some(o)).unwrap_or(o));
        let thresholds = StripeThresholds::current();
        let mut stripes = if self.using_polytree {
            DynamicStripeIndex::build(&self.op, &mut tags, thresholds)
        } else {
            None
        };

        for k in 0..self.horz_join_list.len() {
            let j = self.horz_join_list[k];
            let or1 = tags.outrec_of(self.op[j.op1 as usize].outrec);
            let mut or2 = tags.outrec_of(self.op[j.op2 as usize].outrec);

            let op1b = self.op[j.op1 as usize].next;
            let op2b = self.op[j.op2 as usize].prev;
            self.op[j.op1 as usize].next = j.op2;
            self.op[j.op2 as usize].prev = j.op1;
            self.op[op1b as usize].prev = op2b;
            self.op[op2b as usize].next = op1b;
            if let Some(ref mut st) = stripes {
                st.insert_edge(&self.op, j.op1, j.op2);
                st.insert_edge(&self.op, op2b, op1b);
            }

            if or1 == or2 {
                or2 = self.new_outrec();
                self.outrec_list[or2 as usize].pts = Some(op1b);
                tags.split(&mut self.op, or1, or2, j.op1, op1b);

                let or1_pts = self.outrec_list[or1 as usize].pts.unwrap();
                if tags.outrec_of(self.op[or1_pts as usize].outrec) == or2 {
                    self.outrec_list[or1 as usize].pts = Some(j.op1);
                }

                if self.using_polytree {
                    let (p1, p2) =
                        (self.outrec_list[or1 as usize].pts.unwrap(), self.outrec_list[or2 as usize].pts.unwrap());
                    let r1 = tags.root_of_outrec(or1);
                    let r2 = tags.root_of_outrec(or2);
                    let ops = &self.op;
                    let p2_contains_p1 = if let Some(ref st) = stripes {
                        if tags.len_of_root(r2) > thresholds.min_ring && ops[p2 as usize].next != p2 && ops[p2 as usize].prev != ops[p2 as usize].next {
                            path2_contains_path1_ops_with(ops, p1, p2, |pt| st.point_in_ring(ops, &mut tags, pt, r2))
                        } else {
                            path2_contains_path1_ops(ops, p1, p2)
                        }
                    } else {
                        path2_contains_path1_ops(ops, p1, p2)
                    };
                    if p2_contains_p1 {
                        self.outrec_list[or1 as usize].pts = Some(p2);
                        self.outrec_list[or2 as usize].pts = Some(p1);
                        tags.swap_outrecs(or1, or2);
                        self.outrec_list[or2 as usize].owner = Some(or1);
                    } else {
                        let p1_contains_p2 = if let Some(ref st) = stripes {
                            if tags.len_of_root(r1) > thresholds.min_ring && ops[p1 as usize].next != p1 && ops[p1 as usize].prev != ops[p1 as usize].next {
                                path2_contains_path1_ops_with(ops, p2, p1, |pt| st.point_in_ring(ops, &mut tags, pt, r1))
                            } else {
                                path2_contains_path1_ops(ops, p2, p1)
                            }
                        } else {
                            path2_contains_path1_ops(ops, p2, p1)
                        };
                        if p1_contains_p2 {
                            self.outrec_list[or2 as usize].owner = Some(or1);
                        } else {
                            self.outrec_list[or2 as usize].owner = self.outrec_list[or1 as usize].owner;
                        }
                    }

                    self.outrec_list[or1 as usize].splits.get_or_insert_with(Vec::new).push(or2);
                } else {
                    self.outrec_list[or2 as usize].owner = Some(or1);
                }
            } else {
                self.outrec_list[or2 as usize].pts = None;
                tags.merge(or1, or2);
                if self.using_polytree {
                    self.set_owner(or2, or1);
                    if self.outrec_list[or2 as usize].splits.is_some() {
                        self.move_splits(or2, or1);
                    }
                } else {
                    self.outrec_list[or2 as usize].owner = Some(or1);
                }
            }
        }
    }

    fn check_bounds(&mut self, outrec: u32) -> bool {
        if self.outrec_list[outrec as usize].pts.is_none() {
            return false;
        }
        if !self.outrec_list[outrec as usize].bounds.is_empty() {
            return true;
        }
        self.clean_collinear(outrec);
        let pts = self.outrec_list[outrec as usize].pts;
        if pts.is_none() {
            return false;
        }
        let mut path = std::mem::take(&mut self.outrec_list[outrec as usize].path);
        let ok = build_path64(&self.op, pts, self.reverse_solution, false, &mut path);
        let o = &mut self.outrec_list[outrec as usize];
        o.path = path;
        if !ok {
            return false;
        }
        o.bounds = get_bounds(&o.path);
        true
    }

    fn path2_contains_path1_indexed(&mut self, op1: u32, owner: u32) -> bool {
        let owner_pts = self.outrec_list[owner as usize].pts.unwrap();
        if self.outrec_list[owner as usize].path.len() <= self.pip_index_threshold {
            return path2_contains_path1_ops(&self.op, op1, owner_pts);
        }

        if self.outrec_list[owner as usize].pip_index.is_none() {
            let index = StripeIndex::build_from_ring(&self.op, Some(owner_pts));
            self.outrec_list[owner as usize].pip_index = Some(index);
        }

        let index = self.outrec_list[owner as usize].pip_index.as_ref().unwrap();
        if index.is_empty() {
            return path2_contains_path1_ops(&self.op, op1, owner_pts);
        }

        use super::core::PointInPolygonResult::*;
        let mut pip = IsOn;
        let mut op = op1;
        loop {
            match index.point_in_polygon(self.op[op as usize].pt) {
                IsOutside => {
                    if pip == IsOutside {
                        return false;
                    }
                    pip = IsOutside;
                }
                IsInside => {
                    if pip == IsInside {
                        return true;
                    }
                    pip = IsInside;
                }
                IsOn => {}
            }
            op = self.op[op as usize].next;
            if op == op1 {
                break;
            }
        }

        super::stripe::path2_contains_path1(
            &super::stripe::get_clean_path(&self.op, op1),
            &super::stripe::get_clean_path(&self.op, owner_pts),
        )
    }

    fn check_split_owner(&mut self, outrec: u32, splits_owner: u32) -> bool {
        if self.split_owner_stack.contains(&(splits_owner, self.recursive_split_sets)) {
            #[cfg(any(test, feature = "kernel-oracle"))]
            crate::geom::kernel_diff::note_split_owner_guard_hit();
            return false;
        }
        self.split_owner_stack.push((splits_owner, self.recursive_split_sets));
        let found = self.check_split_owner_scanned(outrec, splits_owner);
        self.split_owner_stack.pop();
        found
    }

    fn check_split_owner_scanned(&mut self, outrec: u32, splits_owner: u32) -> bool {
        let splits = self.outrec_list[splits_owner as usize].splits.as_ref().unwrap();
        let scan = match self.split_scans.remove(&splits_owner) {
            Some(mut scan) if scan.is_complete(splits.len()) || scan.calls < scan.rebuild_after => {
                scan.calls += 1;
                Some(scan)
            }
            Some(scan) => Some(SplitScan::build(splits, &self.outrec_list, &mut self.settled_unions, scan.rebuild_after * 2)),
            None if SplitScan::worth_building(splits.len()) => Some(SplitScan::build(splits, &self.outrec_list, &mut self.settled_unions, 1)),
            None => None,
        };
        let found = self.check_split_owner_with(outrec, splits_owner, scan.as_ref());
        if let Some(scan) = scan {
            self.split_scans.insert(splits_owner, scan);
        }
        found
    }

    fn check_split_owner_with(&mut self, outrec: u32, splits_owner: u32, scan: Option<&SplitScan>) -> bool {
        let mut idx = 0;
        while idx < self.outrec_list[splits_owner as usize].splits.as_ref().unwrap().len() {
            let splits = self.outrec_list[splits_owner as usize].splits.as_ref().unwrap();
            if let Some(scan) = scan {
                idx = scan.next_candidate(idx, &self.outrec_list[outrec as usize].bounds, splits, outrec);
                if idx >= splits.len() {
                    break;
                }
            }
            let split = splits[idx];
            idx += 1;
            if self.outrec_list[split as usize].pts.is_none()
                && self.outrec_list[split as usize].splits.is_some()
                && self.check_split_owner(outrec, split)
            {
                return true;
            }
            let Some(split) = self.get_real_outrec(Some(split)) else {
                continue;
            };
            if split == outrec || self.outrec_list[split as usize].recursive_split == Some(outrec) {
                continue;
            }
            self.outrec_list[split as usize].recursive_split = Some(outrec);
            self.recursive_split_sets += 1;

            if self.outrec_list[split as usize].splits.is_some() && self.check_split_owner(outrec, split) {
                return true;
            }

            if !self.check_bounds(split) {
                continue;
            }
            let (sb, ob) = (self.outrec_list[split as usize].bounds, self.outrec_list[outrec as usize].bounds);
            if !sb.contains(&ob) {
                continue;
            }
            let outrec_pts = self.outrec_list[outrec as usize].pts.unwrap();
            if !self.path2_contains_path1_indexed(outrec_pts, split) {
                continue;
            }

            if !self.is_valid_owner(outrec, Some(split)) {
                self.outrec_list[split as usize].owner = self.outrec_list[outrec as usize].owner;
            }

            self.outrec_list[outrec as usize].owner = Some(split);
            return true;
        }
        false
    }

    fn recursive_check_owners(&mut self, outrec: u32, polytree: &mut PolyTree64, root: usize) {
        if self.outrec_list[outrec as usize].polypath.is_some() || self.outrec_list[outrec as usize].bounds.is_empty() {
            return;
        }
        while let Some(owner) = self.outrec_list[outrec as usize].owner {
            if self.outrec_list[owner as usize].splits.is_some() && self.check_split_owner(outrec, owner) {
                break;
            }
            let owner = self.outrec_list[outrec as usize].owner.unwrap();
            if self.outrec_list[owner as usize].pts.is_some() && self.check_bounds(owner) {
                let (ob, b) = (self.outrec_list[owner as usize].bounds, self.outrec_list[outrec as usize].bounds);
                if ob.contains(&b) {
                    let pts = self.outrec_list[outrec as usize].pts.unwrap();
                    if self.path2_contains_path1_indexed(pts, owner) {
                        break;
                    }
                }
            }
            self.outrec_list[outrec as usize].owner = self.outrec_list[owner as usize].owner;
        }

        let parent = match self.outrec_list[outrec as usize].owner {
            Some(owner) => {
                if self.outrec_list[owner as usize].polypath.is_none() {
                    self.recursive_check_owners(owner, polytree, root);
                }
                self.outrec_list[owner as usize].polypath.unwrap()
            }
            None => root,
        };
        let path = self.outrec_list[outrec as usize].path.clone();
        self.outrec_list[outrec as usize].polypath = Some(polytree.add_child(parent, path));
    }

    fn build_paths64(&mut self, solution_closed: &mut Paths64, solution_open: &mut Paths64) {
        let mut i = 0;
        while i < self.outrec_list.len() {
            let outrec = i as u32;
            i += 1;
            let Some(pts) = self.outrec_list[outrec as usize].pts else {
                continue;
            };

            let mut path = Path64::new();
            if self.outrec_list[outrec as usize].is_open {
                if build_path64(&self.op, Some(pts), self.reverse_solution, true, &mut path) {
                    solution_open.push(path);
                }
            } else {
                self.clean_collinear(outrec);
                let pts = self.outrec_list[outrec as usize].pts;
                if build_path64(&self.op, pts, self.reverse_solution, false, &mut path) {
                    solution_closed.push(path);
                }
            }
        }
    }

    pub(super) fn build_tree64(&mut self, polytree: &mut PolyTree64, open_paths: &mut Paths64) {
        polytree.clear();
        open_paths.clear();

        let mut i = 0;
        while i < self.outrec_list.len() {
            let outrec = i as u32;
            i += 1;
            let Some(pts) = self.outrec_list[outrec as usize].pts else {
                continue;
            };

            if self.outrec_list[outrec as usize].is_open {
                let mut path = Path64::new();
                if build_path64(&self.op, Some(pts), self.reverse_solution, true, &mut path) {
                    open_paths.push(path);
                }
                continue;
            }

            if self.check_bounds(outrec) {
                self.recursive_check_owners(outrec, polytree, PolyTree64::ROOT);
            }
        }
    }

    fn build_paths_d(&mut self, solution_closed: &mut PathsD, solution_open: &mut PathsD, inv_scale: f64) {
        solution_closed.clear();
        solution_open.clear();
        let mut i = 0;
        while i < self.outrec_list.len() {
            let outrec = i as u32;
            i += 1;
            let Some(pts) = self.outrec_list[outrec as usize].pts else {
                continue;
            };

            let mut path = PathD::new();
            if self.outrec_list[outrec as usize].is_open {
                if build_path_d(&self.op, Some(pts), self.reverse_solution, true, &mut path, inv_scale) {
                    solution_open.push(path);
                }
            } else {
                self.clean_collinear(outrec);
                let pts = self.outrec_list[outrec as usize].pts;
                if build_path_d(&self.op, pts, self.reverse_solution, false, &mut path, inv_scale) {
                    solution_closed.push(path);
                }
            }
        }
    }

    fn build_tree_d(&mut self, polytree: &mut PolyTree64, open_paths: &mut PathsD, inv_scale: f64) {
        polytree.clear();
        open_paths.clear();

        let mut i = 0;
        while i < self.outrec_list.len() {
            let outrec = i as u32;
            i += 1;
            let Some(pts) = self.outrec_list[outrec as usize].pts else {
                continue;
            };
            if self.outrec_list[outrec as usize].is_open {
                let mut path = PathD::new();
                if build_path_d(&self.op, Some(pts), self.reverse_solution, true, &mut path, inv_scale) {
                    open_paths.push(path);
                }
                continue;
            }

            if self.check_bounds(outrec) {
                self.recursive_check_owners(outrec, polytree, PolyTree64::ROOT);
            }
        }
    }
}

pub struct ClipperD<'a> {
    clipper: Clipper64<'a>,
    scale: f64,
    inv_scale: f64,
    z_callback_d: Option<ZCallbackD<'a>>,
}

impl<'a> ClipperD<'a> {
    pub fn new(precision: i32) -> Result<ClipperD<'a>, ClipperError> {
        let precision = check_precision_range(precision)?;
        let p10 = 10f64.powf(f64::from(precision));
        let ilogb = ((p10.to_bits() >> 52) & 0x7ff) as i32 - 1023;
        let scale = 2f64.powi(ilogb + 1);
        Ok(ClipperD { clipper: Clipper64::new(), scale, inv_scale: 1.0 / scale, z_callback_d: None })
    }

    pub fn clipper(&mut self) -> &mut Clipper64<'a> {
        &mut self.clipper
    }

    pub fn set_z_callback(&mut self, cb: Option<ZCallbackD<'a>>) {
        self.z_callback_d = cb;
    }

    pub fn add_subject(&mut self, subjects: &[PathD]) -> Result<(), ClipperError> {
        let p = scale_paths_64_from_d(subjects, self.scale, self.scale)?;
        self.clipper.add_paths(&p, super::engine::PathType::Subject, false);
        Ok(())
    }

    pub fn add_open_subject(&mut self, open_subjects: &[PathD]) -> Result<(), ClipperError> {
        let p = scale_paths_64_from_d(open_subjects, self.scale, self.scale)?;
        self.clipper.add_paths(&p, super::engine::PathType::Subject, true);
        Ok(())
    }

    pub fn add_clip(&mut self, clips: &[PathD]) -> Result<(), ClipperError> {
        let p = scale_paths_64_from_d(clips, self.scale, self.scale)?;
        self.clipper.add_paths(&p, super::engine::PathType::Clip, false);
        Ok(())
    }

    fn check_callback(&mut self) {
        self.clipper.z_callback = match self.z_callback_d.take() {
            Some(cb) => ZCallback::Scaled(cb, self.inv_scale),
            None => ZCallback::None,
        };
    }

    fn restore_callback(&mut self) {
        if let ZCallback::Scaled(cb, _) = std::mem::replace(&mut self.clipper.z_callback, ZCallback::None) {
            self.z_callback_d = Some(cb);
        }
    }

    pub fn execute(&mut self, clip_type: ClipType, fill_rule: FillRule, closed_paths: &mut PathsD, open_paths: &mut PathsD) -> bool {
        self.check_callback();
        if self.clipper.execute_internal(clip_type, fill_rule, false) {
            self.clipper.build_paths_d(closed_paths, open_paths, self.inv_scale);
        }
        self.clipper.clean_up();
        self.restore_callback();
        self.clipper.succeeded
    }

    pub fn execute_tree(&mut self, clip_type: ClipType, fill_rule: FillRule, polytree: &mut PolyTreeD, open_paths: &mut PathsD) -> bool {
        self.check_callback();
        if self.clipper.execute_internal(clip_type, fill_rule, true) {
            let mut tree64 = PolyTree64::new();
            self.clipper.build_tree_d(&mut tree64, open_paths, self.inv_scale);
            let s = self.inv_scale;
            *polytree = tree64.map(|p| scale_path_d_from_64(p, s, s).expect("inv_scale is never zero"));
        }
        self.clipper.clean_up();
        self.restore_callback();
        self.clipper.succeeded
    }
}
