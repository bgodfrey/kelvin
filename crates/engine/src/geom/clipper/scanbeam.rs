// Port of KiCad 10.0.8 thirdparty/clipper2/Clipper2Lib/src/clipper.engine.cpp (scanbeam loop, horizontals, and maxima).
// Clipper2 is copyright Angus Johnson 2010-2026 and is under the Boost Software License 1.0 (https://www.boost.org/LICENSE_1_0.txt).

use super::core::{
    FillRule, Point64, get_closest_point_on_segment, get_line_intersect_pt, is_collinear, perpendic_dist_from_line_sqrd,
};
use crate::geom::stl_sort::sort_by;
use super::engine::*;

fn sort_intersect_nodes(nodes: &mut [IntersectNode]) {
    sort_by(nodes, |a, b| if a.pt.y == b.pt.y { a.pt.x < b.pt.x } else { a.pt.y > b.pt.y });
}

impl Clipper64<'_> {
    pub(super) fn execute_internal(&mut self, ct: ClipType, fillrule: FillRule, use_polytrees: bool) -> bool {
        self.cliptype = ct;
        self.fillrule = fillrule;
        self.using_polytree = use_polytrees;
        self.reset();
        if ct == ClipType::NoClip {
            return true;
        }
        let Some(mut y) = self.pop_scanline() else {
            return true;
        };
        self.curr_y = y;

        while self.succeeded {
            self.insert_local_minima_into_ael(y);
            while let Some(e) = self.pop_horz() {
                self.do_horizontal(e);
            }
            if !self.horz_seg_list.is_empty() {
                self.convert_horz_segs_to_joins();
                self.horz_seg_list.clear();
            }
            self.bot_y = y;
            match self.pop_scanline() {
                Some(ny) => {
                    y = ny;
                    self.curr_y = y;
                }
                None => break,
            }
            self.do_intersections(y);
            self.do_top_of_scanbeam(y);
            while let Some(e) = self.pop_horz() {
                self.do_horizontal(e);
            }
        }
        if self.succeeded {
            self.process_horz_joins();
        }
        self.succeeded
    }

    pub(super) fn pop_scanline(&mut self) -> Option<i64> {
        let top_peek = self.top_heap.peek().map(|t| t.top_y);
        let y = match (self.minima_ys.last(), top_peek) {
            (Some(&a), Some(b)) => a.max(b),
            (Some(&a), None) => a,
            (None, Some(b)) => b,
            (None, None) => return None,
        };
        while self.minima_ys.last() == Some(&y) {
            self.minima_ys.pop();
        }
        Some(y)
    }

    pub(super) fn do_intersections(&mut self, top_y: i64) {
        let found = if self.wide {
            let found = self.build_intersect_list(top_y);
            sort_intersect_nodes(&mut self.intersect_nodes);
            found
        } else {
            self.build_intersect_list_kinetic(top_y)
        };
        if found {
            self.process_intersect_list_presorted();
            self.intersect_nodes.clear();
        }
    }

    pub(super) fn add_new_intersect_node(&mut self, e1: u32, e2: u32, top_y: i64) {
        let (a1, a2) = (&self.ae[e1 as usize], &self.ae[e2 as usize]);
        let mut ip = Point64::default();
        if !get_line_intersect_pt(a1.bot, a1.top, a2.bot, a2.top, &mut ip) {
            ip = Point64::new(top_x(a1, top_y), top_y);
        }

        if ip.y > self.bot_y || ip.y < top_y {
            let abs_dx1 = a1.dx.abs();
            let abs_dx2 = a2.dx.abs();
            if abs_dx1 > 100.0 && abs_dx2 > 100.0 {
                if abs_dx1 > abs_dx2 {
                    ip = get_closest_point_on_segment(ip, a1.bot, a1.top);
                } else {
                    ip = get_closest_point_on_segment(ip, a2.bot, a2.top);
                }
            } else if abs_dx1 > 100.0 {
                ip = get_closest_point_on_segment(ip, a1.bot, a1.top);
            } else if abs_dx2 > 100.0 {
                ip = get_closest_point_on_segment(ip, a2.bot, a2.top);
            } else {
                if ip.y < top_y {
                    ip.y = top_y;
                } else {
                    ip.y = self.bot_y;
                }
                if abs_dx1 < abs_dx2 {
                    ip.x = top_x(a1, ip.y);
                } else {
                    ip.x = top_x(a2, ip.y);
                }
            }
        }
        self.intersect_nodes.push(IntersectNode { pt: ip, edge1: e1, edge2: e2 });
    }

    fn build_intersect_list_kinetic(&mut self, top_y: i64) -> bool {
        self.dirty_pairs.clear();
        while let Some(&ev) = self.cross_heap.peek() {
            if ev.y_wake < top_y {
                break;
            }
            self.cross_heap.pop(|ev| ev.y_wake);
            let a1 = &self.ae[ev.e1 as usize];
            let a2 = &self.ae[ev.e2 as usize];
            if a1.epoch != ev.gen1 || a2.epoch != ev.gen2 || a1.next_in_ael != Some(ev.e2) {
                continue;
            }
            let x1 = top_x(a1, top_y);
            let x2 = top_x(a2, top_y);
            if x1 > x2 {
                self.dirty_pairs.push((ev.e1, ev.e2));
            } else {
                self.schedule_pair(ev.e1, ev.e2, top_y);
            }
        }
        if self.dirty_pairs.is_empty() {
            return false;
        }

        if self.dirty_pairs.len() == 1 {
            let (e1, e2) = self.dirty_pairs[0];
            let x1 = top_x(&self.ae[e1 as usize], top_y);
            let x2 = top_x(&self.ae[e2 as usize], top_y);
            let left_ok = match self.ae[e1 as usize].prev_in_ael {
                None => true,
                Some(p) => top_x(&self.ae[p as usize], top_y) <= x2,
            };
            let right_ok = match self.ae[e2 as usize].next_in_ael {
                None => true,
                Some(n) => top_x(&self.ae[n as usize], top_y) >= x1,
            };
            if left_ok && right_ok {
                self.add_new_intersect_node(e1, e2, top_y);
                return true;
            }
        }

        self.dirty_clusters.clear();
        let pairs = std::mem::take(&mut self.dirty_pairs);
        let mut raw_clusters = std::mem::take(&mut self.dirty_clusters);
        raw_clusters.clear();
        for &(e1, e2) in &pairs {
            let mut l = e1;
            let mut r = e2;
            let mut max_x = top_x(&self.ae[e1 as usize], top_y);
            let mut min_x = top_x(&self.ae[e2 as usize], top_y);
            loop {
                let mut grew = false;
                while let Some(pl) = self.ae[l as usize].prev_in_ael {
                    let px = top_x(&self.ae[pl as usize], top_y);
                    if px > min_x {
                        l = pl;
                        if px > max_x { max_x = px; }
                        grew = true;
                    } else {
                        break;
                    }
                }
                while let Some(nr) = self.ae[r as usize].next_in_ael {
                    let nx = top_x(&self.ae[nr as usize], top_y);
                    if nx < max_x {
                        r = nr;
                        if nx < min_x { min_x = nx; }
                        grew = true;
                    } else {
                        break;
                    }
                }
                if !grew { break; }
            }
            raw_clusters.push((self.ael_blocks.rank(l), self.ael_blocks.rank(r), l, r, min_x, max_x));
        }
        self.dirty_pairs = pairs;

        raw_clusters.sort_unstable_by_key(|c| c.0);
        let mut stack = std::mem::take(&mut self.cluster_stack);
        stack.clear();
        for i_rc in 0..raw_clusters.len() {
            let mut c = raw_clusters[i_rc];
            while let Some(&prev) = stack.last() {
                if c.0 <= prev.1 || (c.0 == prev.1 + 1 && prev.5 > c.4) {
                    stack.pop();
                    let (mut l, mut rl) = if prev.0 <= c.0 { (prev.2, prev.0) } else { (c.2, c.0) };
                    let (mut r, mut rr) = if prev.1 >= c.1 { (prev.3, prev.1) } else { (c.3, c.1) };
                    let mut min_x = prev.4.min(c.4);
                    let mut max_x = prev.5.max(c.5);
                    loop {
                        let mut grew = false;
                        while let Some(pl) = self.ae[l as usize].prev_in_ael {
                            let px = top_x(&self.ae[pl as usize], top_y);
                            if px > min_x {
                                l = pl;
                                rl -= 1;
                                if px > max_x { max_x = px; }
                                grew = true;
                            } else {
                                break;
                            }
                        }
                        while let Some(nr) = self.ae[r as usize].next_in_ael {
                            let nx = top_x(&self.ae[nr as usize], top_y);
                            if nx < max_x {
                                r = nr;
                                rr += 1;
                                if nx < min_x { min_x = nx; }
                                grew = true;
                            } else {
                                break;
                            }
                        }
                        if !grew { break; }
                    }
                    c = (rl, rr, l, r, min_x, max_x);
                } else {
                    break;
                }
            }
            stack.push(c);
        }

        self.dirty_clusters = raw_clusters;
        for &(_, _, l, r, _, _) in &stack {
            self.sel_order.clear();
            let mut cur = l;
            loop {
                let x = top_x(&self.ae[cur as usize], top_y);
                self.sel_order.push(SelEntry { x, edge: cur });
                if cur == r {
                    break;
                }
                cur = self.ae[cur as usize].next_in_ael.unwrap();
            }
            let count = self.sel_order.len();
            let mut width = 1;
            while width < count {
                let mut start = 0;
                while start + width < count {
                    let mid = start + width;
                    if self.sel_order[mid].x < self.sel_order[mid - 1].x {
                        self.merge_sel_runs(start, mid, (start + 2 * width).min(count), top_y);
                    }
                    start += 2 * width;
                }
                width *= 2;
            }
        }

        self.cluster_stack = stack;
        if self.intersect_nodes.len() > 1 {
            sort_intersect_nodes(&mut self.intersect_nodes);
            let has_dup_pt = self.intersect_nodes.windows(2).any(|w| w[0].pt == w[1].pt);
            if has_dup_pt {
                if self.cluster_stack.len() == 1 {
                    let (rl, rr, mut l, mut r, _, _) = self.cluster_stack[0];
                    let k = (usize::BITS - (rl ^ rr).leading_zeros()) as usize;
                    let span = 1usize << k;
                    let b0 = rl & !(span - 1);
                    let mut cur_r = rl;
                    while cur_r > b0 {
                        l = self.ae[l as usize].prev_in_ael.unwrap();
                        cur_r -= 1;
                    }
                    let mut end_r = rr;
                    let b_end = b0 + span - 1;
                    while end_r < b_end {
                        match self.ae[r as usize].next_in_ael {
                            Some(nx) => { r = nx; end_r += 1; }
                            None => break,
                        }
                    }
                    self.intersect_nodes.clear();
                    self.sel_order.clear();
                    let mut cur = l;
                    loop {
                        let x = top_x(&self.ae[cur as usize], top_y);
                        self.sel_order.push(SelEntry { x, edge: cur });
                        if cur == r { break; }
                        cur = self.ae[cur as usize].next_in_ael.unwrap();
                    }
                    let count = self.sel_order.len();
                    let mut width = 1;
                    while width < count {
                        let mut start = 0;
                        while start + width < count {
                            let mid = start + width;
                            if self.sel_order[mid].x < self.sel_order[mid - 1].x {
                                self.merge_sel_runs(start, mid, (start + 2 * width).min(count), top_y);
                            }
                            start += 2 * width;
                        }
                        width *= 2;
                    }
                } else {
                    self.intersect_nodes.clear();
                    self.build_intersect_list(top_y);
                }
                sort_intersect_nodes(&mut self.intersect_nodes);
            }
        }
        !self.intersect_nodes.is_empty()
    }

    pub(super) fn build_intersect_list(&mut self, top_y: i64) -> bool {
        match self.actives {
            Some(a) if self.ae[a as usize].next_in_ael.is_some() => {}
            _ => return false,
        }

        if self.adjust_curr_x_and_copy_to_sel(top_y) {
            return false;
        }

        let count = self.sel_order.len();
        let mut width = 1;
        while width < count {
            let mut start = 0;
            while start + width < count {
                let mid = start + width;
                if self.sel_order[mid].x < self.sel_order[mid - 1].x {
                    self.merge_sel_runs(start, mid, (start + 2 * width).min(count), top_y);
                }
                start += 2 * width;
            }
            width *= 2;
        }
        !self.intersect_nodes.is_empty()
    }

    fn merge_sel_runs(&mut self, start: usize, mid: usize, end: usize, top_y: i64) {
        let mut merged = std::mem::take(&mut self.sel_merged);
        merged.clear();
        let (mut left, mut right) = (start, mid);
        while left < mid && right < end {
            let r = self.sel_order[right];
            if r.x < self.sel_order[left].x {
                for k in (left..mid).rev() {
                    self.add_new_intersect_node(self.sel_order[k].edge, r.edge, top_y);
                }
                merged.push(r);
                right += 1;
            } else {
                merged.push(self.sel_order[left]);
                left += 1;
            }
        }
        merged.extend_from_slice(&self.sel_order[left..mid]);
        self.sel_order[start..start + merged.len()].copy_from_slice(&merged);
        self.sel_merged = merged;
    }

    pub(super) fn edges_adjacent_in_ael(&self, inode: &IntersectNode) -> bool {
        let a1 = &self.ae[inode.edge1 as usize];
        a1.next_in_ael == Some(inode.edge2) || a1.prev_in_ael == Some(inode.edge2)
    }

    pub(super) fn process_intersect_list_presorted(&mut self) {
        for i in 0..self.intersect_nodes.len() {
            if !self.edges_adjacent_in_ael(&self.intersect_nodes[i]) {
                let mut j = i + 1;
                while !self.edges_adjacent_in_ael(&self.intersect_nodes[j]) {
                    j += 1;
                }
                self.intersect_nodes.swap(i, j);
            }

            let node = self.intersect_nodes[i];
            self.intersect_edges(node.edge1, node.edge2, node.pt);
            self.swap_positions_in_ael(node.edge1, node.edge2);

            self.check_join_left(node.edge2, node.pt, true);
            self.check_join_right(node.edge1, node.pt, true);
        }
    }

    pub(super) fn swap_positions_in_ael(&mut self, e1: u32, e2: u32) {
        let next = self.ae[e2 as usize].next_in_ael;
        if let Some(n) = next {
            self.ae[n as usize].prev_in_ael = Some(e1);
        }
        let prev = self.ae[e1 as usize].prev_in_ael;
        if let Some(p) = prev {
            self.ae[p as usize].next_in_ael = Some(e2);
        }
        self.ae[e2 as usize].prev_in_ael = prev;
        self.ae[e2 as usize].next_in_ael = Some(e1);
        self.ae[e1 as usize].prev_in_ael = Some(e2);
        self.ae[e1 as usize].next_in_ael = next;
        if self.ae[e2 as usize].prev_in_ael.is_none() {
            self.actives = Some(e2);
        }
        self.ael_blocks.swap(e1, e2);
        let y = self.curr_y;
        if let Some(p) = prev {
            self.schedule_pair(p, e2, y);
        }
        self.schedule_pair(e2, e1, y);
        if let Some(n) = next {
            self.schedule_pair(e1, n, y);
        }
    }

    pub(super) fn get_last_op(&self, hot_edge: u32) -> u32 {
        let outrec = self.ae[hot_edge as usize].outrec.unwrap();
        let o = &self.outrec_list[outrec as usize];
        let result = o.pts.unwrap();
        if Some(hot_edge) != o.front_edge { self.op[result as usize].next } else { result }
    }

    pub(super) fn add_trial_horz_join(&mut self, op: u32) {
        if self.outrec_list[self.op[op as usize].outrec as usize].is_open {
            return;
        }
        self.horz_seg_list.push(HorzSegment { left_op: Some(op), right_op: None, left_to_right: true });
    }

    pub(super) fn reset_horz_direction(&self, horz: u32, max_vertex: Option<u32>, horz_left: &mut i64, horz_right: &mut i64) -> bool {
        let h = &self.ae[horz as usize];
        if h.bot.x == h.top.x {
            *horz_left = h.curr_x;
            *horz_right = h.curr_x;
            let mut e = h.next_in_ael;
            while let Some(x) = e {
                if Some(self.ae[x as usize].vertex_top) == max_vertex {
                    break;
                }
                e = self.ae[x as usize].next_in_ael;
            }
            e.is_some()
        } else if h.curr_x < h.top.x {
            *horz_left = h.curr_x;
            *horz_right = h.top.x;
            true
        } else {
            *horz_left = h.top.x;
            *horz_right = h.curr_x;
            false
        }
    }

    pub(super) fn do_horizontal(&mut self, horz: u32) {
        let horz_is_open = self.is_open(horz);
        let y = self.ae[horz as usize].bot.y;
        let vertex_max = if horz_is_open {
            self.get_curr_y_maxima_vertex_open(horz)
        } else {
            self.get_curr_y_maxima_vertex(horz)
        };

        let mut horz_left = 0;
        let mut horz_right = 0;
        let mut is_left_to_right = self.reset_horz_direction(horz, vertex_max, &mut horz_left, &mut horz_right);

        if self.is_hot_edge(horz) {
            let h = &self.ae[horz as usize];
            let pt = Point64::new_z(h.curr_x, y, h.bot.z);
            let op = self.add_out_pt(horz, pt);
            self.add_trial_horz_join(op);
        }

        loop {
            let mut e = if is_left_to_right {
                self.ae[horz as usize].next_in_ael
            } else {
                self.ae[horz as usize].prev_in_ael
            };

            while let Some(ex) = e {
                if Some(self.ae[ex as usize].vertex_top) == vertex_max {
                    if self.is_hot_edge(horz) && is_joined(&self.ae[ex as usize]) {
                        let top = self.ae[ex as usize].top;
                        self.split(ex, top);
                    }

                    if self.is_hot_edge(horz) {
                        while Some(self.ae[horz as usize].vertex_top) != vertex_max {
                            let top = self.ae[horz as usize].top;
                            self.add_out_pt(horz, top);
                            self.update_edge_into_ael(horz);
                        }
                        let top = self.ae[horz as usize].top;
                        if is_left_to_right {
                            self.add_local_max_poly(horz, ex, top);
                        } else {
                            self.add_local_max_poly(ex, horz, top);
                        }
                    }
                    self.delete_from_ael(ex);
                    self.delete_from_ael(horz);
                    return;
                }

                let ecx = self.edge_x(ex, y);
                if vertex_max != Some(self.ae[horz as usize].vertex_top) || self.is_open_end(horz) {
                    if (is_left_to_right && ecx > horz_right) || (!is_left_to_right && ecx < horz_left) {
                        break;
                    }

                    if ecx == self.ae[horz as usize].top.x && !is_horizontal(&self.ae[ex as usize]) {
                        let pt = self.verts[self.next_vertex(horz) as usize].pt;
                        let special =
                            self.is_open(ex) && !self.is_same_poly_type(ex, horz) && !self.is_hot_edge(ex);
                        let tx = top_x(&self.ae[ex as usize], pt.y);
                        if is_left_to_right {
                            if special {
                                if tx > pt.x {
                                    break;
                                }
                            } else if tx >= pt.x {
                                break;
                            }
                        } else if special {
                            if tx < pt.x {
                                break;
                            }
                        } else if tx <= pt.x {
                            break;
                        }
                    }
                }

                let pt = Point64::new(ecx, self.ae[horz as usize].bot.y);
                if is_left_to_right {
                    self.intersect_edges(horz, ex, pt);
                    self.swap_positions_in_ael(horz, ex);
                    self.check_join_left(ex, pt, false);
                    self.ae[horz as usize].curr_x = ecx;
                    e = self.ae[horz as usize].next_in_ael;
                } else {
                    self.intersect_edges(ex, horz, pt);
                    self.swap_positions_in_ael(ex, horz);
                    self.check_join_right(ex, pt, false);
                    self.ae[horz as usize].curr_x = ecx;
                    e = self.ae[horz as usize].prev_in_ael;
                }

                if self.ae[horz as usize].outrec.is_some() {
                    let op = self.get_last_op(horz);
                    self.add_trial_horz_join(op);
                }
            }

            if horz_is_open && self.is_open_end(horz) {
                if self.is_hot_edge(horz) {
                    let top = self.ae[horz as usize].top;
                    self.add_out_pt(horz, top);
                    let orec = self.ae[horz as usize].outrec.unwrap();
                    if self.is_front(horz) {
                        self.outrec_list[orec as usize].front_edge = None;
                    } else {
                        self.outrec_list[orec as usize].back_edge = None;
                    }
                    self.ae[horz as usize].outrec = None;
                }
                self.delete_from_ael(horz);
                return;
            } else if self.verts[self.next_vertex(horz) as usize].pt.y != self.ae[horz as usize].top.y {
                break;
            }

            if self.is_hot_edge(horz) {
                let top = self.ae[horz as usize].top;
                self.add_out_pt(horz, top);
            }
            self.update_edge_into_ael(horz);

            is_left_to_right = self.reset_horz_direction(horz, vertex_max, &mut horz_left, &mut horz_right);
        }

        if self.is_hot_edge(horz) {
            let top = self.ae[horz as usize].top;
            let op = self.add_out_pt(horz, top);
            self.add_trial_horz_join(op);
        }

        self.update_edge_into_ael(horz);
    }

    pub(super) fn do_top_of_scanbeam(&mut self, y: i64) {
        self.sel = None;
        let mut top_edges = std::mem::take(&mut self.top_edges);
        top_edges.clear();
        while let Some(&ev) = self.top_heap.peek() {
            if ev.top_y < y {
                break;
            }
            self.top_heap.pop(|t| t.top_y);
            if self.ae[ev.edge as usize].top.y == y && self.is_in_ael(ev.edge) {
                top_edges.push(ev.edge);
            }
        }
        let n = top_edges.len();
        if n == 2 {
            if self.ael_blocks.order_key(top_edges[0]) > self.ael_blocks.order_key(top_edges[1]) {
                top_edges.swap(0, 1);
            }
        } else if n > 2 {
            let blocks = &self.ael_blocks;
            top_edges.sort_unstable_by_key(|&e| blocks.order_key(e));
        }
        for &x in &top_edges {
            if self.is_in_ael(x) {
                self.do_top_edge(x);
            }
        }
        self.top_edges = top_edges;
    }

    fn is_in_ael(&self, e: u32) -> bool {
        let a = &self.ae[e as usize];
        a.prev_in_ael.is_some() || a.next_in_ael.is_some() || self.actives == Some(e)
    }

    fn do_top_edge(&mut self, x: u32) -> Option<Option<u32>> {
        self.ae[x as usize].curr_x = self.ae[x as usize].top.x;
        if self.is_maxima(x) {
            return Some(self.do_maxima(x));
        }
        if self.is_hot_edge(x) {
            let top = self.ae[x as usize].top;
            self.add_out_pt(x, top);
        }
        self.update_edge_into_ael(x);
        if is_horizontal(&self.ae[x as usize]) {
            self.push_horz(x);
        }
        None
    }

    pub(super) fn do_maxima(&mut self, e: u32) -> Option<u32> {
        let prev_e = self.ae[e as usize].prev_in_ael;
        let mut next_e = self.ae[e as usize].next_in_ael;
        if self.is_open_end(e) {
            if self.is_hot_edge(e) {
                let top = self.ae[e as usize].top;
                self.add_out_pt(e, top);
            }
            if !is_horizontal(&self.ae[e as usize]) {
                if self.is_hot_edge(e) {
                    let orec = self.ae[e as usize].outrec.unwrap();
                    if self.is_front(e) {
                        self.outrec_list[orec as usize].front_edge = None;
                    } else {
                        self.outrec_list[orec as usize].back_edge = None;
                    }
                    self.ae[e as usize].outrec = None;
                }
                self.delete_from_ael(e);
            }
            return next_e;
        }

        let Some(max_pair) = self.get_maxima_pair(e) else {
            return next_e;
        };

        if is_joined(&self.ae[e as usize]) {
            let top = self.ae[e as usize].top;
            self.split(e, top);
        }
        if is_joined(&self.ae[max_pair as usize]) {
            let top = self.ae[max_pair as usize].top;
            self.split(max_pair, top);
        }

        while next_e != Some(max_pair) {
            let n = next_e.unwrap();
            let top = self.ae[e as usize].top;
            self.intersect_edges(e, n, top);
            self.swap_positions_in_ael(e, n);
            next_e = self.ae[e as usize].next_in_ael;
        }

        if self.is_open(e) {
            if self.is_hot_edge(e) {
                let top = self.ae[e as usize].top;
                self.add_local_max_poly(e, max_pair, top);
            }
            self.delete_from_ael(max_pair);
            self.delete_from_ael(e);
            return match prev_e {
                Some(p) => self.ae[p as usize].next_in_ael,
                None => self.actives,
            };
        }

        if self.is_hot_edge(e) {
            let top = self.ae[e as usize].top;
            self.add_local_max_poly(e, max_pair, top);
        }

        self.delete_from_ael(e);
        self.delete_from_ael(max_pair);
        match prev_e {
            Some(p) => self.ae[p as usize].next_in_ael,
            None => self.actives,
        }
    }

    pub(super) fn split(&mut self, e: u32, pt: Point64) {
        if self.ae[e as usize].join_with == JoinWith::Right {
            self.ae[e as usize].join_with = JoinWith::NoJoin;
            let n = self.ae[e as usize].next_in_ael.unwrap();
            self.ae[n as usize].join_with = JoinWith::NoJoin;
            self.add_local_min_poly(e, n, pt, true);
        } else {
            self.ae[e as usize].join_with = JoinWith::NoJoin;
            let p = self.ae[e as usize].prev_in_ael.unwrap();
            self.ae[p as usize].join_with = JoinWith::NoJoin;
            self.add_local_min_poly(p, e, pt, true);
        }
    }

    pub(super) fn check_join_left(&mut self, e: u32, pt: Point64, check_curr_x: bool) {
        let Some(prev) = self.ae[e as usize].prev_in_ael else {
            return;
        };
        if !self.is_hot_edge(e)
            || !self.is_hot_edge(prev)
            || is_horizontal(&self.ae[e as usize])
            || is_horizontal(&self.ae[prev as usize])
            || self.is_open(e)
            || self.is_open(prev)
        {
            return;
        }
        let (a, p) = (&self.ae[e as usize], &self.ae[prev as usize]);
        if (pt.y < a.top.y + 2 || pt.y < p.top.y + 2) && (a.bot.y > pt.y || p.bot.y > pt.y) {
            return;
        }

        if check_curr_x {
            if perpendic_dist_from_line_sqrd(pt, p.bot, p.top) > 0.25 {
                return;
            }
        } else if self.edge_x(e, self.curr_y) != self.edge_x(prev, self.curr_y) {
            return;
        }
        if !is_collinear(a.top, pt, p.top) {
            return;
        }

        let e_idx = self.outrec_list[a.outrec.unwrap() as usize].idx;
        let p_idx = self.outrec_list[p.outrec.unwrap() as usize].idx;
        if e_idx == p_idx {
            self.add_local_max_poly(prev, e, pt);
        } else if e_idx < p_idx {
            self.join_outrec_paths(e, prev);
        } else {
            self.join_outrec_paths(prev, e);
        }
        self.ae[prev as usize].join_with = JoinWith::Right;
        self.ae[e as usize].join_with = JoinWith::Left;
    }

    pub(super) fn check_join_right(&mut self, e: u32, pt: Point64, check_curr_x: bool) {
        let Some(next) = self.ae[e as usize].next_in_ael else {
            return;
        };
        if !self.is_hot_edge(e)
            || !self.is_hot_edge(next)
            || is_horizontal(&self.ae[e as usize])
            || is_horizontal(&self.ae[next as usize])
            || self.is_open(e)
            || self.is_open(next)
        {
            return;
        }
        let (a, n) = (&self.ae[e as usize], &self.ae[next as usize]);
        if (pt.y < a.top.y + 2 || pt.y < n.top.y + 2) && (a.bot.y > pt.y || n.bot.y > pt.y) {
            return;
        }

        if check_curr_x {
            if perpendic_dist_from_line_sqrd(pt, n.bot, n.top) > 0.35 {
                return;
            }
        } else if self.edge_x(e, self.curr_y) != self.edge_x(next, self.curr_y) {
            return;
        }
        if !is_collinear(a.top, pt, n.top) {
            return;
        }

        let e_idx = self.outrec_list[a.outrec.unwrap() as usize].idx;
        let n_idx = self.outrec_list[n.outrec.unwrap() as usize].idx;
        if e_idx == n_idx {
            self.add_local_max_poly(e, next, pt);
        } else if e_idx < n_idx {
            self.join_outrec_paths(e, next);
        } else {
            self.join_outrec_paths(next, e);
        }

        self.ae[e as usize].join_with = JoinWith::Right;
        self.ae[next as usize].join_with = JoinWith::Left;
    }
}
