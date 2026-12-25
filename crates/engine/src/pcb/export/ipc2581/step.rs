// Port of KiCad 10.0.8 pcbnew/pcb_io/ipc2581/pcb_io_ipc2581.cpp (mixBackdrillIntoPadstackHash, ipcPadstackHash,
// pinName, componentName, generateStepSection, generateProfile, addPad, addVia, addPadStack).

use crate::geom::V2;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::board_outline::board_polygon_outlines;
use crate::pcb::connectivity::pad_flash_layer;
use crate::pcb::footprint::Footprint;
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::Padstack;
use crate::pcb::shape::{Shape, ShapeType};
use crate::pcb::track::Via;
use crate::pcb::trigo::ANGLE_0;
use crate::pcb::units::ki_round;

use super::super::hash_eda::{pad_key, via_key};
use super::super::Severity;
use super::xml::NodeId;
use super::Ipc2581Writer;

fn backdrill_key(padstack: &Padstack) -> String {
    format!(
        " backdrill {:?} {:?} {:?} {:?}",
        padstack.secondary_drill, padstack.tertiary_drill, padstack.front_post_machining, padstack.back_post_machining
    )
}

pub(super) fn has_hole(pad: &Pad) -> bool {
    let drill = pad.padstack.drill.size;
    drill.x > 0 && drill.y > 0
}

pub(super) fn has_drilled_hole(pad: &Pad) -> bool {
    has_hole(pad) && pad.padstack.drill.size.x == pad.padstack.drill.size.y
}

pub(super) fn circle_shape(start: V2, end: V2) -> Shape {
    let mut shape = Shape::new(ShapeType::Circle);
    shape.base.start = start;
    shape.base.end = end;
    shape
}

impl<'a> Ipc2581Writer<'a> {
    pub(super) fn board_pad_flash(&self, footprint: usize, pad: usize) -> impl Fn(PcbLayerId) -> bool + 'a {
        let (board, connectivity) = (self.board, self.connectivity);
        let item = ItemRef::Pad { footprint: footprint as u32, pad: pad as u32 };
        move |layer| connectivity.flash_layer(board, item, layer)
    }

    pub(super) fn via_flash(&self, track: usize) -> impl Fn(PcbLayerId) -> bool + 'a {
        let (board, connectivity) = (self.board, self.connectivity);
        let item = ItemRef::Track(track as u32);
        move |layer| connectivity.flash_layer(board, item, layer)
    }

    pub(super) fn pad_padstack_key(&self, pad: &Pad, footprint: Option<&Footprint>, flash: impl Fn(PcbLayerId) -> bool) -> String {
        format!("{}{}", pad_key(self.board, pad, footprint, 0, flash), backdrill_key(&pad.padstack))
    }

    pub(super) fn via_padstack_key(&self, via: &Via, flash: impl Fn(PcbLayerId) -> bool) -> String {
        format!("{}{}", via_key(self.board, via, flash), backdrill_key(&via.padstack))
    }

    pub(super) fn pin_name(&self, pad: &Pad, index: usize) -> String {
        let mut name = pad.number.clone();
        let ii = if name.is_empty() { index } else { 0 };
        if pad.attribute == PadAttrib::Npth {
            name = format!("NPTH{ii}");
        } else if name.is_empty() {
            name = format!("PAD{ii}");
        }
        self.sanitize_id(&name)
    }

    pub(super) fn component_name(&mut self, index: usize) -> String {
        if let Some(name) = self.footprint_refdes_reverse_dict.get(&index) {
            return name.clone();
        }
        let footprint = &self.board.footprints[index];
        let mut reference = footprint.reference().to_string();
        if reference.is_empty() {
            reference = format!("NOREF_{}", &footprint.uuid.to_string()[..8]);
        }
        let base_name = self.gen_string(&reference, Some("CMP"));
        let mut name = base_name.clone();
        let mut suffix = 1;
        loop {
            match self.footprint_refdes_dict.get(&name) {
                Some(&owner) if owner != index => {
                    name = format!("{base_name}_{suffix}");
                    suffix += 1;
                }
                Some(_) => break,
                None => {
                    self.footprint_refdes_dict.insert(name.clone(), index);
                    break;
                }
            }
        }
        self.footprint_refdes_reverse_dict.insert(index, name.clone());
        name
    }

    pub(super) fn generate_step_section(&mut self, cad_data: NodeId) {
        let step = self.append_node(cad_data, "Step");
        let name = self.gen_string(&self.board_name.clone(), Some("BOARD"));
        self.add_attribute(step, "name", &name);
        if self.version > 'B' {
            self.add_attribute(step, "type", "BOARD");
        }
        let datum = self.append_node(step, "Datum");
        self.add_attribute(datum, "x", "0.0");
        self.add_attribute(datum, "y", "0.0");
        self.generate_profile(step);
        self.generate_components(step);
        let attribute = self.insert_node(step, "NonstandardAttribute");
        self.last_padstack = Some(attribute);
        self.add_attribute(attribute, "name", "FOOTPRINT_COUNT");
        self.add_attribute(attribute, "type", "INTEGER");
        self.add_attribute(attribute, "value", &self.board.footprints.len().to_string());
        self.generate_layer_features(step);
        self.generate_layer_set_drill(step);
        self.generate_layer_set_auxilliary(step);
    }

    fn generate_profile(&mut self, step: NodeId) {
        let (success, outline) = board_polygon_outlines(self.board, false);
        if !success || outline.outline_count() == 0 {
            self.report("Board outline is invalid or missing.  Please run DRC.", Severity::Error);
            return;
        }
        let profile = self.append_node(step, "Profile");
        if !self.add_polygon_node(profile, outline.coutline(0), crate::pcb::shape::FillType::FilledShape, 0, crate::pcb::shape::LineStyle::Solid) {
            self.doc.remove_child(step, profile);
            return;
        }
        self.add_polygon_cutouts(profile, outline.cpolygon(0));
    }

    pub(super) fn add_pad(&mut self, node: NodeId, footprint: usize, pad: usize, layer: PcbLayerId) {
        let board = self.board;
        let fp = &board.footprints[footprint];
        let pad_item = &fp.pads[pad];
        let pad_node = self.append_node(node, "Pad");
        let flash = self.board_pad_flash(footprint, pad);
        self.add_padstack_for_pad(pad_node, pad_item, Some(fp), &flash);
        if pad_item.padstack.orientation != ANGLE_0 {
            let xform = self.append_node(pad_node, "Xform");
            self.add_float_attribute(xform, "rotation", pad_item.padstack.orientation.normalized().degrees());
        }
        self.add_pad_location_node(pad_node, pad_item, None);
        self.add_pad_shape(pad_node, pad_item, Some(fp), layer, &flash);
        let pin_ref = self.append_node(pad_node, "PinRef");
        let component = self.component_name(footprint);
        let pin = self.pin_name(pad_item, pad);
        self.add_attribute(pin_ref, "componentRef", &component);
        self.add_attribute(pin_ref, "pin", &pin);
    }

    pub(super) fn add_via(&mut self, node: NodeId, track: usize, via: &Via, layer: PcbLayerId) {
        let flash = self.via_flash(track);
        if !flash(layer) {
            return;
        }
        let pad_node = self.append_node(node, "Pad");
        self.add_padstack_for_via(pad_node, via, &flash);
        self.add_location_node(pad_node, f64::from(via.pos.x), f64::from(via.pos.y));
        let mut dummy = Pad::new(V2::ZERO, self.board.copper_layer_count);
        let hole = via.drill_value(&self.board.legacy, self.board.net_name(via.net));
        dummy.padstack.drill.size = V2::new(hole, hole);
        dummy.pos = via.pos;
        let width = via.width(layer);
        dummy.padstack.copper_layer_mut(F_CU).shape.size = V2::new(width, width);
        let dummy_flash = |l: PcbLayerId| pad_flash_layer(&dummy, l, |_| false);
        self.add_pad_shape(pad_node, &dummy, None, layer, dummy_flash);
    }

    pub(super) fn add_padstack_for_pad(&mut self, pad_node: NodeId, pad: &Pad, footprint: Option<&Footprint>, flash: &dyn Fn(PcbLayerId) -> bool) {
        let key = self.pad_padstack_key(pad, footprint, flash);
        let name = format!("PADSTACK_{}", self.padstack_dict.len() + 1);
        let inserted = !self.padstack_dict.contains_key(&key);
        let id = self.padstack_dict.entry(key).or_insert(name.clone()).clone();
        self.add_attribute(pad_node, "padstackDefRef", &id);
        if !inserted {
            return;
        }
        let def = self.doc.new_node("PadStackDef");
        self.add_attribute(def, "name", &name);
        self.ensure_backdrill_specs(&name, &pad.padstack);
        self.padstacks.push(def);
        if let Some(last) = self.last_padstack {
            self.doc.insert_after(last, def);
            self.last_padstack = Some(def);
        }
        let offset = pad.padstack.copper_layer(F_CU).shape.offset;
        if has_drilled_hole(pad) {
            let hole = self.append_node(def, "PadstackHoleDef");
            let drill = pad.padstack.drill.size;
            let plated = pad.attribute == PadAttrib::Pth;
            self.add_attribute(hole, "name", &format!("{}{}_{}", if plated { "PTH" } else { "NPTH" }, drill.x, drill.y));
            self.add_float_attribute(hole, "diameter", self.scale * f64::from(drill.x));
            self.add_attribute(hole, "platingStatus", if plated { "PLATED" } else { "NONPLATED" });
            self.add_attribute(hole, "plusTol", "0.0");
            self.add_attribute(hole, "minusTol", "0.0");
            self.add_xy(hole, offset, None);
        }
        for layer in pad.padstack.layer_set.seq() {
            if !self.board.is_layer_enabled(layer) {
                continue;
            }
            let pad_def = self.append_node(def, "PadstackPadDef");
            let layer_ref = self.layer_name_map.entry(layer).or_default().clone();
            self.add_attribute(pad_def, "layerRef", &layer_ref);
            self.add_attribute(pad_def, "padUse", "REGULAR");
            self.add_location_node(pad_def, f64::from(offset.x), f64::from(offset.y));
            if has_hole(pad) || !flash(layer) {
                let shape = circle_shape(offset, offset + pad.padstack.drill.size / 2.0);
                self.add_shape(pad_def, &shape, None, false);
            } else {
                self.add_pad_shape(pad_def, pad, footprint, layer, flash);
            }
        }
    }

    pub(super) fn add_padstack_for_via(&mut self, node: NodeId, via: &Via, flash: &dyn Fn(PcbLayerId) -> bool) {
        let key = self.via_padstack_key(via, flash);
        let name = format!("PADSTACK_{}", self.padstack_dict.len() + 1);
        let inserted = !self.padstack_dict.contains_key(&key);
        let id = self.padstack_dict.entry(key).or_insert(name.clone()).clone();
        self.add_attribute(node, "padstackDefRef", &id);
        if !inserted {
            return;
        }
        let def = self.doc.new_node("PadStackDef");
        let last = self.last_padstack.expect("vias are added after the step's first padstack anchor");
        self.doc.insert_after(last, def);
        self.last_padstack = Some(def);
        self.add_attribute(def, "name", &name);
        self.ensure_backdrill_specs(&name, &via.padstack);
        let drill = via.drill_value(&self.board.legacy, self.board.net_name(via.net));
        let hole = self.append_node(def, "PadstackHoleDef");
        self.add_attribute(hole, "name", &format!("PH{drill}"));
        self.add_float_attribute(hole, "diameter", self.scale * f64::from(drill));
        self.add_attribute(hole, "platingStatus", "VIA");
        self.add_attribute(hole, "plusTol", "0.0");
        self.add_attribute(hole, "minusTol", "0.0");
        self.add_attribute(hole, "x", "0.0");
        self.add_attribute(hole, "y", "0.0");
        let add_pad_shape = |writer: &mut Self, layer: PcbLayerId, layer_ref: &str, drill_shape: bool| {
            let radius = if drill_shape { ki_round(f64::from(drill) / 2.0) } else { ki_round(f64::from(via.width(layer)) / 2.0) };
            let shape = circle_shape(V2::ZERO, V2::new(radius, 0));
            let pad_def = writer.append_node(def, "PadstackPadDef");
            writer.add_attribute(pad_def, "layerRef", layer_ref);
            writer.add_attribute(pad_def, "padUse", "REGULAR");
            writer.add_location_node(pad_def, 0.0, 0.0);
            writer.add_shape(pad_def, &shape, None, false);
        };
        for layer in via.board_layer_set(self.board).seq() {
            if !flash(layer) || !self.board.is_layer_enabled(layer) {
                continue;
            }
            let layer_ref = self.layer_name_map.entry(layer).or_default().clone();
            add_pad_shape(self, layer, &layer_ref, false);
        }
        let padstack = &via.padstack;
        let (top, bottom) = (via.top_layer(), via.bottom_layer());
        if padstack.drill.is_filled.unwrap_or(false) {
            let layer_ref = self.gen_layers_string(top, bottom, "FILLING");
            add_pad_shape(self, UNDEFINED_LAYER, &layer_ref, true);
        }
        if padstack.drill.is_capped.unwrap_or(false) {
            let layer_ref = self.gen_layers_string(top, bottom, "CAPPING");
            add_pad_shape(self, UNDEFINED_LAYER, &layer_ref, true);
        }
        use crate::pcb::export::gendrill_writer_base::{is_covered, is_plugged, is_tented};
        for layer in [top, bottom] {
            if is_plugged(padstack, layer) {
                let layer_ref = self.gen_layer_string(layer, "PLUGGING");
                add_pad_shape(self, layer, &layer_ref, true);
            }
            if is_covered(padstack, layer) {
                let layer_ref = self.gen_layer_string(layer, "COVERING");
                add_pad_shape(self, layer, &layer_ref, false);
            }
            if is_tented(padstack, layer) {
                let layer_ref = self.gen_layer_string(layer, "TENTING");
                add_pad_shape(self, layer, &layer_ref, false);
            }
        }
    }
}
