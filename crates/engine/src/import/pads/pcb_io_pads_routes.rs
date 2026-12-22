// Port of KiCad 10.0.8 pcbnew/pcb_io/pads/pcb_io_pads.cpp: loadTracksAndVias, loadCopperShapes, loadClusterGroups and
// loadZones.

use std::collections::{BTreeMap, BTreeSet};

use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::group::Group;
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::shape::{LineStyle, Shape, ShapeType, Stroke, ARC_HIGH_DEF};
use crate::pcb::track::{BoardTrack, Track, Via, ViaType};
use crate::pcb::zone::{Zone, ZoneConnection, ZoneFill};

use super::parser_types as pads;
use super::pcb_io_pads::{from_utf8, model_chain, set_border_display_style, set_zone_layer, PcbIoPads};

fn is_valid_poly(pts: &[pads::ArcPoint]) -> bool {
    if pts.len() >= 3 {
        return true;
    }

    pts.len() == 1 && pts[0].is_arc && pts[0].arc.delta_angle.abs() >= 359.0
}

impl PcbIoPads<'_> {
    fn point(&self, x: f64, y: f64) -> V2 {
        V2 { x: self.scale_coord(x, true), y: self.scale_coord(y, false) }
    }

    fn new_track(&self, start: V2, mid: Option<V2>, end: V2, width: i32, layer: PcbLayerId, net: i32) -> BoardTrack {
        BoardTrack::Track(Track { start, mid, end, width, layer, has_solder_mask: false, local_solder_mask_margin: None, net, locked: false, uuid: Kiid::random() })
    }

    pub(super) fn load_tracks_and_vias(&mut self) {
        let parser = self.parser;
        let mut placed_through_vias: BTreeSet<(i32, i32)> = BTreeSet::new();

        let mut test_point_positions: BTreeSet<(i32, i32)> = BTreeSet::new();

        for tp in &parser.test_points {
            if tp.point_type == "VIA" {
                test_point_positions.insert((self.scale_coord(tp.x, true), self.scale_coord(tp.y, false)));
            }
        }

        for route in &parser.routes {
            let Some(net) = self.find_net(&route.net_name) else { continue };

            for track_def in &route.tracks {
                if track_def.points.len() < 2 {
                    continue;
                }

                let track_layer = self.get_mapped_layer(track_def.layer);

                if !track_layer.is_copper() {
                    continue;
                }

                let track_width = self.scale_size(track_def.width).max(self.min_object_size);

                for i in 0..track_def.points.len() - 1 {
                    let (p1, p2) = (&track_def.points[i], &track_def.points[i + 1]);

                    let start = self.point(p1.x, p1.y);
                    let end = self.point(p2.x, p2.y);

                    if (start - end).euclidean_norm() < 1000 {
                        continue;
                    }

                    if p2.is_arc {
                        let shape_arc = self.make_midpoint_arc(p1, p2, track_width);
                        let arc = self.new_track(shape_arc.p0(), Some(shape_arc.arc_mid()), shape_arc.p1(), track_width, track_layer, net);
                        self.board.tracks.push(arc);
                    } else {
                        let track = self.new_track(start, None, end, track_width, track_layer, net);
                        self.board.tracks.push(track);
                    }
                }
            }

            for via_def in &route.vias {
                let pos = self.point(via_def.location.x, via_def.location.y);

                if test_point_positions.contains(&(pos.x, pos.y)) {
                    continue;
                }

                let mut via_type = ViaType::Through;
                let def = parser.via_defs.get(&via_def.name);

                if let Some(def) = def {
                    via_type = match def.via_type {
                        pads::ViaType::Through => ViaType::Through,
                        pads::ViaType::Blind => ViaType::Blind,
                        pads::ViaType::Buried => ViaType::Buried,
                        pads::ViaType::Microvia => ViaType::Micro,
                    };
                }

                if via_type == ViaType::Through && !placed_through_vias.insert((pos.x, pos.y)) {
                    continue;
                }

                let mut via = Via::new();
                via.net = net;
                via.pos = pos;

                if let Some(def) = def {
                    let width = self.scale_size(def.size).max(self.min_object_size);
                    via.padstack.set_size(V2 { x: width, y: width }, F_CU);
                    let drill = self.scale_size(def.drill).max(self.min_object_size);
                    via.padstack.drill.size = V2 { x: drill, y: drill };

                    let start_layer = if def.start_layer > 0 { self.get_mapped_layer(def.start_layer) } else { UNDEFINED_LAYER };
                    let end_layer = if def.end_layer > 0 { self.get_mapped_layer(def.end_layer) } else { UNDEFINED_LAYER };

                    if start_layer != UNDEFINED_LAYER && end_layer != UNDEFINED_LAYER {
                        via.padstack.drill.start = start_layer;
                        via.padstack.drill.end = end_layer;
                        via.sanitize_layers(self.board.copper_layer_count);
                        via.via_type = via_type;
                    } else {
                        via.padstack.drill.start = F_CU;
                        via.padstack.drill.end = B_CU;
                        via.sanitize_layers(self.board.copper_layer_count);
                        via.via_type = ViaType::Through;
                    }

                    if !def.has_mask_front {
                        via.padstack.front_mask = Some(true);
                    }

                    if !def.has_mask_back {
                        via.padstack.back_mask = Some(true);
                    }
                } else {
                    let width = self.scale_size(20.0).max(self.min_object_size);
                    via.padstack.set_size(V2 { x: width, y: width }, F_CU);
                    let drill = self.scale_size(10.0).max(self.min_object_size);
                    via.padstack.drill.size = V2 { x: drill, y: drill };
                    via.padstack.drill.start = F_CU;
                    via.padstack.drill.end = B_CU;
                    via.sanitize_layers(self.board.copper_layer_count);
                    via.via_type = ViaType::Through;
                }

                self.board.tracks.push(BoardTrack::Via(via));
            }
        }
    }

    fn try_form_rectangle(&self, copper_shapes: &[pads::CopperShape], idx: usize) -> Option<(V2, V2)> {
        let is_rect_candidate = |cs: &pads::CopperShape| cs.outline.len() == 2 && !cs.outline[1].is_arc && !cs.filled && !cs.is_cutout;

        if idx + 3 >= copper_shapes.len() {
            return None;
        }

        let segs = &copper_shapes[idx..idx + 4];

        if !segs.iter().all(is_rect_candidate) {
            return None;
        }

        if segs[1..].iter().any(|seg| seg.net_name != segs[0].net_name) {
            return None;
        }

        if segs[1..].iter().any(|seg| seg.layer != segs[0].layer) {
            return None;
        }

        let mut pts = [V2::default(); 8];

        for i in 0..4 {
            pts[i * 2] = self.point(segs[i].outline[0].x, segs[i].outline[0].y);
            pts[i * 2 + 1] = self.point(segs[i].outline[1].x, segs[i].outline[1].y);
        }

        for i in 0..4 {
            let (s, e) = (pts[i * 2], pts[i * 2 + 1]);

            if s.x != e.x && s.y != e.y {
                return None;
            }
        }

        for i in 0..3 {
            if pts[i * 2 + 1] != pts[(i + 1) * 2] {
                return None;
            }
        }

        if pts[7] != pts[0] {
            return None;
        }

        let (mut min_x, mut max_x, mut min_y, mut max_y) = (pts[0].x, pts[0].x, pts[0].y, pts[0].y);

        for pt in &pts {
            min_x = min_x.min(pt.x);
            max_x = max_x.max(pt.x);
            min_y = min_y.min(pt.y);
            max_y = max_y.max(pt.y);
        }

        Some((V2 { x: min_x, y: min_y }, V2 { x: max_x, y: max_y }))
    }

    pub(super) fn load_copper_shapes(&mut self) {
        let parser = self.parser;
        let copper_shapes = &parser.copper_shapes;

        let mut idx = 0;

        while idx < copper_shapes.len() {
            let copper = &copper_shapes[idx];
            idx += 1;
            let current = idx - 1;

            if copper.outline.len() < 2 {
                continue;
            }

            if copper.is_cutout {
                continue;
            }

            let mut layer = self.get_mapped_layer(copper.layer);

            if layer == UNDEFINED_LAYER {
                layer = F_CU;
            }

            let width = self.scale_size(copper.width).max(self.min_object_size);

            if !layer.is_copper() {
                if let Some((min_corner, max_corner)) = self.try_form_rectangle(copper_shapes, current) {
                    let mut rect = Shape::new(ShapeType::Rectangle);
                    rect.base.start = min_corner;
                    rect.base.end = max_corner;
                    rect.base.stroke = Stroke::new(width, LineStyle::Solid);
                    rect.set_layer(layer);
                    self.board.drawings.push(Drawing::Shape(rect));

                    idx += 3;
                    continue;
                }

                for i in 0..copper.outline.len() - 1 {
                    let (p1, p2) = (&copper.outline[i], &copper.outline[i + 1]);

                    let start = self.point(p1.x, p1.y);
                    let end = self.point(p2.x, p2.y);

                    if (start - end).euclidean_norm() < 1000 {
                        continue;
                    }

                    let mut shape = Shape::new(ShapeType::Segment);

                    if p2.is_arc {
                        self.set_pcb_shape_arc(&mut shape, p1, p2);
                    } else {
                        shape.base.start = start;
                        shape.base.end = end;
                    }

                    shape.base.stroke = Stroke::new(width, LineStyle::Solid);
                    shape.set_layer(layer);
                    self.board.drawings.push(Drawing::Shape(shape));
                }

                continue;
            }

            let net = if copper.net_name.is_empty() { None } else { self.find_net(&copper.net_name) };

            if copper.filled {
                if copper.outline.len() < 3 {
                    continue;
                }

                let mut zone = Zone::new();
                set_zone_layer(&mut zone, layer);
                zone.is_rule_area = false;

                if let Some(net) = net {
                    zone.net = net;
                }

                let mut outline = ShapeLineChain::new();
                self.append_arc_points(&mut outline, &copper.outline);
                outline.set_closed(true);
                zone.outline.push(model_chain(&outline));
                set_border_display_style(&mut zone);

                self.board.zones.push(zone.into());
            } else {
                for i in 0..copper.outline.len() - 1 {
                    let (p1, p2) = (&copper.outline[i], &copper.outline[i + 1]);

                    let start = self.point(p1.x, p1.y);
                    let end = self.point(p2.x, p2.y);

                    if (start - end).euclidean_norm() < 1000 {
                        continue;
                    }

                    let net_code = net.unwrap_or(0);

                    if p2.is_arc {
                        let shape_arc = self.make_midpoint_arc(p1, p2, width);
                        let arc = self.new_track(shape_arc.p0(), Some(shape_arc.arc_mid()), shape_arc.p1(), width, layer, net_code);
                        self.board.tracks.push(arc);
                    } else {
                        let track = self.new_track(start, None, end, width, layer, net_code);
                        self.board.tracks.push(track);
                    }
                }
            }
        }
    }

    pub(super) fn load_cluster_groups(&mut self) {
        let parser = self.parser;

        if parser.clusters.is_empty() {
            return;
        }

        let mut net_to_cluster_map: BTreeMap<String, i32> = BTreeMap::new();

        for cluster in &parser.clusters {
            for net_name in &cluster.net_names {
                net_to_cluster_map.insert(super::common::convert_inverted_net_name(net_name), cluster.id);
            }
        }

        let mut cluster_groups: BTreeMap<i32, usize> = BTreeMap::new();

        for cluster in &parser.clusters {
            let group = Group { name: from_utf8(&cluster.name), uuid: Kiid::random(), locked: false, lib_id: None, members: Vec::new() };
            self.board.groups.push(group);
            cluster_groups.insert(cluster.id, self.board.groups.len() - 1);
        }

        for track in &self.board.tracks {
            let net_code = match track {
                BoardTrack::Track(track) => track.net,
                BoardTrack::Via(via) => via.net,
            };

            let net_name = &self.board.nets[net_code as usize];

            if let Some(cluster_id) = net_to_cluster_map.get(net_name) {
                if let Some(group_index) = cluster_groups.get(cluster_id) {
                    self.board.groups[*group_index].members.push(track.uuid());
                }
            }
        }
    }

    pub(super) fn load_zones(&mut self) {
        let parser = self.parser;
        let pours = &parser.pours;
        let params = &parser.parameters;

        let max_priority = pours.iter().map(|pour_def| pour_def.priority).fold(0, i32::max);

        let mut pour_zone_map: BTreeMap<String, usize> = BTreeMap::new();
        let mut hatout_to_parent: BTreeMap<String, String> = BTreeMap::new();

        for pour_def in pours {
            if pour_def.style == pads::PourStyle::Hatched {
                hatout_to_parent.insert(pour_def.name.clone(), pour_def.owner_pour.clone());
                continue;
            }

            if pour_def.style == pads::PourStyle::VoidOut || pour_def.thermal_type != pads::ThermalType::None {
                continue;
            }

            if pour_def.points.len() < 3 {
                continue;
            }

            let pour_layer = self.get_mapped_layer(pour_def.layer);

            if pour_layer == UNDEFINED_LAYER {
                continue;
            }

            let mut zone = Zone::new();
            set_zone_layer(&mut zone, pour_layer);

            let mut chain = ShapeLineChain::new();
            chain.set_closed(true);
            self.append_arc_points(&mut chain, &pour_def.points);
            zone.outline.push(model_chain(&chain));
            set_border_display_style(&mut zone);

            if pour_def.is_cutout {
                zone.is_rule_area = true;
                zone.do_not_allow_zone_fills = true;
                zone.do_not_allow_tracks = false;
                zone.do_not_allow_vias = false;
                zone.do_not_allow_pads = false;
                zone.do_not_allow_footprints = false;
                zone.name = format!("Cutout_{}", pour_def.owner_pour);
            } else {
                if let Some(net) = self.find_net(&pour_def.net_name) {
                    zone.net = net;
                }

                let kicad_priority = max_priority - pour_def.priority + 1;
                zone.priority = kicad_priority as u32;
                zone.min_thickness = self.scale_size(pour_def.width);

                zone.thermal_gap = self.scale_size(params.thermal_min_clearance);
                zone.thermal_spoke_width = self.scale_size(params.thermal_line_width);

                zone.pad_connection = ZoneConnection::Full;
            }

            self.board.zones.push(zone.into());
            pour_zone_map.insert(pour_def.name.clone(), self.board.zones.len() - 1);
        }

        for pour_def in pours {
            if pour_def.style != pads::PourStyle::Hatched {
                continue;
            }

            if !is_valid_poly(&pour_def.points) {
                continue;
            }

            let Some(zone_index) = pour_zone_map.get(&pour_def.owner_pour).copied() else { continue };

            let pour_layer = self.board.zones[zone_index].first_layer();

            let mut fill_poly = ShapePolySet::new();
            fill_poly.new_outline();
            self.append_arc_points(fill_poly.outline_mut(0), &pour_def.points);

            if fill_poly.coutline(0).point_count() >= 3 && fill_poly.is_polygon_self_intersecting(0) {
                fill_poly.simplify();
            }

            fill_poly.inflate(self.scale_size(pour_def.width) / 2, CornerStrategy::RoundAllCorners, ARC_HIGH_DEF, false);

            let mut all_voids = ShapePolySet::new();

            for void_def in pours {
                if void_def.style != pads::PourStyle::VoidOut {
                    continue;
                }

                if !is_valid_poly(&void_def.points) {
                    continue;
                }

                let Some(parent) = hatout_to_parent.get(&void_def.owner_pour) else { continue };

                if *parent != pour_def.owner_pour {
                    continue;
                }

                let mut void_poly = ShapePolySet::new();
                void_poly.new_outline();
                self.append_arc_points(void_poly.outline_mut(0), &void_def.points);
                void_poly.inflate(self.scale_size(void_def.width) / 2, CornerStrategy::RoundAllCorners, ARC_HIGH_DEF, false);

                all_voids.append_set(&void_poly);
            }

            if all_voids.outline_count() > 0 {
                fill_poly.boolean_subtract(&all_voids);
            }

            let outlines = (0..fill_poly.outline_count()).map(|i| model_chain(fill_poly.coutline(i))).collect();
            let zone = &mut self.board.zones[zone_index];
            zone.fills.insert(pour_layer, ZoneFill { outlines, islands: BTreeSet::new() });
            zone.is_filled = true;
        }
    }
}
