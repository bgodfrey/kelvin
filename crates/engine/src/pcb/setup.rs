// Port of KiCad 10.0.8 pcbnew/board_design_settings.cpp and pcbnew/board_stackup_manager/board_stackup.cpp (the fields the board file holds), with parseSetup, parseBoardStackup and formatSetup.

use crate::geom::V2;

use super::layer::*;
use super::legacy_settings::{
    LAYER_CLASS_COPPER, LAYER_CLASS_COURTYARD, LAYER_CLASS_EDGES, LAYER_CLASS_FAB, LAYER_CLASS_OTHERS, LAYER_CLASS_SILK, MIN_VISIBILITY_MASK,
    class_text_defaults, legacy_visible_items,
};
use super::lexer::{Result, Tok};
use super::out::{iu, quote, Out};
use super::parser::Parser;
use super::units::{format_double2str, mm_to_iu};

pub const NOT_SPECIFIED_PRM: &str = "Not specified";
const MAX_STACKUP_ITEMS: usize = 128;
const DEFAULT_SOLDERMASK_OPACITY: f64 = 0.83;

pub fn is_prm_specified(value: &str) -> bool {
    !value.is_empty() && !value.eq_ignore_ascii_case(NOT_SPECIFIED_PRM)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextDefaults {
    pub size: V2,
    pub thickness: i32,
    pub italic: bool,
    pub upright: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DesignSettings {
    pub board_thickness: i32,
    pub max_error: i32,
    pub fab_text: TextDefaults,
    pub has_stackup: bool,
    pub stackup: Stackup,
    pub solder_mask_expansion: i32,
    pub solder_mask_min_width: i32,
    pub solder_paste_margin: i32,
    pub solder_paste_margin_ratio: f64,
    pub allow_soldermask_bridges_in_fps: bool,
    pub tent_vias_front: bool,
    pub tent_vias_back: bool,
    pub cover_vias_front: bool,
    pub cover_vias_back: bool,
    pub plug_vias_front: bool,
    pub plug_vias_back: bool,
    pub cap_vias: bool,
    pub fill_vias: bool,
    pub aux_origin: V2,
    pub grid_origin: V2,
    pub zone_layer_properties: std::collections::BTreeMap<PcbLayerId, Option<V2>>,
}

impl Default for DesignSettings {
    fn default() -> DesignSettings {
        let text_size = mm_to_iu(1.0);
        DesignSettings {
            board_thickness: mm_to_iu(1.6),
            max_error: super::shape::ARC_HIGH_DEF,
            fab_text: TextDefaults { size: V2 { x: text_size, y: text_size }, thickness: mm_to_iu(0.15), italic: false, upright: false },
            has_stackup: false,
            stackup: Stackup::default(),
            solder_mask_expansion: 0,
            solder_mask_min_width: 0,
            solder_paste_margin: 0,
            solder_paste_margin_ratio: 0.0,
            allow_soldermask_bridges_in_fps: false,
            tent_vias_front: true,
            tent_vias_back: true,
            cover_vias_front: false,
            cover_vias_back: false,
            plug_vias_front: false,
            plug_vias_back: false,
            cap_vias: false,
            fill_vias: false,
            aux_origin: V2::default(),
            grid_origin: V2::default(),
            zone_layer_properties: std::collections::BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stackup {
    pub items: Vec<StackupItem>,
    pub finish_type: String,
    pub has_dielectric_constrains: bool,
    pub edge_connector_constraints: i32,
    pub edge_plating: bool,
}

impl Default for Stackup {
    fn default() -> Stackup {
        Stackup {
            items: Vec::new(),
            finish_type: "None".into(),
            has_dielectric_constrains: false,
            edge_connector_constraints: 0,
            edge_plating: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StackupItemType {
    Copper,
    Dielectric,
    SolderPaste,
    SolderMask,
    Silkscreen,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StackupItem {
    pub item_type: StackupItemType,
    pub layer: PcbLayerId,
    pub dielectric_layer_id: i32,
    pub type_name: String,
    pub sublayers: Vec<DielectricPrms>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DielectricPrms {
    pub material: String,
    pub thickness: i32,
    pub thickness_locked: bool,
    pub epsilon_r: f64,
    pub loss_tangent: f64,
    pub spec_frequency: f64,
    pub dielectric_model: DielectricModel,
    pub color: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DielectricModel {
    Constant,
    DjordjevicSarkar,
}

impl Default for DielectricPrms {
    fn default() -> DielectricPrms {
        DielectricPrms { material: String::new(), thickness: 0, thickness_locked: false, epsilon_r: 1.0, loss_tangent: 0.0, spec_frequency: 1e9, dielectric_model: DielectricModel::Constant, color: String::new() }
    }
}

impl StackupItem {
    pub fn new(item_type: StackupItemType) -> StackupItem {
        let mut prms = DielectricPrms::default();
        let type_name = match item_type {
            StackupItemType::Copper => {
                prms.thickness = mm_to_iu(0.035);
                "copper"
            }
            StackupItemType::Dielectric => {
                prms.color = NOT_SPECIFIED_PRM.into();
                prms.material = "FR4".into();
                prms.loss_tangent = 0.02;
                prms.epsilon_r = 4.5;
                "core"
            }
            StackupItemType::SolderPaste => "solderpaste",
            StackupItemType::SolderMask => {
                prms.color = NOT_SPECIFIED_PRM.into();
                prms.material = NOT_SPECIFIED_PRM.into();
                prms.thickness = mm_to_iu(0.01);
                prms.epsilon_r = 3.3;
                "soldermask"
            }
            StackupItemType::Silkscreen => {
                prms.color = NOT_SPECIFIED_PRM.into();
                prms.material = NOT_SPECIFIED_PRM.into();
                prms.epsilon_r = 1.0;
                "silkscreen"
            }
        };
        StackupItem { item_type, layer: UNDEFINED_LAYER, dielectric_layer_id: 1, type_name: type_name.into(), sublayers: vec![prms] }
    }

    pub fn has_epsilon_r_value(&self) -> bool {
        matches!(self.item_type, StackupItemType::Dielectric | StackupItemType::SolderMask)
    }

    pub fn is_material_editable(&self) -> bool {
        matches!(self.item_type, StackupItemType::Dielectric | StackupItemType::SolderMask | StackupItemType::Silkscreen)
    }

    pub fn is_color_editable(&self) -> bool {
        matches!(self.item_type, StackupItemType::Dielectric | StackupItemType::SolderMask | StackupItemType::Silkscreen)
    }

    pub fn is_thickness_editable(&self) -> bool {
        matches!(self.item_type, StackupItemType::Copper | StackupItemType::Dielectric | StackupItemType::SolderMask)
    }

    pub fn has_material_value(&self, sublayer: usize) -> bool {
        self.is_material_editable() && is_prm_specified(&self.sublayers[sublayer].material)
    }
}

fn legacy_color_with_alpha(name: &str, alpha: f64) -> Option<String> {
    let text = name.trim();
    if text.len() < 7 || !text.starts_with('#') {
        return None;
    }
    let digits: String = text[1..].chars().take_while(char::is_ascii_hexdigit).collect();
    let value = u64::from_str_radix(&digits, 16).ok()?;
    let rgb = if text.len() >= 9 { value >> 8 } else { value };
    let channel = |shift: u32| (rgb >> shift) & 0xff;
    Some(format!("#{:02X}{:02X}{:02X}{:02X}", channel(16), channel(8), channel(0), (alpha * 255.0 + 0.5) as u8))
}

impl Parser<'_> {
    pub fn parse_setup(&mut self) -> Result<()> {
        let mut design = self.board_mut().design.clone();
        design.solder_mask_min_width = 0;
        while self.next()? != Tok::Right {
            if self.lx.cur_tok() != Tok::Left {
                return Err(self.lx.expecting("("));
            }
            self.next()?;
            let key = self.text();
            match key.as_str() {
                "stackup" => self.parse_board_stackup(&mut design)?,
                "last_trace_width" => {
                    self.parse_board_units(&key)?;
                    self.need_right()?;
                }
                "user_trace_width" | "trace_clearance" | "zone_clearance" | "clearance_min" | "trace_min" | "via_size"
                | "via_drill" | "via_min_annulus" | "via_min_size" | "through_hole_min" | "via_min_drill" | "hole_to_hole_min"
                | "uvia_size" | "uvia_drill" | "uvia_min_size" | "uvia_min_drill" | "segment_width" | "edge_width"
                | "mod_edge_width" | "pcb_text_width" | "mod_text_width" | "pad_drill" => {
                    let value = self.parse_board_units(&key)?;
                    let legacy = &mut self.board_mut().legacy;
                    legacy.design_settings_loaded = true;
                    let slot = match key.as_str() {
                        "trace_clearance" => Some(&mut legacy.default_net_class.clearance),
                        "zone_clearance" => Some(&mut legacy.zone_clearance),
                        "clearance_min" => Some(&mut legacy.min_clearance),
                        "trace_min" => Some(&mut legacy.track_min_width),
                        "via_size" => Some(&mut legacy.default_net_class.via_diameter),
                        "via_drill" => Some(&mut legacy.default_net_class.via_drill),
                        "via_min_annulus" => Some(&mut legacy.vias_min_annular_width),
                        "via_min_size" => Some(&mut legacy.vias_min_size),
                        "through_hole_min" | "via_min_drill" => Some(&mut legacy.min_through_drill),
                        "hole_to_hole_min" => Some(&mut legacy.hole_to_hole_min),
                        "uvia_size" => Some(&mut legacy.default_net_class.uvia_diameter),
                        "uvia_drill" => Some(&mut legacy.default_net_class.uvia_drill),
                        "uvia_min_size" => Some(&mut legacy.micro_vias_min_size),
                        "uvia_min_drill" => Some(&mut legacy.micro_vias_min_drill),
                        "segment_width" => Some(&mut legacy.line_thickness[LAYER_CLASS_COPPER]),
                        "edge_width" => Some(&mut legacy.line_thickness[LAYER_CLASS_EDGES]),
                        "mod_edge_width" => Some(&mut legacy.line_thickness[LAYER_CLASS_SILK]),
                        "pcb_text_width" => Some(&mut legacy.text_thickness[LAYER_CLASS_COPPER]),
                        "mod_text_width" => Some(&mut legacy.text_thickness[LAYER_CLASS_SILK]),
                        "pad_drill" => Some(&mut legacy.pad_drill),
                        _ => None,
                    };
                    if let Some(slot) = slot {
                        *slot = Some(value);
                    }
                    if key == "user_trace_width" {
                        if legacy.track_widths.is_empty() {
                            legacy.track_widths.push(0);
                        }
                        legacy.track_widths.push(value);
                    }
                    self.need_right()?;
                }
                "user_via" | "pcb_text_size" | "mod_text_size" | "pad_size" => {
                    let first = self.parse_board_units(&key)?;
                    let second = self.parse_board_units(&key)?;
                    let legacy = &mut self.board_mut().legacy;
                    legacy.design_settings_loaded = true;
                    match key.as_str() {
                        "user_via" => {
                            if legacy.via_dimensions.is_empty() {
                                legacy.via_dimensions.push((0, 0));
                            }
                            legacy.via_dimensions.push((first, second));
                        }
                        "pcb_text_size" => legacy.text_size[LAYER_CLASS_COPPER] = Some((first, second)),
                        "mod_text_size" => legacy.text_size[LAYER_CLASS_SILK] = Some((first, second)),
                        _ => legacy.pad_size = Some((first, second)),
                    }
                    self.need_right()?;
                }
                "user_diff_pair" => {
                    let width = self.parse_board_units(&key)?;
                    let gap = self.parse_board_units(&key)?;
                    let via_gap = self.parse_board_units(&key)?;
                    let legacy = &mut self.board_mut().legacy;
                    legacy.diff_pair_dimensions.push((width, gap, via_gap));
                    legacy.design_settings_loaded = true;
                    self.need_right()?;
                }
                "zone_45_only" | "uvias_allowed" | "blind_buried_vias_allowed" => {
                    self.parse_bool()?;
                    self.board_mut().legacy.design_settings_loaded = true;
                    self.need_right()?;
                }
                "filled_areas_thickness" => {
                    self.parse_bool()?;
                    self.need_right()?;
                }
                "defaults" => {
                    self.parse_defaults(&mut design)?;
                    self.board_mut().legacy.design_settings_loaded = true;
                }
                "pad_to_mask_clearance" => {
                    design.solder_mask_expansion = self.parse_board_units(&key)?;
                    self.need_right()?;
                }
                "solder_mask_min_width" => {
                    design.solder_mask_min_width = self.parse_board_units(&key)?;
                    self.need_right()?;
                }
                "pad_to_paste_clearance" => {
                    design.solder_paste_margin = self.parse_board_units(&key)?;
                    self.need_right()?;
                }
                "pad_to_paste_clearance_ratio" => {
                    design.solder_paste_margin_ratio = self.parse_double(&key)?;
                    self.need_right()?;
                }
                "allow_soldermask_bridges_in_footprints" => {
                    design.allow_soldermask_bridges_in_fps = self.parse_bool()?;
                    self.need_right()?;
                }
                "tenting" => {
                    let (front, back) = self.parse_front_back_opt_bool(true)?;
                    (design.tent_vias_front, design.tent_vias_back) = (front.unwrap_or(false), back.unwrap_or(false));
                }
                "covering" => {
                    let (front, back) = self.parse_front_back_opt_bool(false)?;
                    (design.cover_vias_front, design.cover_vias_back) = (front.unwrap_or(false), back.unwrap_or(false));
                }
                "plugging" => {
                    let (front, back) = self.parse_front_back_opt_bool(false)?;
                    (design.plug_vias_front, design.plug_vias_back) = (front.unwrap_or(false), back.unwrap_or(false));
                }
                "capping" => {
                    design.cap_vias = self.parse_bool()?;
                    self.need_right()?;
                }
                "filling" => {
                    design.fill_vias = self.parse_bool()?;
                    self.need_right()?;
                }
                "aux_axis_origin" => {
                    design.aux_origin = self.parse_xy_values()?;
                    self.need_right()?;
                }
                "grid_origin" => {
                    design.grid_origin = self.parse_xy_values()?;
                    self.need_right()?;
                }
                "visible_elements" => {
                    let visible = self.lx.parse_hex()? | MIN_VISIBILITY_MASK;
                    self.board_mut().legacy.visible_items = Some(legacy_visible_items(visible));
                    self.need_right()?;
                }
                "max_error" => {
                    design.max_error = self.parse_board_units(&key)?;
                    self.board_mut().legacy.design_settings_loaded = true;
                    self.need_right()?;
                }
                "pcbplotparams" => {
                    let params = self.parse_plot_params()?;
                    if let Some(on_mask) = params.legacy_plot_via_on_mask_layer {
                        design.tent_vias_front = !on_mask;
                        design.tent_vias_back = !on_mask;
                    }
                    self.board_mut().plot_params = params;
                }
                "zone_defaults" => self.parse_zone_defaults()?,
                _ => return Err(self.lx.unexpected()),
            }
        }
        let board = self.board_mut();
        board.design = design;
        if !board.design.has_stackup {
            board.design.stackup = super::board_stackup::build_default_stackup_list(board);
        }
        Ok(())
    }

    fn parse_defaults(&mut self, design: &mut DesignSettings) -> Result<()> {
        while self.next()? != Tok::Right {
            if self.lx.cur_tok() != Tok::Left {
                return Err(self.lx.expecting("("));
            }
            self.next()?;
            let key = self.text();
            let line_class = match key.as_str() {
                "copper_line_width" => Some(LAYER_CLASS_COPPER),
                "courtyard_line_width" => Some(LAYER_CLASS_COURTYARD),
                "edge_cuts_line_width" => Some(LAYER_CLASS_EDGES),
                "silk_line_width" => Some(LAYER_CLASS_SILK),
                "fab_layers_line_width" => Some(LAYER_CLASS_FAB),
                "other_layers_line_width" => Some(LAYER_CLASS_OTHERS),
                _ => None,
            };
            let text_class = match key.as_str() {
                "copper_text_dims" => Some(LAYER_CLASS_COPPER),
                "silk_text_dims" => Some(LAYER_CLASS_SILK),
                "fab_layers_text_dims" => Some(LAYER_CLASS_FAB),
                "other_layers_text_dims" => Some(LAYER_CLASS_OTHERS),
                _ => None,
            };
            if let Some(class) = line_class {
                let value = self.parse_board_units(&key)?;
                self.board_mut().legacy.line_thickness[class] = Some(value);
                self.need_right()?;
                continue;
            }
            if let Some(class) = text_class {
                let legacy = &self.board_mut().legacy;
                let (size, thickness) = class_text_defaults(class);
                let mut dims = TextDefaults {
                    size: legacy.text_size[class].map_or(size, |(x, y)| V2 { x, y }),
                    thickness: legacy.text_thickness[class].unwrap_or(thickness),
                    italic: legacy.text_italic[class],
                    upright: legacy.text_upright[class],
                };
                if class == LAYER_CLASS_FAB {
                    dims = design.fab_text;
                }
                self.parse_default_text_dims(&mut dims)?;
                if class == LAYER_CLASS_FAB {
                    design.fab_text = dims;
                }
                let legacy = &mut self.board_mut().legacy;
                legacy.text_size[class] = Some((dims.size.x, dims.size.y));
                legacy.text_thickness[class] = Some(dims.thickness);
                legacy.text_italic[class] = dims.italic;
                legacy.text_upright[class] = dims.upright;
                continue;
            }
            match key.as_str() {
                "edge_clearance" => {
                    let value = self.parse_board_units(&key)?;
                    self.board_mut().legacy.copper_edge_clearance = Some(value);
                    self.need_right()?;
                }
                "dimension_units" => {
                    let value = self.parse_int(&key)?;
                    self.board_mut().legacy.dimension_units = Some(value);
                    self.need_right()?;
                }
                "dimension_precision" => {
                    let value = self.parse_int(&key)?;
                    self.board_mut().legacy.dimension_precision = Some(value);
                    self.need_right()?;
                }
                _ => return Err(self.lx.unexpected()),
            }
        }
        Ok(())
    }

    fn parse_default_text_dims(&mut self, defaults: &mut TextDefaults) -> Result<()> {
        while self.next()? != Tok::Right {
            if self.lx.cur_tok() == Tok::Left {
                self.next()?;
            }
            if self.is("size") {
                defaults.size.x = self.parse_board_units("default text size X")?;
                defaults.size.y = self.parse_board_units("default text size Y")?;
                self.need_right()?;
            } else if self.is("thickness") {
                defaults.thickness = self.parse_board_units("default text width")?;
                self.need_right()?;
            } else if self.is("italic") {
                defaults.italic = true;
            } else if self.is("keep_upright") {
                defaults.upright = true;
            } else {
                return Err(self.lx.expecting("size, thickness, italic or keep_upright"));
            }
        }
        Ok(())
    }

    fn parse_zone_defaults(&mut self) -> Result<()> {
        let mut dropped = std::collections::BTreeMap::new();
        while self.next()? != Tok::Right {
            if self.lx.cur_tok() != Tok::Left {
                return Err(self.lx.expecting("("));
            }
            self.next()?;
            if !self.is("property") {
                return Err(self.lx.unexpected());
            }
            self.parse_zone_layer_property(&mut dropped)?;
        }
        Ok(())
    }

    fn parse_board_stackup(&mut self, design: &mut DesignSettings) -> Result<()> {
        let stackup = &mut design.stackup;
        stackup.items.clear();
        let enabled = self.board_mut().enabled_layers;
        let mut seen = Lset::EMPTY;
        let mut duplicated = false;
        let mut dielectric_index = 1;
        while self.next()? != Tok::Right {
            if self.lx.cur_tok() != Tok::Left {
                return Err(self.lx.expecting("("));
            }
            self.next()?;
            if !self.is("layer") {
                if self.is("copper_finish") {
                    self.lx.need_symbol()?;
                    stackup.finish_type = self.text();
                    self.need_right()?;
                } else if self.is("edge_plating") {
                    self.next()?;
                    stackup.edge_plating = self.is("yes");
                    self.need_right()?;
                } else if self.is("dielectric_constraints") {
                    self.next()?;
                    stackup.has_dielectric_constrains = self.is("yes");
                    self.need_right()?;
                } else if self.is("edge_connector") {
                    self.next()?;
                    stackup.edge_connector_constraints = if self.is("yes") {
                        1
                    } else if self.is("bevelled") {
                        2
                    } else {
                        0
                    };
                    self.need_right()?;
                } else if self.is("castellated_pads") {
                    self.next()?;
                    self.need_right()?;
                } else {
                    self.skip_current()?;
                }
                continue;
            }
            self.lx.need_symbol()?;
            let layer = enabled.seq().into_iter().find(|l| l.name() == self.lx.text()).unwrap_or(UNDEFINED_LAYER);
            let item_type = if layer == F_SILKS || layer == B_SILKS {
                StackupItemType::Silkscreen
            } else if layer == F_MASK || layer == B_MASK {
                StackupItemType::SolderMask
            } else if layer == F_PASTE || layer == B_PASTE {
                StackupItemType::SolderPaste
            } else if layer == UNDEFINED_LAYER {
                StackupItemType::Dielectric
            } else if layer.0 & 1 == 0 {
                StackupItemType::Copper
            } else {
                return Err(self.lx.expecting("layer_name"));
            };
            if layer != UNDEFINED_LAYER {
                if seen.contains(layer) {
                    duplicated = true;
                }
                seen.set(layer);
            }
            let mut item = StackupItem::new(item_type);
            item.layer = layer;
            if item_type == StackupItemType::Dielectric {
                item.dielectric_layer_id = dielectric_index;
                dielectric_index += 1;
            }
            let mut sublayer = 0;
            loop {
                let mut has_next_sublayer = false;
                while self.next()? != Tok::Right {
                    if self.is("addsublayer") {
                        has_next_sublayer = true;
                        break;
                    }
                    if self.lx.cur_tok() != Tok::Left {
                        continue;
                    }
                    self.next()?;
                    let prms = &mut item.sublayers[sublayer];
                    if self.is("type") {
                        self.lx.need_symbol()?;
                        item.type_name = self.text();
                        self.need_right()?;
                    } else if self.is("thickness") {
                        prms.thickness = self.parse_board_units("thickness")?;
                        self.next()?;
                        if self.is("locked") {
                            if item_type == StackupItemType::Dielectric {
                                prms.thickness_locked = true;
                            }
                            self.need_right()?;
                        }
                    } else if self.is("material") {
                        self.lx.need_symbol()?;
                        prms.material = self.text();
                        self.need_right()?;
                    } else if self.is("epsilon_r") {
                        self.next()?;
                        prms.epsilon_r = self.lx.parse_double_cur()?;
                        self.need_right()?;
                    } else if self.is("loss_tangent") {
                        self.next()?;
                        prms.loss_tangent = self.lx.parse_double_cur()?;
                        self.need_right()?;
                    } else if self.is("spec_frequency") && crate::backplane::compatible() {
                        self.next()?;
                        prms.spec_frequency = self.lx.parse_double_cur()?;
                        self.need_right()?;
                    } else if self.is("dielectric_model") && crate::backplane::compatible() {
                        self.next()?;
                        prms.dielectric_model = match self.lx.text() {
                            "constant" => DielectricModel::Constant,
                            "djordjevic_sarkar" => DielectricModel::DjordjevicSarkar,
                            _ => return Err(self.lx.expecting("constant or djordjevic_sarkar")),
                        };
                        self.need_right()?;
                    } else if self.is("color") {
                        self.lx.need_symbol()?;
                        let mut name = self.text();
                        if self.required_version < 20210824 {
                            let alpha = if item_type == StackupItemType::SolderMask { DEFAULT_SOLDERMASK_OPACITY } else { 1.0 };
                            if let Some(converted) = legacy_color_with_alpha(&name, alpha) {
                                name = converted;
                            }
                        }
                        prms.color = name;
                        self.need_right()?;
                    } else {
                        self.skip_current()?;
                    }
                }
                if !has_next_sublayer {
                    break;
                }
                sublayer += 1;
                item.sublayers.insert(sublayer, DielectricPrms::default());
            }
            if !duplicated && stackup.items.len() < MAX_STACKUP_ITEMS {
                stackup.items.push(item);
            }
        }
        design.has_stackup = true;
        Ok(())
    }
}

impl Out<'_> {
    pub fn format_setup(&mut self, design: &DesignSettings, plot: &super::plot::PlotParams) {
        self.print("(setup");
        if design.has_stackup {
            self.format_stackup(&design.stackup);
        }
        self.print(&format!("(pad_to_mask_clearance {})", iu(design.solder_mask_expansion)));
        if design.solder_mask_min_width != 0 {
            self.print(&format!("(solder_mask_min_width {})", iu(design.solder_mask_min_width)));
        }
        if design.solder_paste_margin != 0 {
            self.print(&format!("(pad_to_paste_clearance {})", iu(design.solder_paste_margin)));
        }
        if design.solder_paste_margin_ratio != 0.0 {
            self.print(&format!("(pad_to_paste_clearance_ratio {})", format_double2str(design.solder_paste_margin_ratio)));
        }
        self.format_bool("allow_soldermask_bridges_in_footprints", design.allow_soldermask_bridges_in_fps);
        for (key, front, back) in [
            ("tenting", design.tent_vias_front, design.tent_vias_back),
            ("covering", design.cover_vias_front, design.cover_vias_back),
            ("plugging", design.plug_vias_front, design.plug_vias_back),
        ] {
            self.print(&format!(" ({key} "));
            self.format_bool("front", front);
            self.format_bool("back", back);
            self.print(")");
        }
        self.format_bool("capping", design.cap_vias);
        self.format_bool("filling", design.fill_vias);
        if !design.zone_layer_properties.is_empty() {
            self.print(" (zone_defaults");
            for (layer, offset) in &design.zone_layer_properties {
                if let Some(offset) = offset {
                    self.print(&format!("(property (layer {}) (hatch_position (xy {} {})))", quote(&layer.name()), iu(offset.x), iu(offset.y)));
                }
            }
            self.print(")");
        }
        if design.aux_origin != V2::default() {
            self.print(&format!("(aux_axis_origin {} {})", iu(design.aux_origin.x), iu(design.aux_origin.y)));
        }
        if design.grid_origin != V2::default() {
            self.print(&format!("(grid_origin {} {})", iu(design.grid_origin.x), iu(design.grid_origin.y)));
        }
        self.format_plot_params(plot);
        self.print(")");
    }

    fn format_stackup(&mut self, stackup: &Stackup) {
        if stackup.items.is_empty() {
            return;
        }
        self.print("(stackup");
        for item in &stackup.items {
            let name = if item.layer == UNDEFINED_LAYER { format!("dielectric {}", item.dielectric_layer_id) } else { item.layer.name() };
            self.print(&format!("(layer {} (type {})", quote(&name), quote(&item.type_name)));
            for (index, prms) in item.sublayers.iter().enumerate() {
                if index > 0 {
                    self.print(" addsublayer");
                }
                if item.is_material_editable() && is_prm_specified(&prms.color) {
                    self.print(&format!("(color {})", quote(&prms.color)));
                }
                if item.is_thickness_editable() {
                    self.print(&format!("(thickness {}", iu(prms.thickness)));
                    if item.item_type == StackupItemType::Dielectric && prms.thickness_locked {
                        self.print(" locked");
                    }
                    self.print(")");
                }
                if item.has_material_value(index) {
                    self.print(&format!("(material {})", quote(&prms.material)));
                    if item.has_epsilon_r_value() {
                        self.print(&format!("(epsilon_r {})", format_double2str(prms.epsilon_r)));
                        self.print(&format!("(loss_tangent {})", format_double2str(prms.loss_tangent)));
                    }
                    if crate::backplane::compatible() && item.item_type == StackupItemType::Dielectric {
                        self.print(&format!("(spec_frequency {})", format_double2str(prms.spec_frequency)));
                        self.print(&format!("(dielectric_model {})", if prms.dielectric_model == DielectricModel::Constant { "constant" } else { "djordjevic_sarkar" }));
                    }
                }
            }
            self.print(")");
        }
        if is_prm_specified(&stackup.finish_type) {
            self.print(&format!("(copper_finish {})", quote(&stackup.finish_type)));
        }
        self.format_bool("dielectric_constraints", stackup.has_dielectric_constrains);
        if stackup.edge_connector_constraints > 0 {
            self.print(&format!("(edge_connector {})", if stackup.edge_connector_constraints > 1 { "bevelled" } else { "yes" }));
        }
        if stackup.edge_plating {
            self.format_bool("edge_plating", true);
        }
        self.print(")");
    }
}
