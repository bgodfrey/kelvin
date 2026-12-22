// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/backplane/plan_view_item.cpp (drawPlanes, labelSpot,
// drawCorridors, Ordinal, drawNotesAndAudit): the planes, corridors, notes and problems of the active layer.

use kelvin_engine::geom::V2;
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::pcb::plan::{Corridor, NOTE_GLYPH_PIXELS, NOTE_HEIGHT, Plane, Status, note_width};

use super::draw::Scene;
use super::look::plane_color;
use super::paint::{APPROVED, BACKDROP, INK, NOTE_FILL, PROBLEM, Paint, Point, REJECTED, VERIFIED, WARN, WHITE, band, brightened, chain, ink, midpoint, prefix, width_of};

const TEXT: f32 = 12.0;
const NARROWEST: f64 = 12.0;
const DRAFT: i32 = 1_500_000;
const LONGEST: usize = 48;

fn polygon(plane: &Plane) -> Option<ShapePolySet> {
    let outer = plane.outline.first().filter(|ring| ring.len() >= 3)?;
    let mut polygon = ShapePolySet::new();
    let closed = |ring: &[V2]| {
        let mut chain = chain(ring);
        chain.set_closed(true);
        chain
    };
    polygon.add_outline(&closed(outer));
    for hole in &plane.outline[1..] {
        polygon.add_hole(&closed(hole), -1);
    }
    Some(polygon)
}

fn fill(scene: &Scene, paint: &mut Paint, polygon: &ShapePolySet, color: rune::Color) {
    let mut whole = polygon.clone();
    whole.fracture(false);
    for index in 0..whole.outline_count() {
        paint.fill(scene.path(whole.coutline(index).cpoints()), color);
    }
}

fn edges(scene: &Scene, paint: &mut Paint, polygon: &ShapePolySet, dashed: bool, width: f32, color: rune::Color) {
    for index in 0..polygon.outline_count() {
        paint.edge(scene.path(polygon.coutline(index).cpoints()), dashed, width, color);
    }
}

fn label_spot(scene: &Scene, polygon: &ShapePolySet, [width, height]: [f32; 2]) -> V2 {
    let bounds = polygon.bbox(0);
    let (wide, tall) = (scene.nm(f64::from(width)) as i32, scene.nm(f64::from(height)) as i32);
    let covered = |at: V2| {
        let label = Box2I::from_size(V2::new(at.x - wide / 2, at.y - tall / 2), V2::new(wide, tall));
        scene.look.parts.iter().filter(|part| part.bounds.intersects(&label)).count()
    };
    let inside = |at: V2| polygon.contains(at, -1, 0, false);
    let centre = bounds.centre();
    let grid = (1..6).flat_map(|down| (1..6).map(move |across| (across, down)));
    let place = |(across, down): (i64, i64)| V2::new((i64::from(bounds.origin().x) + bounds.width() * across / 6) as i32, (i64::from(bounds.origin().y) + bounds.height() * down / 6) as i32);
    std::iter::once(centre).chain(grid.map(place)).filter(|at| inside(*at)).min_by_key(|at| covered(*at)).unwrap_or(centre)
}

struct Marks {
    status: Status,
    edited: bool,
    locked: bool,
    problems: usize,
}

impl Marks {
    fn checks(&self) -> usize {
        match self.status {
            Status::Verified => 2,
            Status::Approved | Status::Routing | Status::Routed => 1,
            _ => 0,
        }
    }

    fn width(&self, size: f32) -> f32 {
        let marks = self.checks() + usize::from(self.edited) + usize::from(self.locked);
        let counted = if self.problems > 0 { size * 1.3 + width_of(&self.problems.to_string(), TEXT, true) } else { 0.0 };
        marks as f32 * size + counted
    }

    fn draw(&self, paint: &mut Paint, [mut x, y]: Point, size: f32) {
        x += size / 2.0;
        let color = if self.status == Status::Verified { ink(VERIFIED, 1.0) } else { ink(WHITE, 0.95) };
        for _ in 0..self.checks() {
            paint.check([x, y], size, color);
            x += if self.status == Status::Verified { size * 0.55 } else { size };
        }
        if self.status == Status::Verified {
            x += size * 0.9;
        }
        if self.edited {
            paint.pencil([x, y], size * 0.9, ink(WHITE, 0.9));
            x += size;
        }
        if self.locked {
            paint.lock([x, y], size * 0.9, ink(WHITE, 0.9));
            x += size;
        }
        if self.problems > 0 {
            x += size * 0.3;
            paint.warning([x, y], size);
            paint.text(&self.problems.to_string(), [x + size * 0.6, y], TEXT, ink(PROBLEM, 1.0), true);
        }
    }
}

fn plane(scene: &Scene, paint: &mut Paint, plane: &Plane, shown: &ShapePolySet) {
    let color = if plane.status == Status::Rejected { REJECTED } else { plane_color(plane) };
    let selected = scene.selected(&plane.id);
    let problems = scene.look.progress.items.get(&plane.id).map_or(0, |item| item.problem_count());
    let base = if scene.view.is_some() { 0.92 } else { 0.42 };
    let part = match plane.status {
        Status::Proposed => 0.7,
        Status::Routed | Status::Verified => 0.35,
        _ => 1.0,
    };
    fill(scene, paint, shown, ink(color, base * part));
    let (width, edge) = match (selected, problems) {
        (true, _) => (2.5, ink(WHITE, 1.0)),
        (_, 1..) => (2.0, ink(PROBLEM, 1.0)),
        _ if plane.status == Status::Verified => (1.0, ink(VERIFIED, 1.0)),
        _ => (1.0, ink(brightened(color, 0.3), 0.95)),
    };
    edges(scene, paint, shown, plane.status == Status::Proposed && !plane.edited && !selected, width, edge);
    if selected || scene.hovered(&plane.id) {
        for [x, y] in scene.path(&plane.outline[0]) {
            paint.block([x - 3.0, y - 3.0], [x + 3.0, y + 3.0], ink(WHITE, 1.0));
        }
    }
    let bounds = shown.bbox(0);
    if (bounds.width().min(bounds.height()) as f64) <= scene.nm(40.0) {
        return;
    }
    let words = width_of(&plane.net, TEXT, true);
    let pill = [words + TEXT, TEXT * 1.5];
    let at = scene.at(label_spot(scene, shown, pill));
    paint.pill(at, pill, ink(BACKDROP, 0.85), ink(brightened(color, 0.35), 1.0), 1.0);
    paint.centred(&plane.net, at, TEXT, ink(WHITE, 0.95), true);
    let marks = Marks { status: plane.status, edited: plane.edited, locked: plane.locked, problems };
    marks.draw(paint, [at[0] + pill[0] / 2.0 + 2.0, at[1]], TEXT);
}

pub fn planes(scene: &Scene, paint: &mut Paint) {
    let mut planes: Vec<&Plane> = scene.plan.planes.iter().filter(|plane| plane.layer == scene.layer).collect();
    planes.sort_by_key(|plane| std::cmp::Reverse(plane.priority));
    let (mut taken, mut twice) = (ShapePolySet::new(), ShapePolySet::new());
    let mut shown = Vec::new();
    for item in planes {
        let Some(whole) = polygon(item) else { continue };
        let mut own = whole.clone();
        if !taken.is_empty() {
            let mut both = whole.clone();
            both.boolean_intersection(&taken);
            if !both.is_empty() {
                twice.boolean_add(&both);
            }
            own.boolean_subtract(&taken);
        }
        taken.boolean_add(&whole);
        shown.push((item, own));
    }
    for (item, own) in shown.iter().rev().filter(|(_, own)| !own.is_empty()) {
        plane(scene, paint, item, own);
    }
    if !twice.is_empty() {
        overlap(scene, paint, &twice);
    }
    for split in scene.plan.splits.iter().filter(|split| split.layer == scene.layer) {
        paint.dashed(&scene.path(&split.path), false, 1.5, (6.0, 6.0), ink(WHITE, 0.9));
    }
}

fn overlap(scene: &Scene, paint: &mut Paint, twice: &ShapePolySet) {
    let bounds = twice.bbox(0);
    let (step, half) = (scene.nm(6.0), scene.nm(1.2));
    let (tall, top, bottom) = (bounds.height() as f64, bounds.origin().y, bounds.end().y);
    let mut stripes = ShapePolySet::new();
    let mut left = f64::from(bounds.origin().x) - tall;
    while left < f64::from(bounds.end().x) {
        let ring = [(left - half, bottom), (left + half, bottom), (left + half + tall, top), (left - half + tall, top)].map(|(x, y)| V2::new(x as i32, y));
        let mut stripe = chain(&ring);
        stripe.set_closed(true);
        stripes.add_outline(&stripe);
        left += step;
    }
    stripes.boolean_intersection(twice);
    fill(scene, paint, twice, ink(PROBLEM, 0.25));
    fill(scene, paint, &stripes, ink(PROBLEM, 0.9));
    edges(scene, paint, twice, false, 1.5, ink(PROBLEM, 1.0));
}

pub fn ordinal(order: i32) -> String {
    match order {
        1 => "1st".to_owned(),
        2 => "2nd".to_owned(),
        3 => "3rd".to_owned(),
        _ => format!("{order}th"),
    }
}

fn ties(scene: &Scene, paint: &mut Paint, corridor: &Corridor, color: [f32; 3]) {
    let (Some(first), Some(last), Some(group)) = (corridor.path.first(), corridor.path.last(), scene.plan.group(&corridor.group)) else { return };
    for net in &group.nets {
        for (parts, end) in [(&corridor.from, first), (&corridor.to, last)] {
            for pad in parts.iter().filter_map(|part| scene.look.pads.get(&(part.clone(), net.clone()))).flatten() {
                paint.line(scene.at(*end), scene.at(*pad), 0.8, ink(color, 0.55));
            }
        }
    }
}

fn holes(scene: &Scene, paint: &mut Paint, corridor: &Corridor, color: [f32; 3]) {
    let away = |from: V2, to: V2| f64::from(from.x - to.x).hypot(f64::from(from.y - to.y));
    let (first, last) = (corridor.path[0], corridor.path[corridor.path.len() - 1]);
    let end = |at: V2| if away(at, first) <= away(at, last) { first } else { last };
    for at in corridor.vias.iter().copied().chain(corridor.escapes.iter().map(|escape| escape.at)) {
        paint.line(scene.at(at), scene.at(end(at)), 1.0, ink(color, 0.7));
    }
    for via in &corridor.vias {
        let [x, y] = scene.at(*via);
        let diamond = vec![[x, y - 4.0], [x + 4.0, y], [x, y + 4.0], [x - 4.0, y]];
        paint.fill(diamond.clone(), ink(BACKDROP, 0.9));
        paint.stroke(diamond, true, 1.2, ink([0.95, 0.96, 0.96], 0.95));
    }
    for escape in &corridor.escapes {
        paint.disc(scene.at(escape.at), 4.0, ink(color, 0.95));
        paint.disc(scene.at(escape.at), 2.0, ink(BACKDROP, 0.9));
    }
}

fn label(scene: &Scene, paint: &mut Paint, corridor: &Corridor, color: [f32; 3]) {
    let item = scene.look.progress.items.get(&corridor.id);
    let problems = item.map_or(0, |item| item.problem_count());
    let group = scene.plan.group(&corridor.group);
    let nets = group.map_or(0, |group| group.nets.len());
    let mut words = match nets {
        _ if corridor.status == Status::Routing && corridor.total > 0 => format!("{}/{}", corridor.routed, corridor.total),
        0 => String::new(),
        1 => "1 net".to_owned(),
        _ => format!("{nets} nets"),
    };
    if corridor.order > 0 && !matches!(corridor.status, Status::Routed | Status::Verified) {
        words = format!("{words} \u{b7} {}", ordinal(corridor.order));
    }
    let middle = scene.at(midpoint(&corridor.path));
    let marks = Marks { status: corridor.status, edited: corridor.edited, locked: corridor.locked, problems };
    let (own, icon) = (width_of(&words, TEXT, true), TEXT * 1.05);
    let more = marks.width(icon);
    let gap = if own > 0.0 && more > 0.0 { TEXT * 0.3 } else { 0.0 };
    let wide = own + gap + more + TEXT;
    if own + more > 0.0 {
        let rim = if problems > 0 { ink(PROBLEM, 1.0) } else if corridor.status == Status::Verified { ink(VERIFIED, 1.0) } else { ink(color, 0.9) };
        paint.pill(middle, [wide, TEXT * 1.45], ink(BACKDROP, 0.88), rim, 1.2);
        let left = middle[0] - wide / 2.0 + TEXT / 2.0;
        paint.text(&words, [left, middle[1]], TEXT, ink(WHITE, 1.0), true);
        marks.draw(paint, [left + own + gap, middle[1]], icon);
    }
    if let Some(item) = item.filter(|_| problems > 0) {
        let why = shortened(&scene.look.problem(item), LONGEST);
        let wide_why = width_of(&why, TEXT * 0.85, false) + TEXT;
        let left = middle[0] + wide / 2.0 + TEXT * 0.4;
        paint.pill([left + wide_why / 2.0, middle[1]], [wide_why, TEXT * 1.3], ink(BACKDROP, 0.92), ink(PROBLEM, 0.6), 1.0);
        paint.text(&why, [left + TEXT / 2.0, middle[1]], TEXT * 0.85, ink(PROBLEM, 1.0), false);
    }
    if scene.selected(&corridor.id) || scene.hovered(&corridor.id) {
        let name = group.map_or(&corridor.id, |group| &group.name);
        let state = item.map_or(corridor.status.name(), |item| item.state);
        paint.centred(&format!("{name}  \u{b7}  {state}"), [middle[0], middle[1] - TEXT * 1.6], TEXT * 0.9, ink(WHITE, 0.95), false);
    }
}

pub fn shortened(words: &str, most: usize) -> String {
    if words.chars().count() <= most { words.to_owned() } else { words.chars().take(most - 1).chain(['\u{2026}']).collect() }
}

pub fn corridors(scene: &Scene, paint: &mut Paint) {
    let max_error = (scene.nm(0.5) as i32).max(2000);
    let mut corridors: Vec<&Corridor> = scene.plan.corridors.iter().filter(|corridor| corridor.layer == scene.layer).collect();
    corridors.sort_by_key(|corridor| corridor.order);
    for corridor in corridors {
        let color = if corridor.status == Status::Rejected { REJECTED } else { scene.look.corridor_color(corridor) };
        ties(scene, paint, corridor, color);
        let wide = corridor.width.max(scene.nm(NARROWEST) as i32);
        let shape = band(&corridor.path, wide, max_error);
        if shape.is_empty() {
            continue;
        }
        let selected = scene.selected(&corridor.id);
        let problems = scene.look.progress.items.get(&corridor.id).map_or(0, |item| item.problem_count());
        let copper = matches!(corridor.status, Status::Routed | Status::Verified);
        let solid = matches!(corridor.status, Status::Approved | Status::Routing);
        let strength = if copper { 0.0 } else if solid { 0.62 } else { 0.36 } + if scene.hovered(&corridor.id) { 0.1 } else { 0.0 };
        if strength > 0.0 {
            fill(scene, paint, &shape, ink(color, strength));
        }
        if corridor.status == Status::Routing && corridor.total > 0 {
            let done = prefix(&corridor.path, f64::from(corridor.routed) / f64::from(corridor.total));
            fill(scene, paint, &band(&done, wide, max_error), ink(brightened(color, 0.15), 0.92));
        }
        let (width, edge) = match corridor.status {
            _ if selected => (2.5, ink(WHITE, 1.0)),
            _ if problems > 0 => (2.0, ink(PROBLEM, 1.0)),
            Status::Verified => (2.0, ink(VERIFIED, 1.0)),
            Status::Routed => (1.0, ink(color, 0.9)),
            _ => (if corridor.locked { 2.0 } else { 1.3 }, ink(color, 0.9)),
        };
        edges(scene, paint, &shape, corridor.status == Status::Proposed && !corridor.edited && !selected && problems == 0, width, edge);
        if !copper {
            paint.stroke(scene.path(&corridor.path), false, 1.2, ink(color, 0.9));
        }
        holes(scene, paint, corridor, color);
        if selected {
            for [x, y] in scene.path(&corridor.path) {
                paint.block([x - 3.5, y - 3.5], [x + 3.5, y + 3.5], ink(color, 1.0));
                paint.frame([x - 3.5, y - 3.5], [x + 3.5, y + 3.5], 1.0, ink(WHITE, 1.0));
            }
        }
        label(scene, paint, corridor, color);
    }
}

pub fn draft(scene: &Scene, paint: &mut Paint) {
    let Some(draft) = scene.view.and_then(|view| view.draft.as_ref()) else { return };
    let mut path = draft.points.clone();
    path.extend(draft.to);
    if draft.plane && path.len() >= 2 {
        path.push(path[0]);
    }
    if let [only] = path[..] {
        path.push(V2::new(only.x + 1, only.y));
    }
    let wide = if draft.plane { scene.nm(2.0) as i32 } else { DRAFT };
    let shape = band(&path, wide, (scene.nm(0.5) as i32).max(2000));
    fill(scene, paint, &shape, ink(WHITE, 0.18));
    edges(scene, paint, &shape, false, 1.5, ink(WHITE, 0.9));
}

pub fn notes(scene: &Scene, paint: &mut Paint) {
    let size = NOTE_GLYPH_PIXELS as f32;
    for note in scene.plan.notes.iter().filter(|note| note.layer == "*" || note.layer == scene.layer) {
        let [x, y] = scene.at(note.at);
        let wide = note_width(&note.text, NOTE_GLYPH_PIXELS) as f32;
        let x = if scene.s.appearance.flipped { x - wide } else { x };
        let (low, high) = ([x, y], [x + wide, y + size * NOTE_HEIGHT as f32]);
        paint.block(low, high, ink(NOTE_FILL, 0.95));
        paint.frame(low, high, 1.0, if scene.selected(&note.id) { ink(WHITE, 1.0) } else { ink(NOTE_FILL.map(|part| part * 0.7), 0.95) });
        paint.text(&note.text, [x + size * 0.5, y + size * 0.85], size, ink(INK, 1.0), false);
    }
    for warning in scene.look.audit.warnings.iter().filter(|warning| warning.layer == scene.layer && warning.at != V2::ZERO) {
        let at = scene.at(warning.at);
        paint.disc(at, 7.6, ink(WHITE, 0.95));
        paint.disc(at, 6.4, ink(WARN, 1.0));
        paint.centred("!", at, size, ink(WHITE, 1.0), true);
    }
}

pub fn status_color(status: Status) -> [f32; 3] {
    match status {
        Status::Approved => APPROVED,
        Status::Rejected => WARN,
        _ => super::paint::WAITING,
    }
}
