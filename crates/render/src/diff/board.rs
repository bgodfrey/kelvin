use std::collections::{HashMap, HashSet};

use kelvin_engine::geom::V2;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::board_connected_item::fill_outlines_poly_set;
use kelvin_engine::pcb::zone::Zone;
use kelvin_engine::settings::layer_ids::*;
use kelvin_engine::vcs::diff::{Change, Diff, ItemKind, Status};

use super::{ghost, DiffColors, Overlay, Role};
use crate::pcb::layers::{is_clearance_layer, is_netname_layer, is_pad_copper_layer, is_via_copper_layer, is_copper_layer, is_zone_fill_layer};
use crate::pcb::paint::{paint_item, PaintState, Painter};
use crate::pcb::{mirror, BoardScene, HighContrastMode, Inputs, ItemId, Visibility};
use crate::scene::Shape;

#[derive(Clone, Copy, PartialEq)]
enum Class {
    Copper,
    Hole,
    Zone,
    Ink,
    Fab,
}

fn classify(layer: i32) -> Option<Class> {
    if is_netname_layer(layer) || is_clearance_layer(layer) {
        return None;
    }
    if is_zone_fill_layer(layer) {
        return Some(Class::Zone);
    }
    if is_copper_layer(layer) || is_pad_copper_layer(layer) || is_via_copper_layer(layer) {
        return Some(Class::Copper);
    }
    match layer {
        LAYER_VIA_HOLES | LAYER_PAD_PLATEDHOLES | LAYER_NON_PLATEDHOLES => Some(Class::Hole),
        LAYER_VIA_HOLEWALLS | LAYER_PAD_HOLEWALLS | LAYER_ANCHOR | LAYER_LOCKED_ITEM_SHADOW | LAYER_RATSNEST => None,
        F_MASK | B_MASK | F_PASTE | B_PASTE | F_ADHES | B_ADHES => None,
        F_FAB | B_FAB => Some(Class::Fab),
        _ => Some(Class::Ink),
    }
}

struct Index<'a> {
    board: &'a Board,
    inputs: &'a Inputs,
    items: HashMap<Kiid, ItemId>,
}

impl<'a> Index<'a> {
    fn new(board: &'a Board, inputs: &'a Inputs) -> Index<'a> {
        let mut items = HashMap::new();
        for item in crate::pcb::board_items(board) {
            let id = match item {
                ItemId::Track(i) => board.tracks[i].uuid(),
                ItemId::Drawing(i) => board.drawings[i].uuid(),
                ItemId::Zone(i) => board.zones[i].uuid,
                ItemId::Point(i) => board.points[i].uuid,
                ItemId::Footprint(f) => board.footprints[f].uuid,
                ItemId::FpPad(f, i) => board.footprints[f].pads[i].uuid,
                ItemId::FpDrawing(f, i) => board.footprints[f].drawings[i].uuid(),
                ItemId::FpField(f, i) => board.footprints[f].fields[i].text.uuid,
                ItemId::FpZone(f, i) => board.footprints[f].zones[i].uuid,
                ItemId::FpPoint(f, i) => board.footprints[f].points[i].uuid,
                ItemId::BoardOutline => continue,
            };
            items.insert(id, item);
        }
        Index { board, inputs, items }
    }

    fn expand(&self, item: ItemId) -> Vec<ItemId> {
        let ItemId::Footprint(f) = item else { return vec![item] };
        let footprint = &self.board.footprints[f];
        let mut all = vec![item];
        all.extend((0..footprint.pads.len()).map(|i| ItemId::FpPad(f, i)));
        all.extend((0..footprint.drawings.len()).map(|i| ItemId::FpDrawing(f, i)));
        all.extend((0..footprint.fields.len()).map(|i| ItemId::FpField(f, i)));
        all.extend((0..footprint.zones.len()).map(|i| ItemId::FpZone(f, i)));
        all
    }

    fn painted(&self, ids: &[Kiid]) -> Vec<(Class, Shape)> {
        let display = crate::pcb::DisplayOptions { net_names: 0, pad_numbers: false, ..Default::default() };
        let visibility = Visibility::all();
        let colors = HashMap::new();
        let selected = HashSet::new();
        let state = PaintState {
            board: self.board,
            inputs: self.inputs,
            display: &display,
            visibility: &visibility,
            active_layer: F_CU,
            high_contrast: HighContrastMode::Normal,
            flipped: false,
            net_color_index: &colors,
            selected_footprints: &selected,
            forced_transparency: &[],
            footprint_tints: &[],
            world_per_pixel: 0.0,
            net_labels: std::sync::Arc::new(HashSet::new()),
            translucent_tracks: false,
        };
        let mut painter = Painter::new(&state);
        let mut out = Vec::new();
        let mut done = HashSet::new();
        for id in ids {
            let Some(&item) = self.items.get(id) else { continue };
            let whole = matches!(item, ItemId::Footprint(_));
            let mut painted: Vec<(Class, Shape)> = Vec::new();
            for item in self.expand(item) {
                if !done.insert(item) {
                    continue;
                }
                let zone = matches!(item, ItemId::Zone(_) | ItemId::FpZone(..));
                let (prims, _) = paint_item(&mut painter, item);
                painted.extend(prims.into_iter().filter_map(|prim| {
                    let class = classify(prim.layer)?;
                    let class = if zone && class == Class::Copper { Class::Zone } else { class };
                    Some((class, prim.shape))
                }));
            }
            if whole && painted.iter().any(|(class, _)| *class != Class::Fab) {
                painted.retain(|(class, _)| *class != Class::Fab);
            }
            out.append(&mut painted);
        }
        out
    }

    fn zone(&self, id: Kiid) -> Option<&'a Zone> {
        match self.items.get(&id)? {
            ItemId::Zone(i) => Some(&*self.board.zones[*i]),
            ItemId::FpZone(f, i) => Some(&self.board.footprints[*f].zones[*i]),
            _ => None,
        }
    }
}

fn put_set(overlay: &Overlay, scene: &mut BoardScene, status: Status, set: &ShapePolySet, flipped: bool) {
    for outline in 0..set.outline_count() {
        let points = |chain: &[V2]| chain.to_vec();
        let shape = Shape::Polygon {
            outline: points(set.coutline(outline).cpoints()),
            holes: (0..set.hole_count(outline)).map(|hole| points(set.chole(outline, hole).cpoints())).collect(),
        };
        let shape = if flipped { mirror(&shape) } else { shape };
        overlay.put(&mut scene.scene, Role::Fill, status, &shape);
    }
}

fn refill(overlay: &Overlay, scene: &mut BoardScene, was: &Zone, is: &Zone, flipped: bool) {
    let layers: std::collections::BTreeSet<_> = was.fills.keys().chain(is.fills.keys()).copied().collect();
    for layer in layers {
        let set = |zone: &Zone| fill_outlines_poly_set(zone.fills.get(&layer).map_or(&[][..], |fill| &fill.outlines[..]));
        let (old, new) = (set(was), set(is));
        let mut gained = new.clone();
        gained.boolean_subtract(&old);
        let mut lost = old;
        lost.boolean_subtract(&new);
        put_set(overlay, scene, Status::Added, &gained, flipped);
        put_set(overlay, scene, Status::Removed, &lost, flipped);
    }
}

fn draw(overlay: &Overlay, scene: &mut BoardScene, index: &Index, ids: &[Kiid], status: Status, old: bool, flipped: bool) {
    for (class, shape) in index.painted(ids) {
        let role = match class {
            Class::Zone => Role::Fill,
            Class::Hole => Role::Hole,
            Class::Copper if old => Role::Old,
            Class::Copper => Role::Solid,
            Class::Ink | Class::Fab if old => Role::OldInk,
            Class::Ink | Class::Fab => Role::Ink,
        };
        let shape = if flipped { mirror(&shape) } else { shape };
        overlay.put(&mut scene.scene, role, status, &shape);
    }
}

fn renamed(overlay: &Overlay, scene: &mut BoardScene, after: &Index, ids: &[Kiid], flipped: bool) {
    for (class, shape) in after.painted(ids) {
        let role = match class {
            Class::Copper => Role::Solid,
            Class::Hole => Role::Hole,
            Class::Zone | Class::Ink | Class::Fab => continue,
        };
        let shape = if flipped { mirror(&shape) } else { shape };
        overlay.put(&mut scene.scene, role, Status::Changed, &shape);
    }
}

fn zones<'a>(before: &Index<'a>, after: &Index<'a>, change: &Change) -> Option<(&'a Zone, &'a Zone)> {
    if change.kind != ItemKind::Zone || change.status != Status::Changed {
        return None;
    }
    Some((before.zone(*change.before.first()?)?, after.zone(*change.after.first()?)?))
}

pub fn board_overlay(scene: &mut BoardScene, before: (&Board, &Inputs), after: (&Board, &Inputs), diff: &Diff, colors: DiffColors) -> Overlay {
    let flipped = scene.view().flipped;
    ghost(&mut scene.scene);
    let mut overlay = Overlay::new(&mut scene.scene, colors, flipped);
    let (before, after) = (Index::new(before.0, before.1), Index::new(after.0, after.1));
    for change in &diff.changes {
        if change.renamed_from().is_some() {
            renamed(&overlay, scene, &after, &change.after, flipped);
        }
        if matches!(change.kind, ItemKind::Net | ItemKind::Setup | ItemKind::Teardrop) {
            continue;
        }
        if let Some((was, is)) = zones(&before, &after, change) {
            refill(&overlay, scene, was, is, flipped);
            let outline: Vec<(Class, Shape)> = after.painted(&change.after).into_iter().filter(|(class, _)| *class != Class::Zone).collect();
            for (_, shape) in outline {
                let shape = if flipped { mirror(&shape) } else { shape };
                overlay.put(&mut scene.scene, Role::Ink, Status::Changed, &shape);
            }
            continue;
        }
        draw(&overlay, scene, &before, &change.before, change.status, true, flipped);
        draw(&overlay, scene, &after, &change.after, change.status, false, flipped);
    }
    overlay.mark(diff, None);
    overlay
}
