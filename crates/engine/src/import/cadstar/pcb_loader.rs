// Port of KiCad 10.0.8 pcbnew/pcb_io/cadstar/cadstar_pcb_archive_loader.cpp (Load, LoadLibrary, the stackup, the layer mapping, the design rules and the getters).

use std::collections::{BTreeMap, BTreeSet};

use crate::io_error::IoError;
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::board_stackup::build_default_stackup_list;
use crate::pcb::footprint::Footprint;
use crate::pcb::net_settings::NetSettings;
use crate::pcb::netclass::DEFAULT;
use crate::pcb::layer::{
    LayerType as BoardLayerType, Lset, PcbLayerId, B_ADHES, B_CRTYD, B_CU, B_FAB, B_MASK, B_PASTE, B_SILKS, CMTS_USER, DWGS_USER, ECO1_USER,
    ECO2_USER, F_ADHES, F_CRTYD, F_CU, F_FAB, F_MASK, F_PASTE, F_SILKS, IN1_CU, UNDEFINED_LAYER, USER_1,
};
use crate::pcb::setup::{DielectricPrms, Stackup, StackupItem, StackupItemType};
use crate::pcb::trigo::EdaAngle;
use crate::pcb::units::mm_to_iu;

use super::archive::Result;
use crate::import::common::layer_mapping::{all_board_tech_mask, all_layers_mask, valid_remapping_layers, InputLayerDesc, LayerMapping};

use super::archive_items::AttributeValue;
use super::archive_parts::Part;
use super::archive_parser::{Hatch, LineCode, ParserContext, TextCode};
use super::pcb_parser::*;

pub(super) const DEFAULT_TRACK_WIDTH: i32 = 200_000;
pub(super) const DEFAULT_EDGE_WIDTH: i32 = 50_000;
const ODD_LAYER_IDS: u128 = 0xAAAA_AAAA_AAAA_AAAA_AAAA_AAAA_AAAA_AAAA;
const KEY_CORE: &str = "core";
const KEY_PREPREG: &str = "prepreg";

pub struct CadstarPcbArchiveLoader<'a> {
    pub(super) a: &'a CadstarPcbArchive,
    pub(super) context: ParserContext,
    pub(super) layers: BTreeMap<String, Layer>,
    pub(super) layer_mapping: LayerMapping,
    pub(super) log_layer_warnings: bool,
    pub(super) board: Board,
    pub(super) layermap: BTreeMap<String, PcbLayerId>,
    pub(super) library_map: BTreeMap<String, Footprint>,
    pub(super) group_map: BTreeMap<String, usize>,
    pub(super) component_map: BTreeMap<String, usize>,
    pub(super) librarycopperpads: BTreeMap<String, BTreeMap<i64, Vec<i64>>>,
    pub(super) net_map: BTreeMap<String, i32>,
    pub(super) zones_map: BTreeMap<String, usize>,
    pub(super) power_plane_layers: Vec<String>,
    pub(super) design_center: V2,
    pub(super) hatchcodes_tested: BTreeSet<String>,
    pub(super) padcodes_tested: BTreeSet<String>,
    pub(super) fonts_reported: BTreeSet<(String, bool, bool)>,
    pub(super) done_copper_warning: bool,
    pub(super) done_spacing_class_warning: bool,
    pub(super) done_net_class_warning: bool,
    pub(super) done_tear_drop_warning: bool,
    pub(super) num_nets: i32,
    pub(super) num_copper_layers: i32,
    pub(super) min_clearance: i32,
    pub(super) net_settings: NetSettings,
    pub(super) net_class_map: BTreeMap<(String, String, String), String>,
}

struct LayerBlock {
    elec_layer_id: String,
    construction_layers: Vec<String>,
}

impl LayerBlock {
    fn new() -> LayerBlock {
        LayerBlock { elec_layer_id: String::new(), construction_layers: Vec::new() }
    }

    fn is_initialised(&self) -> bool {
        !self.elec_layer_id.is_empty() || !self.construction_layers.is_empty()
    }
}

#[derive(Clone, Copy)]
enum LogLevel {
    None,
    Msg,
    Warn,
}

pub(super) fn lset_name(layer: PcbLayerId) -> String {
    layer.name()
}

impl<'a> CadstarPcbArchiveLoader<'a> {
    pub fn new(archive: &'a mut CadstarPcbArchive, layer_mapping: LayerMapping, log_layer_warnings: bool) -> CadstarPcbArchiveLoader<'a> {
        CadstarPcbArchiveLoader {
            context: std::mem::take(&mut archive.context),
            layers: std::mem::take(&mut archive.assignments.layerdefs.layers),
            a: archive,
            layer_mapping,
            log_layer_warnings,
            board: Board::default(),
            layermap: BTreeMap::new(),
            library_map: BTreeMap::new(),
            group_map: BTreeMap::new(),
            component_map: BTreeMap::new(),
            librarycopperpads: BTreeMap::new(),
            net_map: BTreeMap::new(),
            zones_map: BTreeMap::new(),
            power_plane_layers: Vec::new(),
            design_center: V2::new(0, 0),
            hatchcodes_tested: BTreeSet::new(),
            padcodes_tested: BTreeSet::new(),
            fonts_reported: BTreeSet::new(),
            done_copper_warning: false,
            done_spacing_class_warning: false,
            done_net_class_warning: false,
            done_tear_drop_warning: false,
            num_nets: 0,
            num_copper_layers: 0,
            min_clearance: 0,
            net_settings: NetSettings::default(),
            net_class_map: BTreeMap::new(),
        }
    }

    pub(super) fn warning(&mut self, text: String) {
        self.context.log.warning(text);
    }

    pub(super) fn error(&mut self, text: String) {
        self.context.log.error(text);
    }

    pub(super) fn message(&mut self, text: String) {
        self.context.log.message(text);
    }

    pub fn load(&mut self) -> Result<()> {
        let design_limit = self.a.assignments.technology.settings.design_limit;
        let multiplier = i64::from(self.a.kicad_unit_multiplier);
        let design_size_x = design_limit.x * multiplier;
        let design_size_y = design_limit.y * multiplier;
        let max_design_size = i64::from(i32::MAX);
        if design_size_x > max_design_size || design_size_y > max_design_size {
            let mm = |v: i64| v as f64 / 1e6;
            return Err(IoError::new(format!(
                "The design is too large and cannot be imported into KiCad. \nPlease reduce the maximum design size in CADSTAR by navigating to: \nDesign Tab -> Properties -> Design Options -> Maximum Design Size. \nCurrent Design size: {:.2}, {:.2} millimeters. \nMaximum permitted design size: {:.2}, {:.2} millimeters.\n",
                mm(design_size_x),
                mm(design_size_y),
                mm(max_design_size),
                mm(max_design_size)
            )));
        }
        let (first, second) = self.a.assignments.technology.settings.design_area;
        self.design_center = (first.v2() + second.v2()) / 2.0;
        if self.a.layout.net_synch == super::pcb_layout::NetSynch::Warning {
            self.warning(
                "The selected file indicates that nets might be out of synchronisation with the schematic. It is recommended that you carry out an 'Align Nets' procedure in CADSTAR and re-import, to avoid inconsistencies between the PCB and the schematic. "
                    .into(),
            );
        }
        self.load_board_stackup()?;
        self.remap_unsure_layers();
        self.load_design_rules();
        self.load_component_library()?;
        self.load_groups()?;
        self.load_boards();
        self.load_figures();
        self.load_texts();
        self.load_dimensions();
        self.load_areas();
        self.load_components()?;
        self.load_documentation_symbols()?;
        self.load_templates();
        self.load_coppers();
        for id in Lset::all_cu_mask(self.num_copper_layers).seq() {
            if !self.calculate_zone_priorities(id) {
                let name = self.board.layer_name(id);
                self.error(format!(
                    "Unable to determine zone fill priorities for layer '{name}'. A best attempt has been made but it is possible that DRC errors exist and that manual editing of the zone priorities is required."
                ));
            }
        }
        self.load_nets()?;
        self.load_text_variables();
        if !self.a.layout.trunks.is_empty() {
            self.warning("The CADSTAR design contains Trunk routing elements, which have no KiCad equivalent. These elements were not loaded.".into());
        }
        if let Some(variant) = self.a.layout.variant_hierarchy.variants.values().next() {
            let name = variant.name.clone();
            self.warning(format!("The CADSTAR design contains variants which has no KiCad equivalent. Only the variant '{name}' was loaded."));
        }
        if !self.a.layout.reuse_blocks.is_empty() {
            self.warning(
                "The CADSTAR design contains re-use blocks which has no KiCad equivalent. The re-use block information has been discarded during the import."
                    .into(),
            );
        }
        self.warning(
            "CADSTAR fonts are different to the ones in KiCad. This will likely result in alignment issues that may cause DRC errors. Please review the imported text elements carefully and correct manually if required."
                .into(),
        );
        self.message("The CADSTAR design has been imported successfully.\nPlease review the import errors and warnings (if any).".into());
        Ok(())
    }

    pub fn load_library(&mut self) -> Result<Vec<Footprint>> {
        self.library_map.clear();
        self.board = Board::default();
        self.design_center = V2::new(0, 0);
        self.load_board_stackup()?;
        self.remap_unsure_layers();
        self.load_component_library()?;
        Ok(std::mem::take(&mut self.library_map).into_values().collect())
    }

    fn log_board_stackup_warning(&mut self, cadstar_layer_name: &str, kicad_layer: PcbLayerId) {
        if self.log_layer_warnings {
            self.warning(format!(
                "The CADSTAR layer '{cadstar_layer_name}' has no KiCad equivalent. All elements on this layer have been mapped to KiCad layer '{}' instead.",
                lset_name(kicad_layer)
            ));
        }
    }

    fn log_board_stackup_message(&mut self, cadstar_layer_name: &str, kicad_layer: PcbLayerId) {
        if self.log_layer_warnings {
            self.message(format!(
                "The CADSTAR layer '{cadstar_layer_name}' has been assumed to be a technical layer. All elements on this layer have been mapped to KiCad layer '{}'.",
                lset_name(kicad_layer)
            ));
        }
    }

    fn layer(&self, id: &str) -> Result<Layer> {
        self.layers.get(id).cloned().ok_or_else(|| IoError::new(format!("map::at: layer '{id}'")))
    }

    fn init_stackup_item(&self, cadstar_layer: &Layer, item_index: usize, sublayer: usize, stackup: &mut Stackup) -> Option<String> {
        let item = &mut stackup.items[item_index];
        if !cadstar_layer.material_id.is_empty() && let Some(material) = self.a.assignments.layerdefs.materials.get(&cadstar_layer.material_id) {
            let prms = &mut item.sublayers[sublayer];
            prms.material = material.name.clone();
            prms.epsilon_r = material.permittivity.get_double();
            prms.loss_tangent = material.loss_tangent.get_double();
        }
        if cadstar_layer.thickness != 0 {
            item.sublayers[sublayer].thickness = self.get_kicad_length(cadstar_layer.thickness);
        }
        (!cadstar_layer.name.is_empty()).then(|| cadstar_layer.name.clone())
    }

    fn load_board_stackup(&mut self) -> Result<()> {
        let mut cadstar_board_stackup: Vec<LayerBlock> = Vec::new();
        let mut current_block = LayerBlock::new();
        let mut first = true;
        for cadstar_layer_id in &self.a.assignments.layerdefs.layer_stack {
            let cadstar_layer = self.layer(cadstar_layer_id)?;
            match cadstar_layer.type_ {
                LayerType::JumperLayer | LayerType::Power | LayerType::Elec => {
                    if current_block.is_initialised() {
                        cadstar_board_stackup.push(std::mem::replace(&mut current_block, LayerBlock::new()));
                    }
                    current_block.elec_layer_id = cadstar_layer_id.clone();
                    first = false;
                }
                LayerType::Construction => {
                    if first {
                        self.warning(format!(
                            "The CADSTAR construction layer '{}' is on the outer surface of the board. It has been ignored.",
                            cadstar_layer.name
                        ));
                    } else {
                        current_block.construction_layers.push(cadstar_layer_id.clone());
                    }
                }
                _ => {}
            }
        }
        if current_block.is_initialised() {
            cadstar_board_stackup.push(current_block);
        }
        self.num_copper_layers = cadstar_board_stackup.len() as i32;
        let last = cadstar_board_stackup.last_mut().ok_or_else(|| IoError::new("vector::back: empty layer stack"))?;
        if !last.construction_layers.is_empty() {
            let dropped = std::mem::take(&mut last.construction_layers);
            for layer_id in dropped {
                let name = self.layer(&layer_id)?.name;
                self.warning(format!("The CADSTAR construction layer '{name}' is on the outer surface of the board. It has been ignored."));
            }
        }
        if self.num_copper_layers % 2 != 0 {
            let bottom_layer = cadstar_board_stackup.pop().expect("odd count");
            let mut second_to_last = cadstar_board_stackup.pop().ok_or_else(|| IoError::new("vector::back: one layer"))?;
            let mut dummy_layer = LayerBlock::new();
            if let Some(last_construction) = second_to_last.construction_layers.last().cloned() {
                if second_to_last.construction_layers.len() > 1 {
                    second_to_last.construction_layers.pop();
                } else if let Some(layer) = self.layers.get_mut(&last_construction) {
                    layer.thickness /= 2;
                }
                dummy_layer.construction_layers.push(last_construction);
            }
            cadstar_board_stackup.push(second_to_last);
            cadstar_board_stackup.push(dummy_layer);
            cadstar_board_stackup.push(bottom_layer);
            self.num_copper_layers += 1;
        }
        self.board.design.stackup.items.clear();
        self.board.set_enabled_layers(all_layers_mask());
        self.set_copper_layer_count(self.num_copper_layers);
        let mut stackup = build_default_stackup_list(&self.board);
        let mut stack_index = 0;
        for item_index in 0..stackup.items.len() {
            match stackup.items[item_index].item_type {
                StackupItemType::Copper => {
                    let layer_id = cadstar_board_stackup[stack_index].elec_layer_id.clone();
                    let brd_layer = stackup.items[item_index].layer;
                    if layer_id.is_empty() {
                        stackup.items[item_index].sublayers[0].thickness = 0;
                    } else {
                        let copper_layer = self.layer(&layer_id)?;
                        let name = self.init_stackup_item(&copper_layer, item_index, 0, &mut stackup);
                        let copper_type = match copper_layer.type_ {
                            LayerType::JumperLayer => BoardLayerType::Jumper,
                            LayerType::Power => {
                                self.power_plane_layers.push(copper_layer.id.clone());
                                BoardLayerType::Power
                            }
                            _ => BoardLayerType::Signal,
                        };
                        let descr = &mut self.board.layers[brd_layer.0 as usize];
                        descr.layer_type = copper_type;
                        descr.user_name = name.unwrap_or_else(|| brd_layer.name());
                        self.layermap.entry(copper_layer.id.clone()).or_insert(brd_layer);
                    }
                }
                StackupItemType::Dielectric => {
                    let construction = cadstar_board_stackup[stack_index].construction_layers.clone();
                    if construction.is_empty() {
                        stack_index += 1;
                        continue;
                    }
                    stackup.items[item_index].dielectric_layer_id = stack_index as i32 + 1;
                    let elec = cadstar_board_stackup[stack_index].elec_layer_id.clone();
                    let elec_below = cadstar_board_stackup[stack_index + 1].elec_layer_id.clone();
                    let type_name = if elec.is_empty() {
                        KEY_PREPREG
                    } else {
                        let copper_layer = self.layer(&elec)?;
                        if elec_below.is_empty() {
                            if copper_layer.embedding == Embedding::Above {
                                KEY_CORE
                            } else {
                                KEY_PREPREG
                            }
                        } else {
                            let copper_layer_below = self.layer(&elec_below)?;
                            if copper_layer.embedding == Embedding::Above && copper_layer_below.embedding == Embedding::Below {
                                KEY_CORE
                            } else {
                                KEY_PREPREG
                            }
                        }
                    };
                    stackup.items[item_index].type_name = type_name.to_string();
                    for (sublayer, construction_id) in construction.iter().enumerate() {
                        let dielectric_layer = self.layer(construction_id)?;
                        if sublayer > 0 {
                            add_dielectric_prms(&mut stackup.items[item_index], sublayer);
                        }
                        self.init_stackup_item(&dielectric_layer, item_index, sublayer, &mut stackup);
                        self.layermap.entry(dielectric_layer.id.clone()).or_insert(UNDEFINED_LAYER);
                    }
                    stack_index += 1;
                }
                StackupItemType::Silkscreen => stackup.items[item_index].sublayers[0].color = "White".into(),
                StackupItemType::SolderMask => stackup.items[item_index].sublayers[0].color = "Green".into(),
                StackupItemType::SolderPaste => {}
            }
        }
        self.board.design.board_thickness = build_board_thickness_from_stackup(&stackup);
        self.board.design.stackup = stackup;
        self.board.design.has_stackup = true;
        let mut num_elec_layers_processed = 0;
        let mut current_doc_layer = 0;
        let doc_layers = [DWGS_USER, CMTS_USER, USER_1, user(2), user(3), user(4), user(5), user(6), user(7), user(8), user(9)];
        for cadstar_layer_id in &self.a.assignments.layerdefs.layer_stack {
            let cur_layer = self.layer(cadstar_layer_id)?;
            let layer_name = cur_layer.name.to_lowercase();
            let mut kicad_layer_id = UNDEFINED_LAYER;
            let selection = match cur_layer.type_ {
                LayerType::AllDoc | LayerType::AllElec | LayerType::AllLayer | LayerType::AssCompCopp | LayerType::NoLayer => {
                    return Err(IoError::new(format!("Unexpected layer '{}' in layer stack.", cur_layer.name)));
                }
                LayerType::JumperLayer | LayerType::Elec | LayerType::Power => {
                    num_elec_layers_processed += 1;
                    None
                }
                LayerType::Construction | LayerType::Undefined => None,
                LayerType::Doc => {
                    if current_doc_layer >= doc_layers.len() {
                        current_doc_layer = 0;
                    }
                    kicad_layer_id = doc_layers[current_doc_layer];
                    current_doc_layer += 1;
                    self.log_board_stackup_message(&cur_layer.name, kicad_layer_id);
                    None
                }
                LayerType::NonElec => Some(match cur_layer.sub_type {
                    LayerSubtype::Assembly => (F_FAB, B_FAB, LogLevel::None),
                    LayerSubtype::Placement => (F_CRTYD, B_CRTYD, LogLevel::None),
                    LayerSubtype::None if layer_name.contains("glue") || layer_name.contains("adhesive") => (F_ADHES, B_ADHES, LogLevel::Msg),
                    LayerSubtype::None if layer_name.contains("silk") || layer_name.contains("legend") => (F_SILKS, B_SILKS, LogLevel::Msg),
                    LayerSubtype::None if layer_name.contains("assembly") || layer_name.contains("fabrication") => (F_FAB, B_FAB, LogLevel::Msg),
                    LayerSubtype::None if layer_name.contains("resist") || layer_name.contains("mask") => (F_MASK, B_MASK, LogLevel::Msg),
                    LayerSubtype::None if layer_name.contains("paste") => (F_PASTE, B_PASTE, LogLevel::Msg),
                    LayerSubtype::None => (ECO1_USER, ECO2_USER, LogLevel::Warn),
                    LayerSubtype::Paste => (F_PASTE, B_PASTE, LogLevel::Msg),
                    LayerSubtype::Silkscreen => (F_SILKS, B_SILKS, LogLevel::Msg),
                    LayerSubtype::SolderResist => (F_MASK, B_MASK, LogLevel::Msg),
                    LayerSubtype::Rout | LayerSubtype::Clearance => (ECO1_USER, ECO2_USER, LogLevel::Warn),
                }),
            };
            if let Some((front, back, level)) = selection {
                kicad_layer_id = if num_elec_layers_processed >= self.num_copper_layers { back } else { front };
                match level {
                    LogLevel::None => {}
                    LogLevel::Msg => self.log_board_stackup_message(&cur_layer.name, kicad_layer_id),
                    LogLevel::Warn => self.log_board_stackup_warning(&cur_layer.name, kicad_layer_id),
                }
            }
            self.layermap.entry(cur_layer.id.clone()).or_insert(kicad_layer_id);
        }
        Ok(())
    }

    fn set_copper_layer_count(&mut self, count: i32) {
        self.board.copper_layer_count = count;
        let mut enabled = Lset(self.board.enabled_layers.0 & ODD_LAYER_IDS);
        if count > 0 {
            enabled = enabled.or(Lset::all_cu_mask(count));
        }
        self.board.enabled_layers = enabled;
    }

    fn remap_unsure_layers(&mut self) {
        let mut enabled_layers = self.board.enabled_layers;
        let valid_remapping_layers = valid_remapping_layers(enabled_layers);
        let mut input_layers = Vec::new();
        let mut cadstar_layer_name_map: BTreeMap<String, String> = BTreeMap::new();
        for (layer_id, kicad_layer) in &self.layermap {
            let Some(cur_layer) = self.layers.get(layer_id) else { continue };
            if matches!(cur_layer.type_, LayerType::NonElec | LayerType::Doc) {
                input_layers.push(InputLayerDesc {
                    name: cur_layer.name.clone(),
                    permitted_layers: valid_remapping_layers,
                    auto_map_layer: *kicad_layer,
                    required: true,
                });
                cadstar_layer_name_map.entry(cur_layer.name.clone()).or_insert_with(|| cur_layer.id.clone());
            }
        }
        if input_layers.is_empty() {
            return;
        }
        let re_mapped_layers = self.layer_mapping.handle(&input_layers);
        for (name, layer) in re_mapped_layers {
            if layer == UNDEFINED_LAYER {
                continue;
            }
            let cadstar_layer_id = &cadstar_layer_name_map[&name];
            self.layermap.insert(cadstar_layer_id.clone(), layer);
            enabled_layers.set(layer);
        }
        self.board.set_enabled_layers(enabled_layers);
    }

    fn load_design_rules(&mut self) {
        for id in ["T_T", "C_B", "H_H"] {
            match self.a.assignments.codedefs.spacing_codes.get(id).map(|code| code.spacing) {
                None => self.warning("Design rule %s was not found. This was ignored.".into()),
                Some(spacing) => {
                    let value = self.get_kicad_length(spacing);
                    match id {
                        "T_T" => {
                            self.min_clearance = value;
                            self.board.legacy.min_clearance = Some(value);
                        }
                        "C_B" => self.board.legacy.copper_edge_clearance = Some(value),
                        _ => self.board.legacy.hole_to_hole_min = Some(value),
                    }
                }
            }
        }
        let track_min_width = self.get_kicad_length(self.a.assignments.technology.min_route_width);
        let legacy = &mut self.board.legacy;
        legacy.track_min_width = Some(track_min_width);
        legacy.vias_min_size = Some(track_min_width);
        legacy.vias_min_annular_width = Some(track_min_width / 2);
        legacy.min_through_drill = Some(50_800);
        legacy.hole_clearance = Some(0);
        if self.a.assignments.codedefs.spacing_codes.contains_key("T_T") {
            let clearance = self.min_clearance;
            self.net_settings.default_net_class.clearance.set(clearance, DEFAULT);
        } else {
            self.warning("Design rule %s was not found. This was ignored.".into());
        }
        self.warning(
            "KiCad design rules are different from CADSTAR ones. Only the compatible design rules were imported. It is recommended that you review the design rules that have been applied."
                .into(),
        );
    }

    pub(super) fn get_kicad_length(&self, cadstar_length: i64) -> i32 {
        (cadstar_length * i64::from(self.a.kicad_unit_multiplier)) as i32
    }

    pub(super) fn get_angle_tenth_degree(&self, cadstar_angle: i64) -> f64 {
        if self.a.header.format.version > 8 {
            cadstar_angle as f64 / 100.0
        } else {
            cadstar_angle as f64
        }
    }

    pub(super) fn get_angle(&self, cadstar_angle: i64) -> EdaAngle {
        if self.a.header.format.version > 8 {
            EdaAngle(cadstar_angle as f64 / 1000.0)
        } else {
            EdaAngle(f64::from(cadstar_angle as i32) / 10.0)
        }
    }

    pub(super) fn get_angle_degrees(&self, cadstar_angle: i64) -> f64 {
        self.get_angle_tenth_degree(cadstar_angle) / 10.0
    }

    pub(super) fn get_kicad_point(&self, cadstar_point: V2) -> V2 {
        let m = self.a.kicad_unit_multiplier;
        V2::new((cadstar_point.x - self.design_center.x) * m, -(cadstar_point.y - self.design_center.y) * m)
    }

    pub(super) fn get_line_thickness(&self, line_code_id: &str) -> i32 {
        match self.a.assignments.codedefs.base.line_codes.get(line_code_id) {
            Some(LineCode { width, .. }) => self.get_kicad_length(*width),
            None => DEFAULT_EDGE_WIDTH,
        }
    }

    pub(super) fn get_copper_width(&self, id: &str) -> i32 {
        self.get_kicad_length(self.a.assignments.codedefs.copper_codes.get(id).map_or(0, |code| code.copper_width))
    }

    pub(super) fn get_text_code(&self, id: &str) -> TextCode {
        self.a.assignments.codedefs.base.text_codes.get(id).cloned().unwrap_or_default()
    }

    pub(super) fn get_pad_code(&self, id: &str) -> PadCode {
        self.a.assignments.codedefs.pad_codes.get(id).cloned().unwrap_or_default()
    }

    pub(super) fn get_via_code(&self, id: &str) -> ViaCode {
        self.a.assignments.codedefs.via_codes.get(id).cloned().unwrap_or_default()
    }

    pub(super) fn get_layer_pair(&self, id: &str) -> LayerPair {
        self.a.assignments.codedefs.layer_pairs.get(id).cloned().unwrap_or_default()
    }

    pub(super) fn get_attribute_name(&self, id: &str) -> String {
        self.a.assignments.codedefs.base.attribute_names.get(id).map(|a| a.name.clone()).unwrap_or_default()
    }

    pub(super) fn get_attribute_value(id: &str, attr_map: &BTreeMap<String, AttributeValue>) -> String {
        attr_map.get(id).map(|a| a.value.clone()).unwrap_or_default()
    }

    pub(super) fn get_layer_type(&self, id: &str) -> LayerType {
        self.layers.get(id).map_or(LayerType::Undefined, |l| l.type_)
    }

    pub(super) fn get_part(&self, id: &str) -> Option<&'a Part> {
        self.a.parts.part_definitions.get(id)
    }

    fn get_hatches(&self, id: &str) -> &'a [Hatch] {
        self.a.assignments.codedefs.base.hatch_codes.get(id).map_or(&[], |code| &code.hatches)
    }

    pub(super) fn get_hatch_code_angle(&mut self, id: &str) -> EdaAngle {
        self.check_and_log_hatch_code(id);
        match self.get_hatches(id).first() {
            None => EdaAngle(0.0),
            Some(hatch) => self.get_angle(hatch.orient_angle),
        }
    }

    pub(super) fn get_kicad_hatch_code_thickness(&mut self, id: &str) -> i32 {
        self.check_and_log_hatch_code(id);
        match self.get_hatches(id).first() {
            None => (mm_to_iu(0.25) * 4).max(mm_to_iu(1.0)),
            Some(hatch) => self.get_kicad_length(hatch.line_width),
        }
    }

    pub(super) fn get_kicad_hatch_code_gap(&mut self, id: &str) -> i32 {
        self.check_and_log_hatch_code(id);
        match self.get_hatches(id).first() {
            None => (mm_to_iu(0.25) * 6).max(mm_to_iu(1.5)),
            Some(hatch) => self.get_kicad_length(hatch.step),
        }
    }

    fn check_and_log_hatch_code(&mut self, id: &str) {
        if self.hatchcodes_tested.contains(id) {
            return;
        }
        let name = self.a.assignments.codedefs.base.hatch_codes.get(id).map_or("", |code| &code.name);
        let hatches = self.get_hatches(id);
        if let [h0, h1] = hatches {
            if h0.line_width != h1.line_width {
                self.warning(format!(
                    "The CADSTAR Hatching code '{}' has different line widths for each hatch. KiCad only supports one width for the hatching. The imported hatching uses the width defined in the first hatch definition, i.e. {:.2} mm.",
                    name,
                    f64::from(self.get_kicad_length(h0.line_width)) / 1e6
                ));
            }
            if h0.step != h1.step {
                self.warning(format!(
                    "The CADSTAR Hatching code '{}' has different step sizes for each hatch. KiCad only supports one step size for the hatching. The imported hatching uses the step size defined in the first hatching definition, i.e. {:.2} mm.",
                    name,
                    f64::from(self.get_kicad_length(h0.step)) / 1e6
                ));
            }
            if (h0.orient_angle - h1.orient_angle).abs() != 90000 {
                self.warning(format!(
                    "The hatches in CADSTAR Hatching code '{}' have an angle  difference of {:.1} degrees. KiCad only supports hatching 90 degrees apart.  The imported hatching has two hatches 90 degrees apart, oriented {:.1} degrees from horizontal.",
                    name,
                    self.get_angle((h0.orient_angle - h1.orient_angle).abs()).0,
                    self.get_angle(h0.orient_angle).0
                ));
            }
        } else {
            self.warning(format!(
                "The CADSTAR Hatching code '{}' has {} hatches defined. KiCad only supports 2 hatches (crosshatching) 90 degrees apart. The imported hatching is crosshatched.",
                name,
                hatches.len()
            ));
        }
        self.hatchcodes_tested.insert(id.to_string());
    }

    pub(super) fn get_kicad_copper_layer_id(&self, layer_num: i64) -> PcbLayerId {
        if layer_num == i64::from(self.num_copper_layers) {
            return B_CU;
        }
        match layer_num {
            1 => F_CU,
            2..=31 => PcbLayerId(IN1_CU.0 + 2 * (layer_num as i32 - 2)),
            32 => B_CU,
            _ => UNDEFINED_LAYER,
        }
    }

    pub(super) fn is_layer_set(&self, id: &str) -> bool {
        matches!(self.get_layer_type(id), LayerType::AllDoc | LayerType::AllElec | LayerType::AllLayer)
    }

    pub(super) fn get_kicad_layer(&self, id: &str) -> PcbLayerId {
        if self.get_layer_type(id) == LayerType::NoLayer {
            return UNDEFINED_LAYER;
        }
        self.layermap.get(id).copied().unwrap_or(UNDEFINED_LAYER)
    }

    pub(super) fn get_kicad_layer_set(&self, id: &str) -> Lset {
        let docs = Lset::of(&[DWGS_USER, CMTS_USER, ECO1_USER, ECO2_USER]).or(Lset::user_defined_layers());
        match self.get_layer_type(id) {
            LayerType::AllDoc => docs,
            LayerType::AllElec => Lset::all_cu_mask(self.num_copper_layers),
            LayerType::AllLayer => Lset::all_cu_mask(self.num_copper_layers).or(docs).or(all_board_tech_mask()),
            _ => Lset::of(&[self.get_kicad_layer(id)]),
        }
    }
}

use crate::ctext::user_layer as user;

fn add_dielectric_prms(item: &mut StackupItem, index: usize) {
    item.sublayers.insert(index, DielectricPrms::default());
}

fn build_board_thickness_from_stackup(stackup: &Stackup) -> i32 {
    stackup
        .items
        .iter()
        .filter(|item| matches!(item.item_type, StackupItemType::Copper | StackupItemType::Dielectric | StackupItemType::SolderMask))
        .flat_map(|item| item.sublayers.iter())
        .map(|prms| prms.thickness)
        .sum()
}
