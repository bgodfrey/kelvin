use std::collections::BTreeMap;

use crate::geom::seg::Seg;
use crate::geom::shape::ShapeRef;
use crate::geom::vector2d::V2;
use crate::kiid::Kiid;
use crate::project::project_file::ProjectFile;

use crate::pcb::board::Board;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::drc::report::{MarkerLayer, Violation};
use crate::pcb::expr::ExprBoard;
use crate::pcb::expr::item::{ItemId, all_items};
use crate::pcb::layer::{F_CU, PcbLayerId, copper_stack};
use crate::pcb::track::BoardTrack;

use super::fold::Folded;
use super::layout::{Finding, Layout, transition_edges};
use super::stack::least_radius;
use super::{Kind, RigidFlex, Usage};

fn mm(nm: f64) -> String {
    format!("{:.2}", nm / 1e6)
}

fn item_kind(item: ItemId, board: &Board) -> &'static str {
    match item {
        ItemId::Track(i) => match board.track(i) {
            BoardTrack::Track(track) if track.mid.is_some() => "Arc",
            BoardTrack::Track(_) => "Track",
            BoardTrack::Via(_) => "Via",
        },
        ItemId::Pad { .. } => "Pad",
        ItemId::Zone(_) | ItemId::FpZone { .. } => "Zone",
        ItemId::Drawing(_) | ItemId::FpDrawing { .. } => "Graphic",
        ItemId::Field { .. } => "Text",
        _ => "Item",
    }
}

fn copper_layers_of(item: ItemId, board: &Board) -> Vec<PcbLayerId> {
    match item {
        ItemId::Track(i) => match board.track(i) {
            BoardTrack::Via(via) => copper_between(board.copper_layer_count, via.padstack.drill.start, via.padstack.drill.end),
            BoardTrack::Track(track) => vec![track.layer],
        },
        ItemId::Pad { footprint, pad } => {
            let pad = &board.footprint(footprint).pads[pad as usize];
            let plated = pad.padstack.drill.size.x > 0 && pad.padstack.drill.size.y > 0;
            let mut layers: Vec<PcbLayerId> = copper_stack(board.copper_layer_count).into_iter().filter(|layer| pad.padstack.layer_set.contains(*layer)).collect();
            if plated {
                for layer in copper_between(board.copper_layer_count, pad.padstack.drill.start, pad.padstack.drill.end) {
                    if !layers.contains(&layer) {
                        layers.push(layer);
                    }
                }
            }
            layers
        }
        _ => item.layer_set(board).seq().filter(|layer| layer.is_copper()).collect(),
    }
}

fn copper_between(count: i32, start: PcbLayerId, end: PcbLayerId) -> Vec<PcbLayerId> {
    let layers = copper_stack(count);
    let index = |layer| layers.iter().position(|candidate| *candidate == layer);
    match (index(start), index(end)) {
        (Some(a), Some(b)) => layers[a.min(b)..=a.max(b)].to_vec(),
        _ => vec![start, end],
    }
}

fn technical_layers_of(item: ItemId, board: &Board) -> Vec<PcbLayerId> {
    let is_graphic = matches!(item, ItemId::Drawing(_) | ItemId::FpDrawing { .. } | ItemId::Field { .. });
    if !is_graphic {
        return Vec::new();
    }
    item.layer_set(board).seq().filter(|layer| !layer.is_copper() && is_technical(*layer)).collect()
}

fn is_technical(layer: PcbLayerId) -> bool {
    use crate::pcb::layer::*;
    matches!(layer, F_MASK | B_MASK | F_PASTE | B_PASTE | F_SILKS | B_SILKS | F_ADHES | B_ADHES)
}

fn shape_collides(expr: &ExprBoard, item: ItemId, layer: PcbLayerId, region: &crate::geom::shape_poly_set::ShapePolySet) -> Option<V2> {
    let shape = expr.effective_shape(item, layer);
    let mut pos = V2::ZERO;
    let hit = region.collide_shape(shape.as_ref(), 0, None, Some(&mut pos));
    hit.then_some(pos)
}

fn layer_transitions(expr: &ExprBoard, flex: &RigidFlex, layout: &Layout, out: &mut Vec<Finding>) {
    let board = expr.board;
    let own: Vec<Kiid> = flex.regions.iter().map(|region| region.outline).chain(flex.stiffeners.iter().map(|stiffener| stiffener.outline)).chain(flex.bends.iter().map(|bend| bend.line)).collect();
    let mut deflated: BTreeMap<usize, crate::geom::shape_poly_set::ShapePolySet> = BTreeMap::new();
    for (at, area) in layout.areas.iter().enumerate() {
        let mut polygon = area.polygon.clone_drop_triangulation();
        polygon.deflate(1_000, crate::geom::corner_strategy::CornerStrategy::AllowAcuteCorners, 500);
        deflated.insert(at, polygon);
    }
    for item in all_items(board) {
        let uuid = item.uuid(board);
        if own.contains(&uuid) || matches!(item.view(board), crate::properties::ItemRef::PcbField(field) if !field.text.base.visible) {
            continue;
        }
        if matches!(item, ItemId::Group(_) | ItemId::FpGroup { .. } | ItemId::Generator(_) | ItemId::Point(_) | ItemId::FpPoint { .. } | ItemId::Footprint(_) | ItemId::TableCell { .. } | ItemId::FpTableCell { .. }) {
            continue;
        }
        if matches!(item, ItemId::Zone(_) | ItemId::FpZone { .. }) {
            let is_rule_area = match item.view(board) {
                crate::properties::ItemRef::Zone(zone) => zone.is_rule_area,
                _ => false,
            };
            if is_rule_area {
                continue;
            }
            zone_transitions(expr, item, flex, layout, &deflated, out);
            continue;
        }
        let copper = copper_layers_of(item, board);
        let technical = technical_layers_of(item, board);
        if copper.is_empty() && technical.is_empty() {
            continue;
        }
        for (at, area) in layout.areas.iter().enumerate() {
            let region = &flex.regions[area.region];
            let mut missing_copper: Vec<PcbLayerId> = Vec::new();
            let mut at_pos = None;
            for &layer in &copper {
                if area.stack.has(layer) {
                    continue;
                }
                if let Some(pos) = shape_collides(expr, item, layer, &deflated[&at]) {
                    missing_copper.push(layer);
                    at_pos = at_pos.or(Some(pos));
                }
            }
            let mut missing_technical: Vec<PcbLayerId> = Vec::new();
            for &layer in &technical {
                if area.stack.has(layer) {
                    continue;
                }
                if let Some(pos) = shape_collides(expr, item, layer, &deflated[&at]) {
                    missing_technical.push(layer);
                    at_pos = at_pos.or(Some(pos));
                }
            }
            if missing_copper.is_empty() && missing_technical.is_empty() {
                continue;
            }
            let pos = at_pos.unwrap_or_else(|| expr.bounding_box(item).centre());
            let kind = item_kind(item, board);
            let span = copper_span_text(&area.stack);
            if !missing_copper.is_empty() {
                let names = missing_copper.iter().map(|layer| layer.name()).collect::<Vec<_>>().join(", ");
                out.push(Finding::error(format!("{kind} on {names} enters {}, which has {span}.", region.name), pos, vec![uuid, region.outline], missing_copper[0]));
            }
            if !missing_technical.is_empty() {
                let names = missing_technical.iter().map(|layer| layer.name()).collect::<Vec<_>>().join(", ");
                out.push(Finding::warning(format!("{kind} on {names} enters {}, which has {span}.", region.name), pos, vec![uuid, region.outline], missing_technical[0]));
            }
        }
    }
}

fn copper_span_text(stack: &super::stack::Stack) -> String {
    let copper = stack.copper();
    match (copper.first(), copper.last()) {
        (Some(first), Some(last)) if copper.len() > 1 => format!("{} to {}", first.name(), last.name()),
        (Some(first), _) => first.name(),
        _ => "no copper".to_string(),
    }
}

fn zone_transitions(expr: &ExprBoard, item: ItemId, flex: &RigidFlex, layout: &Layout, deflated: &BTreeMap<usize, crate::geom::shape_poly_set::ShapePolySet>, out: &mut Vec<Finding>) {
    let board = expr.board;
    let uuid = item.uuid(board);
    let zone_layers = item.layer_set(board).seq().filter(|layer| layer.is_copper()).collect::<Vec<_>>();
    let filled = match item.view(board) {
        crate::properties::ItemRef::Zone(zone) => zone.is_filled,
        _ => false,
    };
    for (at, area) in layout.areas.iter().enumerate() {
        let region = &flex.regions[area.region];
        let mut missing: Vec<PcbLayerId> = Vec::new();
        let mut pos = None;
        for &layer in &zone_layers {
            if area.stack.has(layer) {
                continue;
            }
            if filled {
                let fill = expr.zone_fill(item, layer);
                let mut hit = V2::ZERO;
                if deflated[&at].collide_shape(ShapeRef::PolySet(fill.as_ref()), 0, None, Some(&mut hit)) {
                    missing.push(layer);
                    pos = pos.or(Some(hit));
                }
            } else {
                let outline = expr.zone_outline(item);
                let mut hit = V2::ZERO;
                if deflated[&at].collide_shape(ShapeRef::PolySet(outline.as_ref()), 0, None, Some(&mut hit)) {
                    missing.push(layer);
                    pos = pos.or(Some(hit));
                }
            }
        }
        if missing.is_empty() {
            continue;
        }
        let pos = pos.unwrap_or_else(|| expr.bounding_box(item).centre());
        let names = missing.iter().map(|layer| layer.name()).collect::<Vec<_>>().join(", ");
        let span = copper_span_text(&area.stack);
        if filled {
            out.push(Finding::error(format!("Zone on {names} enters {}, which has {span}.", region.name), pos, vec![uuid, region.outline], missing[0]));
        } else {
            out.push(Finding::warning(format!("Zone on {names} is not filled, so its copper in {} was not checked. Refill zones.", region.name), pos, vec![uuid, region.outline], missing[0]));
        }
    }
}

fn holes_near_transitions(expr: &ExprBoard, flex: &RigidFlex, layout: &Layout, out: &mut Vec<Finding>) {
    if flex.hole_to_flex <= 0 {
        return;
    }
    let board = expr.board;
    for area in &layout.areas {
        let region = &flex.regions[area.region];
        if region.kind != Kind::Flex {
            continue;
        }
        let edges = transition_edges(&area.polygon, &layout.board);
        if edges.is_empty() {
            continue;
        }
        for item in all_items(board) {
            let Some(hole) = expr.effective_hole_shape(item).filter(|shape| shape.width() > 0) else { continue };
            let drill = hole.get_seg();
            let Some(least) = edges.iter().map(|edge| edge.distance_seg(drill)).min() else { continue };
            let least = f64::from(least) - f64::from(hole.width()) / 2.0;
            if least < f64::from(flex.hole_to_flex) {
                let pos = drill.center();
                out.push(Finding::warning(
                    format!("{}: a hole is {} mm from the flex transition. {} requires {} mm.", region.name, mm(least.max(0.0)), region.name, mm(f64::from(flex.hole_to_flex))),
                    pos,
                    vec![item.uuid(board), region.outline],
                    item.layer(board),
                ));
            }
        }
    }
}

fn in_the_band(expr: &ExprBoard, flex: &RigidFlex, layout: &Layout, out: &mut Vec<Finding>) {
    let board = expr.board;
    for band in &layout.bands {
        let bend = &flex.bends[band.bend];
        for item in all_items(board) {
            match item {
                ItemId::Track(i) => match board.track(i) {
                    BoardTrack::Via(via) => {
                        if band.polygon.contains(via.pos, -1, 0, false) {
                            out.push(Finding::error(format!("{}: a via in the bend.", bend.name), via.pos, vec![via.uuid, bend.line], item.layer(board)));
                        }
                    }
                    BoardTrack::Track(track) => {
                        track_in_band(track, band, bend, out);
                    }
                },
                ItemId::Pad { .. } => {
                    let bbox = expr.bounding_box(item);
                    if box_overlaps_polygon(&bbox, &band.polygon) {
                        out.push(Finding::error(format!("{}: a pad in the bend.", bend.name), bbox.centre(), vec![item.uuid(board), bend.line], item.layer(board)));
                    }
                }
                ItemId::Footprint(index) => {
                    let footprint = board.footprint(index);
                    let layer = footprint.layer;
                    let courtyard = expr.courtyard(index as usize, layer);
                    if overlaps(&courtyard, &band.polygon) {
                        let pos = footprint.pos;
                        out.push(Finding::error(format!("{}: the courtyard of {} overlaps the bend.", bend.name, footprint.reference()), pos, vec![footprint.uuid, bend.line], layer));
                    }
                }
                ItemId::Zone(_) => {
                    let crate::properties::ItemRef::Zone(zone) = item.view(board) else { continue };
                    if zone.is_rule_area || zone.fill_mode != crate::pcb::zone::ZoneFillMode::Polygons {
                        continue;
                    }
                    for layer in zone.layers.seq().filter(|layer| layer.is_copper()) {
                        let fill = expr.zone_fill(item, layer);
                        if overlaps(&fill, &band.polygon) {
                            out.push(Finding::warning(format!("{}: a solid zone fill crosses the bend.", bend.name), zone_position(zone), vec![zone.uuid, bend.line], layer));
                            break;
                        }
                    }
                }
                _ => {}
            }
        }
        width_changes(board, band, bend, out);
        overlapping_tracks(board, band, bend, out);
    }
}

fn zone_position(zone: &crate::pcb::zone::Zone) -> V2 {
    zone.outline.first().and_then(|chain| chain.points.first()).copied().unwrap_or(V2::ZERO)
}

fn overlaps(a: &crate::geom::shape_poly_set::ShapePolySet, b: &crate::geom::shape_poly_set::ShapePolySet) -> bool {
    let mut intersection = a.clone_drop_triangulation();
    intersection.boolean_intersection(b);
    intersection.area() > 0.0
}

fn box_overlaps_polygon(bbox: &crate::geom::box2::Box2I, polygon: &crate::geom::shape_poly_set::ShapePolySet) -> bool {
    let centre = bbox.centre();
    if polygon.contains(centre, -1, 0, false) {
        return true;
    }
    let box_poly = super::layout::polygon_of_chain(&[
        V2::new(bbox.x(), bbox.y()),
        V2::new(bbox.x() + bbox.width() as i32, bbox.y()),
        V2::new(bbox.x() + bbox.width() as i32, bbox.y() + bbox.height() as i32),
        V2::new(bbox.x(), bbox.y() + bbox.height() as i32),
    ]);
    overlaps(&box_poly, polygon)
}

fn track_in_band(track: &crate::pcb::track::Track, band: &super::layout::Band, bend: &super::Bend, out: &mut Vec<Finding>) {
    let seg = Seg::new(track.start, track.end);
    let middle = seg.center();
    if !band.polygon.contains(middle, -1, 0, false) && !overlaps_seg_polygon(&seg, &band.polygon) {
        return;
    }
    let line = Seg::new(band.a, band.b);
    let angle = line.angle(&seg).as_degrees().abs();
    let off_square = (90.0 - angle).abs();
    if off_square > 10.0 {
        out.push(Finding::warning(format!("{}: a track runs {:.1}° off square to the bend line.", bend.name, off_square), middle, vec![track.uuid, bend.line], track.layer));
    }
}

fn overlaps_seg_polygon(seg: &Seg, polygon: &crate::geom::shape_poly_set::ShapePolySet) -> bool {
    polygon.collide_seg(seg, 0, None, None)
}

fn width_changes(board: &Board, band: &super::layout::Band, bend: &super::Bend, out: &mut Vec<Finding>) {
    let mut tracks: Vec<&crate::pcb::track::Track> = Vec::new();
    for item in &board.tracks[..] {
        if let BoardTrack::Track(track) = item {
            tracks.push(track);
        }
    }
    for first in 0..tracks.len() {
        for second in first + 1..tracks.len() {
            let (a, b) = (tracks[first], tracks[second]);
            if a.net != b.net || a.net == 0 || a.width == b.width {
                continue;
            }
            let shared = [a.start, a.end].into_iter().find(|end| *end == b.start || *end == b.end);
            if let Some(end) = shared.filter(|end| band.polygon.contains(*end, -1, 0, false)) {
                out.push(Finding::warning(
                    format!("{}: the track width changes from {} mm to {} mm inside the bend.", bend.name, mm(f64::from(a.width)), mm(f64::from(b.width))),
                    end,
                    vec![a.uuid, b.uuid, bend.line],
                    a.layer,
                ));
            }
        }
    }
}

fn overlapping_tracks(board: &Board, band: &super::layout::Band, bend: &super::Bend, out: &mut Vec<Finding>) {
    let mut count = 0;
    let mut first_pos = V2::ZERO;
    let tracks: Vec<&crate::pcb::track::Track> = board.tracks.iter().filter_map(|item| match item {
        BoardTrack::Track(track) => Some(track),
        _ => None,
    })
    .collect();
    for first in 0..tracks.len() {
        for second in first + 1..tracks.len() {
            let (a, b) = (tracks[first], tracks[second]);
            if a.layer == b.layer {
                continue;
            }
            let seg_a = Seg::new(a.start, a.end);
            let seg_b = Seg::new(b.start, b.end);
            let clearance = (a.width + b.width) / 2;
            if seg_a.distance_seg(&seg_b) < clearance {
                let middle = seg_a.center();
                if band.polygon.contains(middle, -1, 0, false) {
                    count += 1;
                    if count == 1 {
                        first_pos = middle;
                    }
                }
            }
        }
    }
    if count > 0 {
        out.push(Finding::warning(format!("{}: {count} track pairs overlap seen from above inside the bend.", bend.name), first_pos, vec![bend.line], F_CU));
    }
}

fn radius_checks(flex: &RigidFlex, layout: &Layout, out: &mut Vec<Finding>) {
    for band in &layout.bands {
        let bend = &flex.bends[band.bend];
        let stack = &layout.areas[band.area].stack;
        let radius = f64::from(bend.radius);
        if let Some(min_radius) = bend.min_radius {
            if bend.radius < min_radius {
                out.push(Finding::error(format!("{}: the radius {} mm is below its minimum {} mm.", bend.name, mm(radius), mm(f64::from(min_radius))), band.a, vec![bend.line], band.layer()));
                continue;
            }
        }
        if bend.min_radius.is_none() {
            let allowed = match bend.usage {
                Usage::Static => 0.10,
                Usage::Dynamic => 0.003,
            };
            let actual = super::stack::strain(stack, band.neutral_radius);
            if actual > allowed {
                let least = least_radius(stack, allowed, bend.angle > 0.0);
                out.push(Finding::error(format!("{}: the strain is {:.1}%; the radius must be at least {} mm.", bend.name, actual * 100.0, mm(least)), band.a, vec![bend.line], band.layer()));
                continue;
            }
            let copper_count = stack.copper().len();
            let total = stack.thickness();
            let k = match bend.usage {
                Usage::Static => {
                    if copper_count <= 2 {
                        10.0
                    } else {
                        20.0
                    }
                }
                Usage::Dynamic => {
                    if copper_count == 1 {
                        100.0
                    } else {
                        150.0
                    }
                }
            };
            if matches!(bend.usage, Usage::Dynamic) && copper_count > 2 {
                out.push(Finding::warning(format!("{}: a dynamic bend with {copper_count} copper layers is outside the usual rules.", bend.name), band.a, vec![bend.line], band.layer()));
            } else if radius < k * total {
                out.push(Finding::warning(format!("{}: the radius {} mm is under {}× the flex thickness {} mm.", bend.name, mm(radius), k as i32, mm(k * total)), band.a, vec![bend.line], band.layer()));
            }
        }
    }
}

fn merge_duplicates(findings: Vec<Finding>) -> Vec<Finding> {
    let mut merged: Vec<Finding> = Vec::new();
    'outer: for finding in findings {
        for existing in &mut merged {
            if existing.at == finding.at && existing.items == finding.items && existing.level == finding.level && existing.layer == finding.layer {
                if !existing.text.contains(&finding.text) {
                    existing.text = format!("{} {}", existing.text, finding.text);
                }
                continue 'outer;
            }
        }
        merged.push(finding);
    }
    merged
}

pub fn findings(expr: &ExprBoard, project: Option<&ProjectFile>) -> Vec<Finding> {
    let flex = match RigidFlex::read(project) {
        Ok(Some(flex)) => flex,
        Ok(None) => return Vec::new(),
        Err(error) => {
            return vec![Finding::error(format!("the rigid-flex definition is unreadable: {error}"), V2::ZERO, Vec::new(), F_CU)];
        }
    };
    let layout = Layout::new(expr.board, &flex);
    let mut out = Vec::new();
    layer_transitions(expr, &flex, &layout, &mut out);
    holes_near_transitions(expr, &flex, &layout, &mut out);
    in_the_band(expr, &flex, &layout, &mut out);
    radius_checks(&flex, &layout, &mut out);
    out.extend(layout.problems.clone());
    let folded = Folded::new(&layout, 1.0);
    out.extend(super::collision::check(&flex, &layout, &folded));
    out.extend(folded.problems);
    out.extend(super::derived::check(expr.board, &flex, &layout));
    merge_duplicates(out)
}

pub(crate) fn note_flex(expr: &ExprBoard, project: Option<&ProjectFile>, violations: &mut Vec<Violation>) {
    for finding in findings(expr, project) {
        let code = match finding.level {
            super::layout::Level::Error => DrcCode::GenericError,
            super::layout::Level::Warning => DrcCode::GenericWarning,
        };
        let mut violation = Violation::new(code, finding.items, finding.at, MarkerLayer::Board(finding.layer));
        violation.message = finding.text;
        violations.push(violation);
    }
}
