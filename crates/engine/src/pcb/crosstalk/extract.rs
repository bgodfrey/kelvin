use std::collections::{BTreeMap, BTreeSet};

use super::super::board::Board;
use super::super::board_stackup::board_stackup;
use super::super::impedance::{Neighbour, covers, pours, section, typed_power_layers};
use super::super::layer::{B_CU, F_CU, PcbLayerId};
use super::super::setup::StackupItemType;
use super::super::track::{BoardTrack, Track};
use super::super::zone::Zone;
use super::{Crosstalk, Section, Shape, Skipped, field};
use crate::geom::V2;

const STEP_NM: f64 = 250_000.0;
const SHORTEST_NM: f64 = 50_000.0;
const GAP_STEP_NM: f64 = 1_000.0;
const PARALLEL_SINE: f64 = 0.01;
const REACH_HEIGHTS: f64 = 10.0;

type Point = [f64; 2];

fn point(at: V2) -> Point {
    [f64::from(at.x), f64::from(at.y)]
}

fn rounded([x, y]: Point) -> V2 {
    V2::new(x.round() as i32, y.round() as i32)
}

fn moved(at: Point, along: Point, by: f64) -> Point {
    [at[0] + along[0] * by, at[1] + along[1] * by]
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn less(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn apart(a: Point, b: Point) -> f64 {
    let [x, y] = less(a, b);
    x.hypot(y)
}

struct Straight<'a> {
    track: &'a Track,
    from: Point,
    along: Point,
    length: f64,
}

impl<'a> Straight<'a> {
    fn of(track: &'a Track) -> Option<Straight<'a>> {
        let (from, to) = (point(track.start), point(track.end));
        let length = apart(from, to);
        (track.mid.is_none() && length > 0.0).then(|| Straight { track, from, along: [(to[0] - from[0]) / length, (to[1] - from[1]) / length], length })
    }

    fn distance_to(&self, at: Point) -> f64 {
        let along = dot(less(at, self.from), self.along).clamp(0.0, self.length);
        apart(at, moved(self.from, self.along, along))
    }
}

struct Beside<'a> {
    track: &'a Track,
    span: [f64; 2],
    offset: f64,
    tilt: f64,
    across: Point,
}

impl Beside<'_> {
    fn distance(&self, along: f64) -> f64 {
        self.offset + self.tilt * along
    }

    fn gap(&self, own: &Track, along: f64) -> f64 {
        self.distance(along).abs() - (f64::from(own.width) + f64::from(self.track.width)) / 2.0
    }
}

fn beside<'a>(own: &Straight, other: &Straight<'a>) -> Option<Beside<'a>> {
    let across = [-own.along[1], own.along[0]];
    let sine = dot(other.along, across);
    if own.track.layer != other.track.layer || sine.abs() > PARALLEL_SINE {
        return None;
    }
    let cosine = dot(other.along, own.along);
    let start = less(other.from, own.from);
    let (first, tilt) = (dot(start, own.along), sine / cosine);
    let ends = [first, first + cosine * other.length];
    let span = [ends[0].min(ends[1]).max(0.0), ends[0].max(ends[1]).min(own.length)];
    (span[1] - span[0] > 0.0).then(|| Beside { track: other.track, span, offset: dot(start, across) - first * tilt, tilt, across })
}

struct Under {
    copper_nm: f64,
    planes: Vec<Neighbour>,
}

fn under(board: &Board, layer: PcbLayerId) -> Option<Under> {
    let stackup = board_stackup(board);
    let copper: Vec<PcbLayerId> = stackup.items.iter().filter(|item| item.item_type == StackupItemType::Copper).map(|item| item.layer).collect();
    let mut planes: Vec<Neighbour> = copper.iter().filter(|other| **other != layer).filter_map(|other| {
        let found = section(&stackup, layer, |candidate, _| candidate == *other)?;
        found.above.or(found.below)
    }).collect();
    planes.sort_by(|a, b| a.slab.height_nm.total_cmp(&b.slab.height_nm));
    Some(Under { copper_nm: section(&stackup, layer, |_, _| false)?.copper_nm, planes })
}

#[derive(Clone, Copy, PartialEq)]
struct Found {
    beside: usize,
    plane: (usize, i32),
}

struct Scene<'a> {
    pours: Vec<&'a Zone>,
    power: Vec<PcbLayerId>,
    others: Vec<Straight<'a>>,
}

impl Scene<'_> {
    fn plane(&self, under: &Under, points: [Point; 2]) -> Option<(usize, i32)> {
        let [a, b] = points.map(rounded);
        under.planes.iter().enumerate().filter(|(_, plane)| self.power.is_empty() || self.power.contains(&plane.layer)).find_map(|(index, plane)| {
            let zone = self.pours.iter().find(|zone| covers(zone, plane.layer, a))?;
            let same = self.pours.iter().any(|other| other.net == zone.net && covers(other, plane.layer, b));
            same.then_some((index, zone.net))
        })
    }

    fn blocked(&self, layer: PcbLayerId, [a, b]: [Point; 2]) -> bool {
        let middle = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        let half = apart(a, b) / 2.0;
        self.others.iter().filter(|other| other.track.layer == layer).any(|other| {
            other.distance_to(middle) < half && {
                let along = dot(less(middle, other.from), other.along).clamp(0.0, other.length);
                let nearest = moved(other.from, other.along, along);
                let axis = [(b[0] - a[0]) / (2.0 * half), (b[1] - a[1]) / (2.0 * half)];
                let offset = less(nearest, middle);
                dot(offset, [-axis[1], axis[0]]).abs() <= STEP_NM / 2.0 + f64::from(other.track.width) / 2.0
            }
        }) || self.poured(layer, middle)
    }

    fn poured(&self, layer: PcbLayerId, at: Point) -> bool {
        self.pours.iter().any(|zone| covers(zone, layer, rounded(at)))
    }
}

pub(super) fn between(board: &Board, aggressor: i32, victim: i32) -> Result<Crosstalk, String> {
    if aggressor == victim {
        return Err("name two different nets".into());
    }
    let tracks = |net: i32| board.tracks.iter().filter_map(move |track| match track {
        BoardTrack::Track(track) if track.net == net => Some(track),
        _ => None,
    });
    for net in [aggressor, victim] {
        if tracks(net).next().is_none() {
            return Err(format!("net {} has no tracks", board.net_name(net)));
        }
    }
    let own: Vec<Straight> = tracks(aggressor).filter_map(Straight::of).collect();
    let other: Vec<Straight> = tracks(victim).filter_map(Straight::of).collect();
    let layers: BTreeSet<PcbLayerId> = own.iter().map(|line| line.track.layer).collect();
    let scene = Scene {
        pours: pours(board).collect(),
        power: typed_power_layers(board),
        others: board.tracks.iter().filter_map(|track| match track {
            BoardTrack::Track(track) if track.net != aggressor && track.net != victim && layers.contains(&track.layer) => Straight::of(track),
            _ => None,
        }).collect(),
    };
    let unders: BTreeMap<PcbLayerId, Under> = layers.iter().filter_map(|layer| Some((*layer, under(board, *layer)?))).collect();
    let mut skipped: BTreeMap<Skipped, f64> = BTreeMap::new();
    let mut sections = Vec::new();
    let mut pour_beside = false;
    for line in &own {
        let Some(under) = unders.get(&line.track.layer) else { continue };
        let Some(nearest) = under.planes.first() else { continue };
        let reach = REACH_HEIGHTS * nearest.slab.height_nm;
        let besides: Vec<Beside> = other.iter().filter_map(|other| beside(line, other)).filter(|found| {
            let gaps = found.span.map(|along| found.gap(line.track, along));
            gaps[0].min(gaps[1]) <= reach && gaps[0].max(gaps[1]) > 0.0
        }).collect();
        let mut stops: Vec<f64> = besides.iter().flat_map(|found| found.span).collect();
        stops.sort_by(f64::total_cmp);
        stops.dedup_by(|next, kept| *next - *kept < 1.0);
        let facing = |found: &Beside, along: f64| {
            let at = moved(line.from, line.along, along);
            [at, moved(at, found.across, found.distance(along))]
        };
        let judged = |along: f64| -> Option<Result<Found, Skipped>> {
            let (index, found) = besides.iter().enumerate().filter(|(_, found)| (found.span[0]..=found.span[1]).contains(&along))
                .min_by(|(_, a), (_, b)| a.distance(along).abs().total_cmp(&b.distance(along).abs()))?;
            if found.gap(line.track, along) <= 0.0 {
                return None;
            }
            let points = facing(found, along);
            if line.track.layer != F_CU && line.track.layer != B_CU {
                return Some(Err(Skipped::InnerLayer));
            }
            if scene.blocked(line.track.layer, points) {
                return Some(Err(Skipped::CopperBetween));
            }
            Some(scene.plane(under, points).map(|plane| Found { beside: index, plane }).ok_or(Skipped::NoPlane))
        };
        let mut open: Option<(Found, [f64; 2])> = None;
        let mut runs: Vec<(Found, [f64; 2])> = Vec::new();
        for pair in stops.windows(2) {
            let steps = ((pair[1] - pair[0]) / STEP_NM).ceil().max(1.0);
            let step = (pair[1] - pair[0]) / steps;
            for index in 0..steps as usize {
                let from = pair[0] + index as f64 * step;
                match judged(from + step / 2.0) {
                    Some(Ok(found)) => match &mut open {
                        Some((kept, span)) if *kept == found => span[1] = from + step,
                        _ => runs.extend(open.replace((found, [from, from + step]))),
                    },
                    other => {
                        runs.extend(open.take());
                        if let Some(Err(why)) = other {
                            *skipped.entry(why).or_default() += step;
                        }
                    }
                }
            }
        }
        runs.extend(open);
        for (found, span) in runs.into_iter().filter(|(_, span)| span[1] - span[0] >= SHORTEST_NM) {
            let pair = &besides[found.beside];
            let middle = (span[0] + span[1]) / 2.0;
            let plane = &under.planes[found.plane.0];
            let shape = Shape {
                width_nm: [line.track.width, pair.track.width].map(f64::from),
                gap_nm: (pair.gap(line.track, middle) / GAP_STEP_NM).round().max(1.0) * GAP_STEP_NM,
                copper_nm: under.copper_nm,
                height_nm: plane.slab.height_nm,
                epsilon_r: plane.slab.epsilon_r,
            };
            let [a, b] = facing(pair, middle);
            let outward = shape.width_nm.map(|width| width / 2.0 + shape.height_nm);
            let toward = [(b[0] - a[0]) / apart(a, b), (b[1] - a[1]) / apart(a, b)];
            pour_beside |= scene.poured(line.track.layer, moved(a, toward, -outward[0])) || scene.poured(line.track.layer, moved(b, toward, outward[1]));
            let [start, end] = span.map(|along| facing(pair, along).map(rounded));
            let known = sections.iter().find(|section: &&Section| section.shape == shape).map(|section| section.line);
            sections.push(Section {
                layer: line.track.layer,
                plane: plane.layer,
                plane_net: found.plane.1,
                aggressor: [start[0], end[0]],
                victim: [start[1], end[1]],
                length_nm: span[1] - span[0],
                shape,
                line: known.unwrap_or_else(|| field::line(&shape)),
            });
        }
    }
    let curved: f64 = tracks(aggressor).filter(|track| track.mid.is_some()).filter(|arc| {
        let (at, reach) = (point(arc.start), unders.get(&arc.layer).and_then(|under| under.planes.first()).map_or(0.0, |plane| REACH_HEIGHTS * plane.slab.height_nm));
        tracks(victim).any(|other| other.mid.is_some() && other.layer == arc.layer && apart(at, point(other.start)).min(apart(at, point(other.end))) <= reach)
    }).map(|arc| apart(point(arc.start), point(arc.end))).sum();
    if curved > 0.0 {
        skipped.insert(Skipped::Curved, curved);
    }
    skipped.retain(|_, nm| *nm >= SHORTEST_NM);
    if sections.is_empty() {
        let names = format!("{} and {}", board.net_name(aggressor), board.net_name(victim));
        return Err(if skipped.is_empty() {
            format!("{names} run side by side nowhere on the board")
        } else {
            let parts: Vec<String> = skipped.iter().map(|(why, nm)| format!("{:.1} mm {}", nm / 1e6, why.said())).collect();
            format!("no part of {names} can be estimated: they run side by side for {}. The estimate covers straight tracks on an outer layer over one poured plane", parts.join(", "))
        });
    }
    let apart_nm = put_in_line(&mut sections);
    Ok(Crosstalk { aggressor, victim, sections, skipped, apart_nm, pour_beside, stackup_from_board: board.design.has_stackup })
}

fn put_in_line(sections: &mut Vec<Section>) -> f64 {
    let end = |section: &Section, side: usize| {
        let (a, b) = (point(section.aggressor[side]), point(section.victim[side]));
        [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
    };
    let flip = |section: &mut Section| {
        section.aggressor.reverse();
        section.victim.reverse();
    };
    let alone = |at: usize, side: usize| {
        let here = end(&sections[at], side);
        sections.iter().enumerate().filter(|(other, _)| *other != at).flat_map(|(_, other)| [end(other, 0), end(other, 1)]).map(|there| apart(here, there)).fold(f64::INFINITY, f64::min)
    };
    let (first, side) = (0..sections.len()).flat_map(|at| [(at, 0), (at, 1)]).max_by(|a, b| alone(a.0, a.1).total_cmp(&alone(b.0, b.1))).expect("there is a section");
    let mut line = vec![sections.swap_remove(first)];
    if side == 1 {
        flip(&mut line[0]);
    }
    let mut total = 0.0;
    while !sections.is_empty() {
        let here = end(line.last().expect("the line has a section"), 1);
        let (next, side) = (0..sections.len()).flat_map(|at| [(at, 0), (at, 1)]).min_by(|a, b| apart(here, end(&sections[a.0], a.1)).total_cmp(&apart(here, end(&sections[b.0], b.1)))).expect("a section is left");
        let mut found = sections.swap_remove(next);
        total += apart(here, end(&found, side));
        if side == 1 {
            flip(&mut found);
        }
        line.push(found);
    }
    *sections = line;
    total
}
