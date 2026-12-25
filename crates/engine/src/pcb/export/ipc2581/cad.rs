// Port of KiCad 10.0.8 pcbnew/pcb_io/ipc2581/pcb_io_ipc2581.cpp (generateContentStackup, generateCadSpecs,
// addCadHeader, addLayerAttributes, generateStackup, generateCadLayers, generateDrillLayers, generateAuxilliaryLayers,
// ensureBackdrillSpecs, addBackdrillSpecRefs, pruneUnusedBackdrillSpecs) with
// pcbnew/board_stackup_manager/stackup_predefined_prms.cpp (the standard colours).

use crate::pcb::board_stackup::{build_board_thickness_from_stackup, layer_distance};
use crate::pcb::export::layer_items::auxiliary_via_layers;
use crate::pcb::layer::*;
use crate::pcb::padstack::{is_front_layer, DrillProps, Padstack, PostMachiningMode};
use crate::pcb::setup::{StackupItem, StackupItemType};
use crate::pcb::track::BoardTrack;

use super::xml::NodeId;
use super::{AuxLayerType, HoleItem, Ipc2581Writer};

const NOT_SPECIFIED: &str = "Not specified";
const KEY_CORE: &str = "core";

const GBRJOB_COLORS: [(&str, [u8; 3]); 9] = [
    (NOT_SPECIFIED, [80, 80, 80]),
    ("Green", [60, 150, 80]),
    ("Red", [128, 0, 0]),
    ("Blue", [0, 0, 128]),
    ("Purple", [80, 0, 80]),
    ("Black", [20, 20, 20]),
    ("White", [200, 200, 200]),
    ("Yellow", [128, 128, 0]),
    ("User defined", [128, 128, 128]),
];

const DIELECTRIC_COLORS: [(&str, [u8; 3]); 7] = [
    (NOT_SPECIFIED, [80, 80, 80]),
    ("FR4 natural", [109, 116, 75]),
    ("PTFE natural", [252, 252, 250]),
    ("Polyimide", [205, 130, 0]),
    ("Phenolic natural", [92, 17, 6]),
    ("Aluminum", [213, 213, 213]),
    ("User defined", [128, 128, 128]),
];

fn standard_colors(item_type: StackupItemType) -> &'static [(&'static str, [u8; 3])] {
    match item_type {
        StackupItemType::Silkscreen | StackupItemType::SolderMask => &GBRJOB_COLORS,
        StackupItemType::Dielectric => &DIELECTRIC_COLORS,
        _ => &[],
    }
}

fn is_prm_specified(value: &str) -> bool {
    !value.is_empty() && !value.eq_ignore_ascii_case(NOT_SPECIFIED)
}

fn html_color(text: &str) -> Option<[u8; 3]> {
    let hex = text.strip_prefix('#')?;
    let byte = |i: usize| hex.get(i..i + 2).and_then(|h| u8::from_str_radix(h, 16).ok());
    Some([byte(0)?, byte(2)?, byte(4)?])
}

fn surface_finish(finish: &str) -> Option<&'static str> {
    match finish.to_uppercase().as_str() {
        "" | "NONE" | "NOT SPECIFIED" | "USER DEFINED" => None,
        "ENIG" => Some("ENIG-N"),
        "ENEPIG" => Some("ENEPIG-N"),
        "HAL SNPB" | "HAL LEAD-FREE" => Some("S"),
        "HARD GOLD" => Some("G"),
        "IMMERSION TIN" => Some("ISn"),
        "IMMERSION NICKEL" => Some("N"),
        "IMMERSION SILVER" => Some("IAg"),
        "IMMERSION GOLD" => Some("DIG"),
        "HT_OSP" => Some("HT_OSP"),
        "OSP" => Some("OSP"),
        _ => Some("OTHER"),
    }
}

fn is_valid_layer_for_2581(layer: PcbLayerId) -> bool {
    layer.is_copper() || (layer.0 >= 0 && !layer.is_copper() && layer.0 <= USER_1.0 + 16) || layer == UNDEFINED_LAYER
}

impl Ipc2581Writer<'_> {
    pub(super) fn stackup_layer_name(&mut self, item: &StackupItem, sublayer: usize, prefix: &str) -> String {
        let mut name = if item.item_type == StackupItemType::Dielectric {
            format!("DIELECTRIC_{}", item.dielectric_layer_id)
        } else if item.layer.0 >= 0 {
            self.board.layer_name(item.layer)
        } else {
            String::new()
        };
        if sublayer > 0 {
            name.push_str(&format!("_{sublayer}"));
        }
        self.gen_string(&name, Some(prefix))
    }

    pub(super) fn generate_content_stackup(&mut self, content: NodeId) -> NodeId {
        let color_node = self.doc.new_node("DictionaryColor");
        let items = self.stackup.items.clone();
        for item in &items {
            for sublayer in 0..item.sublayers.len() {
                let name = self.stackup_layer_name(item, sublayer, "LAYER");
                if sublayer == 0 && item.item_type != StackupItemType::Dielectric {
                    self.layer_name_map.entry(item.layer).or_insert_with(|| name.clone());
                }
                let node = self.append_node(content, "LayerRef");
                self.add_attribute(node, "name", &name);
                let color_name = &item.sublayers[sublayer].color;
                if !is_prm_specified(color_name) {
                    continue;
                }
                let entry = self.append_node(color_node, "EntryColor");
                let id = self.gen_string(&name, Some("COLOR"));
                self.add_attribute(entry, "id", &id);
                let color = self.append_node(entry, "Color");
                let rgb = if color_name.starts_with('#') {
                    html_color(color_name)
                } else {
                    standard_colors(item.item_type).iter().find(|(n, _)| n == color_name).map(|(_, rgb)| *rgb)
                };
                if let Some(rgb) = rgb {
                    for (channel, value) in ["r", "g", "b"].into_iter().zip(rgb) {
                        self.add_attribute(color, channel, &value.to_string());
                    }
                }
            }
        }
        color_node
    }

    fn generate_cad_specs(&mut self, cad_header: NodeId) {
        let items = self.stackup.items.clone();
        for item in &items {
            for sublayer in 0..item.sublayers.len() {
                let name = self.stackup_layer_name(item, sublayer, "SPEC_LAYER");
                let prms = &item.sublayers[sublayer];
                let spec = self.append_node(cad_header, "Spec");
                self.add_attribute(spec, "name", &name);
                let general = self.append_node(spec, "General");
                self.add_attribute(general, "type", "MATERIAL");
                let property = self.append_node(general, "Property");
                match item.item_type {
                    StackupItemType::Copper => {
                        self.add_attribute(property, "text", "COPPER");
                        let conductor = self.append_node(spec, "Conductor");
                        self.add_attribute(conductor, "type", "CONDUCTIVITY");
                        let property = self.append_node(conductor, "Property");
                        self.add_attribute(property, "unit", "SIEMENS/M");
                        self.add_attribute(property, "value", "5.959E7");
                    }
                    StackupItemType::Dielectric => {
                        self.add_attribute(property, "text", &item.sublayers[0].material);
                        let property = self.append_node(general, "Property");
                        self.add_attribute(property, "text", &format!("Type : {}", item.type_name));
                        let dielectric = self.append_node(spec, "Dielectric");
                        self.add_attribute(dielectric, "type", "DIELECTRIC_CONSTANT");
                        let property = self.append_node(dielectric, "Property");
                        let value = self.float_val(prms.epsilon_r);
                        self.add_attribute(property, "value", &value);
                        let dielectric = self.append_node(spec, "Dielectric");
                        self.add_attribute(dielectric, "type", "LOSS_TANGENT");
                        let property = self.append_node(dielectric, "Property");
                        let value = self.float_val(prms.loss_tangent);
                        self.add_attribute(property, "value", &value);
                    }
                    StackupItemType::Silkscreen => {
                        self.add_attribute(property, "text", &item.type_name);
                        let property = self.append_node(general, "Property");
                        self.add_attribute(property, "text", &format!("Color : {}", item.sublayers[0].color));
                        let property = self.append_node(general, "Property");
                        self.add_attribute(property, "text", &format!("Type : {}", item.type_name));
                    }
                    StackupItemType::SolderMask => {
                        self.add_attribute(property, "text", "SOLDERMASK");
                        let property = self.append_node(general, "Property");
                        self.add_attribute(property, "text", &format!("Color : {}", item.sublayers[0].color));
                        let property = self.append_node(general, "Property");
                        self.add_attribute(property, "text", &format!("Type : {}", item.type_name));
                        if prms.epsilon_r > 1.0 {
                            let dielectric = self.append_node(spec, "Dielectric");
                            self.add_attribute(dielectric, "type", "DIELECTRIC_CONSTANT");
                            let property = self.append_node(dielectric, "Property");
                            let value = self.float_val(prms.epsilon_r);
                            self.add_attribute(property, "value", &value);
                        }
                        if prms.loss_tangent > 0.0 {
                            let dielectric = self.append_node(spec, "Dielectric");
                            self.add_attribute(dielectric, "type", "LOSS_TANGENT");
                            let property = self.append_node(dielectric, "Property");
                            let value = self.float_val(prms.loss_tangent);
                            self.add_attribute(property, "value", &value);
                        }
                    }
                    StackupItemType::SolderPaste => {}
                }
            }
        }
        if self.version > 'B' {
            if let Some(finish) = surface_finish(&self.stackup.finish_type) {
                let spec = self.append_node(cad_header, "Spec");
                self.add_attribute(spec, "name", "SURFACE_FINISH");
                let node = self.append_node(spec, "SurfaceFinish");
                self.add_attribute(node, "type", finish);
                if finish == "OTHER" {
                    let comment = self.stackup.finish_type.clone();
                    self.add_attribute(node, "comment", &comment);
                }
            }
        }
    }

    pub(super) fn add_cad_header(&mut self, ecad: NodeId) {
        let header = self.append_node(ecad, "CadHeader");
        self.add_attribute(header, "units", self.units_str);
        self.cad_header_node = Some(header);
        self.generate_cad_specs(header);
    }

    pub(super) fn add_layer_attributes(&mut self, node: NodeId, layer: PcbLayerId) {
        let side = |front: PcbLayerId| if layer == front { "TOP" } else { "BOTTOM" };
        let (function, side) = match layer {
            F_ADHES | B_ADHES => ("GLUE", side(F_ADHES)),
            F_PASTE | B_PASTE => ("SOLDERPASTE", side(F_PASTE)),
            F_SILKS | B_SILKS => ("SILKSCREEN", side(F_SILKS)),
            F_MASK | B_MASK => ("SOLDERMASK", side(F_MASK)),
            EDGE_CUTS => ("BOARD_OUTLINE", "ALL"),
            B_CRTYD | F_CRTYD => ("COURTYARD", side(F_CRTYD)),
            B_FAB | F_FAB => ("ASSEMBLY", side(F_FAB)),
            DWGS_USER | CMTS_USER | ECO1_USER | ECO2_USER | MARGIN => ("DOCUMENT", "NONE"),
            _ if layer.0 >= USER_1.0 && layer.0 <= USER_1.0 + 16 && !layer.is_copper() => ("DOCUMENT", "NONE"),
            _ if layer.is_copper() => ("CONDUCTOR", if layer == F_CU { "TOP" } else if layer == B_CU { "BOTTOM" } else { "INTERNAL" }),
            _ => return,
        };
        self.add_attribute(node, "layerFunction", function);
        self.add_attribute(node, "polarity", "POSITIVE");
        self.add_attribute(node, "side", side);
    }

    pub(super) fn generate_stackup(&mut self, cad_data: NodeId) {
        let has_coating = self.version > 'B' && surface_finish(&self.stackup.finish_type).is_some();
        let stackup_node = self.append_node(cad_data, "Stackup");
        let thickness = self.float_val(self.scale * build_board_thickness_from_stackup(&self.stackup) as f64);
        self.add_attribute(stackup_node, "name", "Primary_Stackup");
        self.add_attribute(stackup_node, "overallThickness", &thickness);
        self.add_attribute(stackup_node, "tolPlus", "0.0");
        self.add_attribute(stackup_node, "tolMinus", "0.0");
        self.add_attribute(stackup_node, "whereMeasured", "MASK");
        if self.version > 'B' {
            self.add_attribute(stackup_node, "stackupStatus", "PROPOSED");
        }
        let group = self.append_node(stackup_node, "StackupGroup");
        self.add_attribute(group, "name", "Primary_Stackup_Group");
        self.add_attribute(group, "thickness", &thickness);
        self.add_attribute(group, "tolPlus", "0.0");
        self.add_attribute(group, "tolMinus", "0.0");
        let mut sequence = 0;
        let add_coating = |writer: &mut Self, name: &str, sequence: &mut i32| {
            let layer = writer.append_node(group, "StackupLayer");
            writer.add_attribute(layer, "layerOrGroupRef", name);
            writer.add_attribute(layer, "thickness", "0.0");
            writer.add_attribute(layer, "tolPlus", "0.0");
            writer.add_attribute(layer, "tolMinus", "0.0");
            writer.add_attribute(layer, "sequence", &sequence.to_string());
            *sequence += 1;
            let spec_ref = writer.append_node(layer, "SpecRef");
            writer.add_attribute(spec_ref, "id", "SURFACE_FINISH");
        };
        let items = self.stackup.items.clone();
        for item in &items {
            for sublayer in 0..item.sublayers.len() {
                if has_coating && item.layer == F_CU && sublayer == 0 {
                    add_coating(self, "COATING_TOP", &mut sequence);
                }
                let layer_node = self.append_node(group, "StackupLayer");
                let spec_name = self.stackup_layer_name(item, sublayer, "SPEC_LAYER");
                let layer_name = self.stackup_layer_name(item, sublayer, "LAYER");
                let thickness = self.float_val(self.scale * item.sublayers[0].thickness as f64);
                self.add_attribute(layer_node, "layerOrGroupRef", &layer_name);
                self.add_attribute(layer_node, "thickness", &thickness);
                self.add_attribute(layer_node, "tolPlus", "0.0");
                self.add_attribute(layer_node, "tolMinus", "0.0");
                self.add_attribute(layer_node, "sequence", &sequence.to_string());
                sequence += 1;
                let spec_ref = self.append_node(layer_node, "SpecRef");
                self.add_attribute(spec_ref, "id", &spec_name);
                if has_coating && item.layer == B_CU && sublayer == item.sublayers.len() - 1 {
                    add_coating(self, "COATING_BOTTOM", &mut sequence);
                }
            }
        }
    }

    pub(super) fn generate_cad_layers(&mut self, cad_data: NodeId) {
        let mut added = std::collections::BTreeSet::new();
        let items = self.stackup.items.clone();
        for item in &items {
            for sublayer in 0..item.sublayers.len() {
                let node = self.append_node(cad_data, "Layer");
                let name = self.stackup_layer_name(item, sublayer, "LAYER");
                self.add_attribute(node, "name", &name);
                if item.item_type == StackupItemType::Dielectric {
                    let function = if item.type_name == KEY_CORE { "DIELCORE" } else { "DIELPREG" };
                    self.add_attribute(node, "layerFunction", function);
                    self.add_attribute(node, "polarity", "POSITIVE");
                    self.add_attribute(node, "side", "INTERNAL");
                    continue;
                }
                added.insert(item.layer);
                self.add_layer_attributes(node, item.layer);
                self.layer_name_map.entry(item.layer).or_insert(name);
            }
        }
        for layer in self.board.enabled_layers.seq() {
            if added.contains(&layer) || !is_valid_layer_for_2581(layer) {
                continue;
            }
            let name = self.gen_layer_string(layer, "LAYER");
            self.layer_name_map.entry(layer).or_insert_with(|| name.clone());
            added.insert(layer);
            let node = self.append_node(cad_data, "Layer");
            self.add_attribute(node, "name", &name);
            self.add_layer_attributes(node, layer);
        }
        if self.version > 'B' && surface_finish(&self.stackup.finish_type).is_some() {
            for (name, side) in [("COATING_TOP", "TOP"), ("COATING_BOTTOM", "BOTTOM")] {
                let node = self.append_node(cad_data, "Layer");
                self.add_attribute(node, "name", name);
                self.add_attribute(node, "layerFunction", "COATINGCOND");
                self.add_attribute(node, "side", side);
                self.add_attribute(node, "polarity", "POSITIVE");
            }
        }
    }

    pub(super) fn generate_drill_layers(&mut self, cad_data: NodeId) {
        for (index, track) in self.board.tracks.iter().enumerate() {
            if let BoardTrack::Via(via) = track {
                self.drill_layers.entry((via.top_layer(), via.bottom_layer())).or_default().push(HoleItem::Via(index));
            }
        }
        for (fi, footprint) in self.board.footprints.iter().enumerate() {
            for (pi, pad) in footprint.pads.iter().enumerate() {
                let drill = pad.padstack.drill.size;
                let has_hole = drill.x > 0 && drill.y > 0;
                if has_hole && drill.x == drill.y {
                    self.drill_layers.entry((F_CU, B_CU)).or_default().push(HoleItem::Pad(fi, pi));
                } else if has_hole {
                    self.slot_holes.entry((F_CU, B_CU)).or_default().push((fi, pi));
                }
            }
        }
        let drill_keys: Vec<_> = self.drill_layers.keys().copied().collect();
        let slot_keys: Vec<_> = self.slot_holes.keys().copied().collect();
        for ((top, bottom), prefix, function) in
            drill_keys.into_iter().map(|k| (k, "DRILL", "DRILL")).chain(slot_keys.into_iter().map(|k| (k, "SLOT", "ROUT")))
        {
            let node = self.append_node(cad_data, "Layer");
            let name = self.gen_layers_string(top, bottom, prefix);
            self.add_attribute(node, "name", &name);
            self.add_attribute(node, "layerFunction", function);
            self.add_attribute(node, "polarity", "POSITIVE");
            self.add_attribute(node, "side", "ALL");
            let span = self.append_node(node, "Span");
            let from = self.gen_layer_string(top, "LAYER");
            let to = self.gen_layer_string(bottom, "LAYER");
            self.add_attribute(span, "fromLayer", &from);
            self.add_attribute(span, "toLayer", &to);
        }
    }

    pub(super) fn generate_auxilliary_layers(&mut self, cad_data: NodeId) {
        self.auxiliary_layers = auxiliary_via_layers(self.board);
        let keys: Vec<_> = self.auxiliary_layers.keys().copied().collect();
        for (kind, first, second) in keys {
            let (name, function) = match kind {
                AuxLayerType::Covering => ("COVERING", "COATINGNONCOND"),
                AuxLayerType::Plugging => ("PLUGGING", "HOLEFILL"),
                AuxLayerType::Tenting => ("TENTING", "COATINGNONCOND"),
                AuxLayerType::Filling => ("FILLING", "HOLEFILL"),
                AuxLayerType::Capping => ("CAPPING", "COATINGCOND"),
            };
            let node = self.append_node(cad_data, "Layer");
            self.add_attribute(node, "layerFunction", function);
            self.add_attribute(node, "polarity", "POSITIVE");
            if second == UNDEFINED_LAYER {
                let layer_name = self.gen_layer_string(first, name);
                self.add_attribute(node, "name", &layer_name);
                self.add_attribute(node, "side", if is_front_layer(first) { "TOP" } else { "BOTTOM" });
            } else {
                let layer_name = self.gen_layers_string(first, second, name);
                self.add_attribute(node, "name", &layer_name);
                let external = |layer: PcbLayerId| layer == F_CU || layer == B_CU;
                let side = match (external(first), external(second)) {
                    (true, true) => "ALL",
                    (true, false) => "TOP",
                    (false, true) => "BOTTOM",
                    (false, false) => "INTERNAL",
                };
                self.add_attribute(node, "side", side);
                let span = self.append_node(node, "Span");
                let from = self.gen_layer_string(first, "LAYER");
                let to = self.gen_layer_string(second, "LAYER");
                self.add_attribute(span, "fromLayer", &from);
                self.add_attribute(span, "toLayer", &to);
            }
        }
    }

    pub(super) fn ensure_backdrill_specs(&mut self, padstack_name: &str, padstack: &Padstack) {
        if self.padstack_backdrill_specs.contains_key(padstack_name) {
            return;
        }
        let has_backdrill = |d: &DrillProps| d.start != UNDEFINED_LAYER && d.end != UNDEFINED_LAYER && (d.size.x > 0 || d.size.y > 0);
        let (secondary, tertiary) = (&padstack.secondary_drill, &padstack.tertiary_drill);
        if !has_backdrill(secondary) && !has_backdrill(tertiary) {
            return;
        }
        let Some(cad_header) = self.cad_header_node else { return };
        let has_ref = |writer: &Self, layer: PcbLayerId| writer.layer_name_map.contains_key(&layer);
        for drill in [secondary, tertiary] {
            if has_backdrill(drill) && (!has_ref(self, drill.start) || !has_ref(self, drill.end)) {
                return;
            }
        }
        let cu_stack = self.board.enabled_layers.cu_stack();
        let must_not_cut = |drill: &DrillProps| -> PcbLayerId {
            let Some(index) = cu_stack.iter().position(|&l| l == drill.end) else { return UNDEFINED_LAYER };
            if drill.start == F_CU {
                return cu_stack.get(index + 1).copied().unwrap_or(UNDEFINED_LAYER);
            }
            if drill.start == B_CU {
                return if index == 0 { UNDEFINED_LAYER } else { cu_stack[index - 1] };
            }
            UNDEFINED_LAYER
        };
        let create_spec = |writer: &mut Self, drill: &DrillProps, spec_name: String| -> String {
            if !has_backdrill(drill) {
                return String::new();
            }
            let Some(start_layer) = writer.layer_name_map.get(&drill.start).cloned() else { return String::new() };
            let must_not = must_not_cut(drill);
            let must_not_entry = writer.layer_name_map.get(&must_not).cloned();
            let spec = writer.append_node(cad_header, "Spec");
            writer.add_attribute(spec, "name", &spec_name);
            let mode = if drill.start == F_CU {
                padstack.front_post_machining.mode
            } else if drill.start == B_CU {
                padstack.back_post_machining.mode
            } else {
                None
            };
            let comment = match mode {
                Some(PostMachiningMode::Counterbore) => "post-machining=COUNTERBORE",
                Some(PostMachiningMode::Countersink) => "post-machining=COUNTERSINK",
                None => "",
            };
            let backdrill = writer.append_node(spec, "Backdrill");
            writer.add_attribute(backdrill, "type", "START_LAYER");
            let property = writer.append_node(backdrill, "Property");
            writer.add_attribute(property, "layerOrGroupRef", &start_layer);
            if let Some(entry) = must_not_entry.filter(|_| must_not != UNDEFINED_LAYER) {
                let backdrill = writer.append_node(spec, "Backdrill");
                writer.add_attribute(backdrill, "type", "MUST_NOT_CUT_LAYER");
                let property = writer.append_node(backdrill, "Property");
                writer.add_attribute(property, "layerOrGroupRef", &entry);
            }
            let mut stub_length = 0;
            if must_not != UNDEFINED_LAYER {
                let dielectric = layer_distance(&writer.stackup, drill.end, must_not);
                if dielectric > 0 {
                    stub_length = dielectric / 2;
                }
            }
            let backdrill = writer.append_node(spec, "Backdrill");
            writer.add_attribute(backdrill, "type", "MAX_STUB_LENGTH");
            let property = writer.append_node(backdrill, "Property");
            let value = writer.float_val(writer.scale * stub_length as f64);
            writer.add_attribute(property, "value", &value);
            let unit = match writer.units_str {
                "INCH" => "INCH",
                _ => "MM",
            };
            writer.add_attribute(property, "unit", unit);
            if !comment.is_empty() {
                let backdrill = writer.append_node(spec, "Backdrill");
                writer.add_attribute(backdrill, "type", "OTHER");
                writer.add_attribute(backdrill, "comment", comment);
            }
            writer.backdrill_spec_nodes.insert(spec_name.clone(), spec);
            spec_name
        };
        let index = self.backdrill_spec_index + 1;
        let secondary_spec = create_spec(self, secondary, format!("BD_{index}A"));
        let tertiary_spec = create_spec(self, tertiary, format!("BD_{index}B"));
        if secondary_spec.is_empty() && tertiary_spec.is_empty() {
            return;
        }
        self.backdrill_spec_index = index;
        self.padstack_backdrill_specs.insert(padstack_name.to_string(), [secondary_spec, tertiary_spec]);
    }

    pub(super) fn add_backdrill_spec_refs(&mut self, hole: NodeId, padstack_name: &str) {
        let Some(specs) = self.padstack_backdrill_specs.get(padstack_name).cloned() else { return };
        for spec in specs.iter().filter(|s| !s.is_empty()) {
            let node = self.append_node(hole, "SpecRef");
            self.add_attribute(node, "id", spec);
            self.backdrill_spec_used.insert(spec.clone());
        }
    }

    pub(super) fn prune_unused_backdrill_specs(&mut self) {
        let Some(cad_header) = self.cad_header_node else { return };
        let unused: Vec<String> = self.backdrill_spec_nodes.keys().filter(|name| !self.backdrill_spec_used.contains(*name)).cloned().collect();
        for name in unused {
            let node = self.backdrill_spec_nodes.remove(&name).expect("the spec exists");
            self.doc.remove_child(cad_header, node);
        }
    }
}
