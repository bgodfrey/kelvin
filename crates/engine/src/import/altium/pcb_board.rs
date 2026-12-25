// Port of KiCad 10.0.8 pcbnew/pcb_io/altium/altium_pcb.cpp: the board, layer, class, component, model, net, rule
// and union streams.

use std::collections::{BTreeMap, BTreeSet};

use crate::import::common::embedded_files::compress_and_encode;
use crate::import::common::layer_mapping::{valid_remapping_layers, InputLayerDesc};
use crate::kiid::Kiid;
use crate::pcb::embedded::{EmbeddedFile, EmbeddedFileType};
use crate::pcb::export::Severity;
use crate::pcb::footprint::Model3d;
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::netclass::{NetClass, Param};
use crate::pcb::setup::{StackupItemType, NOT_SPECIFIED_PRM};
use crate::pcb::shape::{LineStyle, Shape, ShapeType, Stroke};
use crate::pcb::text::FieldId;
use crate::pcb::trigo::EdaAngle;
use crate::pcb::units::{ki_round, mm_to_iu};

use super::binary_parser::{format_path, AltiumBinaryParser};
use super::parser_pcb::*;
use super::parser_pcb_records::{AComponentBody6, ARegion6};
use super::parser_utils::altium_to_kicad_lib_id;
use super::pcb::{
    altium_unnamed_net_name, apply_altium_netclass_rules, get_altium_netclass_scope_name, is_altium_layer_a_plane,
    shape_line_chain_from_altium_vertices, AltiumPcb, EmbeddedModelData, ALTIUM_PADSTACK_IDX_COUNT,
};
use super::pcb_compound_file::AltiumPcbCompoundFile;
use super::project_variants::altium_unique_id_to_kiid;
use super::AltiumError;

const DEFAULT_BOARD_THICKNESS_MM: f64 = 1.6;
const DEFAULT_EDGE_WIDTH_MM: f64 = 0.05;
const FORBIDDEN_FILE_NAME_CHARS: &str = "*?\\/:\"<>|";
pub(super) const COMPOUND_FILE_HEADER: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

pub fn win_file_name(path: &str) -> (String, String) {
    let full = path.rsplit(['\\', '/']).next().unwrap_or("").to_string();
    let full = match full.split_once(':') {
        Some((_, rest)) if path.len() >= 2 && path.as_bytes()[1] == b':' && !path.contains(['\\', '/']) => rest.to_string(),
        _ => full,
    };
    let name = match full.rfind('.') {
        Some(index) if index > 0 => full[..index].to_string(),
        _ => full.clone(),
    };
    (full, name)
}

fn normalize_angle_degrees(angle: f64, min: f64, max: f64) -> f64 {
    let mut angle = angle;
    while angle < min {
        angle += 360.0;
    }
    while angle >= max {
        angle -= 360.0;
    }
    angle
}

fn rotate_point_f64(x: &mut f64, y: &mut f64, angle: EdaAngle) {
    let angle = angle.normalized();
    let (px, py) = (*x, *y);
    let (nx, ny) = if angle.0 == 0.0 {
        (px, py)
    } else if angle.0 == 90.0 {
        (py, -px)
    } else if angle.0 == 180.0 {
        (-px, -py)
    } else if angle.0 == 270.0 {
        (-py, px)
    } else {
        let (sinus, cosinus) = (angle.sin(), angle.cos());
        (py * sinus + px * cosinus, py * cosinus - px * sinus)
    };
    *x = nx;
    *y = ny;
}

fn iu_to_mm(value: i32) -> f64 {
    value as f64 / 1e6
}

fn is_layer_name_courtyard(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.contains("courtyard") || lower.contains("court yard") || lower.contains("crtyd")
}

fn is_layer_name_assembly(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.contains("assembly") || lower.contains("assy")
}

fn is_layer_name_top_side(name: &str) -> bool {
    let lower = name.to_lowercase();
    let checks = [
        (lower.starts_with("top"), lower.starts_with("bot")),
        (lower.ends_with("_t"), lower.ends_with("_b")),
        (lower.ends_with(".t"), lower.ends_with(".b")),
        (lower.contains("top"), lower.contains("bot")),
    ];
    for (top, bottom) in checks {
        if top != bottom {
            return top;
        }
    }
    true
}

impl AltiumPcb<'_> {
    pub(super) fn set_layer_name(&mut self, layer: PcbLayerId, name: &str) {
        if layer.0 < 0 {
            return;
        }
        if name.is_empty() {
            self.board.layers[layer.0 as usize].user_name.clear();
        } else if !name.contains('"') && self.board.is_layer_enabled(layer) {
            self.board.layers[layer.0 as usize].user_name = name.to_string();
        }
    }

    fn set_layer_type(&mut self, layer: PcbLayerId, layer_type: LayerType) {
        if self.board.is_layer_enabled(layer) {
            self.board.layers[layer.0 as usize].layer_type = layer_type;
        }
    }

    fn set_copper_layer_count(&mut self, count: i32) {
        self.board.copper_layer_count = count;
        let mut enabled = self.board.enabled_layers.without(Lset::all_cu());
        if count > 0 {
            enabled = enabled.or(Lset::all_cu_mask(count));
        }
        self.board.enabled_layers = enabled;
    }

    pub(super) fn parse_file_header(&mut self, reader: &mut AltiumBinaryParser) {
        reader.read_and_set_subrecord_length();
        reader.read_wx_string();
    }

    pub(super) fn parse_extended_primitive_information_data(&mut self, reader: &mut AltiumBinaryParser) -> Result<(), AltiumError> {
        while reader.get_remaining_bytes() >= 4 {
            let elem = AExtendedPrimitiveInformation::read(reader, &mut self.log)?;
            self.drain_log();
            self.extended_primitive_information_maps
                .entry(elem.primitive_object_id)
                .or_default()
                .entry(elem.primitive_index)
                .or_default()
                .push(elem);
        }
        reader.expect_fully_parsed("ExtendedPrimitiveInformation")
    }

    pub(super) fn parse_board6_data(&mut self, reader: &mut AltiumBinaryParser) -> Result<(), AltiumError> {
        let unexpected = || AltiumError("Board6 stream, unexpected item while parsing stackup".into());
        let mut elem = ABoard6::read(reader, &mut self.log)?;
        self.drain_log();
        reader.expect_fully_parsed("Board6")?;
        self.board.design.aux_origin = elem.origin;
        self.board.design.grid_origin = elem.origin;

        let mut layercount = 0usize;
        let mut layerid = layer::TOP_LAYER as usize;
        while layerid < elem.stackup.len() && layerid != 0 {
            layerid = elem.stackup[layerid - 1].next_id;
            layercount += 1;
        }
        let kicad_layercount = if layercount % 2 == 0 { layercount } else { layercount + 1 };
        self.set_copper_layer_count(kicad_layercount as i32);

        let mut stackup = crate::pcb::board_stackup::build_default_stackup_list(self.board);
        let mut it = stackup.items.iter().position(|item| item.item_type == StackupItemType::Copper).unwrap_or(stackup.items.len());
        let mut cu_layer = copper_stack(32).into_iter();

        let mut altium_layer_id = layer::TOP_LAYER as usize;
        while altium_layer_id < elem.stackup.len() && altium_layer_id != 0 {
            let altium_layer = &elem.stackup[altium_layer_id - 1];
            if altium_layer.next_id == 0 && layercount != kicad_layercount {
                let item = stackup.items.get_mut(it).ok_or_else(unexpected)?;
                let unused_layer = item.layer;
                if item.item_type != StackupItemType::Copper {
                    return Err(unexpected());
                }
                item.sublayers[0].thickness = 0;
                it += 1;
                let item = stackup.items.get_mut(it).ok_or_else(unexpected)?;
                if item.item_type != StackupItemType::Dielectric {
                    return Err(unexpected());
                }
                item.sublayers[0].thickness = 0;
                item.sublayers[0].thickness_locked = true;
                it += 1;
                self.set_layer_name(unused_layer, "[unused]");
            }
            self.layermap.entry(altium_layer_id as u32).or_insert(cu_layer.next().unwrap_or(UNDEFINED_LAYER));
            let item = stackup.items.get_mut(it).ok_or_else(unexpected)?;
            if item.item_type != StackupItemType::Copper {
                return Err(unexpected());
            }
            item.sublayers[0].thickness = altium_layer.copperthick;
            let klayer = item.layer;
            let name = altium_layer.name.clone();
            let copperthick = altium_layer.copperthick;
            let next_id = altium_layer.next_id;
            self.set_layer_name(klayer, &name);
            if copperthick == 0 {
                self.set_layer_type(klayer, LayerType::Jumper);
            } else if is_altium_layer_a_plane(altium_layer_id as u32) {
                self.set_layer_type(klayer, LayerType::Power);
            }
            if klayer == B_CU {
                if next_id != 0 {
                    return Err(AltiumError("Board6 stream, unexpected id while parsing last stackup layer".into()));
                }
                self.layermap.insert(altium_layer_id as u32, B_CU);
                break;
            }
            it += 1;
            let altium_layer = &elem.stackup[altium_layer_id - 1];
            let item = stackup.items.get_mut(it).ok_or_else(unexpected)?;
            if item.item_type != StackupItemType::Dielectric {
                return Err(unexpected());
            }
            let prms = &mut item.sublayers[0];
            prms.thickness = altium_layer.dielectricthick;
            prms.material = if altium_layer.dielectricmaterial.is_empty() {
                NOT_SPECIFIED_PRM.to_string()
            } else {
                altium_layer.dielectricmaterial.clone()
            };
            prms.epsilon_r = altium_layer.dielectricconst;
            if altium_layer.dielectriclosstangent > 0.0 {
                prms.loss_tangent = altium_layer.dielectriclosstangent;
            }
            it += 1;
            altium_layer_id = next_id;
        }

        self.helper_fill_mechanical_layer_assignments(&elem.stackup);
        self.remap_unsure_layers(&mut elem.stackup);

        for stackup_layer in &elem.stackup {
            let alayer = stackup_layer.layer_id;
            if (layer::TOP_OVERLAY..=layer::BOTTOM_SOLDER).contains(&alayer)
                || (layer::MECHANICAL_1..=layer::MECHANICAL_16).contains(&alayer)
                || (layer::V7_MECHANICAL_17..=layer::V7_MECHANICAL_LAST).contains(&alayer)
            {
                let klayer = self.get_kicad_layer(alayer);
                self.set_layer_name(klayer, &stackup_layer.name);
            }
        }

        if elem.discarded_vertices > 0 {
            self.report(
                format!("Board outline has {} vertices outside the coordinate range; they were dropped.", elem.discarded_vertices),
                Severity::Error,
            );
        }

        self.helper_build_padstack_layer_index();
        self.helper_create_board_outline(&elem.board_vertices);
        self.board.design.board_thickness = stackup
            .items
            .iter()
            .filter(|item| matches!(item.item_type, StackupItemType::Copper | StackupItemType::Dielectric | StackupItemType::SolderMask))
            .map(|item| item.sublayers.iter().map(|prms| prms.thickness).sum::<i32>())
            .sum();
        self.board.design.stackup = stackup;
        self.board.design.has_stackup = true;
        Ok(())
    }

    fn helper_build_padstack_layer_index(&mut self) {
        self.padstack_layer_index.clear();
        for (altium_layer, kicad_layer) in &self.layermap {
            if !(layer::TOP_LAYER..=layer::BOTTOM_LAYER).contains(altium_layer) {
                continue;
            }
            if kicad_layer.is_copper() {
                self.padstack_layer_index.insert(*kicad_layer, (*altium_layer - layer::TOP_LAYER) as i32);
            }
        }
    }

    pub(super) fn helper_get_padstack_layer_index(&self, layer: PcbLayerId) -> i32 {
        if self.padstack_layer_index.is_empty() {
            let ordinal = copper_layer_to_ordinal(layer);
            return if ordinal < ALTIUM_PADSTACK_IDX_COUNT as usize { ordinal as i32 } else { -1 };
        }
        self.padstack_layer_index.get(&layer).copied().unwrap_or(-1)
    }

    fn remap_unsure_layers(&mut self, stackup: &mut [ABoard6LayerStackup]) {
        let mut enabled_layers = self.board.enabled_layers;
        if stackup.is_empty() {
            return;
        }
        let valid_remapping_layers = valid_remapping_layers(enabled_layers);
        let mut input_layers: Vec<InputLayerDesc> = Vec::new();
        let mut altium_layer_name_map: BTreeMap<String, u32> = BTreeMap::new();
        let mut front_courtyard_mapped = false;
        let mut back_courtyard_mapped = false;
        for cur_layer in stackup.iter() {
            let layer_num = cur_layer.layer_id;
            if matches!(
                layer_num,
                layer::MULTI_LAYER
                    | layer::CONNECTIONS
                    | layer::BACKGROUND
                    | layer::DRC_ERROR_MARKERS
                    | layer::SELECTIONS
                    | layer::VISIBLE_GRID_1
                    | layer::VISIBLE_GRID_2
                    | layer::PAD_HOLES
                    | layer::VIA_HOLES
            ) {
                continue;
            }
            let existing = self.layermap.get(&layer_num).copied();
            if existing == Some(UNDEFINED_LAYER) {
                continue;
            }
            if ((layer::TOP_LAYER..=layer::BOTTOM_LAYER).contains(&layer_num) || is_altium_layer_a_plane(layer_num)) && existing.is_none() {
                continue;
            }
            let auto_map = if let Some(existing) = existing {
                existing
            } else if is_layer_name_courtyard(&cur_layer.name) {
                let top = is_layer_name_top_side(&cur_layer.name);
                if top && !front_courtyard_mapped {
                    front_courtyard_mapped = true;
                    F_CRTYD
                } else if !top && !back_courtyard_mapped {
                    back_courtyard_mapped = true;
                    B_CRTYD
                } else if !front_courtyard_mapped {
                    front_courtyard_mapped = true;
                    F_CRTYD
                } else if !back_courtyard_mapped {
                    back_courtyard_mapped = true;
                    B_CRTYD
                } else {
                    self.get_kicad_layer(layer_num)
                }
            } else if is_layer_name_assembly(&cur_layer.name) {
                if is_layer_name_top_side(&cur_layer.name) { F_FAB } else { B_FAB }
            } else {
                self.get_kicad_layer(layer_num)
            };
            input_layers.push(InputLayerDesc {
                name: cur_layer.name.clone(),
                permitted_layers: valid_remapping_layers,
                auto_map_layer: auto_map,
                required: (layer::TOP_LAYER..=layer::BOTTOM_LAYER).contains(&layer_num),
            });
            altium_layer_name_map.entry(cur_layer.name.clone()).or_insert(layer_num);
            self.layer_names.entry(layer_num).or_insert(cur_layer.name.clone());
        }
        let last = stackup.len() - 1;
        stackup[0] = stackup[last].clone();
        if input_layers.is_empty() {
            return;
        }
        let remapped = self.layer_mapping.handle(&input_layers);
        for (name, kicad_layer) in &remapped {
            if *kicad_layer == UNDEFINED_LAYER {
                self.report(format!("Layer '{name}' could not be mapped and will be skipped."), Severity::Warning);
                continue;
            }
            let altium_id = altium_layer_name_map[name];
            self.layermap.insert(altium_id, *kicad_layer);
            enabled_layers.set(*kicad_layer);
        }
        for (name, altium_layer) in &altium_layer_name_map {
            if remapped.get(name).is_none_or(|layer| *layer == UNDEFINED_LAYER) {
                self.layermap.insert(*altium_layer, UNDEFINED_LAYER);
            }
        }
        self.board.set_enabled_layers(enabled_layers);
    }

    pub(super) fn helper_fill_mechanical_layer_assignments(&mut self, stackup: &[ABoard6LayerStackup]) {
        for stackup_layer in stackup {
            let alayer = stackup_layer.layer_id;
            if !((layer::MECHANICAL_1..=layer::MECHANICAL_16).contains(&alayer)
                || (layer::V7_MECHANICAL_17..=layer::V7_MECHANICAL_LAST).contains(&alayer))
            {
                continue;
            }
            if !stackup_layer.mechenabled {
                self.layermap.entry(alayer).or_insert(UNDEFINED_LAYER);
                continue;
            }
            let target = match stackup_layer.mechkind {
                mechkind::ASSEMBLY_TOP => F_FAB,
                mechkind::ASSEMBLY_BOT => B_FAB,
                mechkind::COURTYARD_TOP => F_CRTYD,
                mechkind::COURTYARD_BOT => B_CRTYD,
                mechkind::GLUE_POINTS_TOP => F_ADHES,
                mechkind::GLUE_POINTS_BOT => B_ADHES,
                mechkind::ASSEMBLY_NOTES | mechkind::FAB_NOTES => CMTS_USER,
                mechkind::DIMENSIONS => DWGS_USER,
                mechkind::DIMENSIONS_TOP => F_FAB,
                mechkind::DIMENSIONS_BOT => B_FAB,
                mechkind::VALUE_TOP => F_FAB,
                mechkind::VALUE_BOT => B_FAB,
                mechkind::DESIGNATOR_TOP => F_FAB,
                mechkind::DESIGNATOR_BOT => B_FAB,
                mechkind::COMPONENT_OUTLINE_TOP => F_FAB,
                mechkind::COMPONENT_OUTLINE_BOT => B_FAB,
                mechkind::COMPONENT_CENTER_TOP => F_FAB,
                mechkind::COMPONENT_CENTER_BOT => B_FAB,
                mechkind::BOARD | mechkind::BOARD_SHAPE | mechkind::V_CUT => EDGE_CUTS,
                _ => UNDEFINED_LAYER,
            };
            if target != UNDEFINED_LAYER {
                self.layermap.entry(alayer).or_insert(target);
            }
        }
    }

    pub(super) fn helper_create_board_outline(&mut self, vertices: &[AltiumVertice]) {
        let line_chain = shape_line_chain_from_altium_vertices(vertices);
        let stroke = Stroke::new(mm_to_iu(DEFAULT_EDGE_WIDTH_MM), LineStyle::Solid);
        let mut i = 0;
        while i <= line_chain.point_count() && i != -1 {
            if line_chain.is_arc_start(i as usize) {
                let arc = line_chain.arc(line_chain.arc_index(i as usize) as usize);
                let mut shape = Shape::new(ShapeType::Arc);
                shape.base.stroke = stroke.clone();
                shape.set_layer(EDGE_CUTS);
                shape.base.set_arc_geometry(arc.p0(), arc.arc_mid(), arc.p1());
                self.board.drawings.push(Drawing::Shape(shape));
            } else {
                let seg = line_chain.segment(i);
                let mut shape = Shape::new(ShapeType::Segment);
                shape.base.stroke = stroke.clone();
                shape.set_layer(EDGE_CUTS);
                shape.base.start = seg.a;
                shape.base.end = seg.b;
                self.board.drawings.push(Drawing::Shape(shape));
            }
            i = line_chain.next_shape(i);
        }
    }

    pub(super) fn parse_classes6_data(&mut self, reader: &mut AltiumBinaryParser) -> Result<(), AltiumError> {
        while reader.get_remaining_bytes() >= 4 {
            let elem = AClass6::read(reader)?;
            if elem.kind != class_kind::NET_CLASS {
                continue;
            }
            let netclass = NetClass::new(&elem.name, false);
            let netclass_name = netclass.name();
            for name in &elem.names {
                let net_name = self.schematic_cased_net_name(name);
                self.net_settings.set_netclass_pattern_assignment(&net_name, &netclass_name);
            }
            if netclass_name == crate::pcb::netclass::DEFAULT || self.net_settings.net_classes.contains_key(&netclass_name) {
                self.report(
                    format!("More than one Altium netclass with name '{}' found. Only the first one will be imported.", elem.name),
                    Severity::Error,
                );
            } else {
                self.net_settings.net_classes.insert(netclass_name, netclass);
            }
        }
        reader.expect_fully_parsed("Classes6")?;
        self.net_classes_loaded = true;
        Ok(())
    }

    pub(super) fn parse_components6_data(&mut self, reader: &mut AltiumBinaryParser) -> Result<(), AltiumError> {
        while reader.get_remaining_bytes() >= 4 {
            let elem = AComponent6::read(reader, &mut self.log)?;
            self.drain_log();
            let mut footprint = crate::pcb::footprint::Footprint::new();
            let (_, lib_name) = win_file_name(&elem.sourcefootprintlibrary);
            let mut fp_name = elem.pattern.clone();
            if fp_name.contains('\\') || fp_name.contains('/') {
                fp_name = win_file_name(&fp_name).0;
            }
            footprint.fpid = altium_to_kicad_lib_id(&lib_name, &fp_name);
            footprint.set_position(elem.position);
            footprint.set_orientation(EdaAngle(elem.rotation));
            let mut reference = elem.sourcedesignator.clone();
            if reference.chars().all(|c| c.is_ascii_digit()) {
                reference.insert_str(0, "UNK");
            }
            set_field_text(&mut footprint, FieldId::Reference, reference);
            let id = altium_unique_id_to_kiid(&elem.source_unique_id);
            let path_id = Kiid::parse(&elem.source_hierachical_path).unwrap_or_else(Kiid::random);
            footprint.path = format!("/{path_id}/{id}");
            footprint.sheetname = elem.source_hierachical_path.clone();
            footprint.sheetfile = format!("{}.kicad_sch", elem.source_hierachical_path);
            footprint.locked = elem.locked;
            field_mut(&mut footprint, FieldId::Reference).text.base.visible = elem.nameon;
            field_mut(&mut footprint, FieldId::Value).text.base.visible = elem.commenton;
            footprint.layer = if elem.layer == layer::TOP_LAYER { F_CU } else { B_CU };
            self.components.push(self.board.footprints.len());
            self.board.footprints.push(footprint.into());
        }
        reader.expect_fully_parsed("Components6")
    }

    pub(super) fn helper_embed_model(footprint: &mut crate::pcb::footprint::Footprint, model_name: &str, compressed: &[u8]) -> String {
        if !footprint.embedded_files.contains_key(model_name) {
            let data = miniz_oxide::inflate::decompress_to_vec_zlib(compressed).unwrap_or_else(|error| error.output);
            let (compressed_encoded_data, data_hash) = compress_and_encode(&data);
            let file = EmbeddedFile {
                name: model_name.to_string(),
                file_type: EmbeddedFileType::Model,
                compressed_encoded_data,
                data_hash,
            };
            crate::pcb::embedded::add_file(&mut footprint.embedded_files, file);
        }
        format!("kicad-embed://{model_name}")
    }

    pub(super) fn convert_component_body6_to_footprint_item(
        &mut self,
        file: &AltiumPcbCompoundFile,
        footprint: usize,
        elem: &AComponentBody6,
    ) {
        if !elem.model_is_embedded {
            return;
        }
        let Some((model, data)) = file.get_lib_model(&elem.model_id) else {
            let reference = self.board.footprints[footprint].reference().to_string();
            self.report(format!("Model {} not found for footprint {reference}", elem.model_id), Severity::Error);
            return;
        };
        let footprint = &mut self.board.footprints[footprint];
        let model_name = if elem.model_name.is_empty() { model.name.clone() } else { elem.model_name.clone() };
        let filename = Self::helper_embed_model(footprint, &model_name, data);
        let mut offset = [
            iu_to_mm(elem.model_position[0] as i32),
            -iu_to_mm(elem.model_position[1] as i32),
            iu_to_mm(elem.model_position[2] as i32),
        ];
        let mut orientation = footprint.orient;
        let flipped = footprint.layer == B_CU;
        if flipped {
            offset[1] = -offset[1];
            orientation = -orientation;
        }
        let mut rotation = elem.model_rotation;
        if (elem.body_projection == 1) != flipped {
            rotation[0] += 180.0;
            rotation[2] = -rotation[2];
            offset[2] = -DEFAULT_BOARD_THICKNESS_MM - offset[2];
        }
        let (mut x, mut y) = (offset[0], offset[1]);
        rotate_point_f64(&mut x, &mut y, orientation);
        footprint.models.push(Model3d {
            filename,
            offset: [x, y, offset[2]],
            scale: [1.0, 1.0, 1.0],
            rotation: [
                normalize_angle_degrees(-rotation[0], -180.0, 180.0),
                normalize_angle_degrees(-rotation[1], -180.0, 180.0),
                normalize_angle_degrees(-rotation[2] + elem.rotation + orientation.0, -180.0, 180.0),
            ],
            opacity: elem.body_opacity_3d,
            show: true,
        });
    }

    pub(super) fn parse_components_bodies6_data(&mut self, reader: &mut AltiumBinaryParser) -> Result<(), AltiumError> {
        while reader.get_remaining_bytes() >= 4 {
            let mut elem = AComponentBody6::read(reader)?;
            if elem.component == ALTIUM_COMPONENT_NONE {
                continue;
            }
            if self.components.len() <= elem.component as usize {
                return Err(AltiumError(format!(
                    "ComponentsBodies6 stream tries to access component id {} of {} existing components",
                    elem.component,
                    self.components.len()
                )));
            }
            if !elem.model_is_embedded {
                continue;
            }
            let Some(model_data) = self.embedded_models.get(&elem.model_id) else {
                self.report(
                    format!("ComponentsBodies6 stream tries to access model id {} which does not exist", elem.model_id),
                    Severity::Error,
                );
                continue;
            };
            let board_thickness = self.board.design.board_thickness;
            let footprint = &mut self.board.footprints[self.components[elem.component as usize]];
            let filename = Self::helper_embed_model(footprint, &model_data.modelname, &model_data.data);
            let fp_position = footprint.pos;
            let mut offset = [
                iu_to_mm(ki_round(elem.model_position[0] - fp_position.x as f64)),
                -iu_to_mm(ki_round(elem.model_position[1] - fp_position.y as f64)),
                iu_to_mm(ki_round(elem.model_position[2])),
            ];
            let mut orientation = footprint.orient;
            let flipped = footprint.layer == B_CU;
            if flipped {
                offset[1] = -offset[1];
                orientation = -orientation;
            }
            if (elem.body_projection == 1) != flipped {
                elem.model_rotation[0] += 180.0;
                elem.model_rotation[2] = -elem.model_rotation[2];
                offset[2] = -iu_to_mm(board_thickness) - offset[2];
            }
            let (mut x, mut y) = (offset[0], offset[1]);
            rotate_point_f64(&mut x, &mut y, orientation);
            footprint.models.push(Model3d {
                filename,
                offset: [x, y, offset[2]],
                scale: [1.0, 1.0, 1.0],
                rotation: [
                    normalize_angle_degrees(-elem.model_rotation[0], -180.0, 180.0),
                    normalize_angle_degrees(-elem.model_rotation[1], -180.0, 180.0),
                    normalize_angle_degrees(-elem.model_rotation[2] + elem.rotation + orientation.0, -180.0, 180.0),
                ],
                opacity: elem.body_opacity_3d,
                show: true,
            });
        }
        reader.expect_fully_parsed("ComponentsBodies6")
    }

    pub(super) fn parse_models_data(
        &mut self,
        file: &AltiumPcbCompoundFile,
        reader: &mut AltiumBinaryParser,
        root_dir: &[&str],
    ) -> Result<(), AltiumError> {
        if reader.get_remaining_bytes() == 0 {
            return Ok(());
        }
        let mut idx = 0;
        while reader.get_remaining_bytes() >= 4 {
            let elem = AModel::read(reader)?;
            let index = idx.to_string();
            let mut step_path: Vec<&str> = root_dir.to_vec();
            step_path.push(&index);
            let valid_name = !elem.name.is_empty() && elem.name.is_ascii() && !elem.name.contains(|c| FORBIDDEN_FILE_NAME_CHARS.contains(c));
            let storage_name = if valid_name { elem.name.clone() } else { format!("model_{idx}") };
            idx += 1;
            let Some(step_entry) = file.file.find_stream(&step_path)? else {
                self.report(format!("File not found: '{}'. 3D-model not imported.", format_path(&step_path)), Severity::Error);
                continue;
            };
            let content = file.file.reader.read_file(&step_entry, 0, step_entry.size as usize)?;
            self.embedded_models.entry(elem.id.clone()).or_insert(EmbeddedModelData {
                modelname: storage_name,
                rotation: elem.rotation,
                z_offset: elem.z_offset,
                data: content,
            });
        }
        let mut name_id_map: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (id, data) in &self.embedded_models {
            name_id_map.entry(data.modelname.clone()).or_default().push(id.clone());
        }
        for ids in name_id_map.values() {
            for (i, id) in ids.iter().enumerate().skip(1) {
                let Some(model) = self.embedded_models.get_mut(id) else { continue };
                let model_name = model.modelname.clone();
                model.modelname = match model_name.rfind('.') {
                    Some(dot) => format!("{}_{i}.{}", &model_name[..dot], &model_name[dot + 1..]),
                    None => format!("{model_name}_{i}"),
                };
            }
        }
        reader.expect_fully_parsed("Models")
    }

    pub fn map_schematic_net_names(&mut self, schematics: &[std::path::PathBuf]) {
        let mut ambiguous = BTreeSet::new();
        for schematic in schematics {
            collect_schematic_net_names(schematic, &mut self.schematic_net_names, &mut ambiguous);
        }
        for key in ambiguous {
            self.schematic_net_names.remove(&key);
        }
    }

    pub(super) fn schematic_cased_net_name(&self, net_name: &str) -> String {
        self.schematic_net_names.get(&net_name.to_uppercase()).cloned().unwrap_or_else(|| net_name.to_string())
    }

    pub(super) fn parse_nets6_data(&mut self, reader: &mut AltiumBinaryParser) -> Result<(), AltiumError> {
        let mut unnamed_net_count = 0;
        while reader.get_remaining_bytes() >= 4 {
            let elem = ANet6::read(reader)?;
            let mut net_name = self.schematic_cased_net_name(&elem.name);
            if net_name.is_empty() {
                net_name = altium_unnamed_net_name(self.board, &mut unnamed_net_count);
                let message =
                    format!("Altium net {} has no name; imported as '{}'.", self.altium_to_kicad_netcodes.len(), net_name);
                self.report(message, Severity::Warning);
            }
            let netcode = self.board.nets.len() as i32;
            self.board.nets.push(net_name);
            self.altium_to_kicad_netcodes.push(netcode);
        }
        reader.expect_fully_parsed("Nets6")
    }

    pub(super) fn parse_rules6_data(&mut self, reader: &mut AltiumBinaryParser) -> Result<(), AltiumError> {
        while reader.get_remaining_bytes() >= 4 {
            let elem = ARule6::read(reader)?;
            self.rules.entry(elem.kind).or_default().push(elem);
        }
        for rules in self.rules.values_mut() {
            rules.sort_by_key(|rule| rule.priority);
        }
        let clearance = self.get_rule_default(AltiumRuleKind::Clearance).map(|rule| rule.clearance_gap);
        let track_width = self.get_rule_default(AltiumRuleKind::Width).map(|rule| rule.preferred_width);
        let routing_vias = self.get_rule_default(AltiumRuleKind::RoutingVias).map(|rule| (rule.width, rule.hole_width));
        let soldermask = self.get_rule_default(AltiumRuleKind::SolderMaskExpansion).map(|rule| rule.soldermask_expansion);
        let pastemask = self.get_rule_default(AltiumRuleKind::PasteMaskExpansion).map(|rule| rule.pastemask_expansion);
        if let Some(expansion) = soldermask {
            self.board.design.solder_mask_expansion = expansion;
        }
        if let Some(margin) = pastemask {
            self.board.design.solder_paste_margin = margin;
        }
        let default_netclass = &mut self.net_settings.default_net_class;
        let parent = default_netclass.name();
        let param = |value: i32| Param { value: Some(value), parent: parent.clone() };
        if let Some(gap) = clearance {
            default_netclass.clearance = param(gap);
        }
        if let Some(width) = track_width {
            default_netclass.track_width = param(width);
        }
        if let Some((width, hole)) = routing_vias {
            default_netclass.via_diameter = param(width);
            default_netclass.via_drill = param(hole);
        }
        let mut unresolved = Vec::new();
        apply_altium_netclass_rules(&self.rules, &mut self.net_settings, &mut unresolved);
        let messages: Vec<String> = unresolved
            .iter()
            .map(|rule| {
                let netclass_name = get_altium_netclass_scope_name(rule).unwrap_or_default();
                format!(
                    "Altium rule '{}' applies to netclass '{}', which this board does not define. Its constraint is not imported.",
                    rule.name, netclass_name
                )
            })
            .collect();
        for message in messages {
            self.report(message, Severity::Info);
        }
        reader.expect_fully_parsed("Rules6")
    }

    pub(super) fn parse_board_regions_data(&mut self, reader: &mut AltiumBinaryParser) -> Result<(), AltiumError> {
        while reader.get_remaining_bytes() >= 4 {
            ARegion6::read(reader, false, &mut self.log)?;
            self.drain_log();
        }
        reader.expect_fully_parsed("BoardRegions")
    }

    pub(super) fn parse_wide_strings6_data(&mut self, reader: &mut AltiumBinaryParser) -> Result<(), AltiumError> {
        self.unicode_strings = reader.read_wide_string_table();
        reader.expect_fully_parsed("WideStrings6")
    }

    pub(super) fn parse_smart_unions6_data(&mut self, reader: &mut AltiumBinaryParser) -> Result<(), AltiumError> {
        while reader.get_remaining_bytes() >= 4 {
            let elem = ASmartUnion6::read(reader)?;
            if elem.is_tuning && elem.unionindex != 0 {
                self.tuning_unions.push(elem);
            }
        }
        reader.expect_fully_parsed("SmartUnions6")
    }

    pub(super) fn parse_union_names_data(&mut self, reader: &mut AltiumBinaryParser) -> Result<(), AltiumError> {
        reader.read_u32();
        self.union_names = reader.read_wide_string_table();
        reader.expect_fully_parsed("UnionNames")
    }
}

pub(super) fn field_mut(footprint: &mut crate::pcb::footprint::Footprint, id: FieldId) -> &mut crate::pcb::text::Field {
    footprint.fields.iter_mut().find(|field| field.id == id).expect("mandatory fields exist")
}

pub(super) fn set_field_text(footprint: &mut crate::pcb::footprint::Footprint, id: FieldId, text: String) {
    field_mut(footprint, id).text.base.text = text;
}

pub fn copper_layer_to_ordinal(layer: PcbLayerId) -> usize {
    match layer {
        F_CU => 0,
        B_CU => MAX_CU_LAYERS as usize - 1,
        _ => (layer.0 / 2 - 1) as usize,
    }
}

fn collect_schematic_net_names(path: &std::path::Path, names: &mut BTreeMap<String, String>, ambiguous: &mut BTreeSet<String>) {
    use super::props_utils::{read_int, read_string};
    let mut collect = |props: &super::props_utils::Props| {
        let name = match read_int(props, "RECORD", 0) {
            16 | 18 => read_string(props, "NAME", ""),
            17 | 25 => read_string(props, "TEXT", ""),
            _ => return,
        };
        if name.is_empty() {
            return;
        }
        let key = name.to_uppercase();
        match names.get(&key) {
            None => {
                names.insert(key, name);
            }
            Some(existing) if *existing != name => {
                ambiguous.insert(key);
            }
            Some(_) => {}
        }
    };
    let Ok(bytes) = std::fs::read(path) else { return };
    if bytes.starts_with(&COMPOUND_FILE_HEADER) {
        let Ok(file) = super::binary_parser::AltiumCompoundFile::from_buffer(bytes) else { return };
        let Ok(Some(header)) = file.find_stream(&["FileHeader"]) else { return };
        let Ok(mut reader) = AltiumBinaryParser::from_stream(&file, &header) else { return };
        while reader.get_remaining_bytes() > 0 {
            collect(&reader.read_properties());
        }
    } else {
        let mut reader = super::ascii_parser::AltiumAsciiParser::new(&bytes);
        while reader.can_read() {
            collect(&reader.read_properties());
        }
    }
}
