use kelvin_engine::pcb::track::Track;

use super::*;

const GHOST: f32 = 0.32;
const GHOST_CORE: f32 = 1.5;

fn color(s: &State, item: &PreviewItem, alpha: f32) -> Color {
    if item.collision {
        return s.theme.c.warning;
    }
    let c = match item.shape {
        PreviewShape::Via { .. } => s.theme.c.ink_muted,
        PreviewShape::Chain { .. } | PreviewShape::Solid { .. } => s.layer_color(LayerId(item.layer.0 as u8)),
    };
    Color { a: alpha, ..c }
}

fn circle(center: [f32; 2], radius: f32) -> Vec<[f32; 2]> {
    (0..32)
        .map(|k| {
            let a = k as f32 / 32.0 * std::f32::consts::TAU;
            [center[0] + radius * a.cos(), center[1] + radius * a.sin()]
        })
        .collect()
}

fn quiet(s: &State, item: &PreviewItem) -> Shape {
    let scale = super::super::canvas(s).points_per_nm as f32;
    let to_screen = |p: V2| screen(s, editor(s).mirror(s, p));
    match &item.shape {
        PreviewShape::Chain { points, width } => {
            let points: Vec<[f32; 2]> = points.iter().map(|&p| to_screen(p)).collect();
            let body = Shape::new().stroke_with(points.clone(), false, (*width as f32 * scale).max(1.0), LineCap::Round, color(s, item, GHOST));
            super::super::draw_marks::dashed(body, &points, false, GHOST_CORE, color(s, item, 1.0))
        }
        PreviewShape::Via { center, diameter, drill } => {
            let ring = (*diameter - *drill) as f32 / 2.0 * scale;
            let body = Shape::new().stroke_with(circle(to_screen(*center), (*diameter as f32 * scale - ring) / 2.0), true, ring.max(1.0), LineCap::Round, color(s, item, GHOST));
            body.stroke_with(circle(to_screen(*center), *diameter as f32 * scale / 2.0), true, GHOST_CORE, LineCap::Round, color(s, item, 1.0))
        }
        PreviewShape::Solid { .. } => Shape::new(),
    }
}

pub fn tour_rim(s: &State, centre: V2, radius: i64, key: &'static str) -> El {
    let scale = super::super::canvas(s).points_per_nm as f32;
    let ring = Shape::new().stroke_with(circle(screen(s, editor(s).mirror(s, centre)), radius as f32 * scale + 2.0), true, 2.0, LineCap::Round, s.theme.c.accent);
    canvas(ring).key(key).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
}

pub fn overlay(s: &State, r: &Route) -> Vec<El> {
    let to_screen = |p: V2| screen(s, editor(s).mirror(s, p));
    let mut out = super::super::courtyard::overlay(s, &r.shades);
    out.extend(super::super::inline_drag::overlay(s, &r.dynamic_ratsnest));
    out.extend(grid::guides(s, &r.snapper));
    let disc = r.cursor.filter(|_| s.tour.is_some()).and_then(|(at, _)| s.tour_disc_at(at));
    match (r.cursor, disc) {
        (Some(_), Some((centre, radius))) => out.push(tour_rim(s, centre, radius, "tour-rim")),
        (Some((_, Some(anchor))), _) => out.push(grid::marker(s, anchor)),
        _ => {}
    }
    if let Some(start) = r.start.filter(|_| r.routing && !r.dragging && s.tour.is_none()) {
        out.push(super::super::draw_marks::start_mark(s, to_screen(start)));
    }
    let routing = r.routing && !r.dragging;
    if routing {
        out.extend(route_hud::halos(s, &r.hud));
    }
    let drawn = r.ghost.items.iter().filter(|_| routing);
    out.extend(drawn.enumerate().map(|(k, item)| canvas(quiet(s, item)).key(format!("ghost{k}")).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))));
    out.extend(marks(s, r.bridge.iter().flat_map(|bridge| &bridge.items).chain(&r.preview.items)));
    if let Some((cursor, _)) = r.cursor.filter(|_| routing) {
        out.extend(route_hud::card(s, &r.hud, r.blocked(), cursor, &r.preview.items, &r.ghost.items));
    }
    out
}

pub fn track_item(track: &Track, max_error: i32) -> PreviewItem {
    PreviewItem { shape: PreviewShape::Chain { points: measure::points_of(track, max_error), width: track.width }, net: track.net, layer: track.layer, clearance: 0, head: false, collision: false }
}

pub fn marks<'a>(s: &State, items: impl IntoIterator<Item = &'a PreviewItem>) -> Vec<El> {
    let c = &s.theme.c;
    let scale = super::super::canvas(s).points_per_nm as f32;
    let to_screen = |p: V2| screen(s, editor(s).mirror(s, p));
    let discs = s.tour_pad_discs();
    let mut out = Vec::new();
    for (k, item) in items.into_iter().enumerate() {
        let shows_clearance = item.clearance > 0;
        match &item.shape {
            PreviewShape::Chain { points, width } => {
                let trimmed = (!discs.is_empty()).then(|| crate::shell::tour::trim_into(points, &discs));
                let points: Vec<[f32; 2]> = trimmed.as_deref().unwrap_or(points).iter().map(|&p| to_screen(p)).collect();
                if points.len() < 2 {
                    continue;
                }
                let mut shape = Shape::new();
                if shows_clearance {
                    shape = shape.stroke(points.clone(), (*width + 2 * item.clearance) as f32 * scale, color(s, item, 0.2));
                }
                shape = shape.stroke_with(points, false, (*width as f32 * scale).max(1.0), LineCap::Round, color(s, item, 0.8));
                out.push(canvas(shape).key(format!("route{k}")).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));
            }
            PreviewShape::Solid { outlines } => {
                let mut shape = Shape::new();
                for outline in outlines {
                    shape = shape.fill(outline.iter().map(|&p| to_screen(p)).collect::<Vec<_>>(), color(s, item, 0.8));
                }
                out.push(canvas(shape).key(format!("route{k}")).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));
            }
            PreviewShape::Via { center, diameter, drill } => {
                let p = to_screen(*center);
                let mut shape = Shape::new();
                if shows_clearance {
                    shape = shape.fill(circle(p, (*diameter / 2 + item.clearance) as f32 * scale), color(s, item, 0.2));
                }
                shape = shape.fill(circle(p, *diameter as f32 / 2.0 * scale), color(s, item, 0.8));
                shape = shape.fill(circle(p, *drill as f32 / 2.0 * scale), c.ground);
                out.push(canvas(shape).key(format!("route{k}")).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));
            }
        }
    }
    out
}
