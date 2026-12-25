use std::ops::Range;

use super::image::{Aperture, ApertureKind, DrawItem, GerberImage, HoleKind, Shape};
use super::math::{angle_of, rotate_point};
use crate::geom::V2;

type P = [f64; 2];

#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
}

impl Bounds {
    pub fn empty() -> Bounds {
        Bounds { min_x: f64::INFINITY, min_y: f64::INFINITY, max_x: f64::NEG_INFINITY, max_y: f64::NEG_INFINITY }
    }

    pub fn is_empty(&self) -> bool {
        self.min_x > self.max_x || self.min_y > self.max_y
    }

    pub fn include(&mut self, other: &Bounds) {
        self.min_x = self.min_x.min(other.min_x);
        self.min_y = self.min_y.min(other.min_y);
        self.max_x = self.max_x.max(other.max_x);
        self.max_y = self.max_y.max(other.max_y);
    }

    pub(super) fn of_points(points: &[P]) -> Bounds {
        let mut bounds = Bounds::empty();
        for point in points {
            bounds.include(&Bounds { min_x: point[0], min_y: point[1], max_x: point[0], max_y: point[1] });
        }
        bounds
    }

    pub(super) fn grown(self, by: f64) -> Bounds {
        Bounds { min_x: self.min_x - by, min_y: self.min_y - by, max_x: self.max_x + by, max_y: self.max_y + by }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Viewport {
    pub origin_x: f64,
    pub origin_y: f64,
    pub pitch: f64,
    pub width: u32,
    pub height: u32,
}

impl Viewport {
    pub fn covering(bounds: &Bounds, pitch: f64) -> Viewport {
        let (width, height) = if bounds.is_empty() { (1, 1) } else { (((bounds.max_x - bounds.min_x) / pitch).ceil() as u32 + 2, ((bounds.max_y - bounds.min_y) / pitch).ceil() as u32 + 2) };
        Viewport { origin_x: bounds.min_x - pitch, origin_y: bounds.min_y - pitch, pitch, width, height }
    }

    fn row_centre(&self, row: i64) -> f64 {
        self.origin_y + (row as f64 + 0.5) * self.pitch
    }

    fn column_start(&self, x: f64) -> i64 {
        ((x - self.origin_x) / self.pitch - 0.5).ceil() as i64
    }

    fn rows_of(&self, y_min: f64, y_max: f64) -> Range<i64> {
        let first = ((y_min - self.origin_y) / self.pitch - 0.5).floor() as i64;
        let last = ((y_max - self.origin_y) / self.pitch - 0.5).ceil() as i64 + 1;
        first.max(0)..last.min(self.height as i64).max(first.max(0))
    }
}

pub struct Bitmap {
    pub width: u32,
    pub first_row: u32,
    pub rows: u32,
    words_per_row: usize,
    data: Vec<u64>,
}

impl Bitmap {
    pub fn new(width: u32, first_row: u32, rows: u32) -> Bitmap {
        let words_per_row = (width as usize).div_ceil(64);
        Bitmap { width, first_row, rows, words_per_row, data: vec![0; words_per_row * rows as usize] }
    }

    pub fn fill(&mut self, value: bool) {
        self.data.fill(if value { u64::MAX } else { 0 });
        self.trim_row_ends();
    }

    fn trim_row_ends(&mut self) {
        let spare = self.words_per_row * 64 - self.width as usize;
        if spare > 0 && self.words_per_row > 0 {
            let mask = u64::MAX >> spare;
            for row in 0..self.rows as usize {
                let last = (row + 1) * self.words_per_row - 1;
                self.data[last] &= mask;
            }
        }
    }

    pub fn row_words(&self, row: u32) -> &[u64] {
        let start = (row - self.first_row) as usize * self.words_per_row;
        &self.data[start..start + self.words_per_row]
    }

    pub fn get(&self, x: u32, row: u32) -> bool {
        self.row_words(row)[x as usize / 64] >> (x % 64) & 1 == 1
    }

    pub fn count_ones(&self) -> u64 {
        self.data.iter().map(|word| word.count_ones() as u64).sum()
    }

    pub fn xor(&self, other: &Bitmap) -> Bitmap {
        let data = self.data.iter().zip(&other.data).map(|(a, b)| a ^ b).collect();
        Bitmap { width: self.width, first_row: self.first_row, rows: self.rows, words_per_row: self.words_per_row, data }
    }

    fn apply(&mut self, row: i64, start: i64, end: i64, value: bool) {
        let start = start.clamp(0, self.width as i64) as usize;
        let end = end.clamp(0, self.width as i64) as usize;
        if start >= end {
            return;
        }
        let base = (row - self.first_row as i64) as usize * self.words_per_row;
        let (first_word, last_word) = (start / 64, (end - 1) / 64);
        let first_mask = u64::MAX << (start % 64);
        let last_mask = u64::MAX >> (63 - (end - 1) % 64);
        for word in first_word..=last_word {
            let mut mask = u64::MAX;
            if word == first_word {
                mask &= first_mask;
            }
            if word == last_word {
                mask &= last_mask;
            }
            if value {
                self.data[base + word] |= mask;
            } else {
                self.data[base + word] &= !mask;
            }
        }
    }

    pub fn to_gray(&self, factor: u32) -> (u32, u32, Vec<u8>) {
        let (out_width, out_height) = (self.width.div_ceil(factor), self.rows.div_ceil(factor));
        let mut counts = vec![0u32; (out_width * out_height) as usize];
        for row in 0..self.rows {
            let words = self.row_words(self.first_row + row);
            let out_row = (row / factor) * out_width;
            for x in 0..self.width {
                if words[x as usize / 64] >> (x % 64) & 1 == 1 {
                    counts[(out_row + x / factor) as usize] += 1;
                }
            }
        }
        let gray = counts.iter().map(|&count| (count * 255 / (factor * factor)) as u8).collect();
        (out_width, out_height, gray)
    }
}

#[derive(Debug)]
pub enum Geo {
    Disc { c: P, r: f64 },
    Capsule { a: P, b: P, r: f64 },
    Polygon(Vec<P>),
    Arc { c: P, r: f64, half_width: f64, start: f64, sweep: f64 },
    Annulus { c: P, inner: f64, outer: f64 },
    Holed(Box<Geo>, Box<Geo>),
    Compound(Vec<(bool, Geo)>),
}

impl Geo {
    fn widened_to(mut self, least: f64) -> Geo {
        match &mut self {
            Geo::Capsule { r, .. } => *r = r.max(least),
            Geo::Arc { half_width, .. } => *half_width = half_width.max(least),
            _ => {}
        }
        self
    }

    pub fn extent(&self) -> Bounds {
        match self {
            Geo::Arc { c, r, half_width, start, sweep } => {
                let end = start + sweep;
                let quarters = (start / 90.0).ceil() as i64..=(end / 90.0).floor() as i64;
                let angles = [*start, end].into_iter().chain(quarters.map(|quarter| quarter as f64 * 90.0));
                let points: Vec<P> = angles.map(|angle| [c[0] + r * angle.to_radians().cos(), c[1] + r * angle.to_radians().sin()]).collect();
                Bounds::of_points(&points).grown(*half_width)
            }
            other => other.bounds(),
        }
    }

    pub fn bounds(&self) -> Bounds {
        match self {
            Geo::Disc { c, r } => Bounds { min_x: c[0] - r, min_y: c[1] - r, max_x: c[0] + r, max_y: c[1] + r },
            Geo::Capsule { a, b, r } => Bounds::of_points(&[*a, *b]).grown(*r),
            Geo::Polygon(points) => Bounds::of_points(points),
            Geo::Arc { c, r, half_width, .. } => Bounds { min_x: c[0] - r - half_width, min_y: c[1] - r - half_width, max_x: c[0] + r + half_width, max_y: c[1] + r + half_width },
            Geo::Annulus { c, outer, .. } => Bounds { min_x: c[0] - outer, min_y: c[1] - outer, max_x: c[0] + outer, max_y: c[1] + outer },
            Geo::Holed(outer, _) => outer.bounds(),
            Geo::Compound(parts) => {
                let mut bounds = Bounds::empty();
                for (_, part) in parts {
                    bounds.include(&part.bounds());
                }
                bounds
            }
        }
    }
}

struct Rows {
    first: i64,
    offsets: Vec<u32>,
    spans: Vec<(f64, f64)>,
}

impl Rows {
    fn new(first: i64) -> Rows {
        Rows { first, offsets: vec![0], spans: Vec::new() }
    }

    fn empty(range: &Range<i64>) -> Rows {
        Rows { first: range.start, offsets: vec![0; (range.end - range.start) as usize + 1], spans: Vec::new() }
    }

    fn push(&mut self, start: f64, end: f64) {
        if end > start {
            self.spans.push((start, end));
        }
    }

    fn end_row(&mut self) {
        self.offsets.push(self.spans.len() as u32);
    }

    fn count(&self) -> usize {
        self.offsets.len() - 1
    }

    fn row(&self, index: usize) -> &[(f64, f64)] {
        &self.spans[self.offsets[index] as usize..self.offsets[index + 1] as usize]
    }

    fn merge(&self, other: &Rows, subtract: bool) -> Rows {
        let mut out = Rows::new(self.first);
        for index in 0..self.count() {
            let (a, b) = (self.row(index), other.row(index));
            if subtract { subtract_spans(a, b, &mut out) } else { union_spans(a, b, &mut out) }
            out.end_row();
        }
        out
    }
}

fn union_spans(a: &[(f64, f64)], b: &[(f64, f64)], out: &mut Rows) {
    let (mut i, mut j) = (0, 0);
    let mut current: Option<(f64, f64)> = None;
    while i < a.len() || j < b.len() {
        let next = if j >= b.len() || (i < a.len() && a[i].0 <= b[j].0) {
            i += 1;
            a[i - 1]
        } else {
            j += 1;
            b[j - 1]
        };
        match current {
            Some((start, end)) if next.0 <= end => current = Some((start, end.max(next.1))),
            Some((start, end)) => {
                out.push(start, end);
                current = Some(next);
            }
            None => current = Some(next),
        }
    }
    if let Some((start, end)) = current {
        out.push(start, end);
    }
}

fn subtract_spans(a: &[(f64, f64)], b: &[(f64, f64)], out: &mut Rows) {
    let mut j = 0;
    for &(start, end) in a {
        let mut cursor = start;
        while j < b.len() && b[j].1 <= cursor {
            j += 1;
        }
        let mut k = j;
        while k < b.len() && b[k].0 < end {
            if b[k].0 > cursor {
                out.push(cursor, b[k].0);
            }
            cursor = cursor.max(b[k].1);
            k += 1;
        }
        if cursor < end {
            out.push(cursor, end);
        }
    }
}

fn intersect_spans(a: &[(f64, f64)], b: &[(f64, f64)], out: &mut Vec<(f64, f64)>) {
    for &(a_start, a_end) in a {
        for &(b_start, b_end) in b {
            let (start, end) = (a_start.max(b_start), a_end.min(b_end));
            if end > start {
                out.push((start, end));
            }
        }
    }
}

fn disc_rows(c: P, r: f64, view: &Viewport, range: &Range<i64>) -> Rows {
    let mut rows = Rows::new(range.start);
    for row in range.clone() {
        let dy = view.row_centre(row) - c[1];
        let squared = r * r - dy * dy;
        if squared > 0.0 {
            let half = squared.sqrt();
            rows.push(c[0] - half, c[0] + half);
        }
        rows.end_row();
    }
    rows
}

struct Edge {
    y0: f64,
    y1: f64,
    x0: f64,
    slope: f64,
    direction: i32,
}

fn polygon_rows(points: &[P], view: &Viewport, range: &Range<i64>) -> Rows {
    let mut edges: Vec<Edge> = Vec::with_capacity(points.len());
    for index in 0..points.len() {
        let (p, q) = (points[index], points[(index + 1) % points.len()]);
        if p[1] == q[1] {
            continue;
        }
        let (top, bottom, direction) = if p[1] < q[1] { (p, q, 1) } else { (q, p, -1) };
        edges.push(Edge { y0: top[1], y1: bottom[1], x0: top[0], slope: (bottom[0] - top[0]) / (bottom[1] - top[1]), direction });
    }
    edges.sort_by(|a, b| a.y0.total_cmp(&b.y0));
    let mut rows = Rows::new(range.start);
    let mut active: Vec<usize> = Vec::new();
    let mut next = 0;
    let mut crossings: Vec<(f64, i32)> = Vec::new();
    for row in range.clone() {
        let y = view.row_centre(row);
        while next < edges.len() && edges[next].y0 <= y {
            if edges[next].y1 > y {
                active.push(next);
            }
            next += 1;
        }
        active.retain(|&index| edges[index].y1 > y);
        crossings.clear();
        crossings.extend(active.iter().map(|&index| {
            let edge = &edges[index];
            (edge.x0 + (y - edge.y0) * edge.slope, edge.direction)
        }));
        crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut winding, mut start) = (0, 0.0);
        for &(x, direction) in &crossings {
            let before = winding;
            winding += direction;
            if before == 0 && winding != 0 {
                start = x;
            } else if before != 0 && winding == 0 {
                rows.push(start, x);
            }
        }
        rows.end_row();
    }
    rows
}

fn half_line(coefficient: f64, constant: f64) -> (f64, f64) {
    if coefficient > 0.0 {
        (-constant / coefficient, f64::INFINITY)
    } else if coefficient < 0.0 {
        (f64::NEG_INFINITY, -constant / coefficient)
    } else if constant >= 0.0 {
        (f64::NEG_INFINITY, f64::INFINITY)
    } else {
        (f64::INFINITY, f64::NEG_INFINITY)
    }
}

fn arc_body_rows(c: P, r: f64, half_width: f64, start: f64, sweep: f64, view: &Viewport, range: &Range<i64>) -> Rows {
    let outer = r + half_width;
    let inner = r - half_width;
    let (start_radians, end_radians) = (start.to_radians(), (start + sweep).to_radians());
    let (u, v) = ([start_radians.cos(), start_radians.sin()], [end_radians.cos(), end_radians.sin()]);
    let mut rows = Rows::new(range.start);
    let mut annulus: Vec<(f64, f64)> = Vec::new();
    let mut wedge: Vec<(f64, f64)> = Vec::new();
    let mut result: Vec<(f64, f64)> = Vec::new();
    for row in range.clone() {
        let py = view.row_centre(row) - c[1];
        annulus.clear();
        let outer_squared = outer * outer - py * py;
        if outer_squared > 0.0 {
            let outer_half = outer_squared.sqrt();
            let inner_squared = inner * inner - py * py;
            if inner > 0.0 && inner_squared > 0.0 {
                let inner_half = inner_squared.sqrt();
                annulus.push((c[0] - outer_half, c[0] - inner_half));
                annulus.push((c[0] + inner_half, c[0] + outer_half));
            } else {
                annulus.push((c[0] - outer_half, c[0] + outer_half));
            }
        }
        wedge.clear();
        if sweep >= 360.0 {
            wedge.push((f64::NEG_INFINITY, f64::INFINITY));
        } else if sweep <= 180.0 {
            let first = half_line(-u[1], u[0] * py + u[1] * c[0]);
            let second = half_line(v[1], -c[0] * v[1] - py * v[0]);
            let (lo, hi) = (first.0.max(second.0), first.1.min(second.1));
            if hi > lo {
                wedge.push((lo, hi));
            }
        } else {
            let first = half_line(v[1], -(v[0] * py + v[1] * c[0]));
            let second = half_line(-u[1], c[0] * u[1] + py * u[0]);
            for (lo, hi) in [first, second] {
                if hi > lo {
                    wedge.push((lo, hi));
                }
            }
            wedge.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        result.clear();
        intersect_spans(&annulus, &wedge, &mut result);
        result.sort_by(|a, b| a.0.total_cmp(&b.0));
        for &(lo, hi) in &result {
            rows.push(lo, hi);
        }
        rows.end_row();
    }
    rows
}

impl Geo {
    fn rows(&self, view: &Viewport, range: &Range<i64>) -> Rows {
        match self {
            Geo::Disc { c, r } => disc_rows(*c, *r, view, range),
            Geo::Capsule { a, b, r } => {
                let disc_a = disc_rows(*a, *r, view, range);
                if a == b {
                    return disc_a;
                }
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                let length = dx.hypot(dy);
                let normal = [-dy / length * r, dx / length * r];
                let body = polygon_rows(&[[a[0] + normal[0], a[1] + normal[1]], [b[0] + normal[0], b[1] + normal[1]], [b[0] - normal[0], b[1] - normal[1]], [a[0] - normal[0], a[1] - normal[1]]], view, range);
                disc_a.merge(&disc_rows(*b, *r, view, range), false).merge(&body, false)
            }
            Geo::Polygon(points) => polygon_rows(points, view, range),
            Geo::Arc { c, r, half_width, start, sweep } => {
                let body = arc_body_rows(*c, *r, *half_width, *start, *sweep, view, range);
                if *sweep >= 360.0 {
                    return body;
                }
                let cap = |angle: f64| [c[0] + r * angle.to_radians().cos(), c[1] + r * angle.to_radians().sin()];
                body.merge(&disc_rows(cap(*start), *half_width, view, range), false).merge(&disc_rows(cap(*start + *sweep), *half_width, view, range), false)
            }
            Geo::Annulus { c, inner, outer } => disc_rows(*c, *outer, view, range).merge(&disc_rows(*c, *inner, view, range), true),
            Geo::Holed(shape, hole) => shape.rows(view, range).merge(&hole.rows(view, range), true),
            Geo::Compound(parts) => {
                let mut accumulated = Rows::empty(range);
                for (exposure, part) in parts {
                    accumulated = accumulated.merge(&part.rows(view, range), !exposure);
                }
                accumulated
            }
        }
    }
}

struct Prepared {
    clear: bool,
    geo: Geo,
    bounds: Bounds,
}

pub struct Scene {
    items: Vec<Prepared>,
    negative: bool,
    bounds: Bounds,
}

pub struct BandIndex {
    pub band_height: u32,
    bands: Vec<Vec<u32>>,
}

impl BandIndex {
    pub fn band_count(&self) -> usize {
        self.bands.len()
    }
}

fn corners(position: V2, half: V2, rotation: f64) -> [V2; 4] {
    [V2::new(half.x, half.y), V2::new(-half.x, half.y), V2::new(-half.x, -half.y), V2::new(half.x, -half.y)].map(|corner| {
        let rotated = if rotation != 0.0 { rotate_point(corner, -rotation) } else { corner };
        V2::new(rotated.x.wrapping_add(position.x), rotated.y.wrapping_add(position.y))
    })
}

impl GerberImage {
    pub fn scene(&self) -> Scene {
        self.scene_no_thinner_than(0.0)
    }

    pub fn scene_no_thinner_than(&self, width: f64) -> Scene {
        let mut items = Vec::with_capacity(self.items.len());
        let mut bounds = Bounds::empty();
        for item in &self.items {
            let Some(geo) = self.prepare(item) else { continue };
            let geo = geo.widened_to(width / 2.0);
            let item_bounds = geo.bounds();
            if item_bounds.is_empty() {
                continue;
            }
            bounds.include(&item_bounds);
            items.push(Prepared { clear: self.is_clear(item), geo, bounds: item_bounds });
        }
        Scene { items, negative: self.image_negative, bounds }
    }

    pub fn prepare(&self, item: &DrawItem) -> Option<Geo> {
        let params = self.params_of(item);
        let map = |point: V2| -> P {
            let mapped = self.ab_position(&params, point);
            [mapped.x as f64, mapped.y as f64]
        };
        let aperture = self.apertures.get(&item.dcode);
        match &item.shape {
            Shape::Region { outline } => (outline.len() >= 3).then(|| Geo::Polygon(outline.iter().map(|point| map(*point)).collect())),
            Shape::Line { start, end } => {
                if aperture.is_some_and(|aperture| aperture.kind == ApertureKind::Rect) {
                    return Some(Geo::Polygon(rectangle_stroke(*start, *end, item.size).iter().map(|point| map(*point)).collect()));
                }
                (item.size.x > 0).then(|| Geo::Capsule { a: map(*start), b: map(*end), r: item.size.x as f64 / 2.0 })
            }
            Shape::Arc { start, end, center } => {
                let (arc_start, arc_end) = (*end, *start);
                let radius = super::math::distance(arc_start, *center);
                let ab_center = map(*center);
                let start_vector = [map(arc_start)[0] - ab_center[0], map(arc_start)[1] - ab_center[1]];
                let end_vector = [map(arc_end)[0] - ab_center[0], map(arc_end)[1] - ab_center[1]];
                let start_angle = angle_of(start_vector[0], start_vector[1]);
                let mut end_angle = angle_of(end_vector[0], end_vector[1]);
                if start_angle > end_angle {
                    end_angle += 360.0;
                }
                if arc_start == arc_end {
                    end_angle = start_angle + 360.0;
                }
                let half_width = item.size.x as f64 / 2.0;
                if half_width <= 0.0 {
                    return None;
                }
                Some(Geo::Arc { c: ab_center, r: radius, half_width, start: start_angle, sweep: end_angle - start_angle })
            }
            Shape::Flash { position } => self.prepare_flash(aperture?, *position, &map),
        }
    }

    pub fn prepare_flash(&self, aperture: &Aperture, position: V2, map: &dyn Fn(V2) -> P) -> Option<Geo> {
        let half = V2::new(aperture.size.x / 2, aperture.size.y / 2);
        let hole = |rotation: f64| -> Option<Geo> {
            match aperture.hole {
                HoleKind::None => None,
                HoleKind::Round => Some(Geo::Disc { c: map(position), r: (aperture.drill.x / 2) as f64 }),
                HoleKind::Rect => Some(Geo::Polygon(corners(position, V2::new(aperture.drill.x / 2, aperture.drill.y / 2), rotation).iter().map(|point| map(*point)).collect())),
            }
        };
        let with_hole = |shape: Geo, rotation: f64| match hole(rotation) {
            Some(hole) => Geo::Holed(Box::new(shape), Box::new(hole)),
            None => shape,
        };
        Some(match aperture.kind {
            ApertureKind::Circle => with_hole(Geo::Disc { c: map(position), r: (aperture.size.x >> 1) as f64 }, 0.0),
            ApertureKind::Rect => {
                let start = V2::new(position.x - half.x, position.y - half.y);
                let end = V2::new(start.x + aperture.size.x, start.y + aperture.size.y);
                let (a, b) = (map(start), map(end));
                let (low, high) = ([a[0].min(b[0]), a[1].min(b[1])], [a[0].max(b[0]), a[1].max(b[1])]);
                with_hole(Geo::Polygon(vec![low, [high[0], low[1]], high, [low[0], high[1]]]), 0.0)
            }
            ApertureKind::Oval => {
                let (mut start, mut end) = (position, position);
                let width = if aperture.size.x > aperture.size.y {
                    let delta = (aperture.size.x - aperture.size.y) / 2;
                    start.x -= delta;
                    end.x += delta;
                    aperture.size.y
                } else {
                    let delta = (aperture.size.y - aperture.size.x) / 2;
                    start.y -= delta;
                    end.y += delta;
                    aperture.size.x
                };
                with_hole(Geo::Capsule { a: map(start), b: map(end), r: width as f64 / 2.0 }, 0.0)
            }
            ApertureKind::Polygon => {
                let edges = aperture.edge_count.clamp(3, 12);
                let initial = V2::new(aperture.size.x >> 1, 0);
                let points: Vec<P> = (0..edges)
                    .map(|index| {
                        let mut point = rotate_point(initial, 360.0 * index as f64 / edges as f64);
                        if aperture.rotation != 0.0 {
                            point = rotate_point(point, -aperture.rotation);
                        }
                        map(V2::new(point.x.wrapping_add(position.x), point.y.wrapping_add(position.y)))
                    })
                    .collect();
                with_hole(Geo::Polygon(points), aperture.rotation)
            }
            ApertureKind::Macro => {
                let owner = self.macros.get(aperture.macro_index?)?;
                let parts = owner
                    .shape(&aperture.macro_params)
                    .into_iter()
                    .map(|part| {
                        let moved = |point: V2| V2::new(point.x.wrapping_add(position.x), point.y.wrapping_add(position.y));
                        let geo = match part.shape {
                            super::macros::Part::Polygon(points) => Geo::Polygon(points.iter().map(|point| map(moved(*point))).collect()),
                            super::macros::Part::Disc { center, radius } => Geo::Disc { c: map(moved(center)), r: radius as f64 },
                            super::macros::Part::Annulus { center, inner, outer } => Geo::Annulus { c: map(moved(center)), inner: inner as f64, outer: outer as f64 },
                        };
                        (part.exposure, geo)
                    })
                    .collect();
                Geo::Compound(parts)
            }
        })
    }
}

pub(super) fn rectangle_stroke(start: V2, end: V2, size: V2) -> Vec<V2> {
    let (mut start, mut end) = (start, end);
    if start.x > end.x {
        std::mem::swap(&mut start, &mut end);
    }
    let mut delta = V2::new(end.x - start.x, end.y - start.y);
    let change = delta.y < 0;
    if change {
        delta.y = -delta.y;
    }
    let mut corner = V2::new(-(size.x / 2), -(size.y / 2));
    let mut points = vec![corner];
    corner.y += size.y;
    points.push(corner);
    if delta.x != 0 || delta.y != 0 {
        corner = V2::new(corner.x + delta.x, corner.y + delta.y);
        points.push(corner);
    }
    corner.x += size.x;
    points.push(corner);
    corner.y -= size.y;
    points.push(corner);
    if delta.x != 0 || delta.y != 0 {
        corner = V2::new(corner.x - delta.x, corner.y - delta.y);
        points.push(corner);
    }
    points
        .into_iter()
        .map(|point| {
            let y = if change { -point.y } else { point.y };
            V2::new(point.x + start.x, y + start.y)
        })
        .collect()
}

impl Scene {
    pub fn bounds(&self) -> Bounds {
        self.bounds
    }

    pub fn index(&self, view: &Viewport, band_height: u32) -> BandIndex {
        let band_count = view.height.div_ceil(band_height) as usize;
        let mut bands: Vec<Vec<u32>> = vec![Vec::new(); band_count];
        for (number, item) in self.items.iter().enumerate() {
            let rows = view.rows_of(item.bounds.min_y, item.bounds.max_y);
            if rows.start >= rows.end {
                continue;
            }
            for band in (rows.start / band_height as i64)..=((rows.end - 1) / band_height as i64) {
                bands[band as usize].push(number as u32);
            }
        }
        BandIndex { band_height, bands }
    }

    pub fn render_band(&self, view: &Viewport, index: &BandIndex, band: usize) -> Bitmap {
        let first_row = band as u32 * index.band_height;
        let rows = index.band_height.min(view.height - first_row);
        let mut bitmap = Bitmap::new(view.width, first_row, rows);
        if self.negative {
            bitmap.fill(true);
        }
        let band_range = first_row as i64..(first_row + rows) as i64;
        for &number in &index.bands[band] {
            let item = &self.items[number as usize];
            let item_rows = view.rows_of(item.bounds.min_y, item.bounds.max_y);
            let range = item_rows.start.max(band_range.start)..item_rows.end.min(band_range.end);
            if range.start >= range.end {
                continue;
            }
            let spans = item.geo.rows(view, &range);
            for offset in 0..spans.count() {
                let row = range.start + offset as i64;
                for &(start, end) in spans.row(offset) {
                    bitmap.apply(row, view.column_start(start), view.column_start(end), !item.clear);
                }
            }
        }
        bitmap
    }

    pub fn render(&self, view: &Viewport) -> Bitmap {
        let index = self.index(view, view.height.max(1));
        self.render_band(view, &index, 0)
    }
}
