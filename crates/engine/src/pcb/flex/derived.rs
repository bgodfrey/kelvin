use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::vector2d::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::item::Drawing;
use crate::pcb::layer::Lset;
use crate::pcb::out::{CTL_FOR_BOARD, Out};
use crate::pcb::polyline::LineChain;
use crate::sexpr::FormatMode;
use crate::pcb::text::Text;
use crate::pcb::zone::Zone;

use super::layout::{Finding, Layout};
use super::{RigidFlex, Usage};

pub enum DerivedItem {
    Area(Zone),
    Text(Text),
}

impl DerivedItem {
    pub fn uuid(&self) -> Kiid {
        match self {
            DerivedItem::Area(zone) => zone.uuid,
            DerivedItem::Text(text) => text.uuid,
        }
    }

    pub fn matches(&self, board: &Board, uuid: &Kiid) -> bool {
        let kind = if matches!(self, Self::Area(_)) { "area" } else { "text" };
        saved_digest(board, uuid, kind).is_some_and(|digest| digest == self.digest(board))
    }

    pub(crate) fn digest(&self, board: &Board) -> String {
        let mut out = output(board);
        match self {
            Self::Area(zone) => out.format_zone(zone),
            Self::Text(text) => out.format_text(text, None, None, false),
        }
        digest(out)
    }
}

fn output(board: &Board) -> Out<'_> {
    let mut out = Out::new(CTL_FOR_BOARD, Some(board.copper_layer_count), &board.nets);
    out.board_layers = Some(board.enabled_layers);
    out.board = Some(board);
    out
}

fn digest(out: Out<'_>) -> String {
    blake3::hash(out.w.finish(FormatMode::Normal).as_bytes()).to_hex().to_string()
}

pub(crate) fn saved_digest(board: &Board, uuid: &Kiid, kind: &str) -> Option<String> {
    let mut out = output(board);
    match kind {
        "area" => {
            let zone = board.zones.iter().find(|zone| zone.uuid == *uuid && zone.is_rule_area)?;
            out.format_zone(zone);
        }
        "text" => {
            let text = board.drawings.iter().find_map(|drawing| match drawing {
                Drawing::Text(text) if text.uuid == *uuid => Some(text),
                _ => None,
            })?;
            out.format_text(text, None, None, false);
        }
        _ => return None,
    }
    Some(digest(out))
}

fn polyset_to_outline(polygon: &ShapePolySet) -> Vec<LineChain> {
    let mut outlines = Vec::new();
    for index in 0..polygon.outline_count() {
        let chain = polygon.coutline(index);
        let mut points: Vec<V2> = chain.cpoints().to_vec();
        if chain.is_closed() && points.len() > 1 && points.first() == points.last() {
            points.pop();
        }
        let mut outline = LineChain { shapes: crate::geom::point_shapes::PointShapes::plain(points.len()), points, ..LineChain::default() };
        outline.set_closed(true);
        outlines.push(outline);
    }
    outlines
}

fn rule_area(uuid: Kiid, polygon: &ShapePolySet, layers: Lset, name: String, tracks: bool, vias: bool, pads: bool, fills: bool, footprints: bool) -> Zone {
    let mut zone = Zone::new();
    zone.uuid = uuid;
    zone.is_rule_area = true;
    zone.layers = layers;
    zone.name = name;
    zone.outline = polyset_to_outline(polygon);
    zone.do_not_allow_tracks = tracks;
    zone.do_not_allow_vias = vias;
    zone.do_not_allow_pads = pads;
    zone.do_not_allow_zone_fills = fills;
    zone.do_not_allow_footprints = footprints;
    zone
}

fn label(uuid: Kiid, layer: crate::pcb::layer::PcbLayerId, pos: V2, text: String) -> Text {
    let mut item = Text::new_on_board();
    item.uuid = uuid;
    item.layer = layer;
    item.base.pos = pos;
    item.base.text = text;
    item
}

fn bbox_middle(polygon: &ShapePolySet) -> V2 {
    let bbox = polygon.bbox(0);
    V2::new(bbox.x() + (bbox.width() / 2) as i32, bbox.y() + (bbox.height() / 2) as i32)
}

pub fn expected_with_uuids(flex: &RigidFlex, layout: &Layout, uuids: &std::collections::BTreeMap<String, Kiid>) -> Vec<(String, DerivedItem)> {
    let mut items = expected(flex, layout);
    for (key, item) in items.iter_mut() {
        if let Some(uuid) = uuids.get(key) {
            match item {
                DerivedItem::Area(zone) => zone.uuid = *uuid,
                DerivedItem::Text(text) => text.uuid = *uuid,
            }
        }
    }
    items
}

pub fn expected(flex: &RigidFlex, layout: &Layout) -> Vec<(String, DerivedItem)> {
    let mut items = Vec::new();
    for area in &layout.areas {
        let region = &flex.regions[area.region];
        let missing: Vec<crate::pcb::layer::PcbLayerId> = layout.base.copper().into_iter().filter(|layer| !area.stack.has(*layer)).collect();
        if !missing.is_empty() {
            let layers = Lset::of(&missing);
            let names = missing.iter().map(|layer| layer.name()).collect::<Vec<_>>().join(", ");
            let key = format!("region:{}:area", region.name);
            items.push((key, DerivedItem::Area(rule_area(Kiid::random(), &area.polygon, layers, format!("{}: no {}", region.name, names), true, true, true, true, false))));
        }
        let copper = area.stack.copper();
        let span = match (copper.first(), copper.last()) {
            (Some(first), Some(last)) if copper.len() > 1 => format!("{} to {}", first.name(), last.name()),
            (Some(first), _) => first.name(),
            _ => "no copper".to_string(),
        };
        let thickness = area.stack.thickness() / 1e6;
        let layer = super::layout::outline_layer(layout, area.region);
        let middle = bbox_middle(&area.polygon);
        let key = format!("region:{}:text", region.name);
        items.push((key, DerivedItem::Text(label(Kiid::random(), layer, middle, format!("{}: {}, {:.3} mm", region.name, span, thickness)))));
    }
    for stiffener in &flex.stiffeners {
        let Some(patch) = layout.patches.iter().find(|patch| flex.stiffeners[patch.stiffener].name == stiffener.name) else { continue };
        let layer = super::layout::stiffener_layer(layout, patch.stiffener);
        let middle = bbox_middle(&patch.polygon);
        let key = format!("stiffener:{}:text", stiffener.name);
        items.push((key, DerivedItem::Text(label(Kiid::random(), layer, middle, format!("{}: {} {:.3} mm, {}", stiffener.name, stiffener.material, f64::from(stiffener.thickness) / 1e6, stiffener.side.name())))));
    }
    for band in &layout.bands {
        let bend = &flex.bends[band.bend];
        let key = format!("bend:{}:area", bend.name);
        items.push((key.clone(), DerivedItem::Area(rule_area(Kiid::random(), &band.polygon, Lset::of(&layout.base.copper()), format!("{}: no vias, pads or parts", bend.name), false, true, true, false, true))));
        let direction = if bend.angle > 0.0 { "front" } else { "back" };
        let usage = match bend.usage {
            Usage::Static => "static",
            Usage::Dynamic => "dynamic",
        };
        let text = format!("{}: {:.0}° to {}, R {:.2} mm inside, {}", bend.name, bend.angle.abs(), direction, f64::from(bend.radius) / 1e6, usage);
        let end = bend_end(band);
        let key = format!("bend:{}:text", bend.name);
        items.push((key, DerivedItem::Text(label(Kiid::random(), band.layer(), end, text))));
    }
    items
}

fn bend_end(band: &super::layout::Band) -> V2 {
    let length = ((band.b.x - band.a.x) as f64).hypot((band.b.y - band.a.y) as f64);
    if length == 0.0 {
        return band.b;
    }
    let (ux, uy) = ((band.b.x - band.a.x) as f64 / length, (band.b.y - band.a.y) as f64 / length);
    V2::new((band.b.x as f64 + ux * 500_000.0).round() as i32, (band.b.y as f64 + uy * 500_000.0).round() as i32)
}

pub fn check(board: &Board, flex: &RigidFlex, layout: &Layout) -> Vec<Finding> {
    let mut findings = Vec::new();
    let items = expected_with_uuids(flex, layout, &flex.derived);
    for (key, item) in items {
        let region_name = key.split_once(':').and_then(|(_, tail)| tail.rsplit_once(':')).map_or("", |(name, _)| name);
        match flex.derived.get(&key) {
            None => {
                findings.push(Finding::warning(format!("The keepouts of {region_name} do not match its outline. Update the flex keepouts."), position_of(&item), vec![], layer_of(&item)));
            }
            Some(uuid) => {
                if !item.matches(board, uuid) {
                    findings.push(Finding::warning(format!("The keepouts of {region_name} do not match its outline. Update the flex keepouts."), position_of(&item), vec![*uuid], layer_of(&item)));
                }
            }
        }
    }
    findings
}

fn position_of(item: &DerivedItem) -> V2 {
    match item {
        DerivedItem::Area(zone) => zone.outline.first().and_then(|chain| chain.points.first()).copied().unwrap_or(V2::ZERO),
        DerivedItem::Text(text) => text.base.pos,
    }
}

fn layer_of(item: &DerivedItem) -> crate::pcb::layer::PcbLayerId {
    match item {
        DerivedItem::Area(zone) => zone.layers.first(),
        DerivedItem::Text(text) => text.layer,
    }
}
