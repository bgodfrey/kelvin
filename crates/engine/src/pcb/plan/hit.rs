// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/backplane/plan_tool.cpp (HitTest, HitOtherLayer,
// distToPath, zoomTo): the plan item under a click, and the part of the board that shows some plan items.

use std::cmp::Reverse;

use crate::geom::V2;
use crate::geom::seg::Seg;
use crate::geom::shape_line_chain::ShapeLineChain;

use super::{BoardPlan, Ids};

const REACH_PIXELS: f64 = 6.0;
pub const NOTE_GLYPH_PIXELS: f64 = 11.0;
const NOTE_ADVANCE: f64 = 0.62;
pub const NOTE_HEIGHT: f64 = 1.7;
const ROOM: i32 = 2_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub id: String,
    pub corner: Option<usize>,
}

pub fn note_width(text: &str, glyph: f64) -> f64 {
    glyph * NOTE_ADVANCE * text.len() as f64 + glyph
}

fn nearest_segment(at: V2, path: &[V2]) -> Option<(i32, usize)> {
    let distances = path.windows(2).enumerate().map(|(index, ends)| (Seg::new(ends[0], ends[1]).distance(at), index + 1));
    distances.min_by_key(|(distance, _)| *distance)
}

fn inside(at: V2, ring: &[V2]) -> bool {
    let mut chain = ShapeLineChain::new();
    for point in ring {
        chain.append(*point, false);
    }
    chain.set_closed(true);
    chain.point_inside(at, 0, false)
}

impl BoardPlan {
    pub fn hit(&self, at: V2, layer: &str, selected: &Ids, per_pixel: f64) -> Option<Hit> {
        let reach = REACH_PIXELS * per_pixel;
        let glyph = NOTE_GLYPH_PIXELS * per_pixel;
        let on_note = |origin: V2, text: &str| {
            let (dx, dy) = (f64::from(at.x) - f64::from(origin.x), f64::from(at.y) - f64::from(origin.y));
            dx >= 0.0 && dx <= note_width(text, glyph) && dy >= 0.0 && dy <= glyph * NOTE_HEIGHT
        };
        let whole = |id: &str| Some(Hit { id: id.to_owned(), corner: None });
        if let Some(note) = self.notes.iter().find(|note| (note.layer == "*" || note.layer == layer) && on_note(note.at, &note.text)) {
            return whole(&note.id);
        }
        let held = |id: &String, on: &str| on == layer && selected.contains(id);
        let paths = self.corridors.iter().filter(|item| held(&item.id, &item.layer)).map(|item| (&item.id, &item.path));
        let rings = self.planes.iter().filter(|item| held(&item.id, &item.layer)).filter_map(|item| Some((&item.id, item.outline.first()?)));
        for (id, points) in paths.chain(rings) {
            let corner = points.iter().position(|point| f64::from((*point - at).euclidean_norm()) <= reach);
            if corner.is_some() {
                return Some(Hit { id: id.clone(), corner });
            }
        }
        let mut corridors: Vec<_> = self.corridors.iter().filter(|item| item.layer == layer).collect();
        corridors.sort_by_key(|item| Reverse(item.order));
        let near = |distance: i32, width: i32| f64::from(distance) <= f64::from(width) / 2.0 + reach;
        if let Some(corridor) = corridors.into_iter().find(|item| nearest_segment(at, &item.path).is_some_and(|(distance, _)| near(distance, item.width))) {
            return whole(&corridor.id);
        }
        let mut planes: Vec<_> = self.planes.iter().filter(|item| item.layer == layer).collect();
        planes.sort_by_key(|item| Reverse(item.priority));
        planes.into_iter().find(|item| item.outline.first().is_some_and(|ring| inside(at, ring))).and_then(|plane| whole(&plane.id))
    }

    pub fn hit_other_layer(&self, at: V2, active: &str, selected: &Ids, per_pixel: f64) -> Option<(String, String)> {
        let mut layers: Vec<&str> = Vec::new();
        for layer in self.corridors.iter().map(|item| &item.layer).chain(self.planes.iter().map(|item| &item.layer)) {
            if layer != active && !layers.contains(&layer.as_str()) {
                layers.push(layer);
            }
        }
        let hits: Vec<_> = layers.into_iter().filter_map(|layer| Some((self.hit(at, layer, selected, per_pixel)?.id, layer.to_owned()))).collect();
        let corridor = hits.iter().find(|(id, _)| self.corridor(id).is_some());
        corridor.or_else(|| hits.iter().find(|(id, _)| self.plane(id).is_some())).cloned()
    }

    pub fn new_corner_at(&self, id: &str, at: V2) -> Option<usize> {
        nearest_segment(at, &self.corridor(id)?.path).map(|(_, before)| before)
    }

    pub fn window_on(&self, ids: &[String]) -> Option<(V2, V2)> {
        let mut points: Vec<V2> = Vec::new();
        let mut margin = 0;
        for id in ids {
            if let Some(corridor) = self.corridor(id) {
                points.extend(&corridor.path);
                margin = margin.max(corridor.width);
            } else if let Some(plane) = self.plane(id) {
                points.extend(plane.outline.first().into_iter().flatten());
            } else {
                points.extend(self.splits.iter().filter(|split| split.id == *id).flat_map(|split| &split.path));
                points.extend(self.notes.iter().filter(|note| note.id == *id).map(|note| note.at));
            }
        }
        let low = points.iter().copied().reduce(|a, b| V2::new(a.x.min(b.x), a.y.min(b.y)))?;
        let high = points.iter().copied().reduce(|a, b| V2::new(a.x.max(b.x), a.y.max(b.y)))?;
        let side = (high.x - low.x).max(high.y - low.y) + 2 * margin;
        let more = margin + side / 3 + ROOM;
        Some((V2::new(low.x - more, low.y - more), V2::new(high.x + more, high.y + more)))
    }
}
