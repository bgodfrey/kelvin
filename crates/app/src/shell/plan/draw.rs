// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/backplane/plan_view_item.cpp (ViewDraw,
// drawPlanBackdrop, drawOverview): the order in which the plan is drawn, the board behind it and the small picture of each layer.

use std::sync::Arc;

use kelvin_app::canvas::Canvas;
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::layer::PcbLayerId;
use kelvin_engine::pcb::plan::{BoardPlan, Layer, layer_chip};
use rune::El;

use super::look::{Look, layer_name, look, plane_color};
use super::paint::{BACKDROP, BAND, HEADER_DIM, HEADER_TEXT, OUTLINE, PART_EDGE, PART_FILL, PART_TEXT, Paint, Point, WHITE, ink, width_of};
use super::{PlanView, header, items};
use crate::shell::tools::board::mirror;
use crate::shell::{BOARD, State, View};

const COLUMN: f32 = 96.0;
const CHIP: f32 = 16.0;
const SPACE: f32 = 10.0;
const ROOM: f32 = 24.0;
const NARROW: f32 = 120.0;
const MOST_COLUMNS: usize = 4;

pub(super) struct Scene<'a> {
    pub s: &'a State,
    pub look: Arc<Look>,
    pub plan: &'a BoardPlan,
    pub layer: String,
    pub canvas: &'a Canvas,
    pub view: Option<&'a PlanView>,
}

impl Scene<'_> {
    pub fn at(&self, point: V2) -> Point {
        let point = mirror(self.s, point);
        self.canvas.screen_at([f64::from(point.x), f64::from(point.y)]).map(|side| side as f32)
    }

    pub fn path(&self, points: &[V2]) -> Vec<Point> {
        points.iter().map(|point| self.at(*point)).collect()
    }

    pub fn nm(&self, pixels: f64) -> f64 {
        pixels / self.canvas.points_per_nm
    }

    pub fn size(&self) -> Point {
        self.canvas.viewport().map(|side| side as f32)
    }

    pub fn selected(&self, id: &str) -> bool {
        self.view.is_some_and(|view| view.selected.contains(id))
    }

    pub fn hovered(&self, id: &str) -> bool {
        self.view.is_some_and(|view| view.hovered.as_deref() == Some(id))
    }
}

pub struct Panel {
    pub layer: String,
    pub at: Point,
    pub size: Point,
}

pub fn panels(s: &State, look: &Look) -> Vec<Panel> {
    let Some((_, board)) = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()).filter(|_| look.plan.layers.len() > 1) else { return Vec::new() };
    let (width, height) = (look.edges.width() as f32, look.edges.height() as f32);
    let [across, down] = s.canvases[BOARD].viewport().map(|side| side as f32);
    if width <= 0.0 || height <= 0.0 {
        return Vec::new();
    }
    let (aspect, most) = (height / width, down - ROOM);
    let count = look.plan.layers.len();
    let wide = |columns: usize| (COLUMN - (columns - 1) as f32 * SPACE) / columns as f32;
    let tall = |columns: usize| count.div_ceil(columns) as f32 * (wide(columns) * aspect + CHIP + SPACE);
    let columns = (1..=MOST_COLUMNS).find(|columns| tall(*columns) <= most).unwrap_or(MOST_COLUMNS);
    let panel = if tall(columns) > most { (most / count.div_ceil(columns) as f32 - CHIP - SPACE) / aspect } else { wide(columns) };
    let copper = board.enabled_layers.cu_stack();
    let mut layers: Vec<&Layer> = look.plan.layers.iter().collect();
    layers.sort_by_key(|layer| copper.iter().position(|copper| copper.standard_name() == layer.layer).unwrap_or(copper.len()));
    let first = [across - COLUMN - 14.0, 12.0];
    let place = |(index, layer): (usize, &Layer)| Panel {
        layer: layer.layer.clone(),
        at: [first[0] + (index % columns) as f32 * (panel + SPACE), first[1] + (index / columns) as f32 * (panel * aspect + CHIP + SPACE)],
        size: [panel, panel * aspect + CHIP],
    };
    layers.into_iter().enumerate().map(place).collect()
}

fn overview(scene: &Scene, paint: &mut Paint) {
    let panels = panels(scene.s, &scene.look);
    let (Some(first), Some((_, board))) = (panels.first(), scene.s.engine.as_ref().and_then(|engine| engine.design().board.as_ref())) else { return };
    let edges = scene.look.edges;
    paint.block([first.at[0] - SPACE, 0.0], scene.size(), ink(BAND, 1.0));
    for panel in &panels {
        let [left, top] = [panel.at[0], panel.at[1] + CHIP];
        let [width, height] = [panel.size[0], panel.size[1] - CHIP];
        let scale = width / edges.width() as f32;
        let put = |point: &V2| {
            let across = (f64::from(point.x) - f64::from(edges.origin().x)) as f32 * scale;
            let across = if scene.s.appearance.flipped { width - across } else { across };
            [left + across, top + (f64::from(point.y) - f64::from(edges.origin().y)) as f32 * scale]
        };
        let kept = |[x, y]: Point| [x.clamp(left, left + width), y.clamp(top, top + height)];
        let active = panel.layer == scene.layer;
        let (low, high) = ([left - 4.0, top - 4.0], [left + width + 4.0, top + height + 4.0]);
        paint.block(low, high, ink(BACKDROP, 1.0));
        paint.frame(low, high, if active { 1.6 } else { 1.0 }, if active { ink(WHITE, 1.0) } else { ink(PART_EDGE, 0.6) });

        let power = scene.plan.layers.iter().any(|layer| layer.layer == panel.layer && layer.role == "power");
        let chip = board.enabled_layers.cu_stack().into_iter().find(|layer| layer.standard_name() == panel.layer).map(|layer| layer_chip(board, layer)).unwrap_or_default();
        let role = if power { "PWR" } else { "SIG" };
        let words = if width < NARROW { format!("{} {role}", chip.split(' ').next().unwrap_or_default()) } else { format!("{chip} \u{b7} {role}") };
        paint.text(&words, [panel.at[0], panel.at[1] + 6.0], if width < NARROW { 9.0 } else { 10.0 }, ink(if active { HEADER_TEXT } else { HEADER_DIM }, 1.0), active);

        for plane in scene.plan.planes.iter().filter(|plane| plane.layer == panel.layer) {
            if let Some(ring) = plane.outline.first().filter(|ring| ring.len() >= 3) {
                paint.fill(ring.iter().map(|point| kept(put(point))).collect(), ink(plane_color(plane), 0.85));
            }
        }
        for corridor in scene.plan.corridors.iter().filter(|corridor| corridor.layer == panel.layer && corridor.path.len() >= 2) {
            let wide = (corridor.width as f32 * scale).max(3.0);
            paint.stroke(corridor.path.iter().map(put).collect(), false, wide, ink(scene.look.corridor_color(corridor), 0.95));
        }
        for ring in &scene.look.outline {
            paint.stroke(ring.iter().map(put).collect(), true, 1.0, ink(OUTLINE, 0.8));
        }
    }
}

fn backdrop(scene: &Scene, paint: &mut Paint) {
    paint.block([0.0, 0.0], scene.size(), ink(BACKDROP, 1.0));
    for ring in scene.look.outline.iter().chain(&scene.look.holes) {
        paint.stroke(scene.path(ring), true, 1.6, ink(OUTLINE, 0.95));
    }
    let corners = |part: &super::look::Part| {
        let (a, b) = (scene.at(part.bounds.origin()), scene.at(part.bounds.end()));
        ([a[0].min(b[0]), a[1].min(b[1])], [a[0].max(b[0]), a[1].max(b[1])])
    };
    for part in &scene.look.parts {
        let (low, high) = corners(part);
        paint.block(low, high, ink(PART_FILL, 0.35));
        if part.done > 0.0 {
            let filled = high[1] - (high[1] - low[1]) * part.done as f32;
            paint.block([low[0], filled], high, ink(PART_EDGE, if part.done >= 1.0 { 0.75 } else { 0.45 }));
        }
        if part.rings.is_empty() {
            paint.frame(low, high, 1.0, ink(PART_EDGE, 0.85));
        }
        for ring in &part.rings {
            paint.stroke(scene.path(ring), true, 1.0, ink(PART_EDGE, 0.85));
        }
    }
    let mut placed: Vec<(Point, Point)> = Vec::new();
    for part in &scene.look.parts {
        let (low, high) = corners(part);
        let (wide, tall) = (high[0] - low[0], high[1] - low[1]);
        let size = (wide.min(tall) * 0.28).clamp(7.0, 15.0);
        if size * 0.4 * part.reference.len() as f32 > wide || size > tall * 0.9 {
            continue;
        }
        let words = width_of(&part.reference, size, false);
        let middle = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0];
        let (from, to) = ([middle[0] - words / 2.0, middle[1] - size * 0.6], [middle[0] + words / 2.0, middle[1] + size * 0.6]);
        let clash = placed.iter().any(|(a, b)| from[0] < b[0] && a[0] < to[0] && from[1] < b[1] && a[1] < to[1]);
        if words > wide * 1.05 || clash {
            continue;
        }
        placed.push((from, to));
        paint.centred(&part.reference, middle, size, ink(PART_TEXT, 0.95), false);
    }
}

pub fn overlay(s: &State) -> Vec<El> {
    let view = super::view(s);
    if s.ui.view != View::Board || (view.is_none() && !super::shown(s)) {
        return Vec::new();
    }
    let Some(look) = look(s) else { return Vec::new() };
    if view.is_none() && look.plan.is_empty() {
        return Vec::new();
    }
    let kept = Arc::clone(&look.plan);
    let plan = view.and_then(|view| view.preview()).unwrap_or(&kept);
    let scene = Scene { s, plan, layer: layer_name(s), canvas: &s.canvases[BOARD], view, look };
    let mut paint = Paint::default();
    if view.is_some() {
        backdrop(&scene, &mut paint);
    }
    items::planes(&scene, &mut paint);
    items::corridors(&scene, &mut paint);
    items::draft(&scene, &mut paint);
    items::notes(&scene, &mut paint);
    if view.is_some() {
        header::header(&scene, &mut paint);
        overview(&scene, &mut paint);
    } else {
        header::tag(&mut paint);
    }
    paint.done()
}

pub fn copper_named(s: &State, name: &str) -> Option<PcbLayerId> {
    let (_, board) = s.engine.as_ref()?.design().board.as_ref()?;
    board.enabled_layers.cu_stack().into_iter().find(|layer| layer.standard_name() == name)
}
