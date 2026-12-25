// Port of KiCad 10.0.8 pcbnew/pcb_io/cadstar/cadstar_pcb_archive_loader.cpp (loadNets, loadTextVariables, loadNetTracks, loadNetVia, makeTracksFromShapes, applyRouteOffset, getKiCadNet).

use std::collections::BTreeMap;

use crate::io_error::IoError;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::layer::{PcbLayerId, F_CU, UNDEFINED_LAYER};
use crate::pcb::netclass::{NetClass, DEFAULT};
use crate::pcb::shape::ShapeType;
use crate::pcb::track::{BoardTrack, Track, Via, ViaType};

use super::archive::Result;
use super::pcb_layout::{ConnectionPcb, NetPcb, NetVia, Route, RouteVertex};
use super::pcb_loader::{CadstarPcbArchiveLoader, DEFAULT_TRACK_WIDTH};
use super::pcb_loader_draw::{Transform, VertexShape};
use super::pcb_parser::PadShapeType;

fn apply_route_offset(point_to_offset: &mut V2, ref_point: V2, offset_amount: i32) {
    let v = *point_to_offset - ref_point;
    let new_length = v.euclidean_norm() - offset_amount;
    if new_length > 0 {
        *point_to_offset = v.resize(new_length) + ref_point;
    } else {
        *point_to_offset = ref_point;
    }
}

fn track_length(track: &Track) -> f64 {
    match track.mid {
        Some(mid) => ShapeArc::new(track.start, mid, track.end, 0).length(),
        None => f64::from((track.end - track.start).euclidean_norm()),
    }
}

impl CadstarPcbArchiveLoader<'_> {
    fn route_code_width(&self, route_code_id: &str) -> i64 {
        match self.a.assignments.codedefs.base.route_codes.get(route_code_id) {
            Some(rc) if rc.optimal_width > 0 => rc.optimal_width,
            _ => i64::from(DEFAULT_TRACK_WIDTH) / i64::from(self.a.kicad_unit_multiplier),
        }
    }

    fn vertex_width(&self, vertex: &RouteVertex, route_code_id: &str) -> i64 {
        if vertex.route_width_is_explicit { vertex.route_width } else { self.route_code_width(route_code_id) }
    }

    fn junction_size(&self, net: &NetPcb, jpt_net_elem_id: &str, connection_to_ignore: &ConnectionPcb) -> i32 {
        let mut jptsize = i32::MAX;
        for connection in &net.connections {
            let vertices = &connection.route.route_vertices;
            if vertices.is_empty() {
                continue;
            }
            if connection.base.start_node == connection_to_ignore.base.start_node && connection.base.end_node == connection_to_ignore.base.end_node {
                continue;
            }
            if connection.base.start_node == jpt_net_elem_id {
                let s = self.get_kicad_length(self.vertex_width(&vertices[0], &connection.base.route_code_id));
                jptsize = jptsize.max(s);
            } else if connection.base.end_node == jpt_net_elem_id {
                let s = self.get_kicad_length(self.vertex_width(&vertices[vertices.len() - 1], &connection.base.route_code_id));
                jptsize = jptsize.max(s);
            }
        }
        let ignored_vertices = &connection_to_ignore.route.route_vertices;
        if jptsize == i32::MAX && !ignored_vertices.is_empty() {
            let vertex = if connection_to_ignore.base.end_node == jpt_net_elem_id { &ignored_vertices[ignored_vertices.len() - 1] } else { &ignored_vertices[0] };
            jptsize = self.get_kicad_length(self.vertex_width(vertex, &connection_to_ignore.base.route_code_id));
        }
        jptsize
    }

    pub(super) fn load_nets(&mut self) -> Result<()> {
        for net in self.a.layout.nets.values() {
            let mut netname_for_error_reporting = net.base.name.clone();
            let mut netelement_sizes: BTreeMap<String, i32> = BTreeMap::new();
            if netname_for_error_reporting.is_empty() {
                netname_for_error_reporting = format!("${}", net.base.signal_num);
            }
            for (id, via) in &net.vias {
                let via_size = self.load_net_via(&net.base.id, via);
                netelement_sizes.entry(id.clone()).or_insert(via_size);
            }
            for (id, pin) in &net.pins {
                let Some(&fp_index) = self.component_map.get(&pin.component_id) else {
                    self.warning(format!(
                        "The net '{netname_for_error_reporting}' references component ID '{}' which does not exist. This has been ignored.",
                        pin.component_id
                    ));
                    continue;
                };
                let pad_count = self.board.footprints[fp_index].pads.len() as i64;
                if pin.pad_id - 1 > pad_count {
                    let reference = self.board.footprints[fp_index].reference().to_string();
                    self.warning(format!(
                        "The net '{netname_for_error_reporting}' references non-existent pad index '{}' in component '{reference}'. This has been ignored.",
                        pin.pad_id
                    ));
                    continue;
                }
                let pad_index = self.pad_reference(fp_index, pin.pad_id)?;
                let netcode = self.get_kicad_net(&net.base.id);
                self.board.footprints[fp_index].pads[pad_index].net = netcode;
                let symdefid = &self.a.layout.components[&pin.component_id].symdef_id;
                let copper_pads = self.librarycopperpads.get(symdefid).and_then(|assoc| assoc.get(&pin.pad_id)).cloned().unwrap_or_default();
                for copper_pad_id in copper_pads {
                    let index = self.pad_reference(fp_index, copper_pad_id)?;
                    let netcode = self.get_kicad_net(&net.base.id);
                    self.board.footprints[fp_index].pads[index].net = netcode;
                }
                let size = self.board.footprints[fp_index].pads[pad_index].size(F_CU);
                netelement_sizes.entry(id.clone()).or_insert(size.x.min(size.y));
            }
            for connection in &net.connections {
                let mut start_size = i32::MAX;
                let mut end_size = i32::MAX;
                if let Some(&size) = netelement_sizes.get(&connection.base.start_node) {
                    start_size = size;
                } else if net.junctions.contains_key(&connection.base.start_node) {
                    start_size = self.junction_size(net, &connection.base.start_node, connection);
                }
                if let Some(&size) = netelement_sizes.get(&connection.base.end_node) {
                    end_size = size;
                } else if net.junctions.contains_key(&connection.base.end_node) {
                    end_size = self.junction_size(net, &connection.base.end_node, connection);
                }
                start_size /= self.a.kicad_unit_multiplier;
                end_size /= self.a.kicad_unit_multiplier;
                if !connection.unrouted {
                    let default_width = self.route_code_width(&connection.base.route_code_id);
                    self.load_net_tracks(&net.base.id, &connection.route, default_width, i64::from(start_size), i64::from(end_size));
                }
            }
        }
        Ok(())
    }

    fn pad_reference(&self, fp_index: usize, cadstar_pad_id: i64) -> Result<usize> {
        let footprint = &self.board.footprints[fp_index];
        let index = (cadstar_pad_id - 1) as usize;
        if index >= footprint.pads.len() {
            return Err(IoError::new(format!(
                "Unable to find pad index '{cadstar_pad_id}' in footprint '{}'.",
                footprint.reference()
            )));
        }
        Ok(index)
    }

    pub(super) fn load_text_variables(&mut self) {
        self.error("Text Variables could not be set as there is no project loaded.".into());
    }

    fn load_net_tracks(&mut self, cadstar_net_id: &str, route: &Route, default_route_width: i64, start_width: i64, end_width: i64) {
        if route.route_vertices.is_empty() {
            return;
        }
        let mut route_vertices = route.route_vertices.clone();
        for v in &mut route_vertices {
            if !v.route_width_is_explicit {
                v.route_width = default_route_width;
            }
        }
        if start_width < route_vertices[0].route_width {
            let mut new_front_vertex = route.route_vertices[0].clone();
            new_front_vertex.route_width = start_width;
            new_front_vertex.vertex.end = route.start_point;
            route_vertices.insert(0, new_front_vertex);
        }
        if end_width < route_vertices[route_vertices.len() - 1].route_width {
            let mut new_back_vertex = route.route_vertices[route.route_vertices.len() - 1].clone();
            new_back_vertex.route_width = end_width;
            route_vertices.push(new_back_vertex);
        }
        let layer = self.get_kicad_layer(&route.layer_id);
        let mut shapes = Vec::new();
        let mut prev_end = route.start_point;
        for v in &route_vertices {
            let mut vs = self.get_shape_from_vertex(prev_end, &v.vertex, &Transform::NONE);
            vs.shape.set_layer(layer);
            vs.shape.base.stroke.width = self.get_kicad_length(v.route_width);
            vs.shape.locked = v.fixed;
            shapes.push(vs);
            prev_end = v.vertex.end;
            if !self.done_tear_drop_warning && (v.teardrop_at_end || v.teardrop_at_start) {
                self.error("The CADSTAR design contains teardrops. This importer does not yet support them, so the teardrops in the design have been ignored.".into());
                self.done_tear_drop_warning = true;
            }
        }
        let net = self.get_kicad_net(cadstar_net_id);
        self.make_tracks_from_shapes(&shapes, net, UNDEFINED_LAYER, -1);
    }

    fn load_net_via(&mut self, cadstar_net_id: &str, cadstar_via: &NetVia) -> i32 {
        let cs_via_code = self.get_via_code(&cadstar_via.via_code_id);
        let cs_layer_pair = self.get_layer_pair(&cadstar_via.layer_pair_id);
        let mut via = Via::new();
        via.pos = self.get_kicad_point(cadstar_via.location.v2());
        let drill = self.get_kicad_length(cs_via_code.drill_diameter);
        via.padstack.drill.size = V2::new(drill, drill);
        via.locked = cadstar_via.fixed;
        let width = self.get_kicad_length(cs_via_code.shape.size);
        if cs_via_code.shape.shape_type != PadShapeType::Circle {
            self.error(format!(
                "The CADSTAR via code '{}' has different shape from a circle defined. KiCad only supports circular vias so this via type has been changed to be a via with circular shape of {:.2} mm diameter.",
                cs_via_code.name,
                f64::from(width) / 1e6
            ));
        }
        via.padstack.copper_layer_mut(F_CU).shape.size = V2::new(width, width);
        let max_physical_layer = self.a.assignments.technology.max_physical_layer;
        let start_layer_outside = cs_layer_pair.physical_layer_start == 1 || cs_layer_pair.physical_layer_start == max_physical_layer;
        let end_layer_outside = cs_layer_pair.physical_layer_end == 1 || cs_layer_pair.physical_layer_end == max_physical_layer;
        via.via_type = match (start_layer_outside, end_layer_outside) {
            (true, true) => ViaType::Through,
            (false, false) => ViaType::Buried,
            _ => ViaType::Blind,
        };
        via.padstack.drill.start = self.get_kicad_copper_layer_id(cs_layer_pair.physical_layer_start);
        via.padstack.drill.end = self.get_kicad_copper_layer_id(cs_layer_pair.physical_layer_end);
        via.sanitize_layers(self.board.copper_layer_count);
        via.net = self.get_kicad_net(cadstar_net_id);
        self.board.tracks.push(BoardTrack::Via(via));
        width
    }

    pub(super) fn make_tracks_from_shapes(&mut self, shapes: &[VertexShape], net: i32, layer_override: PcbLayerId, width_override: i32) {
        let mut prev_track: Option<Track> = None;

        let add_track = |board_tracks: &mut Vec<BoardTrack>, track: Track| {
            if track_length(&track) != 0.0 {
                board_tracks.push(BoardTrack::Track(track));
            }
        };
        for vs in shapes {
            let shape = &vs.shape;
            let (start, mid, end) = match shape.base.shape {
                ShapeType::Arc => {
                    let mut arc = ShapeArc::new(shape.base.start, shape.base.arc_mid(), shape.base.end, 0);
                    if vs.ends_swapped {
                        arc.reverse();
                    }
                    (arc.p0(), Some(arc.arc_mid()), arc.p1())
                }
                ShapeType::Segment => (shape.base.start, None, shape.base.end),
                _ => continue,
            };
            let mut current = Track {
                start,
                mid,
                end,
                width: if width_override == -1 { shape.base.stroke.width.max(0) } else { width_override },
                layer: if layer_override == UNDEFINED_LAYER { shape.layer } else { layer_override },
                has_solder_mask: false,
                local_solder_mask_margin: None,
                net,
                locked: shape.locked,
                uuid: Kiid::random(),
            };
            if let Some(prev) = prev_track.as_mut() {
                let offset_amount = current.width / 2 - prev.width / 2;
                if offset_amount > 0 {
                    let mut new_start = current.start;
                    apply_route_offset(&mut new_start, current.end, offset_amount);
                    current.start = new_start;
                } else if offset_amount < 0 {
                    let mut new_end = prev.end;
                    apply_route_offset(&mut new_end, prev.start, -offset_amount);
                    prev.end = new_end;
                }
                if current.start != prev.end {
                    let synth_track = Track {
                        start: prev.end,
                        mid: None,
                        end: current.start,
                        width: current.width.min(prev.width),
                        layer: current.layer,
                        has_solder_mask: false,
                        local_solder_mask_margin: None,
                        net: current.net,
                        locked: current.locked,
                        uuid: Kiid::random(),
                    };
                    add_track(&mut self.board.tracks, synth_track);
                }
            }
            if let Some(prev) = prev_track.take() {
                add_track(&mut self.board.tracks, prev);
            }
            prev_track = Some(current);

        }
        if let Some(last) = prev_track {
            add_track(&mut self.board.tracks, last);
        }
    }

    fn net_class_of(&mut self, key: &(String, String, String)) -> String {
        if let Some(name) = self.net_class_map.get(key) {
            return name.clone();
        }
        let (route_code_id, net_class_id, spacing_class_id) = key;
        let codedefs = &self.a.assignments.codedefs;
        let Some(route_code) = codedefs.base.route_codes.get(route_code_id).filter(|code| !route_code_id.is_empty() && code.optimal_width > 0) else {
            return DEFAULT.to_string();
        };
        let mut name = format!("Route code: {}", route_code.name);
        if !net_class_id.is_empty() {
            name.push_str(&format!(" | Net class: {}", codedefs.base.net_classes.get(net_class_id).map_or("", |class| class.name.as_str())));
        }
        if !spacing_class_id.is_empty() {
            name.push_str(&format!(" | Spacing class: {}", codedefs.base.spacing_class_names.get(spacing_class_id).map_or("", |class| class.name.as_str())));
        }
        let width = self.get_kicad_length(route_code.optimal_width);
        let mut netclass = NetClass::new(&name, true);
        netclass.track_width.set(width, &name);
        self.net_settings.net_classes.insert(name.clone(), netclass);
        self.net_class_map.insert(key.clone(), name.clone());
        name
    }

    pub(super) fn get_kicad_net(&mut self, cadstar_net_id: &str) -> i32 {
        if cadstar_net_id.is_empty() {
            return 0;
        }
        if let Some(&code) = self.net_map.get(cadstar_net_id) {
            return code;
        }
        let Some(cs_net) = self.a.layout.nets.get(cadstar_net_id) else {
            return 0;
        };
        let mut new_name = cs_net.base.name.clone();
        if cs_net.base.name.is_empty() {
            if let Some(first_pin) = cs_net.pins.values().next() {
                let reference = self.component_map.get(&first_pin.component_id).map(|&i| self.board.footprints[i].reference().to_string()).unwrap_or_default();
                new_name = format!("Net-({reference}-Pad{})", first_pin.pad_id);
            } else {
                new_name = format!("csNet-{}", cs_net.base.signal_num);
            }
        }
        if !self.done_net_class_warning && !cs_net.base.net_class_id.is_empty() && cs_net.base.net_class_id != "NONE" {
            self.message("The CADSTAR design contains nets with a 'Net Class' assigned. KiCad does not have an equivalent to CADSTAR's Net Class so these elements were not imported. Note: KiCad's version of 'Net Class' is closer to CADSTAR's 'Net Route Code' (which has been imported for all nets).".into());
            self.done_net_class_warning = true;
        }
        if !self.done_spacing_class_warning && !cs_net.base.spacing_class_id.is_empty() && cs_net.base.spacing_class_id != "NONE" {
            self.warning("The CADSTAR design contains nets with a 'Spacing Class' assigned. KiCad does not have an equivalent to CADSTAR's Spacing Class so these elements were not imported. Please review the design rules as copper pours may be affected by this.".into());
            self.done_spacing_class_warning = true;
        }
        self.num_nets += 1;
        let code = self.num_nets;
        let key = (cs_net.base.route_code_id.clone(), cs_net.base.net_class_id.clone(), cs_net.base.spacing_class_id.clone());
        let class_name = self.net_class_of(&key);
        self.net_settings.set_netclass_pattern_assignment(&new_name, &class_name);
        self.board.nets.push(new_name);
        self.net_map.insert(cadstar_net_id.to_string(), code);
        code
    }
}
