use kelvin_app::canvas::guides::{self, Extent, Gap, Guided, Slanted, Slanting, Solid, Target};
use kelvin_engine::geom::V2;
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::expr::item::ItemId;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::footprint_bbox::pcb_text_bbox;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::item_bbox::{footprint_bbox, pad_bbox};
use kelvin_engine::pcb::layer::{B_CRTYD, B_CU, B_FAB, EDGE_CUTS, F_CRTYD, F_FAB, Lset, PcbLayerId};
use kelvin_engine::pcb::shape::ShapeType;
use kelvin_engine::settings::layer_ids::{LAYER_FOOTPRINTS_BK, LAYER_FOOTPRINTS_FR};
use kelvin_engine::pcb::text::Text;
use rune::{El, LineCap, Shape, canvas, col, row, text};

use super::super::model::compact_length;
use super::super::pcb::visible_layers;
use super::super::{BOARD, State, View};
use super::box_grid::BoxGrid;
use super::{board, canvas as view_of, screen};
use crate::theme::{motion, radius, text as ty};

const REACH_POINTS: f64 = 6.0;
const SMALLEST_REACH_POINTS: f64 = 2.0;
const NEARBY_POINTS: f64 = 360.0;
const VISIBLE_POINTS: f64 = 5.0;
const SEGMENT_NM: i64 = 2_000_000;
const TICK: f32 = 5.0;
const LABEL_ROOM: [f32; 2] = [160.0, 24.0];
const LABEL_LINE: f32 = 16.0;
const SMALLEST_GAP: f32 = 3.0;
const LINE: f32 = 1.5;
const CASING: f32 = 4.5;
const BAND: f32 = 0.12;

mod slants;

pub struct Smart {
    made_for: Seen,
    pins: [Option<V2>; 2],
    moving: Extent,
    bodies: Vec<Solid>,
    parts: Vec<Part>,
    index: BoxGrid,
    outline: Vec<Target>,
}

#[derive(Clone, Copy, PartialEq)]
struct Seen {
    revision: u64,
    layers: Lset,
    footprints: [bool; 2],
    flipped: bool,
}

#[derive(Clone, Copy)]
struct Part {
    target: Target,
    back: bool,
}

fn extent(b: Box2I) -> Extent {
    Extent::new(b.origin(), b.end())
}

fn merged(boxes: impl Iterator<Item = Box2I>) -> Option<Box2I> {
    boxes.reduce(|mut all, next| {
        all.merge(&next);
        all
    })
}

fn shapes_on<'a>(board: &'a Board, fp: &'a Footprint, layer: PcbLayerId) -> impl Iterator<Item = Box2I> + 'a {
    fp.drawings.iter().filter_map(move |drawing| match drawing {
        Drawing::Shape(shape) if shape.layer == layer => {
            let mut b = shape.base.bounding_box(board.design.max_error);
            b.inflate_by(-(shape.base.stroke.width.max(0) / 2));
            Some(b)
        }
        _ => None,
    })
}

fn body(board: &Board, fp: &Footprint) -> Option<Extent> {
    let back = fp.layer == B_CU;
    let courtyard = merged(shapes_on(board, fp, if back { B_CRTYD } else { F_CRTYD }));
    let found = courtyard
        .or_else(|| merged(fp.pads.iter().map(|pad| pad_bbox(pad, board.design.max_error)).chain(shapes_on(board, fp, if back { B_FAB } else { F_FAB }))))
        .or_else(|| footprint_bbox(board, fp, false))?;
    Some(Extent { origin: Some(fp.pos), ..extent(found) })
}

fn text_extent(board: &Board, fp: Option<&Footprint>, text: &Text) -> Extent {
    Extent { origin: Some(text.base.pos), ..extent(pcb_text_bbox(board, fp, text)) }
}

enum Carried {
    Part(Extent, bool),
    Words(Extent, PcbLayerId, Option<usize>),
}

fn carried(board: &Board, item: ItemId) -> Option<Carried> {
    match item {
        ItemId::Footprint(f) => {
            let fp = board.footprints.get(f as usize)?;
            Some(Carried::Part(body(board, fp)?, fp.layer.is_back()))
        }
        ItemId::Field { footprint, field } => {
            let fp = board.footprints.get(footprint as usize)?;
            let words = &fp.fields.get(field as usize)?.text;
            Some(Carried::Words(text_extent(board, Some(fp), words), words.layer, Some(footprint as usize)))
        }
        ItemId::FpDrawing { footprint, drawing } => {
            let fp = board.footprints.get(footprint as usize)?;
            let Drawing::Text(words) = fp.drawings.get(drawing as usize)? else { return None };
            Some(Carried::Words(text_extent(board, Some(fp), words), words.layer, Some(footprint as usize)))
        }
        ItemId::Drawing(d) => {
            let Drawing::Text(words) = board.drawings.get(d as usize)? else { return None };
            Some(Carried::Words(text_extent(board, None, words), words.layer, None))
        }
        _ => None,
    }
}

pub fn prepare(s: &State, ids: &[Kiid], kept: Option<Box<Smart>>) -> Option<Box<Smart>> {
    if s.ui.view != View::Board {
        return None;
    }
    let host = board::host(s)?;
    let made_for = Seen {
        revision: s.engine.as_ref()?.revision(),
        layers: visible_layers(s.shown_layers()),
        footprints: [host.pcb.element_visible(LAYER_FOOTPRINTS_FR), host.pcb.element_visible(LAYER_FOOTPRINTS_BK)],
        flipped: s.appearance.flipped,
    };
    if let Some(kept) = kept.filter(|kept| kept.made_for == made_for) {
        return Some(kept);
    }
    let b = host.board;
    let mut moving: Option<Extent> = None;
    let mut origin = None;
    let mut count = 0;
    let mut bodies = Vec::new();
    let mut word_layers = Vec::new();
    let mut owners = Vec::new();
    for id in ids {
        let Some(item) = board::item_by_uuid(s, &host, id) else { continue };
        let found = match carried(b, item) {
            Some(Carried::Part(extent, back)) => {
                bodies.push(Solid { extent, back });
                extent
            }
            Some(Carried::Words(extent, layer, owner)) => {
                word_layers.push(layer);
                owners.extend(owner);
                extent
            }
            None => continue,
        };
        count += 1;
        origin = found.origin;
        moving = Some(moving.map_or(found, |all| all.union(found)));
    }
    let mut moving = moving?;
    moving.origin = origin.filter(|_| count == 1);
    let skip: std::collections::HashSet<&Kiid> = ids.iter().collect();
    let only_words = bodies.is_empty();
    let mut parts = Vec::new();
    for (f, fp) in b.footprints.iter().enumerate() {
        if (only_words && !owners.contains(&f)) || !board::footprint_shown(&host, f) || skip.contains(&fp.uuid) {
            continue;
        }
        let back = fp.layer.is_back();
        let under = !only_words && !bodies.iter().any(|body| body.back == back);
        if let Some(extent) = body(b, fp) {
            let extent = if only_words { Extent { origin: None, ..extent } } else { extent };
            parts.push(Part { target: Target { extent, axes: [true; 2], spaced: !only_words && !under, centres_only: under }, back });
        }
    }
    if only_words {
        parts.extend(words(b, &word_layers, made_for.layers, &skip).map(|extent| Part { target: Target { extent, axes: [true; 2], spaced: false, centres_only: false }, back: false }));
    }
    let mut outline = if made_for.layers.contains(EDGE_CUTS) && !only_words { outline(b) } else { Vec::new() };
    if made_for.flipped {
        moving = moving.mirrored_x();
        let extents = bodies.iter_mut().map(|body| &mut body.extent).chain(parts.iter_mut().map(|part| &mut part.target.extent)).chain(outline.iter_mut().map(|target| &mut target.extent));
        for extent in extents {
            *extent = extent.mirrored_x();
        }
    }
    let index = indexed(&parts);
    Some(Box::new(Smart { made_for, pins: [None; 2], moving, bodies, parts, index, outline }))
}

fn words<'a>(b: &'a Board, layers: &'a [PcbLayerId], shown: Lset, skip: &'a std::collections::HashSet<&Kiid>) -> impl Iterator<Item = Extent> + 'a {
    let seen = move |words: &Text| words.base.visible && shown.contains(words.layer) && layers.contains(&words.layer) && !skip.contains(&words.uuid);
    let of_parts = b.footprints.iter().filter(move |fp| !skip.contains(&fp.uuid)).flat_map(move |fp| {
        let fields = fp.fields.iter().map(|field| &field.text);
        let drawn = fp.drawings.iter().filter_map(|drawing| match drawing {
            Drawing::Text(words) => Some(&**words),
            _ => None,
        });
        fields.chain(drawn).filter(move |words| seen(words)).map(move |words| text_extent(b, Some(fp), words))
    });
    let on_board = b.drawings.iter().filter_map(move |drawing| match drawing {
        Drawing::Text(words) if seen(words) => Some(text_extent(b, None, words)),
        _ => None,
    });
    of_parts.chain(on_board)
}

fn outline(b: &Board) -> Vec<Target> {
    let drawings = b.drawings.iter().chain(b.footprints.iter().flat_map(|fp| fp.drawings.iter()));
    let mut whole: Option<Extent> = None;
    let mut edges = Vec::new();
    let mut side = |from: V2, to: V2| {
        let upright = from.x == to.x && i64::from(to.y - from.y).abs() >= SEGMENT_NM;
        let level = from.y == to.y && i64::from(to.x - from.x).abs() >= SEGMENT_NM;
        if upright || level {
            edges.push(Target { extent: Extent::new(from, to), axes: [upright, level], spaced: false, centres_only: false });
        }
    };
    for drawing in drawings {
        let Drawing::Shape(shape) = drawing else { continue };
        if shape.layer != EDGE_CUTS {
            continue;
        }
        let mut found = shape.base.bounding_box(b.design.max_error);
        found.inflate_by(-(shape.base.stroke.width.max(0) / 2));
        whole = Some(whole.map_or(extent(found), |all| all.union(extent(found))));
        let (start, end) = (shape.base.start, shape.base.end);
        match shape.base.shape {
            ShapeType::Segment => side(start, end),
            ShapeType::Rectangle => {
                for corner in [V2::new(end.x, start.y), V2::new(start.x, end.y)] {
                    side(start, corner);
                    side(corner, end);
                }
            }
            ShapeType::Poly => {
                for ring in shape.base.poly.iter().filter_map(|polygon| polygon.first()) {
                    for (k, &from) in ring.points.iter().enumerate() {
                        side(from, ring.points[(k + 1) % ring.points.len()]);
                    }
                }
            }
            ShapeType::Arc | ShapeType::Circle | ShapeType::Bezier | ShapeType::Ellipse | ShapeType::EllipseArc => {}
        }
    }
    edges.extend(whole.map(|extent| Target { extent, axes: [true; 2], spaced: false, centres_only: false }));
    edges
}

fn distance(a: &Extent, b: &Extent) -> f64 {
    let gap = |a0: i32, a1: i32, b0: i32, b1: i32| (i64::from(b0) - i64::from(a1)).max(i64::from(a0) - i64::from(b1)).max(0) as f64;
    gap(a.lo.x, a.hi.x, b.lo.x, b.hi.x).hypot(gap(a.lo.y, a.hi.y, b.lo.y, b.hi.y))
}

fn on_screen(a: &Extent, window: &Extent) -> bool {
    a.lo.x <= window.hi.x && a.hi.x >= window.lo.x && a.lo.y <= window.hi.y && a.hi.y >= window.lo.y
}

pub fn solve(s: &State, smart: &Smart, raw: V2, grid: V2, magnet: [bool; 2], alt: bool) -> Guided {
    let ppn = view_of(s).points_per_nm;
    let still = Guided { by: grid, ..Guided::default() };
    let wide = f64::from(smart.moving.hi.x - smart.moving.lo.x) * ppn;
    let tall = f64::from(smart.moving.hi.y - smart.moving.lo.y) * ppn;
    if wide.max(tall) < VISIBLE_POINTS {
        return still;
    }
    let reach = (wide.min(tall) / 2.0).clamp(SMALLEST_REACH_POINTS, REACH_POINTS);
    let [width, height] = view_of(s).viewport();
    let (lo, hi) = view_of(s).world_bounds([0.0, 0.0, width, height]);
    let window = Extent::new(V2::new(lo[0].floor() as i32, lo[1].floor() as i32), V2::new(hi[0].ceil() as i32, hi[1].ceil() as i32));
    let (targets, obstacles) = near(smart, smart.moving.moved(grid), window, ppn);
    let request = guides::Request { moving: smart.moving, targets: &targets, bodies: &smart.bodies, obstacles: &obstacles, raw, grid, tolerance: (reach / ppn).round() as i32, magnet };
    if !alt || magnet != [true; 2] {
        return guides::solve(&request);
    }
    let outlined = smart.outline.iter().filter(|t| on_screen(&t.extent, &window)).count();
    guides::solve_slanted(&request, &Slanting { parts: &targets[..targets.len() - outlined], pins: smart.pins })
}

pub fn unpin(smart: &mut Smart) {
    smart.pins = [None; 2];
}

pub fn pin(smart: &mut Smart, at: V2) -> bool {
    let area = |e: &Extent| i64::from(e.hi.x - e.lo.x) * i64::from(e.hi.y - e.lo.y);
    let under = |e: &Extent| e.lo.x <= at.x && at.x <= e.hi.x && e.lo.y <= at.y && at.y <= e.hi.y;
    let Some(found) = smart.parts.iter().map(|part| &part.target.extent).filter(|e| under(e)).min_by_key(|e| area(e)) else { return false };
    let pivot = found.pivot();
    smart.pins = match smart.pins {
        [Some(a), b] if a == pivot => [b, None],
        [a, Some(b)] if b == pivot => [a, None],
        [None, _] => [Some(pivot), None],
        [a, None] => [a, Some(pivot)],
        [_, Some(b)] => [Some(b), Some(pivot)],
    };
    true
}

fn indexed(parts: &[Part]) -> BoxGrid {
    BoxGrid::of(parts.iter().map(|part| {
        let Extent { lo, hi, .. } = part.target.extent;
        Some(([lo.x.into(), lo.y.into()], [hi.x.into(), hi.y.into()]))
    }))
}

fn candidates(smart: &Smart, placed: Extent, ppn: f64) -> Vec<u32> {
    let reach = (NEARBY_POINTS / ppn).ceil() as i64 + 1;
    smart.index.near([i64::from(placed.lo.x) - reach, i64::from(placed.lo.y) - reach], [i64::from(placed.hi.x) + reach, i64::from(placed.hi.y) + reach])
}

fn near(smart: &Smart, placed: Extent, window: Extent, ppn: f64) -> (Vec<Target>, Vec<Solid>) {
    let mut targets = Vec::new();
    let mut obstacles = Vec::new();
    for Part { target, back } in candidates(smart, placed, ppn).into_iter().map(|at| smart.parts[at as usize]) {
        let extent = target.extent;
        if distance(&placed, &extent) * ppn > NEARBY_POINTS {
            continue;
        }
        if target.spaced {
            obstacles.push(Solid { extent, back });
        }
        let size = f64::from((extent.hi.x - extent.lo.x).max(extent.hi.y - extent.lo.y)) * ppn;
        if on_screen(&extent, &window) && size >= VISIBLE_POINTS && (!target.centres_only || placed.touches(&extent)) {
            targets.push(target);
        }
    }
    targets.extend(smart.outline.iter().filter(|t| on_screen(&t.extent, &window)).copied());
    (targets, obstacles)
}

pub fn scene(s: &mut State, [at_x, at_y]: [f64; 2], points_per_mm: f64) {
    s.set_view(View::Board);
    s.canvases[BOARD].jump_to(([at_x * 1e6, at_y * 1e6], points_per_mm * 1e-6));
}

pub fn alignment_scene(s: &mut State, at: [f64; 2], points_per_mm: f64) {
    scene(s, at, points_per_mm);
    let Some(board) = s.board() else { return };
    let part = |name: &str| board.footprints.iter().find(|fp| fp.reference() == name);
    let (Some(column), Some(moving)) = (part("R1"), part("R6")) else { return };
    let (id, start) = (moving.uuid, moving.pos);
    let end = V2::new(column.pos.x + 60_000, start.y - 500_000);
    s.set_selection([id].into_iter().collect());
    s.ui.pointer = Some(screen(s, start));
    s.run(super::super::keymap::Action::Move);
    let point = screen(s, end);
    s.ui.pointer = Some(point);
    super::edit::moved(s, point, rune::Mods::default());
}

pub fn slant_scene(s: &mut State, points_per_mm: f64, pinned: bool) {
    s.set_view(View::Board);
    let Some(board) = s.board() else { return };
    let part = |name: &str| board.footprints.iter().find(|fp| fp.reference() == name);
    let (Some(first), Some(second), Some(moving)) = (part("C2"), part("U2"), part("R6")) else { return };
    let (id, start, [a, b]) = (moving.uuid, moving.pos, [first.pos, second.pos]);
    let end = if pinned { V2::new((a.x + b.x) / 2 + 120_000, (a.y + b.y) / 2 - 90_000) } else { V2::new(a.x + 9_000_000, a.y + 8_950_000) };
    let centre = if pinned { end } else { V2::new(a.x + 4_500_000, a.y + 4_500_000) };
    scene(s, [f64::from(centre.x) / 1e6, f64::from(centre.y) / 1e6], points_per_mm);
    let alt = rune::Mods { alt: true, ..rune::Mods::default() };
    s.set_selection([id].into_iter().collect());
    s.ui.pointer = Some(screen(s, start));
    s.run(super::super::keymap::Action::Move);
    super::edit::moved(s, screen(s, start), alt);
    if pinned {
        for pin in [a, b] {
            let [point_x, point_y] = screen(s, pin);
            super::edit::primary(s, &rune::Drag::at_point(rune::Phase::Up, point_x, point_y, 0.0, 0.0, 1), alt);
        }
    }
    let point = screen(s, end);
    s.ui.pointer = Some(point);
    super::edit::moved(s, point, alt);
}

pub fn gap_scene(s: &mut State, gap: i32, axis: usize, points_per_mm: f64) {
    const ROW: V2 = V2::new(150_000_000, 20_000_000);
    const ASIDE: i32 = 8_000_000;
    s.set_view(View::Board);
    let Some(board) = s.board() else { return };
    let named = |name: &str| board.footprints.iter().find(|fp| fp.reference() == name).and_then(|fp| Some((fp.uuid, body(board, fp)?)));
    let (Some(low), Some(high), Some(moved)) = (named("R1"), named("R2"), named("R3")) else { return };
    let size = if axis == 0 { moved.1.hi.x - moved.1.lo.x } else { moved.1.hi.y - moved.1.lo.y };
    let at = |along: i32, across: i32| if axis == 0 { V2::new(ROW.x + along, ROW.y + across) } else { V2::new(ROW.x + across, ROW.y + along) };
    let places = [(low, at(-(size + gap), 0)), (high, at(size + gap, 0)), (moved, at(0, ASIDE))];
    for ((id, extent), centre) in places {
        let by = centre - V2::new(extent.lo.x / 2 + extent.hi.x / 2, extent.lo.y / 2 + extent.hi.y / 2);
        s.run_command("item.move", serde_json::json!({ "ids": [id.to_string()], "dx": by.x, "dy": by.y }));
    }
    s.canvases[BOARD].set_viewport([1440.0, 900.0]);
    s.canvases[BOARD].jump_to(([f64::from(ROW.x), f64::from(ROW.y)], points_per_mm * 1e-6));
    let Some(from) = s.board().and_then(|board| board.footprints.iter().find(|fp| fp.uuid == moved.0)).map(|fp| fp.pos) else { return };
    s.set_selection([moved.0].into_iter().collect());
    s.ui.pointer = Some(screen(s, from));
    s.run(super::super::keymap::Action::Move);
    let point = screen(s, from - at(0, ASIDE) + at(0, 0));
    s.ui.pointer = Some(point);
    super::edit::moved(s, point, rune::Mods::default());
}

pub fn overlay(s: &State, guided: &Guided) -> Vec<El> {
    if guided.lines.is_empty() && guided.gaps.is_empty() && guided.slanted == Slanted::default() {
        return Vec::new();
    }
    let color = s.theme.c.guide;
    let mut bands = Shape::new();
    let mut strokes: Vec<([f32; 2], [f32; 2])> = Vec::new();
    let mut ticked = |from: [f32; 2], to: [f32; 2]| {
        let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
        let length = dx.hypot(dy);
        if length == 0.0 {
            return;
        }
        strokes.push((from, to));
        let (side_x, side_y) = (-dy / length * TICK, dx / length * TICK);
        for end in [from, to] {
            strokes.push(([end[0] - side_x, end[1] - side_y], [end[0] + side_x, end[1] + side_y]));
        }
    };
    let mut labels = Vec::new();
    let mut labelled = [false; 2];
    let mut label = |from: [f32; 2], to: [f32; 2], axis: usize, length: i64, pitch: Option<i64>| {
        if labelled[axis] || (to[0] - from[0]).hypot(to[1] - from[1]) < SMALLEST_GAP {
            return;
        }
        let viewport = view_of(s).viewport().map(|v| v as f32);
        if (0..2).any(|i| from[i].max(to[i]) < 0.0 || from[i].min(to[i]) > viewport[i]) {
            return;
        }
        labelled[axis] = true;
        let middle = [0, 1].map(|i| (from[i].clamp(0.0, viewport[i]) + to[i].clamp(0.0, viewport[i])) / 2.0);
        let said = |word: &str, value: i64| format!("{word} {}", compact_length(value, s.doc.cursor.units));
        let lines: Vec<String> = std::iter::once(said("Gap", length)).chain(pitch.map(|pitch| said("Pitch", pitch))).collect();
        let vertical = (to[1] - from[1]).abs() > (to[0] - from[0]).abs();
        labels.push(length_pill(s, format!("guide-gap-{axis}"), middle, vertical, lines));
    };
    let mut best: [Option<i32>; 2] = [None; 2];
    let decided = |axis: usize| guided.gaps.iter().any(|gap| gap.axis == axis);
    for line in guided.lines.iter().filter(|line| *best[line.axis].get_or_insert(line.at) == line.at && !decided(line.axis)) {
        let [from, to] = line.span.map(|n| screen(s, if line.axis == 0 { V2::new(line.at, n) } else { V2::new(n, line.at) }));
        ticked(from, to);
        if guided.gaps.is_empty() {
            label(from, to, 1 - line.axis, i64::from(line.span[1]) - i64::from(line.span[0]), None);
        }
    }
    for gap in &guided.gaps {
        let (from, to) = gap_ends(s, gap);
        if (to[0] - from[0]).hypot(to[1] - from[1]) < SMALLEST_GAP {
            continue;
        }
        let corner = |along: i32, across: i32| screen(s, if gap.axis == 0 { V2::new(along, across) } else { V2::new(across, along) });
        let [low, high] = gap.span;
        bands = bands.fill(vec![corner(gap.from, low), corner(gap.to, low), corner(gap.to, high), corner(gap.from, high)], color.alpha(BAND));
        ticked(from, to);
        label(from, to, gap.axis, i64::from(gap.to) - i64::from(gap.from), Some(i64::from(gap.pitch)));
    }
    let casing = s.theme.c.ground;
    let under = strokes.iter().fold(bands, |shape, &(a, b)| shape.line(a, b, CASING, LineCap::Round, casing));
    let shape = strokes.iter().fold(under, |shape, &(a, b)| shape.line(a, b, LINE, LineCap::Butt, color));
    let (shape, pills) = slants::paint(s, &guided.slanted, shape);
    let mut out = vec![canvas(shape).key("smart-guides").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).transition(motion::at_once())];
    out.extend(labels);
    out.extend(pills);
    out
}

fn length_pill(s: &State, key: String, at: [f32; 2], vertical: bool, lines: Vec<String>) -> El {
    let glyphs = lines.iter().map(|line| line.chars().count()).max().unwrap_or(0);
    let rows = lines.len();
    let c = &s.theme.c;
    let holder = centred_on(s, at, &key, vertical, glyphs, rows);
    let pill = col()
        .key(key)
        .px(crate::theme::step::S1H)
        .py(crate::theme::step::HALF)
        .radius(radius::KEYCAP)
        .fill(c.ground)
        .transition(motion::at_once())
        .instant_changes()
        .children(lines.into_iter().enumerate().map(|(k, line)| text(line).font(ty::BODY_STRONG.features("'tnum' 1")).color(if k == 0 { c.ink } else { c.ink_muted })));
    holder.child(pill)
}

fn centred_on(s: &State, [x, y]: [f32; 2], key: &str, vertical: bool, glyphs: usize, rows: usize) -> El {
    let [width, height] = view_of(s).viewport();
    let floor = height as f32 - crate::shell::frame::ABOVE_PALETTE;
    let [room_x, room_y] = [LABEL_ROOM[0].min(width as f32), LABEL_ROOM[1] + (rows.max(1) - 1) as f32 * LABEL_LINE];
    let wide = (glyphs as f32 * 7.2 + 16.0).min(room_x);
    let left = |x: f32| x.clamp(0.0, width as f32 - room_x).round();
    let top = |y: f32| y.clamp(0.0, (floor - room_y).max(0.0)).round();
    let holder = row().key(format!("{key}-room")).transition(motion::at_once()).instant_changes();
    if !vertical {
        let below = y + TICK + 4.0;
        let y = if below + room_y <= floor { below } else { y - TICK - 4.0 - room_y };
        holder.pin(Some(left(x - room_x / 2.0)), Some(top(y)), None, None).w(room_x).justify_center()
    } else {
        let top = top(y - room_y / 2.0);
        let right = x + TICK + 4.0;
        if right + wide <= width as f32 {
            holder.pin(Some(right.round()), Some(top), None, None).max_w((width as f32 - right).max(0.0)).h(room_y).items_center()
        } else {
            holder.pin(Some(left(x - TICK - 4.0 - room_x)), Some(top), None, None).w(room_x).h(room_y).items_center().justify_end()
        }
    }
}

fn gap_ends(s: &State, gap: &Gap) -> ([f32; 2], [f32; 2]) {
    let at = |along: i32| screen(s, if gap.axis == 0 { V2::new(along, gap.cross) } else { V2::new(gap.cross, along) });
    (at(gap.from), at(gap.to))
}
