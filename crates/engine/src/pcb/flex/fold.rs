use std::collections::VecDeque;

use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::vector2d::V2;

use super::layout::{Band, Finding, Layout};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub at: [f64; 3],
    pub axes: [[f64; 3]; 3],
}

impl Place {
    pub fn identity() -> Place {
        Place { at: [0.0, 0.0, 0.0], axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] }
    }

    pub fn world(&self, x: f64, y: f64, z: f64) -> [f64; 3] {
        let mut out = self.at;
        for axis in 0..3 {
            let scale = [x, y, z][axis];
            for coord in 0..3 {
                out[coord] += scale * self.axes[axis][coord];
            }
        }
        out
    }

    pub fn compose(&self, inner: &Place) -> Place {
        let at = self.world(inner.at[0], inner.at[1], inner.at[2]);
        let mut axes = [[0.0; 3]; 3];
        for axis in 0..3 {
            for coord in 0..3 {
                let mut sum = 0.0;
                for k in 0..3 {
                    sum += self.axes[k][coord] * inner.axes[axis][k];
                }
                axes[axis][coord] = sum;
            }
        }
        Place { at, axes }
    }

    fn fits(&self, other: &Place, within: f64) -> bool {
        for coord in 0..3 {
            if (self.at[coord] - other.at[coord]).abs() > within {
                return false;
            }
        }
        for axis in 0..3 {
            for coord in 0..3 {
                if (self.axes[axis][coord] - other.axes[axis][coord]).abs() > within / 1000.0 {
                    return false;
                }
            }
        }
        true
    }
}

#[derive(Clone, Debug)]
pub struct Piece {
    pub polygon: ShapePolySet,
    pub place: Place,
}

#[derive(Clone, Debug)]
pub struct Curl {
    pub band: usize,
    pub polygon: ShapePolySet,
    pub sides: Vec<usize>,
    pub minus: Option<usize>,
    pub plus: Option<usize>,
    pub entry: Option<usize>,
    pub angle: f64,
    pub zn: f64,
    pub width: f64,
    pub a: V2,
    pub b: V2,
    pub entry_place: Place,
}

impl Curl {
    pub fn place_at(&self, p: V2) -> Place {
        if self.width <= 0.0 {
            return self.entry_place;
        }
        let frame = BandFrame::new(self.a, self.b, self.width, self.entry_is_minus());
        let theta = self.angle.to_radians();
        if theta.abs() < 1e-9 {
            return self.entry_place;
        }
        let (t, s) = frame.plane_coords(p);
        let sigma = if self.angle >= 0.0 { 1.0 } else { -1.0 };
        let rho = self.width / theta.abs();
        let phi = (s + self.width / 2.0) / rho;
        let zn = self.zn;
        let (along_n, height) = bend_map(self.width, self.angle, zn, s, 0.0);
        let centre = frame.line_centre;
        let folded_zero = [centre[0] + frame.n[0] * along_n + frame.u[0] * t, centre[1] + frame.n[1] * along_n + frame.u[1] * t, height];
        let cross_un = cross(frame.u, frame.n);
        let handed = if cross_un[2] >= 0.0 { 1.0 } else { -1.0 };
        let rotation = rotation_about(frame.u, handed * sigma * phi);
        let axes = [rotation([1.0, 0.0, 0.0]), rotation([0.0, 1.0, 0.0]), rotation([0.0, 0.0, 1.0])];
        let x = p.x as f64 / 1e6;
        let y = -(p.y as f64) / 1e6;
        let mut at = folded_zero;
        for coord in 0..3 {
            at[coord] -= x * axes[0][coord] + y * axes[1][coord];
        }
        self.entry_place.compose(&Place { at, axes })
    }

    fn entry_is_minus(&self) -> bool {
        self.minus == self.entry
    }

    pub fn strips(&self, most_degrees: f64) -> Vec<ShapePolySet> {
        let theta = self.angle.abs();
        if theta < 1e-9 || most_degrees <= 0.0 {
            return vec![self.polygon.clone_drop_triangulation()];
        }
        let count = (theta / most_degrees).ceil() as i32;
        let w = self.width * 1e6;
        let mut strips = Vec::new();
        let length = ((self.b.x - self.a.x) as f64).hypot((self.b.y - self.a.y) as f64);
        let (ux, uy) = ((self.b.x - self.a.x) as f64 / length, (self.b.y - self.a.y) as f64 / length);
        let (nx, ny) = (-uy, ux);
        let sign = if self.entry_is_minus() { 1.0 } else { -1.0 };
        let (nx, ny) = (nx * sign, ny * sign);
        let mx = (self.a.x as f64 + self.b.x as f64) / 2.0;
        let my = (self.a.y as f64 + self.b.y as f64) / 2.0;
        let half_along = length / 2.0 + 100_000.0;
        for index in 0..count {
            let s1 = -w / 2.0 + w * index as f64 / count as f64;
            let s2 = -w / 2.0 + w * (index + 1) as f64 / count as f64;
            let corner = |along: f64, across: f64| V2::new((mx + ux * along + nx * across).round() as i32, (my + uy * along + ny * across).round() as i32);
            let strip = super::layout::polygon_of_chain(&[corner(-half_along, s1), corner(half_along, s1), corner(half_along, s2), corner(-half_along, s2)]);
            let mut cut = self.polygon.clone_drop_triangulation();
            cut.boolean_intersection(&strip);
            if cut.area() > 0.0 {
                strips.push(cut);
            }
        }
        strips
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Piece(usize),
    Curl(usize),
}

#[derive(Clone, Debug)]
pub struct Folded {
    pub pieces: Vec<Piece>,
    pub curls: Vec<Curl>,
    pub problems: Vec<Finding>,
}

struct BandFrame {
    u: [f64; 3],
    n: [f64; 3],
    line_centre: [f64; 3],
    width: f64,
}

impl BandFrame {
    fn new(a: V2, b: V2, width: f64, entry_minus: bool) -> BandFrame {
        let length = ((b.x - a.x) as f64).hypot((b.y - a.y) as f64);
        let (ux, uy) = ((b.x - a.x) as f64 / length, (b.y - a.y) as f64 / length);
        let (nx_b, ny_b) = (-uy, ux);
        let sign = if entry_minus { 1.0 } else { -1.0 };
        let (nx_b, ny_b) = (nx_b * sign, ny_b * sign);
        let u = [ux, -uy, 0.0];
        let n = [nx_b, -ny_b, 0.0];
        let centre = [(a.x as f64 + b.x as f64) / 2.0 / 1e6, -((a.y as f64 + b.y as f64) / 2.0) / 1e6, 0.0];
        BandFrame { u, n, line_centre: centre, width }
    }

    fn plane_coords(&self, p: V2) -> (f64, f64) {
        let world = [p.x as f64 / 1e6 - self.line_centre[0], -(p.y as f64) / 1e6 - self.line_centre[1]];
        let along = world[0] * self.u[0] + world[1] * self.u[1];
        let across = world[0] * self.n[0] + world[1] * self.n[1];
        (along, across)
    }
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn rotation_about(axis: [f64; 3], angle: f64) -> impl Fn([f64; 3]) -> [f64; 3] {
    let (sin, cos) = angle.sin_cos();
    move |v| {
        let dot = axis[0] * v[0] + axis[1] * v[1] + axis[2] * v[2];
        let c = cross(axis, v);
        let mut out = [0.0; 3];
        for i in 0..3 {
            out[i] = v[i] * cos + c[i] * sin + axis[i] * dot * (1.0 - cos);
        }
        out
    }
}

pub fn bend_map(width: f64, angle_degrees: f64, zn: f64, s: f64, z: f64) -> (f64, f64) {
    let theta = angle_degrees.to_radians();
    if theta.abs() < 1e-9 {
        return (s, z);
    }
    let sigma = if angle_degrees >= 0.0 { 1.0 } else { -1.0 };
    let abs_theta = theta.abs();
    let rho = width / abs_theta;
    let (sin, cos) = (abs_theta.sin(), abs_theta.cos());
    if s <= width / 2.0 {
        let phi = (s + width / 2.0) / rho;
        let r = rho - sigma * (z - zn);
        (-width / 2.0 + r * phi.sin(), zn + sigma * (rho - r * phi.cos()))
    } else {
        (-width / 2.0 + rho * sin - sigma * (z - zn) * sin + (s - width / 2.0) * cos, zn + sigma * rho * (1.0 - cos) + (z - zn) * cos + sigma * (s - width / 2.0) * sin)
    }
}

fn exit_transform(band: &Band, entry_minus: bool, angle_degrees: f64) -> Place {
    let theta = angle_degrees.to_radians();
    if theta.abs() < 1e-9 {
        return Place::identity();
    }
    let frame = BandFrame::new(band.a, band.b, band.width / 1e6, entry_minus);
    let w = frame.width;
    let zn = band.neutral_z / 1e6;
    let sigma = if angle_degrees >= 0.0 { 1.0 } else { -1.0 };
    let abs_theta = theta.abs();
    let rho = w / abs_theta;
    let (sin, cos) = (abs_theta.sin(), abs_theta.cos());
    let cross_un = cross(frame.u, frame.n);
    let handed = if cross_un[2] >= 0.0 { 1.0 } else { -1.0 };
    let alpha = handed * sigma * abs_theta;
    let rotation = rotation_about(frame.u, alpha);
    let o_flat = [frame.line_centre[0] + frame.n[0] * (w / 2.0), frame.line_centre[1] + frame.n[1] * (w / 2.0), zn];
    let along_n = -w / 2.0 + rho * sin;
    let height = zn + sigma * rho * (1.0 - cos);
    let o_folded = [frame.line_centre[0] + frame.n[0] * along_n, frame.line_centre[1] + frame.n[1] * along_n, height];
    let axes = [rotation([1.0, 0.0, 0.0]), rotation([0.0, 1.0, 0.0]), rotation([0.0, 0.0, 1.0])];
    let rotated_o = rotation(o_flat);
    let at = [o_folded[0] - rotated_o[0], o_folded[1] - rotated_o[1], o_folded[2] - rotated_o[2]];
    Place { at, axes }
}

fn edge_midpoints(curl_polygon: &ShapePolySet, a: V2, b: V2, width: f64) -> (Vec<V2>, Vec<V2>) {
    let length = ((b.x - a.x) as f64).hypot((b.y - a.y) as f64);
    if length == 0.0 {
        return (Vec::new(), Vec::new());
    }
    let (ux, uy) = ((b.x - a.x) as f64 / length, (b.y - a.y) as f64 / length);
    let (nx, ny) = (-uy, ux);
    let middle_x = (a.x as f64 + b.x as f64) / 2.0;
    let middle_y = (a.y as f64 + b.y as f64) / 2.0;
    let s_of = |p: V2| (p.x as f64 - middle_x) * nx + (p.y as f64 - middle_y) * ny;
    let mut minus = Vec::new();
    let mut plus = Vec::new();
    for outline in 0..curl_polygon.outline_count() {
        let chain = curl_polygon.coutline(outline);
        for index in 0..chain.segment_count() {
            let seg = chain.csegment(index);
            let sa = s_of(seg.a);
            let sb = s_of(seg.b);
            let half = width / 2.0;
            if (sa + half).abs() <= 5.0 && (sb + half).abs() <= 5.0 {
                minus.push(seg.center());
            }
            if (sa - half).abs() <= 5.0 && (sb - half).abs() <= 5.0 {
                plus.push(seg.center());
            }
        }
    }
    (minus, plus)
}

impl Folded {
    pub fn new(layout: &Layout, amount: f64) -> Folded {
        let mut problems = Vec::new();
        let mut rest = layout.board.clone_drop_triangulation();
        for band in &layout.bands {
            rest.boolean_subtract(&band.polygon);
        }
        let mut pieces: Vec<Piece> = Vec::new();
        for index in 0..rest.outline_count() {
            pieces.push(Piece { polygon: rest.unit_set(index), place: Place::identity() });
        }
        let mut curls: Vec<Curl> = Vec::new();
        for (band_index, band) in layout.bands.iter().enumerate() {
            let mut inside = band.polygon.clone_drop_triangulation();
            inside.boolean_intersection(&layout.board);
            for outline in 0..inside.outline_count() {
                curls.push(Curl {
                    band: band_index,
                    polygon: inside.unit_set(outline),
                    sides: Vec::new(),
                    minus: None,
                    plus: None,
                    entry: None,
                    angle: band.angle * amount,
                    zn: band.neutral_z / 1e6,
                    width: band.width / 1e6,
                    a: band.a,
                    b: band.b,
                    entry_place: Place::identity(),
                });
            }
        }
        for curl in curls.iter_mut() {
            let band = &layout.bands[curl.band];
            let (minus_mids, plus_mids) = edge_midpoints(&curl.polygon, band.a, band.b, band.width);
            let length = ((band.b.x - band.a.x) as f64).hypot((band.b.y - band.a.y) as f64);
            let (ux, uy) = ((band.b.x - band.a.x) as f64 / length, (band.b.y - band.a.y) as f64 / length);
            let (nx, ny) = (-uy, ux);
            let mut sides = Vec::new();
            for (sign, mids) in [(-1.0, minus_mids), (1.0, plus_mids)] {
                let mut found = None;
                'outer: for mid in &mids {
                    let probe = V2::new((mid.x as f64 + nx * sign * 2_000.0).round() as i32, (mid.y as f64 + ny * sign * 2_000.0).round() as i32);
                    for (piece_index, piece) in pieces.iter().enumerate() {
                        if piece.polygon.contains(probe, -1, 0, false) {
                            found = Some(piece_index);
                            break 'outer;
                        }
                    }
                }
                if let Some(piece) = found {
                    sides.push(piece);
                }
                if sign < 0.0 {
                    curl.minus = found;
                } else {
                    curl.plus = found;
                }
            }
            curl.sides = sides;
        }
        for curl in &curls {
            let name = super::layout::bend_name(layout, curl.band);
            let bad = curl.minus.is_none() || curl.plus.is_none() || curl.minus == curl.plus;
            if bad {
                problems.push(Finding::error(format!("{name} does not cross the flex from edge to edge."), curl.a, vec![layout.bands[curl.band].line_id()], layout.bands[curl.band].layer()));
            }
        }
        let mut adjacency: Vec<Vec<usize>> = vec![Vec::new(); pieces.len()];
        for (curl_index, curl) in curls.iter().enumerate() {
            if curl.minus.is_none() || curl.plus.is_none() || curl.minus == curl.plus {
                continue;
            }
            for &piece in &curl.sides {
                adjacency[piece].push(curl_index);
            }
        }
        let mut seen = vec![false; pieces.len()];
        let mut places: Vec<Option<Place>> = vec![None; pieces.len()];
        for start in 0..pieces.len() {
            if seen[start] {
                continue;
            }
            let mut group = vec![start];
            let mut queue = VecDeque::from([start]);
            seen[start] = true;
            while let Some(piece) = queue.pop_front() {
                for &curl_index in &adjacency[piece] {
                    for other in [curls[curl_index].minus, curls[curl_index].plus].into_iter().flatten() {
                        if !seen[other] {
                            seen[other] = true;
                            group.push(other);
                            queue.push_back(other);
                        }
                    }
                }
            }
            let root = group.iter().copied().max_by(|a, b| pieces[*a].polygon.area().partial_cmp(&pieces[*b].polygon.area()).unwrap_or(std::cmp::Ordering::Equal)).unwrap_or(start);
            places[root] = Some(Place::identity());
            let mut queue = VecDeque::from([root]);
            while let Some(piece_index) = queue.pop_front() {
                let entry_place = places[piece_index].unwrap_or_else(Place::identity);
                for &curl_index in &adjacency[piece_index] {
                    let entry_minus = curls[curl_index].minus == Some(piece_index);
                    let other = if entry_minus { curls[curl_index].plus } else { curls[curl_index].minus };
                    let Some(other) = other else { continue };
                    let band = &layout.bands[curls[curl_index].band];
                    let transform = exit_transform(band, entry_minus, curls[curl_index].angle);
                    let place = entry_place.compose(&transform);
                    curls[curl_index].entry = Some(piece_index);
                    curls[curl_index].entry_place = entry_place;
                    match places[other] {
                        None => {
                            places[other] = Some(place);
                            queue.push_back(other);
                        }
                        Some(existing) => {
                            if !existing.fits(&place, 0.001) {
                                let first = super::layout::bend_name(layout, curls[curl_index].band);
                                problems.push(Finding::error(format!("{first} closes a loop that does not fit."), band.a, vec![band.line_id()], band.layer()));
                            }
                        }
                    }
                }
            }
        }
        for (index, piece) in pieces.iter_mut().enumerate() {
            if let Some(place) = places[index] {
                piece.place = place;
            }
        }
        Folded { pieces, curls, problems }
    }

    pub fn place_of(&self, p: V2) -> Option<(Spot, Place)> {
        for (index, piece) in self.pieces.iter().enumerate() {
            if piece.polygon.contains(p, -1, 0, false) {
                return Some((Spot::Piece(index), piece.place));
            }
        }
        for (index, curl) in self.curls.iter().enumerate() {
            if curl.polygon.contains(p, -1, 0, false) {
                return Some((Spot::Curl(index), curl.place_at(p)));
            }
        }
        None
    }
}
