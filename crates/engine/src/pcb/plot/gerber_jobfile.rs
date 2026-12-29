// Port of KiCad 10.0.8 pcbnew/exporters/gerber_jobfile_writer.cpp.

use std::collections::HashSet;
use std::path::Path;

use rayon::prelude::*;

use super::pcbplot::expanded_revision;
use crate::libeval::units::ui_double_2_str;
use crate::pcb::board::Board;
use crate::pcb::board_bbox::board_edges_bbox;
use crate::pcb::board_stackup::{board_stackup, build_default_stackup_list};
use crate::plot::gerber_metadata::gbr_make_project_guid_from_string;
use crate::pcb::export::{BoardFile, DateTime, BUILD_VERSION};
use crate::pcb::layer::*;
use crate::pcb::component_class::{combined_component_classes, ComponentClassSettings};
use super::layers::PlotConnectivity;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::drc::engine::DrcEngine;
use crate::pcb::expr::item::ItemId;
use crate::pcb::expr::ExprBoard;
use crate::pcb::net_settings::NetSettings;
use crate::pcb::pad::PadProp;
use crate::pcb::setup::{is_prm_specified, Stackup, StackupItemType};
use crate::pcb::track::BoardTrack;
use crate::pcb::units::IU_PER_MM;
use crate::project::project_file::ProjectFile;

use super::json::Json;

const BS_EDGE_CONNECTOR_BEVELLED: i32 = 2;

pub struct GerberJobfileWriter<'a> {
    board: &'a Board,
    file: &'a BoardFile,
    project: Option<&'a ProjectFile>,
    connectivity: PlotConnectivity<'a>,
    gerber_file_list: Vec<String>,
    layer_id: Vec<PcbLayerId>,
}

impl<'a> GerberJobfileWriter<'a> {
    pub fn new(board: &'a Board, file: &'a BoardFile, project: Option<&'a ProjectFile>, connectivity: PlotConnectivity<'a>) -> GerberJobfileWriter<'a> {
        GerberJobfileWriter { board, file, project, connectivity, gerber_file_list: Vec::new(), layer_id: Vec::new() }
    }

    pub fn add_gbr_file(&mut self, layer: PcbLayerId, filename: &str) {
        self.gerber_file_list.push(filename.to_string());
        self.layer_id.push(layer);
    }

    pub fn create_job_file(&self, full_filename: &Path, date: &DateTime) -> bool {
        let mut json = Json::object();
        json.set("Header", self.json_header(date));
        json.set("GeneralSpecs", self.json_general_specs());
        json.set("DesignRules", self.json_design_rules());
        json.set("FilesAttributes", self.json_files_attributes());
        json.set("MaterialStackup", self.json_material_stackup());
        let mut text = json.dump(2);
        text.push('\n');
        crate::richio::write_text_output(full_filename, text.as_bytes()).is_ok()
    }

    fn json_header(&self, date: &DateTime) -> Json {
        let mut software = Json::object();
        software.set("Vendor", Json::str("KiCad"));
        software.set("Application", Json::str("Pcbnew"));
        software.set("Version", Json::str(BUILD_VERSION));
        let mut header = Json::object();
        header.set("GenerationSoftware", software);
        header.set("CreationDate", Json::str(&date.iso8601_with_offset()));
        header
    }

    fn json_general_specs(&self) -> Json {
        let board = self.board;
        let mut project_id = Json::object();
        let guid = gbr_make_project_guid_from_string(&self.file.full_name());
        let mut rev = expanded_revision(board);
        if rev.is_empty() {
            rev = "rev?".to_string();
        }
        project_id.set("Name", Json::str(&self.file.name()));
        project_id.set("GUID", Json::str(&guid));
        project_id.set("Revision", Json::str(&rev));
        let brect = board_edges_bbox(board);
        let mut size = Json::object();
        size.set("X", Json::Num(map_value(brect.width() as f64)));
        size.set("Y", Json::Num(map_value(brect.height() as f64)));
        let mut specs = Json::object();
        specs.set("ProjectId", project_id);
        specs.set("Size", size);
        specs.set("LayerNumber", Json::Int(i64::from(board.copper_layer_count)));
        specs.set("BoardThickness", Json::Num(map_value(f64::from(board.design.board_thickness))));
        let stackup = board_stackup(board);
        if !stackup.finish_type.is_empty() {
            specs.set("Finish", Json::str(&stackup.finish_type));
        }
        if stackup.has_dielectric_constrains {
            specs.set("ImpedanceControlled", Json::Bool(true));
        }
        if self.pad_count_with_property(PadProp::Castellated) > 0 {
            specs.set("Castellated", Json::Bool(true));
        }
        if self.pad_count_with_property(PadProp::Pressfit) > 0 {
            specs.set("Press-fit", Json::Bool(true));
        }
        if stackup.edge_plating {
            specs.set("EdgePlating", Json::Bool(true));
        }
        if stackup.edge_connector_constraints != 0 {
            specs.set("EdgeConnector", Json::Bool(true));
            specs.set("EdgeConnectorBevelled", Json::Bool(stackup.edge_connector_constraints == BS_EDGE_CONNECTOR_BEVELLED));
        }
        specs
    }

    fn pad_count_with_property(&self, property: PadProp) -> usize {
        self.board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| pad.property == property).count()
    }

    fn json_files_attributes(&self) -> Json {
        let mut list = Json::array();
        for (name, &layer) in self.gerber_file_list.iter().zip(&self.layer_id) {
            let mut polarity = "Positive";
            let gbr_layer_id = if layer.is_copper() {
                let index = if layer == B_CU {
                    self.board.copper_layer_count
                } else if layer == F_CU {
                    1
                } else {
                    (layer.0 - B_CU.0) / 2 + 1
                };
                let side = if layer == B_CU {
                    "Bot"
                } else if layer == F_CU {
                    "Top"
                } else {
                    "Inr"
                };
                format!("Copper,L{index},{side}")
            } else if is_user_layer(layer) {
                "Other,User".to_string()
            } else {
                let function = match layer {
                    B_ADHES => "Glue,Bot",
                    F_ADHES => "Glue,Top",
                    B_PASTE => "SolderPaste,Bot",
                    F_PASTE => "SolderPaste,Top",
                    B_SILKS => "Legend,Bot",
                    F_SILKS => "Legend,Top",
                    B_MASK => "SolderMask,Bot",
                    F_MASK => "SolderMask,Top",
                    EDGE_CUTS => "Profile",
                    B_FAB => "AssemblyDrawing,Bot",
                    F_FAB => "AssemblyDrawing,Top",
                    _ => continue,
                };
                if layer == B_MASK || layer == F_MASK {
                    polarity = "Negative";
                }
                function.to_string()
            };
            let mut file_json = Json::object();
            file_json.set("Path", Json::str(name));
            file_json.set("FileFunction", Json::str(&gbr_layer_id));
            file_json.set("FilePolarity", Json::str(polarity));
            list.push(file_json);
        }
        list
    }

    fn json_design_rules(&self) -> Json {
        let board = self.board;
        let design = BoardDesignSettings::load(self.project, board);
        let net_settings = NetSettings::load(self.project, &board.legacy);
        let default_clearance = net_settings.default_net_class.clearance.value.unwrap_or(-1);
        let mut expr = ExprBoard::new(board, &design, &net_settings, self.connectivity.built());
        let component_classes = combined_component_classes(&expr, &ComponentClassSettings::load(self.project));
        expr.set_component_classes(component_classes);
        let rules_file = self.file.path.with_extension("kicad_dru");
        let engine = DrcEngine::new(&expr, rules_file.exists().then_some(rules_file.as_path())).0;
        let mut minclearance_outer = default_clearance;
        let has_inner_layers = board.copper_layer_count > 2;
        for class in net_settings.net_classes.values() {
            minclearance_outer = minclearance_outer.min(class.clearance.value.unwrap_or(-1));
        }
        let minclearance_track2track = minclearance_outer;
        let mut seen = HashSet::new();
        let pad_layers: Vec<(ItemId, PcbLayerId)> = (0..)
            .zip(board.footprints.iter())
            .flat_map(|(footprint, fp)| (0..).zip(fp.pads.iter()).map(move |(pad, data)| (ItemId::Pad { footprint, pad }, data)))
            .flat_map(|(item, data)| data.padstack.layer_set.seq().into_iter().map(move |layer| (item, layer)))
            .filter(|&(item, layer)| seen.insert((item.uuid(board), layer)))
            .collect();
        let (min_pad_clearance_outer, min_pad_clearance_inner) = pad_layers
            .into_par_iter()
            .map(|(item, layer)| {
                let clearance = engine.cached_own_clearance(&expr, item, layer);
                if layer == B_CU || layer == F_CU { (clearance, default_clearance) } else { (default_clearance, clearance) }
            })
            .reduce(|| (default_clearance, default_clearance), |a, b| (a.0.min(b.0), a.1.min(b.1)));
        let mut outer = Json::object();
        outer.set("Layers", Json::str("Outer"));
        outer.set("PadToPad", Json::Num(map_value(f64::from(min_pad_clearance_outer))));
        outer.set("PadToTrack", Json::Num(map_value(f64::from(min_pad_clearance_outer))));
        outer.set("TrackToTrack", Json::Num(map_value(f64::from(minclearance_track2track))));
        let mut mintrack_width_outer = i32::MAX;
        let mut mintrack_width_inner = i32::MAX;
        for track in &board.tracks {
            let BoardTrack::Track(track) = track else { continue };
            if track.layer == B_CU || track.layer == F_CU {
                mintrack_width_outer = mintrack_width_outer.min(track.width);
            } else {
                mintrack_width_inner = mintrack_width_inner.min(track.width);
            }
        }
        if mintrack_width_outer != i32::MAX {
            outer.set("MinLineWidth", Json::Num(map_value(f64::from(mintrack_width_outer))));
        }
        let mut minclearance_outer = i32::MAX;
        let mut minclearance_inner = i32::MAX;
        for (zone_index, zone) in (0..).zip(board.zones.iter()) {
            if zone.is_rule_area || !zone.is_on_copper_layer() {
                continue;
            }
            for layer in zone.layers.seq() {
                let zone_clearance = engine.cached_own_clearance(&expr, ItemId::Zone(zone_index), layer);
                if layer == B_CU || layer == F_CU {
                    minclearance_outer = minclearance_outer.min(zone_clearance);
                } else {
                    minclearance_inner = minclearance_inner.min(zone_clearance);
                }
            }
        }
        if minclearance_outer != i32::MAX {
            outer.set("TrackToRegion", Json::Num(map_value(f64::from(minclearance_outer))));
            outer.set("RegionToRegion", Json::Num(map_value(f64::from(minclearance_outer))));
        }
        let mut design_rules = Json::array();
        design_rules.push(outer);
        if has_inner_layers {
            let mut inner = Json::object();
            inner.set("Layers", Json::str("Inner"));
            inner.set("PadToPad", Json::Num(map_value(f64::from(min_pad_clearance_inner))));
            inner.set("PadToTrack", Json::Num(map_value(f64::from(min_pad_clearance_inner))));
            inner.set("TrackToTrack", Json::Num(map_value(f64::from(minclearance_track2track))));
            if mintrack_width_inner != i32::MAX {
                inner.set("MinLineWidth", Json::Num(map_value(f64::from(mintrack_width_inner))));
            }
            if minclearance_inner != i32::MAX {
                inner.set("TrackToRegion", Json::Num(map_value(f64::from(minclearance_inner))));
                inner.set("RegionToRegion", Json::Num(map_value(f64::from(minclearance_inner))));
            }
            design_rules.push(inner);
        }
        design_rules
    }

    fn json_material_stackup(&self) -> Json {
        let board = self.board;
        let mut list = Json::array();
        let (brd_stackup, changed) = synchronize_with_board(&board.design.stackup, board);
        let uptodate = !changed;
        let mut last_copper_layer = F_CU;
        for item in &brd_stackup.items {
            let sub_layer_count = if item.item_type == StackupItemType::Dielectric { item.sublayers.len() } else { 1 };
            for sub_idx in 0..sub_layer_count {
                let prms = &item.sublayers[sub_idx];
                let thickness = map_value(f64::from(prms.thickness));
                let (layer_type, layer_name) = match item.item_type {
                    StackupItemType::Copper => {
                        last_copper_layer = item.layer;
                        ("Copper", board.layer_name(item.layer))
                    }
                    StackupItemType::Silkscreen => ("Legend", item.type_name.clone()),
                    StackupItemType::SolderMask => ("SolderMask", item.type_name.clone()),
                    StackupItemType::SolderPaste => ("SolderPaste", item.type_name.clone()),
                    StackupItemType::Dielectric => {
                        let name = if sub_layer_count > 1 {
                            format!("dielectric layer {} - {}/{}", item.dielectric_layer_id, sub_idx + 1, sub_layer_count)
                        } else {
                            format!("dielectric layer {}", item.dielectric_layer_id)
                        };
                        ("Dielectric", name)
                    }
                };
                let mut layer_json = Json::object();
                layer_json.set("Type", Json::str(layer_type));
                if item.is_color_editable() && uptodate && is_prm_specified(&prms.color) {
                    layer_json.set("Color", Json::str(&gbrjob_color_name(&prms.color, item.item_type)));
                }
                if item.is_thickness_editable() && uptodate {
                    layer_json.set("Thickness", Json::Num(thickness));
                }
                if item.item_type == StackupItemType::Dielectric {
                    if item.has_material_value(sub_idx) {
                        layer_json.set("Material", Json::str(&prms.material));
                        if brd_stackup.has_dielectric_constrains {
                            if prms.epsilon_r > 1.0 {
                                layer_json.set("DielectricConstant", Json::str(&ui_double_2_str(prms.epsilon_r)));
                            }
                            if prms.loss_tangent > 0.0 {
                                layer_json.set("LossTangent", Json::str(&ui_double_2_str(prms.loss_tangent)));
                            }
                        }
                    }
                    let mut next_copper_layer = PcbLayerId(last_copper_layer.0 + 2);
                    if last_copper_layer == F_CU {
                        next_copper_layer = IN1_CU;
                    }
                    if next_copper_layer.0 / 2 >= board.copper_layer_count {
                        next_copper_layer = B_CU;
                    }
                    let sub_layer_name =
                        if sub_layer_count > 1 { format!(" ({}/{})", sub_idx + 1, sub_layer_count) } else { String::new() };
                    let last_name = board.layer_name(last_copper_layer);
                    let next_name = board.layer_name(next_copper_layer);
                    layer_json.set("Name", Json::str(&format!("{last_name}/{next_name}{sub_layer_name}")));
                    layer_json.set("Notes", Json::str(&format!("Type: {layer_name} (from {last_name} to {next_name})")));
                } else if matches!(item.item_type, StackupItemType::SolderMask | StackupItemType::Silkscreen) {
                    let first = &item.sublayers[0];
                    if item.has_material_value(0) {
                        layer_json.set("Material", Json::str(&first.material));
                        if brd_stackup.has_dielectric_constrains {
                            if first.epsilon_r > 1.0 {
                                layer_json.set("DielectricConstant", Json::str(&ui_double_2_str(first.epsilon_r)));
                            }
                            if first.loss_tangent > 0.0 {
                                layer_json.set("LossTangent", Json::str(&ui_double_2_str(first.loss_tangent)));
                            }
                        }
                    }
                    layer_json.set("Name", Json::str(&layer_name));
                } else {
                    layer_json.set("Name", Json::str(&layer_name));
                }
                list.push(layer_json);
            }
        }
        list
    }
}

fn map_value(ui_value: f64) -> f64 {
    let text = format!("{:.4}", ui_value * (1.0 / IU_PER_MM));
    text.parse().expect("a formatted number parses")
}

fn is_user_layer(layer: PcbLayerId) -> bool {
    layer == DWGS_USER || layer == CMTS_USER || layer == ECO1_USER || layer == ECO2_USER || (layer >= USER_1 && !layer.is_copper())
}

fn gbrjob_color_name(color_name: &str, item_type: StackupItemType) -> String {
    if let Some(hex) = color_name.strip_prefix('#') {
        let channel = |index: usize| hex.get(index..index + 2).and_then(|digits| u8::from_str_radix(digits, 16).ok()).unwrap_or(0);
        return format!("R{}G{}B{}", channel(0), channel(2), channel(4));
    }
    let standard: &[(&str, (u8, u8, u8))] = match item_type {
        StackupItemType::Silkscreen | StackupItemType::SolderMask => &GBRJOB_COLORS,
        StackupItemType::Dielectric => &DIELECTRIC_COLORS,
        _ => &[],
    };
    for &(name, (r, g, b)) in standard {
        if color_name == name {
            if is_color_name_normalized(name) {
                return name.to_string();
            }
            let component = |value: u8| ((f64::from(value) / 255.0) * 255.0) as i32;
            return format!("R{}G{}B{}", component(r), component(g), component(b));
        }
    }
    color_name.to_string()
}

const GBRJOB_COLORS: [(&str, (u8, u8, u8)); 9] = [
    ("Not specified", (80, 80, 80)),
    ("Green", (60, 150, 80)),
    ("Red", (128, 0, 0)),
    ("Blue", (0, 0, 128)),
    ("Purple", (80, 0, 80)),
    ("Black", (20, 20, 20)),
    ("White", (200, 200, 200)),
    ("Yellow", (128, 128, 0)),
    ("User defined", (128, 128, 128)),
];

const DIELECTRIC_COLORS: [(&str, (u8, u8, u8)); 7] = [
    ("Not specified", (80, 80, 80)),
    ("FR4 natural", (109, 116, 75)),
    ("PTFE natural", (252, 252, 250)),
    ("Polyimide", (205, 130, 0)),
    ("Phenolic natural", (92, 17, 6)),
    ("Aluminum", (213, 213, 213)),
    ("User defined", (128, 128, 128)),
];

fn is_color_name_normalized(name: &str) -> bool {
    ["Green", "Red", "Blue", "Black", "White", "Yellow"].iter().any(|candidate| candidate.eq_ignore_ascii_case(name))
}

fn synchronize_with_board(stackup: &Stackup, board: &Board) -> (Stackup, bool) {
    let mut synced = build_default_stackup_list(board);
    let same_slot = |a: &crate::pcb::setup::StackupItem, b: &crate::pcb::setup::StackupItem| {
        if a.layer != UNDEFINED_LAYER {
            b.layer == a.layer
        } else {
            b.layer == UNDEFINED_LAYER && b.dielectric_layer_id == a.dielectric_layer_id
        }
    };
    let mut change = stackup.items.iter().any(|current| !synced.items.iter().any(|item| same_slot(current, item)));
    for item in &mut synced.items {
        match stackup.items.iter().find(|initial| same_slot(item, initial)) {
            Some(initial) => *item = initial.clone(),
            None => change = true,
        }
    }
    (synced, change)
}
