// Port of KiCad 10.0.8 thirdparty/clipper2/Clipper2Lib/src/clipper.engine.cpp (Clipper64::IntersectEdges).
// Clipper2 is copyright Angus Johnson 2010-2026 and is under the Boost Software License 1.0 (https://www.boost.org/LICENSE_1_0.txt).

use super::core::{FillRule, Point64};
use super::engine::*;

impl Clipper64<'_> {
    pub(super) fn intersect_edges(&mut self, e1: u32, e2: u32, pt: Point64) {
        if self.has_open_paths && (self.is_open(e1) || self.is_open(e2)) {
            if self.is_open(e1) && self.is_open(e2) {
                return;
            }
            let (edge_o, edge_c) = if self.is_open(e1) { (e1, e2) } else { (e2, e1) };
            if is_joined(&self.ae[edge_c as usize]) {
                self.split(edge_c, pt);
            }

            if self.ae[edge_c as usize].wind_cnt.abs() != 1 {
                return;
            }
            match self.cliptype {
                ClipType::Union => {
                    if !self.is_hot_edge(edge_c) {
                        return;
                    }
                }
                _ => {
                    if self.polytype(edge_c) == PathType::Subject {
                        return;
                    }
                }
            }

            let wc = self.ae[edge_c as usize].wind_cnt;
            match self.fillrule {
                FillRule::Positive => {
                    if wc != 1 {
                        return;
                    }
                }
                FillRule::Negative => {
                    if wc != -1 {
                        return;
                    }
                }
                _ => {
                    if wc.abs() != 1 {
                        return;
                    }
                }
            }

            let result_op;
            if self.is_hot_edge(edge_o) {
                result_op = self.add_out_pt(edge_o, pt);
                let orec = self.ae[edge_o as usize].outrec.unwrap();
                if self.is_front(edge_o) {
                    self.outrec_list[orec as usize].front_edge = None;
                } else {
                    self.outrec_list[orec as usize].back_edge = None;
                }
                self.ae[edge_o as usize].outrec = None;
            } else {
                let lm_vertex = self.locmins[self.ae[edge_o as usize].local_min as usize].vertex;
                if pt == self.verts[lm_vertex as usize].pt && !self.is_open_end_vertex(lm_vertex) {
                    let e3 = self.find_edge_with_matching_loc_min(edge_o);
                    if let Some(e3) = e3.filter(|&e3| self.is_hot_edge(e3)) {
                        let e3or = self.ae[e3 as usize].outrec.unwrap();
                        self.ae[edge_o as usize].outrec = Some(e3or);
                        if self.ae[edge_o as usize].wind_dx > 0 {
                            self.set_sides(e3or, edge_o, e3);
                        } else {
                            self.set_sides(e3or, e3, edge_o);
                        }
                        return;
                    } else {
                        result_op = self.start_open_path(edge_o, pt);
                    }
                } else {
                    result_op = self.start_open_path(edge_o, pt);
                }
            }

            if self.has_z_callback() {
                self.set_z(edge_o, edge_c, result_op);
            }
            return;
        }

        if is_joined(&self.ae[e1 as usize]) {
            self.split(e1, pt);
        }
        if is_joined(&self.ae[e2 as usize]) {
            self.split(e2, pt);
        }

        let mut old_e1_windcnt;
        let old_e2_windcnt;
        if self.polytype(e1) == self.polytype(e2) {
            if self.fillrule == FillRule::EvenOdd {
                old_e1_windcnt = self.ae[e1 as usize].wind_cnt;
                self.ae[e1 as usize].wind_cnt = self.ae[e2 as usize].wind_cnt;
                self.ae[e2 as usize].wind_cnt = old_e1_windcnt;
            } else {
                let e2_wdx = self.ae[e2 as usize].wind_dx;
                let e1_wdx = self.ae[e1 as usize].wind_dx;
                let a1 = &mut self.ae[e1 as usize];
                if a1.wind_cnt + e2_wdx == 0 {
                    a1.wind_cnt = -a1.wind_cnt;
                } else {
                    a1.wind_cnt += e2_wdx;
                }
                let a2 = &mut self.ae[e2 as usize];
                if a2.wind_cnt - e1_wdx == 0 {
                    a2.wind_cnt = -a2.wind_cnt;
                } else {
                    a2.wind_cnt -= e1_wdx;
                }
            }
        } else if self.fillrule != FillRule::EvenOdd {
            let e2_wdx = self.ae[e2 as usize].wind_dx;
            let e1_wdx = self.ae[e1 as usize].wind_dx;
            self.ae[e1 as usize].wind_cnt2 += e2_wdx;
            self.ae[e2 as usize].wind_cnt2 -= e1_wdx;
        } else {
            let a1 = &mut self.ae[e1 as usize];
            a1.wind_cnt2 = if a1.wind_cnt2 == 0 { 1 } else { 0 };
            let a2 = &mut self.ae[e2 as usize];
            a2.wind_cnt2 = if a2.wind_cnt2 == 0 { 1 } else { 0 };
        }

        let (wc1, wc2) = (self.ae[e1 as usize].wind_cnt, self.ae[e2 as usize].wind_cnt);
        match self.fillrule {
            FillRule::EvenOdd | FillRule::NonZero => {
                old_e1_windcnt = wc1.abs();
                old_e2_windcnt = wc2.abs();
            }
            _ => {
                if self.fillrule == self.fillpos {
                    old_e1_windcnt = wc1;
                    old_e2_windcnt = wc2;
                } else {
                    old_e1_windcnt = -wc1;
                    old_e2_windcnt = -wc2;
                }
            }
        }

        let e1_windcnt_in_01 = old_e1_windcnt == 0 || old_e1_windcnt == 1;
        let e2_windcnt_in_01 = old_e2_windcnt == 0 || old_e2_windcnt == 1;

        let (hot1, hot2) = (self.is_hot_edge(e1), self.is_hot_edge(e2));
        if (!hot1 && !e1_windcnt_in_01) || (!hot2 && !e2_windcnt_in_01) {
            return;
        }

        let has_z = self.has_z_callback();
        if hot1 && hot2 {
            if (old_e1_windcnt != 0 && old_e1_windcnt != 1)
                || (old_e2_windcnt != 0 && old_e2_windcnt != 1)
                || (self.polytype(e1) != self.polytype(e2) && self.cliptype != ClipType::Xor)
            {
                let result_op = self.add_local_max_poly(e1, e2, pt);
                if has_z {
                    if let Some(r) = result_op {
                        self.set_z(e1, e2, r);
                    }
                }
            } else if self.is_front(e1) || self.ae[e1 as usize].outrec == self.ae[e2 as usize].outrec {
                let result_op = self.add_local_max_poly(e1, e2, pt);
                let op2 = self.add_local_min_poly(e1, e2, pt, false);
                if has_z {
                    if let Some(r) = result_op {
                        self.set_z(e1, e2, r);
                    }
                    self.set_z(e1, e2, op2);
                }
            } else {
                let result_op = self.add_out_pt(e1, pt);
                let op2 = self.add_out_pt(e2, pt);
                if has_z {
                    self.set_z(e1, e2, result_op);
                    self.set_z(e1, e2, op2);
                }
                self.swap_outrecs(e1, e2);
            }
        } else if hot1 {
            let result_op = self.add_out_pt(e1, pt);
            if has_z {
                self.set_z(e1, e2, result_op);
            }
            self.swap_outrecs(e1, e2);
        } else if hot2 {
            let result_op = self.add_out_pt(e2, pt);
            if has_z {
                self.set_z(e1, e2, result_op);
            }
            self.swap_outrecs(e1, e2);
        } else {
            let (w1, w2) = (i64::from(self.ae[e1 as usize].wind_cnt2), i64::from(self.ae[e2 as usize].wind_cnt2));
            let (e1_wc2, e2_wc2) = match self.fillrule {
                FillRule::EvenOdd | FillRule::NonZero => (w1.abs(), w2.abs()),
                _ => {
                    if self.fillrule == self.fillpos {
                        (w1, w2)
                    } else {
                        (-w1, -w2)
                    }
                }
            };

            if !self.is_same_poly_type(e1, e2) {
                let result_op = self.add_local_min_poly(e1, e2, pt, false);
                if has_z {
                    self.set_z(e1, e2, result_op);
                }
            } else if old_e1_windcnt == 1 && old_e2_windcnt == 1 {
                let mut result_op = None;
                match self.cliptype {
                    ClipType::Union => {
                        if e1_wc2 <= 0 && e2_wc2 <= 0 {
                            result_op = Some(self.add_local_min_poly(e1, e2, pt, false));
                        }
                    }
                    ClipType::Difference => {
                        if (self.polytype(e1) == PathType::Clip && e1_wc2 > 0 && e2_wc2 > 0)
                            || (self.polytype(e1) == PathType::Subject && e1_wc2 <= 0 && e2_wc2 <= 0)
                        {
                            result_op = Some(self.add_local_min_poly(e1, e2, pt, false));
                        }
                    }
                    ClipType::Xor => {
                        result_op = Some(self.add_local_min_poly(e1, e2, pt, false));
                    }
                    _ => {
                        if e1_wc2 > 0 && e2_wc2 > 0 {
                            result_op = Some(self.add_local_min_poly(e1, e2, pt, false));
                        }
                    }
                }
                if let Some(r) = result_op {
                    if has_z {
                        self.set_z(e1, e2, r);
                    }
                }
            }
        }
    }
}
