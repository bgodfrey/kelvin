// Port of KiCad 10.0.8 pcbnew/pcb_io/ipc2581/pcb_io_ipc2581.cpp (generateLayerFeatures, generateLayerSetNet,
// generateLayerSetDrill, generateLayerSetAuxilliary).

use std::collections::BTreeMap;

use crate::pcb::footprint_flip::flip_layer;
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::pad::PadAttrib;
use crate::pcb::shape::{FillType, LineStyle, Shape, ShapeType};
use crate::pcb::text::Text;
use crate::pcb::textbox::TextBox;
use crate::pcb::text_polygons::draw_rotation;
use crate::pcb::text_vars::{shown_text, textbox_shown_text};
use crate::pcb::track::BoardTrack;
use crate::pcb::units::ki_round;
use crate::pcb::zone::TeardropType;

use super::super::layer_items::LayerItem as Feature;
use super::super::hash_eda::{textbox_key, HASH_POS, REL_COORD};
use super::package::is_opposite_side_silk;
use super::step::circle_shape;
use super::xml::NodeId;
use super::{AuxLayerType, HoleItem, Ipc2581Writer};

impl Ipc2581Writer<'_> {
    fn net_name(&mut self, net: i32) -> String {
        let name = self.board.nets.get(net as usize).cloned().unwrap_or_default();
        self.gen_string(&name, Some("NET"))
    }

    pub(super) fn generate_layer_features(&mut self, step: NodeId) {
        let board = self.board;
        let layers = board.enabled_layers.seq();
        let mut elements: BTreeMap<PcbLayerId, BTreeMap<i32, Vec<Feature>>> = BTreeMap::new();
        let mut push = |layer: PcbLayerId, net: i32, feature: Feature| elements.entry(layer).or_default().entry(net.max(0)).or_default().push(feature);
        for (index, track) in board.tracks.iter().enumerate() {
            match track {
                BoardTrack::Via(via) => {
                    let flash = self.via_flash(index);
                    for &layer in &layers {
                        if flash(layer) {
                            push(layer, via.net, Feature::Track(index));
                        }
                    }
                }
                BoardTrack::Track(track) => push(track.layer, track.net, Feature::Track(index)),
            }
        }
        for (index, zone) in board.zones.iter().enumerate() {
            for layer in zone.layers.seq() {
                push(layer, zone.net, Feature::Zone(index));
            }
        }
        for (index, drawing) in board.drawings.iter().enumerate() {
            let net = match drawing {
                Drawing::Shape(shape) => shape.net,
                _ => 0,
            };
            push(drawing.layer(), net, Feature::Drawing(index));
        }
        for (fi, fp) in board.footprints.iter().enumerate() {
            for (index, field) in fp.fields.iter().enumerate() {
                push(field.text.layer, 0, Feature::Field(fi, index));
            }
            for (index, drawing) in fp.drawings.iter().enumerate() {
                for layer in drawing.layer_set().seq() {
                    push(layer, 0, Feature::FootprintDrawing(fi, index));
                }
            }
            for (pi, pad) in fp.pads.iter().enumerate() {
                let flash = self.board_pad_flash(fi, pi);
                for layer in pad.padstack.layer_set.seq() {
                    if flash(layer) {
                        push(layer, pad.net, Feature::Pad(fi, pi));
                    }
                }
                let on = |layer: PcbLayerId| pad.padstack.layer_set.contains(layer);
                if !on(F_MASK) && !on(B_MASK) {
                    if on(F_CU) && flash(F_CU) {
                        push(F_MASK, pad.net, Feature::Pad(fi, pi));
                    }
                    if on(B_CU) && flash(B_CU) {
                        push(B_MASK, pad.net, Feature::Pad(fi, pi));
                    }
                }
            }
        }
        let mut nets: Vec<(&str, i32)> = board.nets.iter().enumerate().map(|(code, name)| (name.as_str(), code as i32)).collect();
        nets.sort();
        for &layer in &layers {
            let layer_node = self.append_node(step, "LayerFeature");
            let layer_ref = self.layer_name_map.entry(layer).or_default().clone();
            self.add_attribute(layer_node, "layerRef", &layer_ref);
            for &(_, net) in &nets {
                let Some(mut items) = elements.get_mut(&layer).and_then(|nets| nets.remove(&net)) else { continue };
                if items.is_empty() {
                    continue;
                }
                items.sort_by_key(|&feature| feature.order(board));
                self.generate_layer_set_net(layer_node, layer, net, &items);
            }
            if !self.doc.has_children(layer_node) {
                self.doc.remove_child(step, layer_node);
            }
        }
    }

    fn generate_layer_set_net(&mut self, layer_node: NodeId, layer: PcbLayerId, net: i32, items: &[Feature]) {
        let board = self.board;
        let layer_set = self.append_node(layer_node, "Set");
        let feature_set = self.append_node(layer_set, "Features");
        let special = self.append_node(feature_set, "UserSpecial");
        let mut has_via = false;
        let mut has_pad = false;
        let mut pad_set: Option<NodeId> = None;
        let mut via_set: Option<NodeId> = None;
        let mut teardrop_features: Option<NodeId> = None;
        let mut teardrop_warning = false;
        let first_connected = !matches!(items[0], Feature::Field(..))
            && !matches!(items[0], Feature::Drawing(i) if !matches!(board.drawings[i], Drawing::Shape(_) | Drawing::TextBox(_)))
            && !matches!(items[0], Feature::FootprintDrawing(f, i) if !matches!(board.footprints[f].drawings[i], Drawing::Shape(_) | Drawing::TextBox(_)));
        if layer.is_copper() && first_connected && net > 0 {
            let name = self.net_name(net);
            self.add_attribute(layer_set, "net", &name);
        }
        for &feature in items {
            match feature {
                Feature::Track(index) => match &board.tracks[index] {
                    BoardTrack::Track(track) => {
                        let mut shape = Shape::new(if track.mid.is_some() { ShapeType::Arc } else { ShapeType::Segment });
                        match track.mid {
                            Some(mid) => shape.base.set_arc_geometry(track.start, mid, track.end),
                            None => {
                                shape.base.start = track.start;
                                shape.base.end = track.end;
                            }
                        }
                        shape.base.stroke.width = track.width;
                        self.add_shape(special, &shape, None, false);
                    }
                    BoardTrack::Via(via) => {
                        let node = match via_set {
                            Some(node) => node,
                            None => {
                                let node = if !has_pad {
                                    has_via = true;
                                    layer_set
                                } else {
                                    let node = self.append_node(layer_set, "Set");
                                    if via.net > 0 {
                                        let name = self.net_name(via.net);
                                        self.add_attribute(node, "net", &name);
                                    }
                                    node
                                };
                                self.add_attribute(node, "padUsage", "VIA");
                                via_set = Some(node);
                                node
                            }
                        };
                        self.add_via(node, index, via, layer);
                    }
                },
                Feature::Zone(index) => {
                    let zone = &board.zones[index];
                    let mut target = special;
                    if zone.teardrop_type != TeardropType::None {
                        if self.version > 'B' {
                            let node = match teardrop_features {
                                Some(node) => node,
                                None => {
                                    let set = self.append_node(layer_node, "Set");
                                    self.add_attribute(set, "geometryUsage", "TEARDROP");
                                    if zone.net > 0 {
                                        let name = self.net_name(zone.net);
                                        self.add_attribute(set, "net", &name);
                                    }
                                    let features = self.append_node(set, "Features");
                                    self.add_location_node(features, 0.0, 0.0);
                                    let node = self.append_node(features, "UserSpecial");
                                    teardrop_features = Some(node);
                                    node
                                }
                            };
                            target = node;
                        } else if !teardrop_warning {
                            self.report(
                                "Teardrops are not supported in IPC-2581 revision B; they were exported as zones.",
                                super::super::Severity::Warning,
                            );
                            teardrop_warning = true;
                        }
                    }
                    let fill = zone.fill_poly_set(layer);
                    for outline in 0..fill.outline_count() {
                        self.add_contour_node(target, &fill, outline, FillType::FilledShape, 0, LineStyle::Solid);
                    }
                }
                Feature::Pad(fi, pi) => {
                    let node = match pad_set {
                        Some(node) => node,
                        None => {
                            let node = if !has_via {
                                has_pad = true;
                                layer_set
                            } else {
                                let node = self.append_node(layer_node, "Set");
                                let pad_net = board.footprints[fi].pads[pi].net;
                                if pad_net > 0 {
                                    let name = self.net_name(pad_net);
                                    self.add_attribute(node, "net", &name);
                                }
                                node
                            };
                            pad_set = Some(node);
                            node
                        }
                    };
                    let pad_layer = if board.footprints[fi].is_flipped() { flip_layer(board, layer) } else { layer };
                    self.add_pad(node, fi, pi, pad_layer);
                }
                Feature::Drawing(index) => match &board.drawings[index] {
                    Drawing::Shape(shape) => self.add_board_shape(layer_node, special, shape),
                    Drawing::Text(text) => self.add_feature_text(layer_node, None, text),
                    Drawing::TextBox(textbox) => self.add_feature_textbox(layer_node, None, textbox),
                    _ => {}
                },
                Feature::FootprintDrawing(fi, index) => match &board.footprints[fi].drawings[index] {
                    Drawing::Shape(shape) => self.add_footprint_shape(layer_node, fi, shape),
                    Drawing::Text(text) => self.add_feature_text(layer_node, Some(fi), text),
                    Drawing::TextBox(textbox) => self.add_feature_textbox(layer_node, Some(fi), textbox),
                    _ => {}
                },
                Feature::Field(fi, index) => self.add_feature_text(layer_node, Some(fi), &board.footprints[fi].fields[index].text),
            }
        }
        if !self.doc.has_children(special) {
            self.doc.remove_child(feature_set, special);
        }
        if !self.doc.has_children(feature_set) {
            self.doc.remove_child(layer_set, feature_set);
        }
        if !self.doc.has_children(layer_set) {
            self.doc.remove_child(layer_node, layer_set);
        }
    }

    fn add_board_shape(&mut self, layer_node: NodeId, special: NodeId, shape: &Shape) {
        if matches!(shape.base.shape, ShapeType::Circle | ShapeType::Rectangle | ShapeType::Poly) {
            let set = self.append_node(layer_node, "Set");
            if shape.net > 0 {
                let name = self.net_name(shape.net);
                self.add_attribute(set, "net", &name);
            }
            let features = self.append_node(set, "Features");
            self.add_shape_location_node(features, shape);
            self.add_shape(features, shape, None, false);
        } else {
            self.add_shape(special, shape, None, false);
        }
    }

    fn add_footprint_shape(&mut self, layer_node: NodeId, fi: usize, shape: &Shape) {
        let fp = &self.board.footprints[fi];
        let set = self.append_node(layer_node, "Set");
        if self.version > 'B' {
            self.add_attribute(set, "geometryUsage", "GRAPHIC");
        }
        if !(self.version == 'B' && is_opposite_side_silk(fp, shape.layer)) {
            let name = self.component_name(fi);
            self.add_attribute(set, "componentRef", &name);
        }
        let features = self.append_node(set, "Features");
        self.add_shape_location_node(features, shape);
        self.add_shape(features, shape, Some(fp), false);
    }

    fn append_text_set(&mut self, layer_node: NodeId, fi: Option<usize>, layer: PcbLayerId, shown: &str) -> NodeId {
        let set = self.append_node(layer_node, "Set");
        if self.version > 'B' {
            self.add_attribute(set, "geometryUsage", "TEXT");
        }
        if let Some(fi) = fi.filter(|&fi| !(self.version == 'B' && is_opposite_side_silk(&self.board.footprints[fi], layer))) {
            let name = self.component_name(fi);
            self.add_attribute(set, "componentRef", &name);
        }
        let attribute = self.append_node(set, "NonstandardAttribute");
        self.add_attribute(attribute, "name", "TEXT");
        self.add_attribute(attribute, "value", shown);
        self.add_attribute(attribute, "type", "STRING");
        set
    }

    fn add_feature_text(&mut self, layer_node: NodeId, fi: Option<usize>, text: &Text) {
        let board = self.board;
        let fp = fi.map(|i| &*board.footprints[i]);
        let shown = shown_text(board, fp, text, 0);
        if !text.base.visible || shown.is_empty() {
            return;
        }
        let is_whitespace = shown.trim().is_empty();
        let is_knockout = text.knockout;
        if is_whitespace && !is_knockout {
            return;
        }
        let set = self.append_text_set(layer_node, fi, text.layer, &shown);
        let glyphs = self.append_node(set, "Features");
        self.add_location_node(glyphs, 0.0, 0.0);
        if is_knockout {
            self.add_knockout_text(glyphs, fp, text);
        } else {
            let rotation = draw_rotation(&text.base, fp.is_some());
            self.add_text(glyphs, &text.base, &shown, rotation);
        }
    }

    fn add_feature_textbox(&mut self, layer_node: NodeId, fi: Option<usize>, textbox: &TextBox) {
        let board = self.board;
        let fp = fi.map(|i| &*board.footprints[i]);
        let shown = textbox_shown_text(board, fp, textbox, 0);
        if !textbox.text.visible || shown.is_empty() {
            return;
        }
        let is_whitespace = shown.trim().is_empty();
        let has_border = textbox.border_enabled;
        if is_whitespace && !has_border {
            return;
        }
        let set = self.append_text_set(layer_node, fi, textbox.layer, &shown);
        if !is_whitespace {
            let glyphs = self.append_node(set, "Features");
            self.add_location_node(glyphs, 0.0, 0.0);
            self.add_text(glyphs, &textbox.text, &shown, textbox.text.angle);
        }
        if has_border {
            let border = self.append_node(set, "Features");
            self.add_eda_shape_location_node(border, &textbox.shape);
            self.add_eda_shape(border, &textbox.shape, textbox_key(textbox, fp, HASH_POS | REL_COORD), false);
        }
    }

    pub(super) fn generate_layer_set_drill(&mut self, step: NodeId) {
        let board = self.board;
        let mut hole_count = 1;
        let drill_layers = std::mem::take(&mut self.drill_layers);
        for (&(top, bottom), items) in &drill_layers {
            let layer_node = self.append_node(step, "LayerFeature");
            let layer_ref = self.gen_layers_string(top, bottom, "DRILL");
            self.add_attribute(layer_node, "layerRef", &layer_ref);
            for &item in items {
                let (key, net, diameter, plating, pos) = match item {
                    HoleItem::Via(index) => {
                        let BoardTrack::Via(via) = &board.tracks[index] else { unreachable!("a drill item is a via") };
                        let flash = self.via_flash(index);
                        (self.via_padstack_key(via, flash), via.net, via.drill_value(&self.board.legacy, self.board.net_name(via.net)), "VIA", via.pos)
                    }
                    HoleItem::Pad(fi, pi) => {
                        let fp = &board.footprints[fi];
                        let pad = &fp.pads[pi];
                        let flash = self.board_pad_flash(fi, pi);
                        let plating = if pad.attribute == PadAttrib::Pth { "PLATED" } else { "NONPLATED" };
                        (self.pad_padstack_key(pad, Some(fp), flash), pad.net, pad.padstack.drill.size.x, plating, pad.pos)
                    }
                };
                let Some(padstack) = self.padstack_dict.get(&key).cloned() else {
                    let message = match item {
                        HoleItem::Via(_) => "Via uses unsupported padstack; omitted from drill data.",
                        HoleItem::Pad(..) => "Pad uses unsupported padstack; hole was omitted from drill data.",
                    };
                    self.report(message, super::super::Severity::Warning);
                    continue;
                };
                let set = self.append_node(layer_node, "Set");
                self.add_attribute(set, "geometry", &padstack);
                if net > 0 {
                    let name = self.net_name(net);
                    self.add_attribute(set, "net", &name);
                }
                let hole = self.append_node(set, "Hole");
                self.add_attribute(hole, "name", &format!("H{hole_count}"));
                hole_count += 1;
                let diameter = self.float_val(self.scale * diameter as f64);
                self.add_attribute(hole, "diameter", &diameter);
                self.add_attribute(hole, "platingStatus", plating);
                self.add_attribute(hole, "plusTol", "0.0");
                self.add_attribute(hole, "minusTol", "0.0");
                self.add_xy(hole, pos, None);
                self.add_backdrill_spec_refs(hole, &padstack);
            }
        }
        self.drill_layers = drill_layers;
        let mut hole_count = 1;
        let slot_holes = std::mem::take(&mut self.slot_holes);
        for (&(top, bottom), pads) in &slot_holes {
            let layer_node = self.append_node(step, "LayerFeature");
            let layer_ref = self.gen_layers_string(top, bottom, "SLOT");
            self.add_attribute(layer_node, "layerRef", &layer_ref);
            for &(fi, pi) in pads {
                let pad = &board.footprints[fi].pads[pi];
                let set = self.append_node(layer_node, "Set");
                if pad.net > 0 {
                    let name = self.net_name(pad.net);
                    self.add_attribute(set, "net", &name);
                }
                self.add_slot_cavity(set, pad, &format!("SLOT{hole_count}"));
                hole_count += 1;
            }
        }
        self.slot_holes = slot_holes;
    }

    pub(super) fn generate_layer_set_auxilliary(&mut self, step: NodeId) {
        let board = self.board;
        let auxiliary = std::mem::take(&mut self.auxiliary_layers);
        for (&(kind, first, second), vias) in &auxiliary {
            let (name, hole) = match kind {
                AuxLayerType::Covering => ("COVERING", false),
                AuxLayerType::Plugging => ("PLUGGING", true),
                AuxLayerType::Tenting => ("TENTING", false),
                AuxLayerType::Filling => ("FILLING", true),
                AuxLayerType::Capping => ("CAPPING", true),
            };
            let layer_node = self.append_node(step, "LayerFeature");
            let layer_ref = if second == UNDEFINED_LAYER {
                self.gen_layer_string(first, name)
            } else {
                self.gen_layers_string(first, second, name)
            };
            self.add_attribute(layer_node, "layerRef", &layer_ref);
            let set = self.append_node(layer_node, "Set");
            for &index in vias {
                let BoardTrack::Via(via) = &board.tracks[index] else { continue };
                let radius = if hole { ki_round(via.drill_value(&self.board.legacy, self.board.net_name(via.net)) as f64 / 2.0) } else { ki_round(via.width(first) as f64 / 2.0) };
                let shape = circle_shape(crate::geom::V2::ZERO, crate::geom::V2::new(radius, 0));
                let pad = self.append_node(set, "Pad");
                let flash = self.via_flash(index);
                self.add_padstack_for_via(pad, via, &flash);
                self.add_location_node(pad, via.pos.x as f64, via.pos.y as f64);
                self.add_shape(pad, &shape, None, false);
            }
        }
        self.auxiliary_layers = auxiliary;
    }
}
