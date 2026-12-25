// Port of KiCad 10.0.8 thirdparty/clipper2/Clipper2Lib/src/clipper.engine.cpp (StripeIndex, PointInOpPolygon, Path2ContainsPath1).
// Clipper2 is copyright Angus Johnson 2010-2026 and is under the Boost Software License 1.0 (https://www.boost.org/LICENSE_1_0.txt).

use super::core::{Path64, Point64, PointInPolygonResult, cross_product_sign, get_bounds, point_in_polygon};
use super::engine::OutPt;

#[derive(Clone, Copy)]
struct StripeEdge {
    a: Point64,
    b: Point64,
}

pub(super) struct StripeIndex {
    edges: Vec<StripeEdge>,
    stripes: Vec<Vec<i32>>,
    y_min: i64,
    stripe_height: i64,
    stripe_count: i32,
}

impl StripeIndex {
    fn y_to_stripe(&self, y: i64) -> i32 {
        let s = (y - self.y_min) / self.stripe_height;
        if s < 0 {
            return 0;
        }
        if s >= i64::from(self.stripe_count) {
            return self.stripe_count - 1;
        }
        s as i32
    }

    fn build(edges: Vec<StripeEdge>) -> StripeIndex {
        let mut index = StripeIndex { edges, stripes: Vec::new(), y_min: 0, stripe_height: 1, stripe_count: 1 };
        if index.edges.is_empty() {
            return index;
        }

        index.y_min = index.edges[0].a.y;
        let mut y_max = index.edges[0].a.y;
        for e in &index.edges {
            index.y_min = index.y_min.min(e.a.y.min(e.b.y));
            y_max = y_max.max(e.a.y.max(e.b.y));
        }

        index.stripe_count = (index.edges.len() as f64).sqrt() as i32;
        if index.stripe_count < 1 {
            index.stripe_count = 1;
        }
        if index.stripe_count > 65536 {
            index.stripe_count = 65536;
        }

        let y_range = y_max - index.y_min;
        index.stripe_height = if y_range <= 0 {
            1
        } else {
            (y_range + i64::from(index.stripe_count) - 1) / i64::from(index.stripe_count)
        };

        let mut total_refs: i64 = 0;
        for e in &index.edges {
            total_refs +=
                i64::from(index.y_to_stripe(e.a.y.max(e.b.y)) - index.y_to_stripe(e.a.y.min(e.b.y)) + 1);
        }

        if total_refs > index.edges.len() as i64 * 8 {
            index.edges.clear();
            return index;
        }

        index.stripes = vec![Vec::new(); index.stripe_count as usize];
        for i in 0..index.edges.len() {
            let e = index.edges[i];
            let s_min = index.y_to_stripe(e.a.y.min(e.b.y));
            let s_max = index.y_to_stripe(e.a.y.max(e.b.y));
            for s in s_min..=s_max {
                index.stripes[s as usize].push(i as i32);
            }
        }
        index
    }

    pub(super) fn build_from_ring(ops: &[OutPt], op: Option<u32>) -> StripeIndex {
        let mut edges = Vec::new();
        if let Some(op) = op {
            let o = &ops[op as usize];
            if o.next != op && o.prev != o.next {
                let mut cur = op;
                loop {
                    let nxt = ops[cur as usize].next;
                    let (cp, np) = (ops[cur as usize].pt, ops[nxt as usize].pt);
                    if cp.x != np.x || cp.y != np.y {
                        edges.push(StripeEdge { a: cp, b: np });
                    }
                    cur = nxt;
                    if cur == op {
                        break;
                    }
                }
            }
        }
        StripeIndex::build(edges)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.edges.is_empty()
    }

    pub(super) fn point_in_polygon(&self, pt: Point64) -> PointInPolygonResult {
        if self.edges.is_empty() {
            return PointInPolygonResult::IsOutside;
        }
        let stripe = &self.stripes[self.y_to_stripe(pt.y) as usize];
        let mut inside = false;
        for &idx in stripe {
            let e = self.edges[idx as usize];
            let cross = cross_product_sign(e.a, e.b, pt);
            if cross == 0
                && pt.x >= e.a.x.min(e.b.x)
                && pt.x <= e.a.x.max(e.b.x)
                && pt.y >= e.a.y.min(e.b.y)
                && pt.y <= e.a.y.max(e.b.y)
            {
                return PointInPolygonResult::IsOn;
            }
            if (e.a.y > pt.y) != (e.b.y > pt.y) && (if e.b.y > pt.y { cross > 0 } else { cross < 0 }) {
                inside = !inside;
            }
        }
        if inside { PointInPolygonResult::IsInside } else { PointInPolygonResult::IsOutside }
    }
}

pub(super) fn point_in_op_polygon(ops: &[OutPt], pt: Point64, op_in: u32) -> PointInPolygonResult {
    point_in_op_polygon_with(ops, pt, op_in, |mut op2, op, is_above| {
        if is_above {
            while op2 != op && ops[op2 as usize].pt.y < pt.y {
                op2 = ops[op2 as usize].next;
            }
        } else {
            while op2 != op && ops[op2 as usize].pt.y > pt.y {
                op2 = ops[op2 as usize].next;
            }
        }
        op2
    })
}

pub(super) fn point_in_op_polygon_with(
    ops: &[OutPt],
    pt: Point64,
    op_in: u32,
    mut skip_same_side: impl FnMut(u32, u32, bool) -> u32,
) -> PointInPolygonResult {
    let mut op = op_in;
    let o = &ops[op as usize];
    if op == o.next || o.prev == o.next {
        return PointInPolygonResult::IsOutside;
    }

    let mut op2 = op;
    loop {
        if ops[op as usize].pt.y != pt.y {
            break;
        }
        op = ops[op as usize].next;
        if op == op2 {
            break;
        }
    }
    if ops[op as usize].pt.y == pt.y {
        return PointInPolygonResult::IsOutside;
    }

    let mut is_above = ops[op as usize].pt.y < pt.y;
    let starting_above = is_above;
    let mut val = 0;
    op2 = ops[op as usize].next;
    while op2 != op {
        op2 = skip_same_side(op2, op, is_above);
        if op2 == op {
            break;
        }

        let p2 = ops[op2 as usize].pt;
        let pp = ops[ops[op2 as usize].prev as usize].pt;

        if p2.y == pt.y {
            if p2.x == pt.x || (p2.y == pp.y && (pt.x < pp.x) != (pt.x < p2.x)) {
                return PointInPolygonResult::IsOn;
            }
            op2 = ops[op2 as usize].next;
            if op2 == op {
                break;
            }
            continue;
        }

        if pt.x < p2.x && pt.x < pp.x {
        } else if pt.x > pp.x && pt.x > p2.x {
            val = 1 - val;
        } else {
            let i = cross_product_sign(pp, p2, pt);
            if i == 0 {
                return PointInPolygonResult::IsOn;
            }
            if (i < 0) == is_above {
                val = 1 - val;
            }
        }
        is_above = !is_above;
        op2 = ops[op2 as usize].next;
    }

    if is_above != starting_above {
        let p2 = ops[op2 as usize].pt;
        let pp = ops[ops[op2 as usize].prev as usize].pt;
        let i = cross_product_sign(pp, p2, pt);
        if i == 0 {
            return PointInPolygonResult::IsOn;
        }
        if (i < 0) == is_above {
            val = 1 - val;
        }
    }

    if val == 0 { PointInPolygonResult::IsOutside } else { PointInPolygonResult::IsInside }
}

pub(super) fn get_clean_path(ops: &[OutPt], op: u32) -> Path64 {
    let mut result = Path64::new();
    let mut op2 = op;
    loop {
        let o = &ops[op2 as usize];
        let (p, n, pr) = (o.pt, ops[o.next as usize].pt, ops[o.prev as usize].pt);
        if o.next != op && ((p.x == n.x && p.x == pr.x) || (p.y == n.y && p.y == pr.y)) {
            op2 = o.next;
        } else {
            break;
        }
    }
    result.push(ops[op2 as usize].pt);
    let mut prev_op = op2;
    op2 = ops[op2 as usize].next;
    while op2 != op {
        let o = &ops[op2 as usize];
        let (p, n, pr) = (o.pt, ops[o.next as usize].pt, ops[prev_op as usize].pt);
        if (p.x != n.x || p.x != pr.x) && (p.y != n.y || p.y != pr.y) {
            result.push(p);
            prev_op = op2;
        }
        op2 = ops[op2 as usize].next;
    }
    result
}

pub(super) fn path2_contains_path1_ops(ops: &[OutPt], op1: u32, op2: u32) -> bool {
    path2_contains_path1_ops_with(ops, op1, op2, |pt| point_in_op_polygon(ops, pt, op2))
}

pub(super) fn path2_contains_path1_ops_with(
    ops: &[OutPt],
    op1: u32,
    op2: u32,
    mut point_in_path2: impl FnMut(Point64) -> PointInPolygonResult,
) -> bool {
    let mut pip = PointInPolygonResult::IsOn;
    let mut op = op1;
    loop {
        match point_in_path2(ops[op as usize].pt) {
            PointInPolygonResult::IsOutside => {
                if pip == PointInPolygonResult::IsOutside {
                    return false;
                }
                pip = PointInPolygonResult::IsOutside;
            }
            PointInPolygonResult::IsInside => {
                if pip == PointInPolygonResult::IsInside {
                    return true;
                }
                pip = PointInPolygonResult::IsInside;
            }
            PointInPolygonResult::IsOn => {}
        }
        op = ops[op as usize].next;
        if op == op1 {
            break;
        }
    }
    path2_contains_path1(&get_clean_path(ops, op1), &get_clean_path(ops, op2))
}

pub fn path2_contains_path1(path1: &[Point64], path2: &[Point64]) -> bool {
    let mut pip = PointInPolygonResult::IsOn;
    for &pt in path1 {
        match point_in_polygon(pt, path2) {
            PointInPolygonResult::IsOutside => {
                if pip == PointInPolygonResult::IsOutside {
                    return false;
                }
                pip = PointInPolygonResult::IsOutside;
            }
            PointInPolygonResult::IsInside => {
                if pip == PointInPolygonResult::IsInside {
                    return true;
                }
                pip = PointInPolygonResult::IsInside;
            }
            PointInPolygonResult::IsOn => {}
        }
    }
    if pip != PointInPolygonResult::IsInside {
        return false;
    }
    let mp1 = get_bounds(path1).mid_point();
    point_in_polygon(mp1, path2) == PointInPolygonResult::IsInside
}
