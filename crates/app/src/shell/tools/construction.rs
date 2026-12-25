// Port of KiCad 10.0.8 pcbnew/tools/pcb_grid_helper.cpp (AddConstructionItems: the geometry of a batch, the proposal by hover) and
// common/preview_items/construction_geom.cpp (the dashed drawing of the construction geometry).

use std::sync::OnceLock;
use std::time::Instant;

use kelvin_engine::action::construction_manager::{ConstructionItem, ConstructionItemBatch};
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::layer::PcbLayerId;
use kelvin_engine::pcb::shape::{EdaShape, ShapeType};
use kelvin_engine::properties::ItemRef;
use rune::{Color, LineCap, Shape};
use serde_json::{Value, json};

use super::super::State;
use super::draw_marks;
use super::grid::Snapper;
use super::{board, canvas, screen};

const CIRCLE_STEPS: usize = 96;

fn reach(s: &State) -> f32 {
    let [width, height] = canvas(s).viewport();
    (f64::from(width) * f64::from(width) + f64::from(height) * f64::from(height)).sqrt() as f32
}

pub fn now_ms() -> u64 {
    static STARTED: OnceLock<Instant> = OnceLock::new();
    STARTED.get_or_init(Instant::now).elapsed().as_millis() as u64
}

pub fn temporary_batch(ids: &[Kiid]) -> ConstructionItemBatch {
    ids.iter().map(|&item| ConstructionItem { item, extension_only: true }).collect()
}

pub fn hover_batch(s: &State, at: V2, keep: &dyn Fn(Kiid) -> bool) -> ConstructionItemBatch {
    let Some(host) = board::host(s) else { return Vec::new() };
    let (pcb, b) = (host.pcb, host.board);
    let active = PcbLayerId(i32::from(s.doc.active_layer.0));
    let all_layers = s.snap_all_layers();
    let accepted = |handle| pcb.item_of(handle).and_then(board::engine_item).filter(|item| keep(host.top(*item).uuid(b)) && (all_layers || item.is_on_layer(b, active)));
    let first = s.canvases[host.canvas].scene.first_hit(at, 0, &|handle| accepted(handle).is_some());
    let ids: Vec<Kiid> = first.and_then(accepted).map(|item| item.uuid(b)).into_iter().collect();
    temporary_batch(&ids)
}

fn ray(shape: Shape, from: V2, toward: V2, width: f32, color: Color, s: &State) -> Shape {
    let (a, b) = (screen(s, board::mirror(s, from)), screen(s, board::mirror(s, toward)));
    let length = (b[0] - a[0]).hypot(b[1] - a[1]);
    if length == 0.0 {
        return shape;
    }
    let far = [a[0] + (b[0] - a[0]) / length * reach(s), a[1] + (b[1] - a[1]) / length * reach(s)];
    draw_marks::dashed(shape, &[a, far], false, width, color)
}

fn arc_points(center: V2, radius: f64, from: f64, sweep: f64, s: &State) -> Vec<[f32; 2]> {
    (0..=CIRCLE_STEPS)
        .map(|k| {
            let angle = from + sweep * k as f64 / CIRCLE_STEPS as f64;
            let world = V2::new((f64::from(center.x) + radius * angle.cos()).round() as i32, (f64::from(center.y) + radius * angle.sin()).round() as i32);
            screen(s, board::mirror(s, world))
        })
        .collect()
}

fn cross(s: &State, at: V2, color: Color, shape: Shape) -> Shape {
    let [px, py] = screen(s, board::mirror(s, at));
    let shape = shape.line([px - 5.0, py], [px + 5.0, py], 1.0, LineCap::Butt, color);
    shape.line([px, py - 5.0], [px, py + 5.0], 1.0, LineCap::Butt, color)
}

struct Geometry {
    kind: ShapeType,
    start: V2,
    end: V2,
    center: V2,
    mid: V2,
    radius: f64,
}

fn geometry_of(s: &State, host: &board::Host, entry: &ConstructionItem, clones: &[(Kiid, Value)]) -> Option<Geometry> {
    if let Some((_, geometry)) = clones.iter().find(|(id, _)| *id == entry.item) {
        let point = |name: &str| Some(V2::new(i32::try_from(geometry[name][0].as_i64()?).ok()?, i32::try_from(geometry[name][1].as_i64()?).ok()?));
        let kind = match geometry["kind"].as_str()? {
            "segment" => ShapeType::Segment,
            "arc" => ShapeType::Arc,
            "circle" => ShapeType::Circle,
            _ => ShapeType::Rectangle,
        };
        let (start, center) = (point("start")?, point("center")?);
        return Some(Geometry { kind, start, end: point("end")?, center, mid: point("mid")?, radius: f64::from(center.x - start.x).hypot(f64::from(center.y - start.y)) });
    }
    let b = host.board;
    let found = board::item_by_uuid(s, host, &entry.item)?;
    let ItemRef::PcbShape(item) = found.view(b) else { return None };
    let drawing = &item.base;
    let arc = drawing.shape == ShapeType::Arc;
    let center = match drawing.shape {
        ShapeType::Arc => drawing.arc_center,
        ShapeType::Rectangle => V2::new(drawing.start.x + (drawing.end.x - drawing.start.x) / 2, drawing.start.y + (drawing.end.y - drawing.start.y) / 2),
        _ => drawing.start,
    };
    Some(Geometry { kind: drawing.shape, start: drawing.start, end: drawing.end, center, mid: if arc { drawing.arc_mid() } else { drawing.start }, radius: if arc { f64::from(drawing.radius()) } else { 0.0 } })
}

pub fn clone_geometry(shape: &EdaShape) -> Option<Value> {
    let kind = match shape.shape {
        ShapeType::Segment => "segment",
        ShapeType::Arc => "arc",
        ShapeType::Circle => "circle",
        ShapeType::Rectangle => "rectangle",
        _ => return None,
    };
    let (start, end) = (shape.start, shape.end);
    let arc = shape.shape == ShapeType::Arc;
    let center = match shape.shape {
        ShapeType::Arc => shape.arc_center,
        ShapeType::Rectangle => V2::new(start.x + (end.x - start.x) / 2, start.y + (end.y - start.y) / 2),
        _ => start,
    };
    let mid = if arc { shape.arc_mid() } else { start };
    Some(json!({ "kind": kind, "start": [start.x, start.y], "end": [end.x, end.y], "center": [center.x, center.y], "mid": [mid.x, mid.y] }))
}

pub fn draw(s: &State, items: &[ConstructionItem], clones: &[(Kiid, Value)], mut shape: Shape, color: Color) -> Shape {
    let color = Color { a: color.a * 0.35, ..color };
    let Some(host) = board::host(s) else { return shape };
    for entry in items {
        let Some(found) = geometry_of(s, &host, entry, clones) else { continue };
        let (start, end, center, radius) = (found.start, found.end, found.center, found.radius);
        match found.kind {
            ShapeType::Segment if entry.extension_only => {
                let along = end - start;
                shape = ray(shape, start, start - along, 1.0, color, s);
                shape = ray(shape, end, end + along, 1.0, color, s);
            }
            ShapeType::Segment => {
                shape = ray(shape, start, end, 1.0, color, s);
                shape = ray(shape, end, start, 1.0, color, s);
            }
            ShapeType::Arc => {
                let angle_of = |p: V2| f64::from(p.y - center.y).atan2(f64::from(p.x - center.x));
                let mid = found.mid;
                let (to_mid, to_start) = (V2::new(mid.x - center.x, mid.y - center.y), V2::new(start.x - center.x, start.y - center.y));
                let direction = if i64::from(to_start.x) * i64::from(to_mid.y) - i64::from(to_start.y) * i64::from(to_mid.x) > 0 { 1.0 } else { -1.0 };
                let sweep = if entry.extension_only {
                    let rest = ((angle_of(start) - angle_of(end)) * direction).rem_euclid(std::f64::consts::TAU);
                    rest * direction
                } else {
                    std::f64::consts::TAU * direction
                };
                let from = if entry.extension_only { angle_of(end) } else { angle_of(start) };
                shape = draw_marks::dashed(shape, &arc_points(center, radius, from, sweep, s), false, 1.0, color);
                shape = cross(s, center, color, shape);
            }
            ShapeType::Circle => shape = cross(s, start, color, shape),
            ShapeType::Rectangle => shape = cross(s, center, color, shape),
            _ => {}
        }
    }
    shape
}

pub fn propose_clone(s: &State, id: Kiid, snapper: &mut Snapper) {
    if !s.ui.advanced.enable_extension_snaps {
        return;
    }
    let Some(host) = board::host(s) else { return };
    let Some(found) = board::item_by_uuid(s, &host, &id) else { return };
    let ItemRef::PcbShape(item) = found.view(host.board) else { return };
    let Some(geometry) = clone_geometry(&item.base) else { return };
    let clone = Kiid::random();
    if matches!(item.base.shape, ShapeType::Segment | ShapeType::Arc) {
        snapper.references.extend([item.base.start, item.base.end].map(|point| board::mirror(s, point)));
    }
    snapper.clones.push((clone, geometry));
    snapper.construction.propose_construction_items(vec![ConstructionItem { item: clone, extension_only: false }], true, now_ms());
}
