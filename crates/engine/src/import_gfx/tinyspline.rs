// Port of KiCad 10.0.8 thirdparty/tinyspline_lib/tinyspline.c (ts_bspline_new, ts_bspline_set_knots, the de Boor evaluation,
// ts_int_bspline_insert_knot, ts_bspline_split, ts_int_bspline_resize, ts_bspline_to_beziers, ts_bspline_elevate_degree) and
// tinysplinecxx.cxx (the BSpline wrapper that the DXF plugin uses).

use crate::geom::vector2d::V2D;

const TS_MAX_NUM_KNOTS: usize = 10000;
const TS_KNOT_EPSILON: f64 = 1e-4_f32 as f64;
pub const TS_POINT_EPSILON: f64 = 1e-5_f32 as f64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SplineError;

type Res<T> = Result<T, SplineError>;

#[derive(Clone, Debug, PartialEq)]
pub struct BSpline {
    deg: usize,
    ctrlp: Vec<V2D>,
    knots: Vec<f64>,
}

struct KnotSpan {
    u: f64,
    index: usize,
    multiplicity: usize,
}

fn knots_equal(x: f64, y: f64) -> bool {
    (x - y).abs() < TS_KNOT_EPSILON
}

fn distance(a: V2D, b: V2D) -> f64 {
    ((a.x - b.x) * (a.x - b.x) + (a.y - b.y) * (a.y - b.y)).sqrt()
}

fn check_knots(knots: &[f64], order: usize) -> Res<()> {
    let mut mult = 1;
    for &[last, knot] in knots.array_windows() {
        if knots_equal(last, knot) {
            mult += 1;
        } else if last > knot {
            return Err(SplineError);
        } else {
            mult = 0;
        }
        if mult > order {
            return Err(SplineError);
        }
    }
    Ok(())
}

impl BSpline {
    pub fn new(ctrlp: Vec<V2D>, deg: usize, knots: Vec<f64>) -> Res<BSpline> {
        if deg >= ctrlp.len() || knots.len() != ctrlp.len() + deg + 1 || knots.len() > TS_MAX_NUM_KNOTS {
            return Err(SplineError);
        }
        check_knots(&knots, deg + 1)?;
        Ok(BSpline { deg, ctrlp, knots })
    }

    pub fn degree(&self) -> usize {
        self.deg
    }

    pub fn control_points(&self) -> &[V2D] {
        &self.ctrlp
    }

    pub fn order(&self) -> usize {
        self.deg + 1
    }

    fn domain(&self) -> (f64, f64) {
        (self.knots[self.deg], self.knots[self.knots.len() - self.order()])
    }

    fn find_knot(&self, mut knot: f64) -> Res<KnotSpan> {
        let knots = &self.knots;
        let last = knots.len() - 1;
        let (min, max) = self.domain();
        if knot < min {
            if !knots_equal(knot, min) {
                return Err(SplineError);
            }
            knot = min;
        } else if knot > max && !knots_equal(knot, max) {
            return Err(SplineError);
        }
        let mut index = last;
        if !knots_equal(knot, knots[last]) {
            let (mut low, mut high) = (0, last);
            index = last / 2;
            let mut bounds = (low, high);
            while knot < knots[index] || knot >= knots[index + 1] {
                if knot < knots[index] {
                    high = index;
                } else {
                    low = index;
                }
                let next = (low + high) / 2;
                if next == index && (low, high) == bounds {
                    return Err(SplineError);
                }
                bounds = (low, high);
                index = next;
            }
        }
        index += knots[index + 1..].iter().take_while(|&&next| knots_equal(knot, next)).count();
        if knots_equal(knot, knots[index]) {
            knot = knots[index];
        }
        let first = index.checked_sub(self.deg).ok_or(SplineError)?;
        let span = knots.get(first..=index).ok_or(SplineError)?;
        let multiplicity = span.iter().position(|&other| knots_equal(knot, other)).map_or(0, |first| span.len() - first);
        Ok(KnotSpan { u: knot, index, multiplicity })
    }

    fn split(&mut self, knot: f64) -> Res<usize> {
        let KnotSpan { u, index, multiplicity } = self.find_knot(knot)?;
        if multiplicity == self.order() {
            return Ok(index);
        }
        let added = self.order() - multiplicity;
        if self.knots.len() + added > TS_MAX_NUM_KNOTS {
            return Err(SplineError);
        }
        let first = index - self.deg;
        let mut row = self.ctrlp.get(first..first + added).ok_or(SplineError)?.to_vec();
        let mut left = Vec::with_capacity(2 * added);
        let mut right = Vec::with_capacity(added);
        for r in 1..=added {
            left.push(row[0]);
            right.push(row[added - r]);
            let (low, high) = (&self.knots[first + r..], &self.knots[index + 1..]);
            for (j, (&from, &to)) in low.iter().zip(high).take(added - r).enumerate() {
                let a = (u - from) / (to - from);
                row[j] = row[j] * (1.0 - a) + row[j + 1] * a;
            }
            row.pop();
        }
        left.extend(right.into_iter().rev());
        self.ctrlp.splice(first..first + added, left);
        self.knots.splice(index + 1..index + 1, std::iter::repeat_n(u, added));
        Ok(index + added)
    }

    pub fn to_beziers(mut self) -> Res<BSpline> {
        let (u_min, _) = self.domain();
        if !knots_equal(self.knots[0], u_min) {
            let outside = self.split(u_min)? - self.deg;
            self.ctrlp.drain(..outside);
            self.knots.drain(..outside);
            self.check_order()?;
        }
        let (_, u_max) = self.domain();
        if !knots_equal(self.knots[self.knots.len() - 1], u_max) {
            let end = self.split(u_max)? + 1;
            self.knots.truncate(end);
            self.ctrlp.truncate(end.saturating_sub(self.order()));
            self.check_order()?;
        }
        let mut k = self.order();
        let mut unchanged = 0;
        while k < self.ctrlp.len() {
            let points = self.ctrlp.len();
            k = self.split(self.knots[k])? + 1;
            unchanged = if self.ctrlp.len() == points { unchanged + 1 } else { 0 };
            if unchanged > points {
                return Err(SplineError);
            }
        }
        Ok(self)
    }

    fn check_order(&self) -> Res<()> {
        if self.deg < self.ctrlp.len() { Ok(()) } else { Err(SplineError) }
    }

    pub fn elevate_degree(self, amount: usize, epsilon: f64) -> Res<BSpline> {
        if amount == 0 {
            return Ok(self);
        }
        let BSpline { deg, ctrlp, knots } = self.to_beziers()?;
        if knots.len() + (ctrlp.len() / (deg + 1) + 1) * amount > TS_MAX_NUM_KNOTS {
            return Err(SplineError);
        }
        let mut elevated = BSpline { deg: deg + amount, ctrlp: Vec::new(), knots: Vec::new() };
        let mut spans = knots.chunks_exact(deg + 1).map(|span| span.iter().copied().chain(std::iter::repeat_n(span[0], amount)));
        elevated.knots.extend(spans.next().into_iter().flatten());
        for (bezier, span) in ctrlp.chunks_exact(deg + 1).zip(spans) {
            let mut bezier = bezier.to_vec();
            for order in deg + 1..=deg + amount {
                let mut previous = bezier[0];
                for (c, point) in bezier.iter_mut().enumerate().skip(1) {
                    let f = c as f64 / order as f64;
                    let raised = previous * f + *point * (1.0 - f);
                    previous = std::mem::replace(point, raised);
                }
                bezier.push(previous);
            }
            if elevated.ctrlp.last().is_some_and(|&end| distance(end, bezier[0]) <= epsilon) {
                elevated.ctrlp.pop();
                elevated.knots.pop();
            }
            elevated.ctrlp.extend(bezier);
            elevated.knots.extend(span);
        }
        Ok(elevated)
    }
}
