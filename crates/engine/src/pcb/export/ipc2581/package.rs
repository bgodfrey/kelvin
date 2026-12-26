// Port of KiCad 10.0.8 pcbnew/pcb_io/ipc2581/pcb_io_ipc2581.cpp (isOppositeSideSilk, addPackage,
// generateComponents) with pcbnew/footprint.cpp (GetBoundingHull, FindPadByNumber).

use rayon::prelude::*;
use std::collections::{BTreeMap, HashSet};

use crate::core::pcb_item::move_footprint;
use crate::geom::box2::Box2I;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::pcb::footprint_bbox::{footprint_bbox, pcb_text_bbox, BoardVisibility};
use crate::pcb::connectivity::pad_flash_layer;
use crate::pcb::footprint::{Footprint, FP_SMD, FP_THROUGH_HOLE};
use crate::pcb::footprint_courtyard::courtyard;
use crate::pcb::footprint_hull::bounding_hull;
use crate::pcb::footprint_flip::flip_footprint;
use crate::pcb::footprint_rotate::set_footprint_orientation;
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::pad::PadAttrib;
use crate::pcb::shape::{FillType, LineStyle, ShapeType};
use crate::pcb::text_polygons::draw_rotation;
use crate::pcb::text_vars::shown_text;
use crate::pcb::trigo::{ANGLE_0, ANGLE_180};

use super::super::hash_eda::{footprint_digest, HASH_POS, REL_COORD};
use super::step::has_hole;
use super::xml::NodeId;
use super::Ipc2581Writer;

pub(super) fn is_opposite_side_silk(footprint: &Footprint, layer: PcbLayerId) -> bool {
    if layer != F_SILKS && layer != B_SILKS {
        return false;
    }
    if footprint.is_flipped() {
        return layer == F_SILKS;
    }
    layer == B_SILKS
}

pub(super) fn normalized_clone(board: &crate::pcb::board::Board, footprint: &Footprint) -> Footprint {
    let mut fp = footprint.clone();
    let origin = V2::ZERO - fp.pos;
    move_footprint(&mut fp, origin);
    set_footprint_orientation(&mut fp, ANGLE_0, board.design.max_error);
    if fp.is_flipped() {
        flip_footprint(board, &mut fp);
    }
    fp
}

fn package_hull(board: &crate::pcb::board::Board, footprint: &Footprint) -> Option<ShapePolySet> {
    let fp = normalized_clone(board, footprint);
    let layer = if footprint.is_flipped() { B_CRTYD } else { F_CRTYD };
    if courtyard(&fp, layer).outline_count() > 0 {
        return None;
    }
    bounding_hull(board, &fp)
}

pub(super) fn normalized_shell(board: &crate::pcb::board::Board, footprint: &Footprint) -> Footprint {
    let mut fp = Footprint {
        kicad11: None,
        drawings: Vec::new(),
        fpid: footprint.fpid.clone(),
        initial_comments: footprint.initial_comments.clone(),
        file_format_version_at_load: footprint.file_format_version_at_load,
        locked: footprint.locked,
        placed: footprint.placed,
        layer: footprint.layer,
        uuid: footprint.uuid,
        pos: footprint.pos,
        orient: footprint.orient,
        lib_description: footprint.lib_description.clone(),
        keywords: footprint.keywords.clone(),
        fields: footprint.fields.clone(),
        generated_field_ids: footprint.generated_field_ids.clone(),
        filters: footprint.filters.clone(),
        path: footprint.path.clone(),
        sheetname: footprint.sheetname.clone(),
        sheetfile: footprint.sheetfile.clone(),
        units: footprint.units.clone(),
        private_layers: footprint.private_layers,
        net_tie_pad_groups: footprint.net_tie_pad_groups.clone(),
        duplicate_pad_numbers_are_jumpers: footprint.duplicate_pad_numbers_are_jumpers,
        jumper_pad_groups: footprint.jumper_pad_groups.clone(),
        solder_mask_margin: footprint.solder_mask_margin,
        solder_paste_margin: footprint.solder_paste_margin,
        solder_paste_margin_ratio: footprint.solder_paste_margin_ratio,
        clearance: footprint.clearance,
        zone_connection: footprint.zone_connection,
        attributes: footprint.attributes,
        allow_missing_courtyard: footprint.allow_missing_courtyard,
        allow_solder_mask_bridges: footprint.allow_solder_mask_bridges,
        stackup_mode: footprint.stackup_mode,
        stackup_layers: footprint.stackup_layers,
        pads: footprint.pads.clone(),
        extruded: None,
        models: footprint.models.clone(),
        embedded_fonts: footprint.embedded_fonts,
        embedded_files: footprint.embedded_files.clone(),
        component_classes: footprint.component_classes.clone(),
        points: footprint.points.clone(),
        zones: footprint.zones.clone(),
        groups: footprint.groups.clone(),
        variants: footprint.variants.clone(),
    };
    let origin = V2::ZERO - fp.pos;
    move_footprint(&mut fp, origin);
    set_footprint_orientation(&mut fp, ANGLE_0, board.design.max_error);
    if fp.is_flipped() {
        flip_footprint(board, &mut fp);
    }
    fp
}

pub(super) fn package_digest(board: &crate::pcb::board::Board, footprint: &Footprint) -> u128 {
    let fp = normalized_clone(board, footprint);
    footprint_digest(board, &fp, HASH_POS | REL_COORD, |index, layer| pad_flash_layer(&fp.pads[index], layer, |_| false))
}

fn find_pad_by_number<'f>(footprint: &'f Footprint, number: &str) -> Option<&'f crate::pcb::pad::Pad> {
    footprint.pads.iter().find(|pad| pad.number == number)
}

impl Ipc2581Writer<'_> {
    fn add_package(&mut self, component: NodeId, index: usize) -> Option<NodeId> {
        let board = self.board;
        let was_flipped = board.footprints[index].is_flipped();
        let key = self.package_digests[index];
        let name = self.gen_string(&format!("{}_{}", board.footprints[index].fpid.item, self.footprint_dict.len() + 1), None);
        let inserted = !self.footprint_dict.contains_key(&key);
        let id = self.footprint_dict.entry(key).or_insert(name.clone()).clone();
        self.add_attribute(component, "packageRef", &id);
        if !inserted {
            return None;
        }
        let fp = normalized_clone(board, &board.footprints[index]);
        let package = self.doc.new_node("Package");
        let mut other_side_view: Option<NodeId> = None;
        self.add_attribute(package, "name", &name);
        self.add_attribute(package, "type", "OTHER");
        let pin_one = ["1", "A1", "A", "a", "a1", "Anode", "ANODE"].into_iter().find(|n| find_pad_by_number(&fp, n).is_some());
        self.add_attribute(package, "pinOne", pin_one.unwrap_or("UNKNOWN"));
        let pin_one_pad = find_pad_by_number(&fp, "1").or_else(|| find_pad_by_number(&fp, "A1"));
        match pin_one_pad.filter(|_| fp.pads.len() >= 2) {
            Some(pad) => {
                let pin_pos = pad.fp_relative_position(Some(&fp.frame()));
                let bbox = footprint_bbox(board, &BoardVisibility::default(), &fp, true);
                let center = bbox.centre();
                let tol_x = (bbox.width() / 20) as i32;
                let tol_y = (bbox.height() / 20) as i32;
                let on_center_x = (pin_pos.x - center.x).abs() <= tol_x;
                let on_center_y = (pin_pos.y - center.y).abs() <= tol_y;
                let orientation = if on_center_x && on_center_y {
                    "CENTER"
                } else if on_center_x && pin_pos.y < center.y {
                    "UPPER_CENTER"
                } else if on_center_x && pin_pos.y > center.y {
                    "LOWER_CENTER"
                } else if on_center_y && pin_pos.x < center.x {
                    "LEFT"
                } else if on_center_y && pin_pos.x > center.x {
                    "RIGHT"
                } else if pin_pos.x < center.x && pin_pos.y < center.y {
                    "UPPER_LEFT"
                } else if pin_pos.x > center.x && pin_pos.y < center.y {
                    "UPPER_RIGHT"
                } else if pin_pos.x < center.x && pin_pos.y > center.y {
                    "LOWER_LEFT"
                } else {
                    "LOWER_RIGHT"
                };
                self.add_attribute(package, "pinOneOrientation", orientation);
            }
            None => {
                self.add_attribute(package, "pinOneOrientation", "OTHER");
                self.add_attribute(package, "comment", "Pin 1 orientation could not be determined");
            }
        }
        let (primary_layer, other_layer) = if was_flipped { (B_CRTYD, F_CRTYD) } else { (F_CRTYD, B_CRTYD) };
        let courtyard_primary = courtyard(&fp, primary_layer);
        let courtyard_other = courtyard(&fp, other_layer);
        if courtyard_primary.outline_count() > 0 {
            let width = courtyard_primary.coutline(0).width();
            self.add_outline_node(package, &courtyard_primary, width, LineStyle::Solid);
        } else {
            if let Some(hull) = self.package_hulls.remove(&index) {
                self.add_outline_node(package, &hull, 0, LineStyle::Solid);
            }
        }
        if courtyard_other.outline_count() > 0 && self.version > 'B' {
            let node = self.doc.new_node("OtherSideView");
            other_side_view = Some(node);
            let width = courtyard_other.coutline(0).width();
            self.add_outline_node(node, &courtyard_other, width, LineStyle::Solid);
        }
        let pickup = self.append_node(package, "PickupPoint");
        self.add_attribute(pickup, "x", "0.0");
        self.add_attribute(pickup, "y", "0.0");
        let mut elements: BTreeMap<PcbLayerId, BTreeMap<bool, Vec<&Drawing>>> = BTreeMap::new();
        for drawing in &fp.drawings {
            let layer = drawing.layer();
            if ![F_SILKS, B_SILKS, F_FAB, B_FAB].contains(&layer) {
                continue;
            }
            if self.version == 'B' && is_opposite_side_silk(&fp, layer) {
                continue;
            }
            let is_abs = !matches!(drawing, Drawing::Shape(shape) if matches!(shape.base.shape, ShapeType::Circle | ShapeType::Rectangle));
            elements.entry(layer).or_default().entry(is_abs).or_default().push(drawing);
        }
        let max_error = board.design.max_error;
        let drawing_bbox = |drawing: &Drawing| -> Box2I {
            match drawing {
                Drawing::Shape(shape) => shape.base.bounding_box(max_error),
                Drawing::Text(text) => pcb_text_bbox(board, Some(&fp), text),
                Drawing::TextBox(textbox) => textbox.shape.bounding_box(max_error),
                _ => Box2I::default(),
            }
        };
        let mut layer_nodes: BTreeMap<PcbLayerId, NodeId> = BTreeMap::new();
        let mut layer_bbox: BTreeMap<PcbLayerId, Box2I> = BTreeMap::new();
        for layer in [F_FAB, B_FAB] {
            if let Some(map) = elements.get(&layer) {
                if let Some(first) = map.get(&true).and_then(|v| v.first()).or_else(|| map.get(&false).and_then(|v| v.first())) {
                    layer_bbox.insert(layer, drawing_bbox(first));
                }
            }
        }
        for (&layer, map) in &elements {
            let is_other_side = if was_flipped { layer == F_SILKS || layer == F_FAB } else { layer == B_SILKS || layer == B_FAB };
            let parent = if is_other_side && self.version > 'B' {
                *other_side_view.get_or_insert_with(|| self.doc.new_node("OtherSideView"))
            } else {
                package
            };
            let node_name = if layer == F_SILKS || layer == B_SILKS { "SilkScreen" } else { "AssemblyDrawing" };
            let layer_node = self.append_node(parent, node_name);
            let marking = self.append_node(layer_node, "Marking");
            self.add_attribute(marking, "markingUsage", "NONE");
            let group = self.append_node(marking, "UserSpecial");
            let update_bbox = layer == F_FAB || layer == B_FAB;
            if update_bbox {
                layer_nodes.insert(layer, layer_node);
            }
            for (&is_abs, drawings) in map {
                for &drawing in drawings {
                    if update_bbox {
                        layer_bbox.entry(layer).or_default().merge(&drawing_bbox(drawing));
                    }
                    let output = if is_abs {
                        group
                    } else {
                        let marking = self.append_node(layer_node, "Marking");
                        self.add_attribute(marking, "markingUsage", "NONE");
                        marking
                    };
                    match drawing {
                        Drawing::Text(text) if text.knockout => self.add_knockout_text(output, Some(&fp), text),
                        Drawing::Text(text) => {
                            let shown = shown_text(board, Some(&fp), text, 0);
                            let rotation = draw_rotation(&text.base, true);
                            self.add_text(output, &text.base, &shown, rotation);
                        }
                        Drawing::Shape(shape) => {
                            if !is_abs {
                                self.add_shape_location_node(output, shape);
                            }
                            self.add_shape(output, shape, Some(&fp), !is_abs);
                        }
                        _ => {}
                    }
                }
            }
            if !self.doc.has_children(group) {
                self.doc.remove_child(marking, group);
                self.doc.remove_child(layer_node, marking);
            }
        }
        for (layer, bbox) in &layer_bbox {
            if bbox.width() <= 0 {
                continue;
            }
            let outline_node = self.insert_node(layer_nodes[layer], "Outline");
            let origin = bbox.origin();
            let end = bbox.end();
            let points = [origin, V2::new(origin.x, end.y), end, V2::new(end.x, origin.y)];
            let chain = ShapeLineChain::from_points(&points, false);
            self.add_polygon_node(outline_node, &chain, FillType::NoFill, 0, LineStyle::Solid);
            self.add_line_desc(outline_node, 0, LineStyle::Solid, false);
        }
        let mut pin_names = std::collections::BTreeSet::new();
        for (pi, pad) in fp.pads.iter().enumerate() {
            let pin_name = self.pin_name(pad, pi);
            let flash = |layer: PcbLayerId| pad_flash_layer(pad, layer, |_| false);
            if pin_names.insert(pin_name.clone()) {
                let pin = self.append_node(package, "Pin");
                self.add_attribute(pin, "number", &pin_name);
                let component_ref = self.gen_string(fp.reference(), Some("CMP"));
                self.net_pin_dict.entry(pad.net.max(0)).or_default().push((component_ref, pin_name.clone()));
                let electrical = if pad.attribute == PadAttrib::Npth {
                    "MECHANICAL"
                } else if pad.is_on_copper_layer() {
                    "ELECTRICAL"
                } else {
                    "UNDEFINED"
                };
                self.add_attribute(pin, "electricalType", electrical);
                self.add_attribute(pin, "type", if has_hole(pad) { "THRU" } else { "SURFACE" });
                let relative = pad.padstack.orientation - fp.orient;
                if relative != ANGLE_0 {
                    let xform = self.append_node(pin, "Xform");
                    let mut pad_angle = relative.normalized();
                    if fp.is_flipped() {
                        pad_angle = (-pad_angle).normalized();
                    }
                    if pad_angle != ANGLE_0 {
                        self.add_float_attribute(xform, "rotation", pad_angle.degrees());
                    }
                }
                self.add_pad_location_node(pin, pad, Some(&fp));
                self.add_pad_shape(pin, pad, Some(&fp), F_CU, flash);
            }
            let dummy = self.doc.new_node("");
            self.add_padstack_for_pad(dummy, pad, Some(&fp), &flash);
        }
        if let Some(node) = other_side_view {
            self.doc.add_child(package, node);
        }
        Some(package)
    }

    pub(super) fn generate_components(&mut self, step: NodeId) {
        let mut component_nodes = Vec::new();
        let mut package_nodes = Vec::new();
        let generate_unique = self.oem_ref.is_empty();
        let board = self.board;
        self.package_digests = board.footprints.par_iter().map(|fp| package_digest(board, fp)).collect();
        let mut seen = HashSet::new();
        let unique: Vec<usize> = (0..board.footprints.len()).filter(|&index| seen.insert(self.package_digests[index])).collect();
        self.package_hulls = unique.into_par_iter().filter_map(|index| Some((index, package_hull(board, &board.footprints[index])?))).collect();
        for (index, fp) in board.footprints.iter().enumerate() {
            let component = self.doc.new_node("Component");
            let refdes = self.component_name(index);
            self.add_attribute(component, "refDes", &refdes);
            if let Some(package) = self.add_package(component, index) {
                package_nodes.push(package);
            }
            let field = if generate_unique { None } else { fp.fields.iter().find(|f| f.name() == self.oem_ref) };
            let name = match field.filter(|f| !f.text.base.text.is_empty()) {
                Some(field) => shown_text(board, Some(fp), &field.text, 0),
                None => format!("{}_{}_{}", fp.fpid.library, fp.fpid.item, fp.value()),
            };
            if self.oem_ref_dict.insert(index, name.clone()).is_some() {
                self.report("Duplicate footprint pointers encountered; IPC-2581 output may be incorrect.", super::super::Severity::Error);
            }
            let part = self.gen_string(&name, Some("REF"));
            self.add_attribute(component, "part", &part);
            let layer_ref = self.layer_name_map.entry(fp.layer).or_default().clone();
            self.add_attribute(component, "layerRef", &layer_ref);
            let mount = if fp.attributes & FP_THROUGH_HOLE != 0 {
                "THMT"
            } else if fp.attributes & FP_SMD != 0 {
                "SMT"
            } else {
                "OTHER"
            };
            self.add_attribute(component, "mountType", mount);
            if fp.orient != ANGLE_0 || fp.is_flipped() {
                let xform = self.append_node(component, "Xform");
                let mut fp_angle = fp.orient.normalized();
                if fp.is_flipped() {
                    fp_angle = (-fp_angle - ANGLE_180).normalized();
                }
                if fp_angle != ANGLE_0 {
                    let value = super::float_val(fp_angle.degrees(), 2);
                    self.add_attribute(xform, "rotation", &value);
                }
                if fp.is_flipped() {
                    self.add_attribute(xform, "mirror", "true");
                }
            }
            self.add_location_node(component, f64::from(fp.pos.x), f64::from(fp.pos.y));
            component_nodes.push(component);
        }
        for padstack in self.padstacks.clone() {
            self.doc.insert_first(step, padstack);
            self.last_padstack = Some(padstack);
        }
        for package in package_nodes {
            self.doc.add_child(step, package);
        }
        for component in component_nodes {
            self.doc.add_child(step, component);
        }
    }
}
