use std::collections::BTreeMap;

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::track::{BoardTrack, Track};

use super::super::pcb_escape::outline::{Bounds, Outline};
use super::super::pcb_escape::problem::apart;
use super::super::pcb_route_spec::Spec;
use super::contacts::Contacts;
use super::room::{Piece, Room};

const PARALLEL: f64 = 1e-3;
const FARTHEST_MATE: f64 = 4.0;
const APART: i32 = 2;
const MARGIN: f64 = 0.5;

pub(super) struct Lane {
    pub(super) track: Track,
    from: V2,
    to: V2,
    offset: f64,
}

pub(super) struct Host {
    layer: usize,
    a: V2,
    along: (f64, f64),
    pub(super) length: f64,
    pub(super) lanes: Vec<Lane>,
    gaps: BTreeMap<i32, i32>,
    replaced: Vec<Outline>,
    contacts: Vec<f64>,
}

#[derive(Clone, Copy)]
pub(super) struct Bump {
    pub(super) at: f64,
    pub(super) left: bool,
    pub(super) high: f64,
}

pub(super) fn dot(a: (f64, f64), b: (f64, f64)) -> f64 {
    a.0 * b.0 + a.1 * b.1
}

pub(super) fn toward(a: V2, b: V2) -> (f64, f64) {
    let length = apart(a, b).max(1.0);
    (f64::from(b.x - a.x) / length, f64::from(b.y - a.y) / length)
}

fn mate<'a>(tracks: &[&'a Track], track: &Track) -> Option<&'a Track> {
    let way = toward(track.start, track.end);
    let near = |other: &&&Track| {
        let across = dot(toward(track.start, other.start), (-way.1, way.0)) * apart(track.start, other.start);
        let parallel = dot(way, toward(other.start, other.end)).abs() > 1.0 - PARALLEL;
        other.layer == track.layer && parallel && across.abs() < FARTHEST_MATE * f64::from(track.width)
    };
    let shared = |other: &&Track| {
        let along = |at: V2| dot(way, toward(track.start, at)) * apart(track.start, at);
        let (from, to) = (along(other.start).min(along(other.end)), along(other.start).max(along(other.end)));
        (to.min(apart(track.start, track.end)) - from.max(0.0)) as i64
    };
    tracks.iter().filter(near).max_by_key(|other| (shared(other), other.uuid)).copied().filter(|other| shared(other) > 0)
}

impl Host {
    pub(super) fn of(board: &Board, room: &Room, spec: &mut Spec, layers: &[PcbLayerId], (net, partner): (i32, Option<i32>)) -> Vec<Host> {
        let straight = |net: i32| board.tracks.iter().filter_map(move |item| match item {
            BoardTrack::Track(track) if track.net == net && track.mid.is_none() && !track.locked => Some(track),
            _ => None,
        });
        let contacts = [Some(net), partner].map(|net| net.map(|net| Contacts::of(board, net, layers)));
        let mates: Vec<&Track> = partner.into_iter().flat_map(straight).collect();
        let bundle = |track: &Track| match partner {
            Some(_) => mate(&mates, track).map(|mate| vec![track.clone(), mate.clone()]),
            None => Some(vec![track.clone()]),
        };
        let bundles: Vec<Vec<Track>> = straight(net).filter_map(bundle).collect();
        let mut hosts: Vec<Host> = bundles.into_iter().filter_map(|tracks| Host::new(tracks, &contacts, room, spec, layers)).collect();
        hosts.sort_by(|a, b| b.length.total_cmp(&a.length).then((a.a.x, a.a.y).cmp(&(b.a.x, b.a.y))));
        hosts
    }

    fn new(tracks: Vec<Track>, contacts: &[Option<Contacts>; 2], room: &Room, spec: &mut Spec, layers: &[PcbLayerId]) -> Option<Host> {
        let layer = layers.iter().position(|&layer| layer == tracks[0].layer)?;
        let start = tracks[0].start;
        let along = toward(start, tracks[0].end);
        let shift = |at: V2| (dot(along, toward(start, at)) * apart(start, at), dot((-along.1, along.0), toward(start, at)) * apart(start, at));
        let ends: Vec<[f64; 2]> = tracks.iter().map(|track| [shift(track.start).0, shift(track.end).0]).collect();
        let from = ends.iter().map(|[a, b]| a.min(*b)).fold(f64::MIN, f64::max);
        let to = ends.iter().map(|[a, b]| a.max(*b)).fold(f64::MAX, f64::min);
        let middle = tracks.iter().map(|track| shift(track.start).1).sum::<f64>() / tracks.len() as f64;
        let place = |x: f64, y: f64| V2::new(start.x + (along.0 * x - along.1 * y).round() as i32, start.y + (along.1 * x + along.0 * y).round() as i32);
        let contacts = tracks.iter().zip(contacts.iter().flatten()).flat_map(|(track, held)| held.between(track)).map(|at| shift(at).0 - from).collect();
        let lanes: Vec<Lane> = tracks.into_iter().zip(&ends).map(|(track, [a, b])| {
            let (from, to) = if a < b { (track.start, track.end) } else { (track.end, track.start) };
            Lane { offset: shift(track.start).1 - middle, from, to, track }
        }).collect();
        let center = place((from + to) / 2.0, middle);
        let area = Bounds::of([place(from, middle), place(to, middle)])?;
        let gaps = room.nets(area.grown(TALLEST as i32)).into_iter().chain(lanes.iter().map(|lane| lane.track.net)).map(|net| (net, if net > 0 { spec.sizes(net, layers[layer], center).clearance } else { 0 })).collect();
        let replaced = lanes.iter().map(|lane| Outline::Capsule { a: lane.track.start, b: lane.track.end, radius: lane.track.width / 2 }).collect();
        (to > from).then(|| Host { layer, a: place(from, middle), along, length: to - from, lanes, gaps, replaced, contacts })
    }

    pub(super) fn width(&self) -> f64 {
        self.lanes.iter().map(|lane| f64::from(lane.track.width)).fold(0.0, f64::max)
    }

    fn own_gap(&self) -> i32 {
        self.lanes.iter().map(|lane| self.gaps[&lane.track.net]).max().unwrap_or_default()
    }

    fn span(&self) -> f64 {
        let offsets = self.lanes.iter().map(|lane| lane.offset);
        offsets.clone().fold(0.0, f64::max) - offsets.fold(0.0, f64::min)
    }

    pub(super) fn cut(&self) -> f64 {
        self.width() + 0.3 * self.span()
    }

    fn across(&self) -> f64 {
        self.span() + self.width() + f64::from(self.own_gap().max(APART * self.width() as i32))
    }

    pub(super) fn foot(&self) -> f64 {
        self.across() + 2.0 * self.cut()
    }

    fn margin(&self) -> f64 {
        MARGIN * self.across()
    }

    fn spine(&self, bump: Bump) -> [(f64, f64); 8] {
        let cut = self.cut().min(bump.high / 2.0);
        let (one, other) = (bump.at + cut, bump.at + self.foot() - cut);
        let high = bump.high;
        [(bump.at, 0.0), (one, cut), (one, high - cut), (one + cut, high), (other - cut, high), (other, high - cut), (other, cut), (other + cut, 0.0)].map(|(x, y)| (x, if bump.left { y } else { -y }))
    }

    fn place(&self, (x, y): (f64, f64)) -> V2 {
        let (dx, dy) = self.along;
        V2::new(self.a.x + (dx * x - dy * y).round() as i32, self.a.y + (dy * x + dx * y).round() as i32)
    }

    pub(super) fn beside(&self, lane: &Lane, bump: Bump) -> Vec<V2> {
        let spine = self.spine(bump);
        let way = |a: (f64, f64), b: (f64, f64)| {
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let length = dx.hypot(dy);
            if length < 1.0 { None } else { Some((dx / length, dy / length)) }
        };
        let mut points = Vec::new();
        let mut before = (1.0, 0.0);
        for (index, &at) in spine.iter().enumerate() {
            let after = match spine.get(index + 1) {
                Some(&next) => way(at, next),
                None => Some((1.0, 0.0)),
            };
            let Some(after) = after else { continue };
            if dot(before, after) > 1.0 - PARALLEL {
                continue;
            }
            let scale = lane.offset / (1.0 + dot(before, after));
            points.push(self.place((at.0 - (before.1 + after.1) * scale, at.1 + (before.0 + after.0) * scale)));
            before = after;
        }
        points
    }

    fn pieces<'a>(&'a self, bump: Bump) -> impl Iterator<Item = Piece> + 'a {
        self.lanes.iter().flat_map(move |lane| {
            let points = self.beside(lane, bump);
            let piece = |pair: &[V2]| Piece { layer: self.layer, a: pair[0], b: pair[1], radius: lane.track.width / 2 };
            points.windows(2).map(piece).collect::<Vec<_>>()
        })
    }

    pub(super) fn fits(&self, room: &Room, bump: Bump) -> bool {
        let own = self.own_gap();
        let lifted = bump.at - self.width()..bump.at + self.foot() + self.width();
        !self.contacts.iter().any(|at| lifted.contains(at)) && self.pieces(bump).all(|piece| room.clear(&piece, |net| Some(self.gaps.get(&net).map_or(own, |&gap| gap.max(own))), &self.replaced))
    }

    pub(super) fn bumps(&self, room: &Room, heights: &[f64]) -> Vec<Bump> {
        let mut found = Vec::new();
        let mut at = self.margin();
        let mut left = true;
        while at + self.foot() + self.margin() <= self.length {
            let choices = heights.iter().rev().flat_map(|&high| [left, !left].map(|left| Bump { at, left, high }));
            let fitting = choices.into_iter().find(|&bump| self.fits(room, bump));
            if let Some(bump) = fitting {
                left = bump.left;
                found.push(bump);
                at += self.foot();
            }
            at += self.width();
        }
        found
    }

    pub(super) fn drawn(&self, bumps: &[Bump]) -> Vec<(&Track, Vec<V2>)> {
        let line = |lane: &Lane| [lane.from].into_iter().chain(bumps.iter().flat_map(|&bump| self.beside(lane, bump))).chain([lane.to]).collect();
        self.lanes.iter().map(|lane| (&lane.track, line(lane))).collect()
    }

    pub(super) fn occupy(&self, room: &mut Room, bumps: &[Bump]) {
        for (track, line) in self.drawn(bumps) {
            line.windows(2).for_each(|pair| room.add_track(&Piece { layer: self.layer, a: pair[0], b: pair[1], radius: track.width / 2 }, track.net));
        }
    }

    pub(super) fn ids(&self) -> impl Iterator<Item = Kiid> + '_ {
        self.lanes.iter().map(|lane| lane.track.uuid)
    }
}

pub(super) const TALLEST: f64 = 3_000_000.0;
