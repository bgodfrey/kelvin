use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::mpsc::{Receiver, channel};

use kelvin_engine::ax::{CheckArgs, CheckJob, Report, mm};
use kelvin_engine::core::{BatchError, Call, CommandError, Diff, Engine};
use kelvin_engine::geom::V2;
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::item_bbox::{drawing_bbox, footprint_bbox, pad_bbox};
use kelvin_engine::pcb::layer::F_CU;
use kelvin_engine::pcb::padstack::{PadShape, PadstackMode};
use kelvin_engine::pcb::track::BoardTrack;
use rune::{El, LineCap, Shape, canvas, el, text};
use serde::Deserialize;

use super::tools::{board as board_tool, draw_marks, screen};
use super::plugins::Change;
use super::{State, View};
use crate::theme::{motion, radius, text as ty};

pub(in crate::shell) mod fields;

const ARC_STEPS: usize = 16;
const CIRCLE_STEPS: usize = 20;
const DRC_MARGIN_NM: i32 = 1_000_000;
const OUTLINE: f32 = 2.0;
const ARROW_HEAD: f32 = 8.0;
const ARROW_GAP: f32 = 10.0;
const ARROW_HALO: f32 = 3.0;
const BADGE_EDGE: f32 = 8.0;

#[derive(Debug, Clone, PartialEq)]
pub enum Mark {
    Stroke { a: V2, b: V2, width: i32 },
    Disc { at: V2, radius: i32 },
    Area(Vec<V2>),
    Frame(Box2I),
    Body(Box2I),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    pub label: String,
    pub layer: String,
    pub footprint: bool,
    pub anchor: V2,
    pub frame: Box2I,
    pub marks: Vec<Mark>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Risk {
    pub rule: &'static str,
    pub items: String,
    pub detail: String,
    pub at: V2,
}

impl Risk {
    pub fn label(&self) -> String {
        let mut words = self.rule.replace('_', " ");
        if let Some(first) = words.get_mut(..1) { first.make_ascii_uppercase(); }
        if self.items.is_empty() { words } else { format!("{words} · {}", self.items) }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Drc {
    Checking,
    Delta { new: Vec<Risk>, cleared: usize },
    NotRun,
    Unavailable(String),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PieceIds {
    pub added: Vec<Kiid>,
    pub changed: Vec<Kiid>,
    pub moved: Vec<Kiid>,
    pub removed: Vec<Kiid>,
}

pub struct Ghost {
    pub revision: u64,
    pub added: Vec<Piece>,
    pub changed: Vec<(Piece, Piece)>,
    pub moved: Vec<(Piece, Piece)>,
    pub removed: Vec<Piece>,
    pub ids: PieceIds,
    pub owners: Option<Vec<HashSet<Kiid>>>,
    pub fields: Vec<fields::Edit>,
    pub stale: Option<String>,
    pub drc: Drc,
    drc_answer: Option<Receiver<Drc>>,
}

fn arc_points(start: V2, mid: V2, end: V2) -> Vec<V2> {
    let (ax, ay, bx, by, cx, cy) = (f64::from(start.x), f64::from(start.y), f64::from(mid.x), f64::from(mid.y), f64::from(end.x), f64::from(end.y));
    let d = 2.0 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by));
    if d.abs() < 1.0 {
        return vec![start, end];
    }
    let ux = ((ax * ax + ay * ay) * (by - cy) + (bx * bx + by * by) * (cy - ay) + (cx * cx + cy * cy) * (ay - by)) / d;
    let uy = ((ax * ax + ay * ay) * (cx - bx) + (bx * bx + by * by) * (ax - cx) + (cx * cx + cy * cy) * (bx - ax)) / d;
    let r = (ax - ux).hypot(ay - uy);
    let angle = |x: f64, y: f64| (y - uy).atan2(x - ux);
    let (a0, a1, am) = (angle(ax, ay), angle(cx, cy), angle(bx, by));
    let tau = std::f64::consts::TAU;
    let norm = |a: f64| a.rem_euclid(tau);
    let ccw_mid = norm(am - a0) < norm(a1 - a0);
    let sweep = if ccw_mid { norm(a1 - a0) } else { norm(a1 - a0) - tau };
    (0..=ARC_STEPS).map(|k| {
        let t = a0 + sweep * k as f64 / ARC_STEPS as f64;
        V2::new((ux + r * t.cos()).round() as i32, (uy + r * t.sin()).round() as i32)
    }).collect()
}

fn span(a: V2, b: V2) -> Box2I {
    let mut all = Box2I::default();
    all.compute(&[a, b]);
    all
}

fn hull(marks: &[Mark]) -> Option<Box2I> {
    let mut all: Option<Box2I> = None;
    let mut add = |b: Box2I| match &mut all {
        Some(held) => {
            held.merge(&b);
        }
        None => all = Some(b),
    };
    for mark in marks {
        match mark {
            Mark::Stroke { a, b, width } => add(span(*a, *b).inflated_by(width / 2)),
            Mark::Disc { at, radius } => add(span(*at, *at).inflated_by(*radius)),
            Mark::Area(points) => {
                for &[a, b] in points.array_windows() {
                    add(span(a, b));
                }
            }
            Mark::Frame(b) | Mark::Body(b) => add(*b),
        }
    }
    all
}

pub fn pieces(board: &Board, ids: &HashSet<Kiid>) -> HashMap<Kiid, Piece> {
    let mut out = HashMap::new();
    let max_error = board.design.max_error;
    for footprint in board.footprints.iter().filter(|footprint| ids.contains(&footprint.uuid)) {
        let mut marks = Vec::with_capacity(footprint.pads.len() + 1);
        for pad in &footprint.pads {
            if pad.padstack.mode != PadstackMode::Normal || pad.shape(F_CU) == PadShape::Custom {
                marks.push(Mark::Frame(pad_bbox(pad, max_error)));
            } else if pad.shape(F_CU) == PadShape::Circle {
                marks.push(Mark::Disc { at: pad.shape_pos(F_CU), radius: pad.size(F_CU).x / 2 });
            } else {
                marks.extend(super::tools::pad_tool::outlines(pad).into_iter().map(Mark::Area));
            }
        }
        let body = footprint_bbox(board, footprint, false).unwrap_or_else(|| span(footprint.pos, footprint.pos));
        marks.push(Mark::Body(body));
        out.insert(footprint.uuid, Piece { label: footprint.reference().to_owned(), layer: footprint.layer.name(), footprint: true, anchor: footprint.pos, frame: body, marks });
    }
    for track in board.tracks.iter().filter(|track| ids.contains(&track.uuid())) {
        let layer = match track {
            BoardTrack::Track(t) => t.layer.name(),
            BoardTrack::Via(v) => format!("{}\u{2013}{}", v.padstack.drill.start.name(), v.padstack.drill.end.name()),
        };
        let (marks, anchor) = match track {
            BoardTrack::Track(t) => {
                let points = t.mid.map_or_else(|| vec![t.start, t.end], |mid| arc_points(t.start, mid, t.end));
                (points.array_windows().map(|&[from, to]| Mark::Stroke { a: from, b: to, width: t.width }).collect::<Vec<_>>(), t.start)
            }
            BoardTrack::Via(v) => (vec![Mark::Disc { at: v.pos, radius: v.width(F_CU) / 2 }], v.pos),
        };
        let frame = hull(&marks).unwrap_or_default();
        out.insert(track.uuid(), Piece { label: super::net_name::display_net(board.net_name(track_net(track))), layer, footprint: false, anchor, frame, marks });
    }
    for zone in board.zones.iter().filter(|zone| ids.contains(&zone.uuid)) {
        let marks: Vec<Mark> = zone.outline.first().map(|chain| vec![Mark::Area(chain.points.clone())]).unwrap_or_default();
        let frame = hull(&marks).unwrap_or_default();
        out.insert(zone.uuid, Piece { label: super::net_name::display_net(board.net_name(zone.net)), layer: String::new(), footprint: false, anchor: frame.centre(), frame, marks });
    }
    for drawing in board.drawings.iter().filter(|drawing| ids.contains(&drawing.uuid())) {
        if let Some(frame) = drawing_bbox(board, None, drawing) {
            out.insert(drawing.uuid(), Piece { label: String::new(), layer: drawing.layer().name(), footprint: false, anchor: frame.centre(), frame, marks: vec![Mark::Frame(frame)] });
        }
    }
    out
}

fn track_net(track: &BoardTrack) -> i32 {
    match track {
        BoardTrack::Track(t) => t.net,
        BoardTrack::Via(v) => v.net,
    }
}

fn ids_of(diff: &Diff, board_name: &str) -> (Vec<Kiid>, Vec<Kiid>, Vec<Kiid>) {
    let ids = |changes: &[kelvin_engine::core::ItemChange]| changes.iter().filter(|change| change.document == board_name).filter_map(|change| Kiid::parse(&change.id)).collect::<Vec<_>>();
    (ids(&diff.added), ids(&diff.modified), ids(&diff.removed))
}

pub fn compose(diff: &Diff, board_name: &str, before: &HashMap<Kiid, Piece>, after: &HashMap<Kiid, Piece>, revision: u64) -> Ghost {
    let (added, modified, removed) = ids_of(diff, board_name);
    let mut ghost = Ghost { revision, added: Vec::new(), changed: Vec::new(), moved: Vec::new(), removed: Vec::new(), ids: PieceIds::default(), owners: None, fields: Vec::new(), stale: None, drc: Drc::NotRun, drc_answer: None };
    for id in added.iter().filter(|id| after.contains_key(*id)) {
        ghost.added.push(after[id].clone());
        ghost.ids.added.push(*id);
    }
    for id in removed.iter().filter(|id| before.contains_key(*id)) {
        ghost.removed.push(before[id].clone());
        ghost.ids.removed.push(*id);
    }
    for id in &modified {
        let (Some(was), Some(now)) = (before.get(id), after.get(id)) else { continue };
        if was.marks == now.marks && was.layer == now.layer {
            continue;
        }
        if was.footprint && was.anchor != now.anchor {
            ghost.moved.push((was.clone(), now.clone()));
            ghost.ids.moved.push(*id);
        } else {
            ghost.changed.push((was.clone(), now.clone()));
            ghost.ids.changed.push(*id);
        }
    }
    ghost
}

impl Ghost {
    pub fn draws_nothing(&self) -> bool {
        self.added.is_empty() && self.changed.is_empty() && self.moved.is_empty() && self.removed.is_empty()
    }

    pub fn is_empty(&self) -> bool {
        self.draws_nothing() && self.fields.is_empty()
    }

    pub fn owners_of_edit(&self, at: usize) -> Option<&HashSet<Kiid>> {
        self.owners.as_ref().and_then(|owners| owners.get(at))
    }

    pub fn bounds(&self) -> Option<Box2I> {
        let frames = self.added.iter().chain(&self.removed).chain(self.changed.iter().chain(&self.moved).flat_map(|(was, now)| [was, now])).map(|piece| piece.frame);
        frames.reduce(|mut all, frame| {
            all.merge(&frame);
            all
        })
    }

    pub fn stale_at(self, revision: u64, stale: Option<String>) -> Ghost {
        Ghost { revision, stale, drc: Drc::NotRun, drc_answer: None, ..self }
    }

    pub fn take_drc(&mut self) -> bool {
        let answer = match self.drc_answer.as_ref().map(Receiver::try_recv) {
            Some(Ok(answer)) => answer,
            Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => Drc::Unavailable("the check stopped before returning a result".to_owned()),
            _ => return false,
        };
        self.drc = answer;
        self.drc_answer = None;
        true
    }

    pub fn words(&self) -> Option<String> {
        match &self.drc {
            Drc::Checking => Some("DRC near the change: checking".to_owned()),
            Drc::Delta { new, cleared } if new.is_empty() && *cleared == 0 => Some("DRC near the change: no new violations".to_owned()),
            Drc::Delta { new, cleared } => Some(format!("DRC near the change: {} new, {} cleared", new.len(), cleared)),
            Drc::Unavailable(cause) => Some(format!("DRC near the change did not run: {cause}")),
            Drc::NotRun => None,
        }
    }
}

fn risks(report: &Report) -> BTreeMap<(&'static str, &str), Risk> {
    report.rules.iter().flat_map(|group| group.violations.iter().map(move |spot| {
        let at = V2::new((spot.x * 1e6).round() as i32, (spot.y * 1e6).round() as i32);
        ((group.rule, spot.items.as_str()), Risk { rule: group.rule, items: spot.items.clone(), detail: spot.detail.clone(), at })
    })).collect()
}

fn compare_checks(before: &Report, after: &Report) -> Drc {
    if let Some(reason) = before.incomplete.as_ref().or(after.incomplete.as_ref()) {
        return Drc::Unavailable(reason.clone());
    }
    let was = risks(before);
    let now = risks(after);
    let cleared = was.keys().filter(|key| !now.contains_key(*key)).count();
    let new = now.into_iter().filter(|(key, _)| !was.contains_key(key)).map(|(_, issue)| issue).collect();
    Drc::Delta { new, cleared }
}

fn area_args(bounds: Box2I) -> CheckArgs {
    let wide = bounds.inflated_by(DRC_MARGIN_NM);
    let (lo, hi) = (wide.origin(), wide.end());
    CheckArgs { area: Some([mm(lo.x.into()), mm(lo.y.into()), mm(hi.x.into()), mm(hi.y.into())]), per_rule: Some(usize::MAX), ..CheckArgs::default() }
}

fn same_place<'a>(resolved: &serde_json::Value, asked: &'a serde_json::Value, id: &str) -> Option<&'a serde_json::Value> {
    match (resolved, asked) {
        (serde_json::Value::String(text), _) if text == id => Some(asked),
        (serde_json::Value::Array(resolved), serde_json::Value::Array(asked)) => resolved.iter().zip(asked).find_map(|(resolved, asked)| same_place(resolved, asked, id)),
        (serde_json::Value::Object(resolved), serde_json::Value::Object(asked)) => resolved.iter().find_map(|(key, resolved)| asked.get(key).and_then(|asked| same_place(resolved, asked, id))),
        _ => None,
    }
}

impl State {
    pub fn proposal_stale(&self) -> bool {
        self.doc.agent.proposal.is_some() && self.agents.ghost.as_ref().is_some_and(|ghost| ghost.stale.is_some())
    }
}

pub fn stale_words(error: &BatchError, calls: &[Call], asked: &[Call]) -> String {
    let named = |id: &Kiid| {
        let (resolved, asked) = (calls.get(error.index)?, asked.get(error.index)?);
        let id = id.to_string();
        same_place(&resolved.args, &asked.args, &id)?.as_str().filter(|name| *name != id).map(str::to_owned)
    };
    match &error.error {
        CommandError::UnknownItem(id) => format!("{} no longer exists", named(id).unwrap_or_else(|| "an item it changes".to_owned())),
        other => format!("{}: {other}", error.command),
    }
}

pub fn of_calls(engine: &mut Engine, calls: &[Call], asked: &[Call], waker: Option<rune::Waker>) -> Option<Ghost> {
    let board_name = engine.design().board.as_ref().map(|_| engine.design().name(kelvin_engine::core::DocId::Board))?;
    let (diff, (after, fields_after)) = match engine.preview_batch_with(calls, |design, diff| {
        let ids: HashSet<Kiid> = diff.added.iter().chain(&diff.modified).filter_map(|change| Kiid::parse(&change.id)).collect();
        let modified: HashSet<Kiid> = diff.modified.iter().filter_map(|change| Kiid::parse(&change.id)).collect();
        (design.board.as_ref().map(|(_, board)| pieces(board, &ids)).unwrap_or_default(), fields::read(design, &modified))
    }) {
        Ok(previewed) => previewed,
        Err(error) => {
            let mut ghost = compose(&Diff::default(), &board_name, &HashMap::new(), &HashMap::new(), engine.revision());
            ghost.stale = Some(stale_words(&error, calls, asked));
            return Some(ghost);
        }
    };
    let gone: HashSet<Kiid> = diff.removed.iter().chain(&diff.modified).filter_map(|change| Kiid::parse(&change.id)).collect();
    let before = engine.design().board.as_ref().map(|(_, board)| pieces(board, &gone)).unwrap_or_default();
    let mut ghost = compose(&diff, &board_name, &before, &after, engine.revision());
    let modified: Vec<Kiid> = diff.modified.iter().filter_map(|change| Kiid::parse(&change.id)).collect();
    ghost.fields = fields::changes(&modified, &fields::read(engine.design(), &modified.iter().copied().collect()), &fields_after);
    ghost.owners = track_owners(calls, &ghost).or_else(|| owners_of(engine, calls, &diff));
    match ghost.bounds() {
        Some(bounds) => {
            let jobs = drc_jobs(engine, calls, bounds);
            match jobs {
                Ok((was, now)) => {
                    let (send, answer) = channel();
                    match std::thread::Builder::new().name("kelvin-ghost-drc".into()).spawn(move || {
                        let _ = send.send(compare_checks(&was.run_aside(), &now.run_aside()));
                        if let Some(wake) = waker {
                            wake();
                        }
                    }) {
                        Ok(_) => {
                            ghost.drc = Drc::Checking;
                            ghost.drc_answer = Some(answer);
                        }
                        Err(error) => ghost.drc = Drc::Unavailable(format!("the checking thread did not start: {error}")),
                    }
                }
                Err(cause) => ghost.drc = Drc::Unavailable(cause),
            }
        }
        None => {}
    }
    Some(ghost)
}

fn ids_in(diff: &Diff) -> impl Iterator<Item = Kiid> + '_ {
    diff.added.iter().chain(&diff.modified).chain(&diff.removed).filter_map(|change| Kiid::parse(&change.id))
}

fn track_owners(calls: &[Call], ghost: &Ghost) -> Option<Vec<HashSet<Kiid>>> {
    if calls.len() < 2 || calls.len() != ghost.added.len() || calls.iter().any(|call| call.command != "board.add_track") {
        return None;
    }
    let mut tracks = HashMap::new();
    for (piece, id) in ghost.added.iter().zip(&ghost.ids.added) {
        let [Mark::Stroke { a, b, .. }] = piece.marks.as_slice() else { return None };
        if tracks.insert((piece.layer.as_str(), [a.x, a.y], [b.x, b.y]), *id).is_some() {
            return None;
        }
    }
    calls.iter().map(|call| {
        let point = |name: &str| <[i32; 2]>::deserialize(&call.args[name]).ok();
        let key = (call.args["layer"].as_str()?, point("start")?, point("end")?);
        Some(HashSet::from([tracks.remove(&key)?]))
    }).collect()
}

fn owners_of(engine: &mut Engine, calls: &[Call], batch: &Diff) -> Option<Vec<HashSet<Kiid>>> {
    if calls.len() < 2 {
        return None;
    }
    let mut draft = engine.begin_draft().ok()?;
    let mut owners = Vec::with_capacity(calls.len());
    for call in calls {
        match engine.extend_draft(&mut draft, std::slice::from_ref(call)) {
            Ok(applied) => owners.push(ids_in(&applied.diff).collect::<HashSet<Kiid>>()),
            Err(_) => {
                engine.abort_draft(draft);
                return None;
            }
        }
    }
    engine.abort_draft(draft);
    let seen: HashSet<Kiid> = owners.iter().flatten().copied().collect();
    ids_in(batch).all(|id| seen.contains(&id)).then_some(owners)
}

fn drc_jobs(engine: &mut Engine, calls: &[Call], bounds: Box2I) -> Result<(CheckJob, CheckJob), String> {
    let args = area_args(bounds);
    let before = engine.ax().check(&args).map_err(|error| error.cause)?;
    let mut draft = engine.begin_draft().map_err(|_| "a script holds the design".to_owned())?;
    let after = match engine.extend_draft(&mut draft, calls) {
        Ok(_) => engine.ax().check(&args).map_err(|error| error.cause),
        Err(error) => Err(error.to_string()),
    };
    engine.abort_draft(draft);
    Ok((before, after?))
}

pub(in crate::shell) fn to_screen(s: &State, at: V2) -> [f32; 2] {
    screen(s, board_tool::mirror(s, at))
}

pub(in crate::shell) fn frame_points(s: &State, b: &Box2I) -> Vec<[f32; 2]> {
    let (lo, hi) = (b.origin(), b.end());
    [lo, V2::new(hi.x, lo.y), hi, V2::new(lo.x, hi.y)].iter().map(|&p| to_screen(s, p)).collect()
}

fn outline(mut shape: Shape, points: &[[f32; 2]], color: rune::Color) -> Shape {
    for (k, &a) in points.iter().enumerate() {
        shape = shape.line(a, points[(k + 1) % points.len()], OUTLINE, LineCap::Butt, color);
    }
    shape
}

fn circle_points(centre: [f32; 2], r: f32) -> Vec<[f32; 2]> {
    let steps = ((r.sqrt() * 5.0) as usize).clamp(CIRCLE_STEPS, 128);
    (0..steps)
        .map(|k| {
            let t = std::f32::consts::TAU * k as f32 / steps as f32;
            [centre[0] + r * t.cos(), centre[1] + r * t.sin()]
        })
        .collect()
}

pub(in crate::shell) fn draw_was(s: &State, mut shape: Shape, piece: &Piece, edge: rune::Color) -> Shape {
    let scale = s.canvases[super::BOARD].points_per_nm as f32;
    for mark in &piece.marks {
        shape = match mark {
            Mark::Stroke { a, b, width } => draw_marks::dashed(shape, &[to_screen(s, *a), to_screen(s, *b)], false, (*width as f32 * scale).max(OUTLINE), edge),
            Mark::Disc { at, radius } => draw_marks::dashed(shape, &circle_points(to_screen(s, *at), (*radius as f32 * scale).max(OUTLINE)), true, OUTLINE, edge),
            Mark::Area(points) => draw_marks::dashed(shape, &points.iter().map(|&p| to_screen(s, p)).collect::<Vec<_>>(), true, OUTLINE, edge),
            Mark::Frame(b) | Mark::Body(b) => draw_marks::dashed(shape, &frame_points(s, b), true, OUTLINE, edge),
        };
    }
    shape
}

pub(in crate::shell) fn draw(s: &State, mut shape: Shape, piece: &Piece, fill: rune::Color, edge: rune::Color) -> Shape {
    let scale = s.canvases[super::BOARD].points_per_nm as f32;
    for mark in &piece.marks {
        shape = match mark {
            Mark::Stroke { a, b, width } => shape.line(to_screen(s, *a), to_screen(s, *b), (*width as f32 * scale).max(OUTLINE), LineCap::Round, fill),
            Mark::Disc { at, radius } => {
                let points = circle_points(to_screen(s, *at), (*radius as f32 * scale).max(OUTLINE));
                outline(shape.fill(points.clone(), fill), &points, edge)
            }
            Mark::Area(points) => {
                let points: Vec<[f32; 2]> = points.iter().map(|&p| to_screen(s, p)).collect();
                outline(shape.fill(points.clone(), fill), &points, edge)
            }
            Mark::Frame(b) => {
                let points = frame_points(s, b);
                outline(shape.fill(points.clone(), fill), &points, edge)
            }
            Mark::Body(b) => outline(shape, &frame_points(s, b), edge),
        };
    }
    shape
}

pub(in crate::shell) fn struck(s: &State, mut shape: Shape, piece: &Piece, color: rune::Color) -> Shape {
    let points = frame_points(s, &piece.frame);
    shape = shape.line(points[0], points[2], OUTLINE, LineCap::Round, color);
    shape.line(points[1], points[3], OUTLINE, LineCap::Round, color)
}

pub(crate) fn arrow(mut shape: Shape, from: [f32; 2], to: [f32; 2], width: f32, color: rune::Color) -> Shape {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let length = dx.hypot(dy);
    if length < ARROW_HEAD {
        return shape;
    }
    let (ux, uy) = (dx / length, dy / length);
    shape = shape.line(from, to, width, LineCap::Round, color);
    for side in [-1.0f32, 1.0] {
        let wing = [to[0] - ARROW_HEAD * (ux + 0.5 * side * uy), to[1] - ARROW_HEAD * (uy - 0.5 * side * ux)];
        shape = shape.line(to, wing, width, LineCap::Round, color);
    }
    shape
}

pub(in crate::shell) fn direction(shape: Shape, from: [f32; 2], to: [f32; 2], halo: rune::Color, color: rune::Color) -> Shape {
    let shape = arrow(shape, from, to, OUTLINE + 2.0 * ARROW_HALO, halo);
    arrow(shape, from, to, OUTLINE + 0.5, color)
}

fn move_arrow(s: &State, shape: Shape, was: &Piece, now: &Piece, halo: rune::Color, color: rune::Color) -> Shape {
    let (from, to) = (to_screen(s, was.anchor), to_screen(s, now.anchor));
    let below = frame_points(s, &was.frame).iter().chain(&frame_points(s, &now.frame)).map(|p| p[1]).fold(f32::MIN, f32::max);
    let shift = below + ARROW_GAP - from[1].min(to[1]);
    direction(shape, [from[0], from[1] + shift], [to[0], to[1] + shift], halo, color)
}

fn wire_ends_in(s: &State, bounds: (V2, V2)) -> Vec<[f32; 2]> {
    use kelvin_engine::sch::items::LineLayer;
    use kelvin_engine::sch::screen::SchItem;
    let Some(engine) = s.engine.as_ref() else { return Vec::new() };
    let Some(document) = super::palette::form::sheet_of(s).0 else { return Vec::new() };
    let Ok(doc) = engine.design().document(&document) else { return Vec::new() };
    let (lo, hi) = bounds;
    let inside = |p: V2| p.x >= lo.x.min(hi.x) && p.x <= lo.x.max(hi.x) && p.y >= lo.y.min(hi.y) && p.y <= lo.y.max(hi.y);
    let mut ends: Vec<V2> = Vec::new();
    for item in &engine.design().screen(doc).items {
        if let SchItem::Line(line) = item
            && matches!(line.layer, LineLayer::Wire | LineLayer::Bus)
        {
            for end in [line.start, line.end] {
                if inside(end) && !ends.contains(&end) {
                    ends.push(end);
                }
            }
        }
    }
    ends.into_iter().map(|p| screen(s, p)).collect()
}

fn sheet_overlay(s: &State) -> Vec<El> {
    let Some(pending) = s.agents.pending.as_ref().filter(|_| s.ui.view == View::Schematic) else { return Vec::new() };
    let (Some(Some(was)), Some(now)) = (pending.was, pending.bounds) else { return Vec::new() };
    let c = &s.theme.c;
    let corners = |(lo, hi): (V2, V2)| [lo, V2::new(hi.x, lo.y), hi, V2::new(lo.x, hi.y)].map(|p| screen(s, p));
    let centre = |(lo, hi): (V2, V2)| V2::new(lo.x / 2 + hi.x / 2, lo.y / 2 + hi.y / 2);
    let (from, to) = (centre(was), centre(now));
    if from == to {
        return Vec::new();
    }
    let (was_points, now_points) = (corners(was), corners(now));
    let mut shape = draw_marks::dashed(Shape::new(), &was_points, true, OUTLINE, c.ink_muted.alpha(0.9));
    let wire_ends = wire_ends_in(s, was);
    for [point_x, point_y] in wire_ends {
        let square = vec![
            [point_x - 4.0, point_y - 4.0],
            [point_x + 4.0, point_y - 4.0],
            [point_x + 4.0, point_y + 4.0],
            [point_x - 4.0, point_y + 4.0],
        ];
        shape = shape.fill(square.clone(), c.accent).stroke_with(square, true, 1.5, LineCap::Round, c.panel);
    }
    let below = was_points.iter().chain(&now_points).map(|p| p[1]).fold(f32::MIN, f32::max) + ARROW_GAP;
    let (a, b) = (screen(s, from), screen(s, to));
    let shift = below - a[1].min(b[1]);
    let (a, b) = ([a[0], a[1] + shift], [b[0], b[1] + shift]);
    shape = direction(shape, a, b, c.panel, c.accent);
    let moved = (f64::from(to.x) - f64::from(from.x)).hypot(f64::from(to.y) - f64::from(from.y)) * f64::from(super::SCH_IU_NM);
    let label = pending.asked.first().and_then(|call| call.args.get("ids")).and_then(|ids| ids.as_array()).and_then(|ids| ids.first()).and_then(|id| id.as_str()).filter(|id| Kiid::parse(id).is_none()).unwrap_or("moved");
    let at = [a[0].max(b[0]), b[1]];
    vec![
        canvas(shape).key("ghost-sheet").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).transition(motion::at_once()),
        badge(s, "ghost-sheet-move".into(), at, format!("{label} {}", super::model::length_text(moved.round() as i64, s.doc.cursor.units))),
    ]
}

pub(in crate::shell) fn badge(s: &State, key: String, [at_x, at_y]: [f32; 2], words: String) -> El {
    let c = &s.theme.c;
    let [width, height] = s.canvases[s.ui.view.canvas()].viewport();
    let room = width as f32 - 2.0 * BADGE_EDGE;
    let floor = height as f32 - super::frame::ABOVE_PALETTE;
    if room <= 0.0 || floor <= BADGE_EDGE || at_x < 0.0 || at_x > width as f32 || at_y < 0.0 || at_y > height as f32 {
        return el();
    }
    let [_, _, w, h] = rune::memo::layout(&key).unwrap_or([0.0, 0.0, 8.0 * words.chars().count() as f32 + 8.0, 16.0]);
    let x = if at_x + 4.0 + w > room + BADGE_EDGE { at_x - w - 4.0 } else { at_x + 4.0 };
    let y = if at_y + 4.0 + h > floor { at_y - h - 4.0 } else { at_y + 4.0 };
    el().key(key)
        .pin(Some(x.round().max(BADGE_EDGE)), Some(y.round().clamp(BADGE_EDGE, (floor - h).max(BADGE_EDGE))), None, None)
        .max_w(room)
        .px(4.0)
        .radius(radius::KEYCAP)
        .fill(c.accent)
        .transition(motion::at_once())
        .child(text(words).font(ty::MICRO).color(c.accent_ink))
}

fn layer_move(was: &Piece, now: &Piece) -> Option<String> {
    (was.layer != now.layer && !was.layer.is_empty() && !now.layer.is_empty()).then(|| format!("{} \u{2192} {}", was.layer, now.layer))
}

fn chosen_owners<'a>(s: &State, ghost: &'a Ghost) -> Option<&'a HashSet<Kiid>> {
    let Some(Change::Calls(calls)) = s.agents.pending.as_ref().map(|pending| &pending.change) else { return None };
    if calls.len() < 2 || ghost.owners.as_ref().is_none_or(|owners| owners.len() != calls.len()) {
        return None;
    }
    ghost.owners_of_edit(s.agent_bar.edit_at.min(calls.len() - 1))
}

fn lit_frame(s: &State, shape: Shape, piece: &Piece, halo: rune::Color, color: rune::Color) -> Shape {
    let points = frame_points(s, &piece.frame);
    let edges: Vec<([f32; 2], [f32; 2])> = (0..points.len()).map(|k| (points[k], points[(k + 1) % points.len()])).collect();
    let shape = edges.iter().fold(shape, |shape, &(a, b)| shape.line(a, b, OUTLINE + 2.0 * ARROW_HALO, LineCap::Round, halo));
    edges.iter().fold(shape, |shape, &(a, b)| shape.line(a, b, OUTLINE + 1.0, LineCap::Round, color))
}

pub fn overlay(s: &State) -> Vec<El> {
    if super::agentbar::preview_hidden(s) {
        return Vec::new();
    }
    if s.ui.view == View::Schematic {
        return sheet_overlay(s);
    }
    let Some(ghost) = s.agents.ghost.as_ref().filter(|_| s.ui.view == View::Board && s.agents.pending.is_some()) else { return Vec::new() };
    if ghost.stale.is_some() {
        return Vec::new();
    }
    let c = &s.theme.c;
    let (add_fill, add_edge) = (c.accent.alpha(0.5), c.accent);
    let cut_edge = c.error;
    let was_edge = c.ink_muted.alpha(0.8);
    let mut shape = Shape::new();
    for piece in &ghost.removed {
        shape = draw_was(s, shape, piece, cut_edge);
        shape = struck(s, shape, piece, cut_edge);
    }
    for (was, now) in &ghost.changed {
        shape = draw_was(s, shape, was, was_edge);
        shape = draw(s, shape, now, add_fill, add_edge);
    }
    for (was, now) in &ghost.moved {
        shape = draw_was(s, shape, was, was_edge);
        shape = draw(s, shape, now, add_fill, add_edge);
        shape = move_arrow(s, shape, was, now, c.panel, add_edge);
    }
    for piece in &ghost.added {
        shape = draw(s, shape, piece, add_fill, add_edge);
    }
    if let Some(owned) = chosen_owners(s, ghost) {
        let ids = &ghost.ids;
        let lit = ghost
            .added
            .iter()
            .zip(&ids.added)
            .chain(ghost.removed.iter().zip(&ids.removed))
            .chain(ghost.changed.iter().map(|(_, now)| now).zip(&ids.changed))
            .chain(ghost.moved.iter().map(|(_, now)| now).zip(&ids.moved))
            .filter(|(_, id)| owned.contains(*id))
            .map(|(piece, _)| piece);
        for piece in lit {
            match piece.marks.as_slice() {
                [Mark::Stroke { a, b, width }] => {
                    let (from, to) = (to_screen(s, *a), to_screen(s, *b));
                    let size = (*width as f32 * s.canvases[super::BOARD].points_per_nm as f32).max(OUTLINE);
                    shape = shape.line(from, to, size + 4.0, LineCap::Round, c.panel)
                        .line(from, to, size, LineCap::Round, c.accent);
                }
                _ => shape = lit_frame(s, shape, piece, c.panel, c.ink),
            }
        }
    }
    if let Some(at) = super::agentbar::review_marker(s) {
        shape = super::attach::show::ring(shape, to_screen(s, at), c.error);
    }
    let mut out = vec![canvas(shape).key("ghost-diff").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).transition(motion::at_once())];
    for (k, (was, now)) in ghost.moved.iter().enumerate() {
        let moved = (f64::from(now.anchor.x) - f64::from(was.anchor.x)).hypot(f64::from(now.anchor.y) - f64::from(was.anchor.y));
        let mut words = format!("{} {}", now.label, super::model::length_text(moved.round() as i64, s.doc.cursor.units));
        if let Some(layer) = layer_move(was, now) {
            words = format!("{words}, {layer}");
        }
        out.push(badge(s, format!("ghost-move-{k}"), to_screen(s, now.frame.end()), words));
    }
    for (k, (was, now)) in ghost.changed.iter().enumerate() {
        if let Some(layer) = layer_move(was, now) {
            out.push(badge(s, format!("ghost-layer-{k}"), to_screen(s, now.frame.end()), format!("{} {layer}", now.label)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::shell::layout_tests::runtime;
    use crate::shell::{State, open};

    #[test]
    fn a_proposal_that_went_stale_before_it_was_drawn_still_says_why_and_cannot_be_accepted() {
        let mut rt = runtime(1440.0, 900.0);
        rt.update(|s: &mut State, _| {
            let path = crate::test_ref::demo_for("ghost-stale", "pic_programmer/pic_programmer.kicad_pro");
            s.install(open::open(Path::new(path), s.look(), None).unwrap());
            s.manager.shown = false;
            crate::shell::agentbar::scenes::stale_before_the_ghost(s);
        });
        for _ in 0..30 {
            rt.frame(1.0 / 60.0);
        }
        let ghost = rt.state.agents.ghost.as_ref().expect("the stale ghost");
        assert!(ghost.stale.is_some() && ghost.bounds().is_none());
        assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("ghost-diff")), "a stale proposal draws no geometry");
        let summary = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("agent-summary")).expect("the decision line is on screen");
        assert!(summary.label.as_deref().is_some_and(|label| label.contains("No longer applies: U2 no longer exists")), "{:?}", summary.label);
        let [x, y, width, height] = summary.rect;
        assert!(width > 0.0 && height > 0.0 && x >= 0.0 && x + width <= 1440.0 && y + height <= 900.0, "{:?}", summary.rect);
        let button = |key: &str| rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key));
        assert_eq!(button("agent-reject").expect("the line has a dismiss button").label.as_deref(), Some("Dismiss"));
        assert!(!button("agent-accept").expect("Accept stays, disabled").focusable, "a stale proposal cannot be accepted");
        rt.update(|s: &mut State, _| s.run(crate::shell::keymap::Action::AcceptProposal));
        assert!(rt.state.doc.agent.proposal.is_some(), "the accept key does not settle a stale proposal");
        assert!(rt.state.ui.toasts.iter().any(|toast| toast.title == "This proposal no longer applies"));
        rt.update(|s: &mut State, _| s.run(crate::shell::keymap::Action::RejectProposal));
        assert!(rt.state.doc.agent.proposal.is_none());
    }
}
