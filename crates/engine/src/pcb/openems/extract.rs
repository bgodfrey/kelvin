// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/openems/openems_board_extractor.cpp (ExtractBoardEmModel
// and the extraction of stackup, tracks, vias, pads and zones).

use std::collections::HashSet;

use super::mesh::build_graded_mesh;
use super::ports::{auto_detect_ports, is_ground_like_net};
use super::settings::{GlobalSettings, ProjectSetup, SimScope};
use super::{BoardEmModel, CopperPad, CopperPoly, CopperSegment, CopperVia, Point, StackupKind, StackupLayer};
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::board_bbox::board_edges_bbox;
use crate::pcb::board_stackup::board_stackup;
use crate::pcb::footprint::Footprint;
use crate::pcb::layer::{B_CU, F_CU, IN1_CU, Lset, PcbLayerId, UNDEFINED_LAYER};
use crate::pcb::pad::Pad;
use crate::pcb::padstack::PadShape;
use crate::pcb::setup::StackupItemType;
use crate::pcb::track::{BoardTrack, Track, Via};
use crate::pcb::zone::Zone;

const IU_PER_MM: f64 = 1e6;
const ARC_STEPS: i32 = 8;

fn iu_to_mm(iu: i32) -> f64 {
    f64::from(iu) / IU_PER_MM
}

fn em_point(at: V2) -> Point {
    (iu_to_mm(at.x), -iu_to_mm(at.y))
}

fn copper_layer(layer: PcbLayerId, thickness_mm: f64) -> StackupLayer {
    StackupLayer { kind: StackupKind::Copper, layer, material: "Copper".to_owned(), thickness_mm, epsilon_r: 1.0, loss_tangent: 0.0, z_bottom_mm: 0.0, z_top_mm: 0.0 }
}

fn dielectric_layer(material: &str, thickness_mm: f64, epsilon_r: f64, loss_tangent: f64) -> StackupLayer {
    StackupLayer { kind: StackupKind::Dielectric, layer: UNDEFINED_LAYER, material: material.to_owned(), thickness_mm, epsilon_r, loss_tangent, z_bottom_mm: 0.0, z_top_mm: 0.0 }
}

fn stackup_from_thickness(board: &Board) -> Vec<StackupLayer> {
    const COPPER_MM: f64 = 0.035;
    let thickness = iu_to_mm(board.design.board_thickness);
    let total = if (0.1..=20.0).contains(&thickness) { thickness } else { 1.6 };
    let count = board.copper_layer_count.max(2);
    let each = (total - f64::from(count) * COPPER_MM).max(0.1) / f64::from(count - 1);
    let mut layers = vec![copper_layer(F_CU, COPPER_MM)];
    for index in 1..count {
        layers.push(dielectric_layer("FR4", each, 4.5, 0.02));
        layers.push(copper_layer(if index == count - 1 { B_CU } else { PcbLayerId(IN1_CU.0 + index - 1) }, COPPER_MM));
    }
    layers
}

fn extract_stackup(board: &Board, model: &mut BoardEmModel) {
    let mut layers = Vec::new();
    for item in &board_stackup(board).items {
        match item.item_type {
            StackupItemType::Copper => {
                let thickness = item.sublayers.first().map_or(0, |sublayer| sublayer.thickness);
                layers.push(copper_layer(item.layer, iu_to_mm(thickness).max(0.009)));
            }
            StackupItemType::Dielectric => layers.extend(item.sublayers.iter().map(|sublayer| {
                let material = if sublayer.material.is_empty() { "FR4" } else { &sublayer.material };
                let epsilon_r = if sublayer.epsilon_r > 1.0 { sublayer.epsilon_r } else { 4.5 };
                dielectric_layer(material, iu_to_mm(sublayer.thickness).max(0.02), epsilon_r, sublayer.loss_tangent.clamp(0.0, 0.5))
            })),
            _ => {}
        }
    }
    let has = |id| layers.iter().any(|layer: &StackupLayer| layer.kind == StackupKind::Copper && layer.layer == id);
    if !has(F_CU) || !has(B_CU) {
        layers = stackup_from_thickness(board);
    }
    layers.reverse();
    let mut z = 0.0;
    for layer in &mut layers {
        layer.z_bottom_mm = z;
        z += layer.thickness_mm;
        layer.z_top_mm = z;
    }
    model.stackup = layers;
    model.z_max_mm = z;
}

fn lesser(current: f64, candidate: f64) -> f64 {
    if candidate < current { candidate } else { current }
}

fn greater(current: f64, candidate: f64) -> f64 {
    if current < candidate { candidate } else { current }
}

struct Extraction<'b> {
    board: &'b Board,
    model: BoardEmModel,
    min: Point,
    max: Point,
}

impl Extraction<'_> {
    fn expand(&mut self, at: Point, pad: f64) {
        self.min = (lesser(self.min.0, at.0 - pad), lesser(self.min.1, at.1 - pad));
        self.max = (greater(self.max.0, at.0 + pad), greater(self.max.1, at.1 + pad));
    }

    fn net_name(&self, net: i32) -> String {
        self.board.net_name(net).to_owned()
    }

    fn segment(&mut self, track: &Track, start: Point, end: Point) {
        let width_mm = iu_to_mm(track.width).max(0.05);
        let (net_name, uuid) = (self.net_name(track.net), track.uuid.to_string());
        self.model.segments.push(CopperSegment { layer: track.layer, start, end, width_mm, net_name, uuid });
        self.expand(start, width_mm * 0.5);
        self.expand(end, width_mm * 0.5);
    }

    fn track(&mut self, track: &Track) {
        if !track.layer.is_copper() {
            return;
        }
        let (start, end) = (em_point(track.start), em_point(track.end));
        let Some(mid) = track.mid.map(em_point) else {
            return self.segment(track, start, end);
        };
        let bend = |t: f64, from: f64, mid: f64, to: f64| {
            (1.0 - t) * (1.0 - t) * from + 2.0 * (1.0 - t) * t * (2.0 * mid - 0.5 * (from + to)) + t * t * to
        };
        let mut last = start;
        for step in 1..=ARC_STEPS {
            let t = f64::from(step) / f64::from(ARC_STEPS);
            let next = (bend(t, start.0, mid.0, end.0), bend(t, start.1, mid.1, end.1));
            self.segment(track, last, next);
            last = next;
        }
    }

    fn via(&mut self, via: &Via) {
        let (top_layer, bottom_layer) = (via.top_layer(), via.bottom_layer());
        let (pos, diameter_mm) = (em_point(via.pos), iu_to_mm(via.width(top_layer)).max(0.15));
        self.model.vias.push(CopperVia { pos, diameter_mm, top_layer, bottom_layer });
        self.expand(pos, diameter_mm * 0.5);
    }

    fn pad(&mut self, footprint: &Footprint, pad: &Pad) {
        let copper = pad.padstack.layer_set.and(Lset::all_cu());
        if !copper.any() {
            return;
        }
        let layer = [F_CU, B_CU].into_iter().find(|layer| copper.contains(*layer)).unwrap_or(copper.first());
        let size = pad.size(layer);
        let size_mm = (iu_to_mm(size.x).max(0.1), iu_to_mm(size.y).max(0.1));
        let hole = pad.padstack.drill.size;
        let pos = em_point(pad.pos);
        self.model.pads.push(CopperPad {
            pos,
            size_mm,
            is_round: pad.shape(layer) == PadShape::Circle,
            is_through: hole.x > 0 && hole.y > 0 && copper.contains(F_CU) && copper.contains(B_CU),
            layer,
            footprint_ref: footprint.reference().to_owned(),
            pad_number: pad.number.clone(),
            net_name: self.net_name(pad.net),
            uuid: pad.uuid.to_string(),
        });
        self.expand(pos, 0.5 * size_mm.0.hypot(size_mm.1));
    }

    fn zone(&mut self, zone: &Zone, expand_bounds: bool) {
        if zone.is_rule_area {
            return;
        }
        for layer in zone.layers.and(Lset::all_cu()).cu_stack() {
            let filled = zone.fills.get(&layer).map(|fill| fill.outlines.as_slice()).filter(|outlines| !outlines.is_empty());
            for chain in filled.unwrap_or_else(|| zone.outline.get(..1).unwrap_or_default()) {
                if chain.points.len() < 3 {
                    continue;
                }
                let vertices_mm: Vec<Point> = chain.points.iter().map(|point| em_point(*point)).collect();
                if expand_bounds {
                    vertices_mm.iter().for_each(|vertex| self.expand(*vertex, 0.0));
                }
                let net_name = self.net_name(zone.net);
                self.model.polygons.push(CopperPoly { layer, vertices_mm, net_name });
            }
        }
    }

    fn items(&mut self, setup: &ProjectSetup) {
        let uuids: HashSet<&str> = setup.selected_item_uuids.iter().map(String::as_str).collect();
        let nets: HashSet<&str> = setup.selected_net_names.iter().map(String::as_str).collect();
        let board = self.board;
        let (by_item, by_net) = (setup.scope == SimScope::SelectedItems && !uuids.is_empty(), setup.scope == SimScope::SelectedNets && !nets.is_empty());
        let wanted = |uuid: crate::kiid::Kiid, net: i32| {
            if by_item { uuids.contains(uuid.to_string().as_str()) } else { !by_net || nets.contains(board.net_name(net)) }
        };
        for track in board.tracks.iter().filter(|track| wanted(track.uuid(), track.net())) {
            match track {
                BoardTrack::Track(track) => self.track(track),
                BoardTrack::Via(via) => self.via(via),
            }
        }
        for footprint in &board.footprints {
            let whole = by_item && wanted(footprint.uuid, 0);
            for pad in footprint.pads.iter().filter(|pad| whole || wanted(pad.uuid, pad.net)) {
                self.pad(footprint, pad);
            }
        }
        for zone in &board.zones {
            let wanted = wanted(zone.uuid, zone.net);
            if wanted || is_ground_like_net(board.net_name(zone.net)) {
                self.zone(zone, wanted);
            }
        }
    }

    fn bounds(&mut self) {
        if self.min.0 > self.max.0 || self.min.1 > self.max.1 {
            let edges = board_edges_bbox(self.board);
            if edges.width() > 0 && edges.height() > 0 {
                self.min = (iu_to_mm(edges.left()), -iu_to_mm(edges.bottom()));
                self.max = (iu_to_mm(edges.right()), -iu_to_mm(edges.top()));
            } else {
                self.min = (0.0, 0.0);
                self.max = (20.0, 10.0);
            }
        }
        let widen = |min: &mut f64, max: &mut f64| {
            if *max - *min < 4.0 {
                let center = 0.5 * (*min + *max);
                (*min, *max) = (center - 2.0, center + 2.0);
            }
        };
        widen(&mut self.min.0, &mut self.max.0);
        widen(&mut self.min.1, &mut self.max.1);
    }
}

pub fn extract_board_em_model(board: &Board, board_name: String, setup: &ProjectSetup, solver: &GlobalSettings) -> BoardEmModel {
    let model = BoardEmModel { board_name, ..BoardEmModel::default() };
    let mut extraction = Extraction { board, model, min: (f64::MAX, f64::MAX), max: (f64::MIN, f64::MIN) };
    extract_stackup(board, &mut extraction.model);
    extraction.items(setup);
    extraction.bounds();
    let Extraction { mut model, mut min, mut max, .. } = extraction;
    model.ports = if setup.ports.is_empty() { auto_detect_ports(&model) } else { setup.ports.clone() };
    for port in &model.ports {
        min = (lesser(min.0, port.x_mm - port.width_mm), lesser(min.1, port.y_mm - port.length_mm));
        max = (greater(max.0, port.x_mm + port.width_mm), greater(max.1, port.y_mm + port.length_mm));
    }
    (model.min_mm, model.max_mm) = (min, max);
    build_graded_mesh(&mut model, solver);
    model
}
