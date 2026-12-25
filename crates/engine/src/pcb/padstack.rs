// Port of KiCad 10.0.8 pcbnew/padstack.cpp and pcbnew/teardrop/teardrop_parameters.h, with their parsers and writers from pcbnew/pcb_io/kicad_sexpr.

use crate::geom::V2;

use super::layer::*;
use super::layer_map::LayerMap;
use super::lexer::{Result, Tok};
use super::out::{iu, quote, Out};
use super::parser::Parser;
use super::shape::Shape;
use super::trigo::{EdaAngle, ANGLE_45, ANGLE_90};
use super::units::{format_double2str, ki_round, mm_to_iu};

pub const INNER_LAYERS: PcbLayerId = IN1_CU;
pub const ZONE_CONNECTION_INHERITED: i32 = -1;
pub const ZONE_CONNECTION_FULL: i32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnconnectedLayerMode {
    KeepAll,
    StartEndOnly,
    RemoveAll,
    RemoveExceptStartAndEnd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PadShape {
    Circle,
    Rectangle,
    Oval,
    Trapezoid,
    RoundRect,
    ChamferedRect,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrillShape {
    Undefined,
    Circle,
    Oblong,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadstackMode {
    Normal,
    FrontInnerBack,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostMachiningMode {
    Counterbore,
    Countersink,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PostMachining {
    pub mode: Option<PostMachiningMode>,
    pub size: i32,
    pub depth: i32,
    pub angle: i32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrillProps {
    pub size: V2,
    pub shape: DrillShape,
    pub start: PcbLayerId,
    pub end: PcbLayerId,
    pub is_filled: Option<bool>,
    pub is_capped: Option<bool>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ShapeProps {
    pub shape: PadShape,
    pub anchor_shape: PadShape,
    pub size: V2,
    pub offset: V2,
    pub round_rect_radius_ratio: f64,
    pub chamfered_rect_ratio: f64,
    pub chamfered_rect_positions: i32,
    pub trapezoid_delta_size: V2,
}

impl Default for ShapeProps {
    fn default() -> ShapeProps {
        ShapeProps {
            shape: PadShape::Circle,
            anchor_shape: PadShape::Rectangle,
            size: V2::default(),
            offset: V2::default(),
            round_rect_radius_ratio: 0.0,
            chamfered_rect_ratio: 0.0,
            chamfered_rect_positions: 0,
            trapezoid_delta_size: V2::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CopperLayerProps {
    pub shape: ShapeProps,
    pub zone_connection: Option<i32>,
    pub thermal_spoke_width: Option<i32>,
    pub thermal_spoke_angle: Option<EdaAngle>,
    pub thermal_gap: Option<i32>,
    pub clearance: Option<i32>,
    pub custom_shapes: Vec<Primitive>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Primitive {
    pub shape: Shape,
    pub proxy: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Padstack {
    pub mode: PadstackMode,
    pub orientation: EdaAngle,
    pub layer_set: Lset,
    pub copper_props: LayerMap<CopperLayerProps>,
    pub front_mask: Option<bool>,
    pub back_mask: Option<bool>,
    pub front_covering: Option<bool>,
    pub back_covering: Option<bool>,
    pub front_plugging: Option<bool>,
    pub back_plugging: Option<bool>,
    pub solder_mask_margin: Option<i32>,
    pub solder_paste_margin: Option<i32>,
    pub solder_paste_margin_ratio: Option<f64>,
    pub back_solder_mask_margin: Option<i32>,
    pub back_solder_paste_margin: Option<i32>,
    pub back_solder_paste_margin_ratio: Option<f64>,
    pub drill: DrillProps,
    pub secondary_drill: DrillProps,
    pub tertiary_drill: DrillProps,
    pub front_post_machining: PostMachining,
    pub back_post_machining: PostMachining,
    pub unconnected_layer_mode: UnconnectedLayerMode,
    pub custom_shape_in_zone_convexhull: bool,
}

impl Padstack {
    pub fn new() -> Padstack {
        let all = CopperLayerProps {
            zone_connection: Some(ZONE_CONNECTION_INHERITED),
            thermal_spoke_angle: Some(ANGLE_45),
            ..CopperLayerProps::default()
        };
        let undefined_drill = DrillProps {
            size: V2::default(),
            shape: DrillShape::Undefined,
            start: UNDEFINED_LAYER,
            end: UNDEFINED_LAYER,
            is_filled: None,
            is_capped: None,
        };
        Padstack {
            mode: PadstackMode::Normal,
            orientation: EdaAngle(0.0),
            layer_set: Lset::EMPTY,
            copper_props: [(F_CU, all)].into_iter().collect(),
            front_mask: None,
            back_mask: None,
            front_covering: None,
            back_covering: None,
            front_plugging: None,
            back_plugging: None,
            solder_mask_margin: None,
            solder_paste_margin: None,
            solder_paste_margin_ratio: None,
            back_solder_mask_margin: None,
            back_solder_paste_margin: None,
            back_solder_paste_margin_ratio: None,
            drill: DrillProps { shape: DrillShape::Circle, start: F_CU, end: B_CU, ..undefined_drill },
            secondary_drill: undefined_drill,
            tertiary_drill: undefined_drill,
            front_post_machining: PostMachining::default(),
            back_post_machining: PostMachining::default(),
            unconnected_layer_mode: UnconnectedLayerMode::KeepAll,
            custom_shape_in_zone_convexhull: false,
        }
    }

    pub fn remove_unconnected(&self) -> bool {
        self.unconnected_layer_mode != UnconnectedLayerMode::KeepAll
    }

    pub fn keep_start_end(&self) -> bool {
        self.unconnected_layer_mode == UnconnectedLayerMode::RemoveExceptStartAndEnd
    }

    pub fn set_remove_unconnected(&mut self, remove: bool) {
        self.unconnected_layer_mode = if remove { UnconnectedLayerMode::RemoveAll } else { UnconnectedLayerMode::KeepAll };
    }

    pub fn set_keep_start_end(&mut self, keep: bool) {
        self.unconnected_layer_mode = if keep { UnconnectedLayerMode::RemoveExceptStartAndEnd } else { UnconnectedLayerMode::RemoveAll };
    }

    pub fn copper_layer_mut(&mut self, layer: PcbLayerId) -> &mut CopperLayerProps {
        let key = match self.mode {
            PadstackMode::Normal => F_CU,
            PadstackMode::FrontInnerBack if is_front_layer(layer) => F_CU,
            PadstackMode::FrontInnerBack if layer.is_back() => B_CU,
            PadstackMode::FrontInnerBack => INNER_LAYERS,
            PadstackMode::Custom => layer,
        };
        self.copper_props.entry(key).or_default()
    }

    pub fn copper_layer(&self, layer: PcbLayerId) -> &CopperLayerProps {
        let props = &self.copper_props;
        match self.mode {
            PadstackMode::FrontInnerBack => {
                if is_front_layer(layer) && props.contains_key(&F_CU) {
                    return &props[&F_CU];
                } else if layer.is_back() && props.contains_key(&B_CU) {
                    return &props[&B_CU];
                } else if let Some(inner) = props.get(&INNER_LAYERS) {
                    return inner;
                }
            }
            PadstackMode::Custom => {
                if is_front_layer(layer) && props.contains_key(&F_CU) {
                    return &props[&F_CU];
                } else if layer.is_back() && props.contains_key(&B_CU) {
                    return &props[&B_CU];
                }
                if let Some(found) = props.get(&layer).or_else(|| props.get(&F_CU)) {
                    return found;
                }
                return props.values().next().expect("a padstack has a copper layer");
            }
            PadstackMode::Normal => {}
        }
        &props[&F_CU]
    }

    pub fn unique_layers(&self) -> Vec<PcbLayerId> {
        match self.mode {
            PadstackMode::Normal => vec![F_CU],
            PadstackMode::FrontInnerBack => vec![F_CU, INNER_LAYERS, B_CU],
            PadstackMode::Custom => self.copper_props.keys().copied().collect(),
        }
    }

    pub fn set_size(&mut self, size: V2, layer: PcbLayerId) {
        self.copper_layer_mut(layer).shape.size = V2 { x: size.x.max(0), y: size.y.max(0) };
    }

    pub fn thermal_spoke_angle(&self, layer: PcbLayerId) -> EdaAngle {
        let props = self.copper_layer(layer);
        props.thermal_spoke_angle.unwrap_or_else(|| default_thermal_spoke_angle_for_shape(props.shape.shape))
    }

    pub fn set_thermal_spoke_angle(&mut self, angle: EdaAngle, layer: PcbLayerId) {
        self.copper_layer_mut(layer).thermal_spoke_angle = Some(angle);
    }
}

pub fn default_thermal_spoke_angle_for_shape(shape: PadShape) -> EdaAngle {
    match shape {
        PadShape::Oval | PadShape::Rectangle | PadShape::RoundRect | PadShape::ChamferedRect => ANGLE_90,
        _ => ANGLE_45,
    }
}

pub fn default_spoke_angle(shape: &ShapeProps) -> EdaAngle {
    if shape.shape == PadShape::Circle || (shape.shape == PadShape::Custom && shape.anchor_shape == PadShape::Circle) {
        ANGLE_45
    } else {
        ANGLE_90
    }
}

pub fn is_back_layer(layer: PcbLayerId) -> bool {
    matches!(layer, B_CU | B_ADHES | B_PASTE | B_SILKS | B_MASK | B_CRTYD | B_FAB)
}

pub fn is_front_layer(layer: PcbLayerId) -> bool {
    matches!(layer, F_CU | F_ADHES | F_PASTE | F_SILKS | F_MASK | F_CRTYD | F_FAB)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Teardrop {
    pub max_len: i32,
    pub max_width: i32,
    pub best_length_ratio: f64,
    pub best_width_ratio: f64,
    pub filter_ratio: f64,
    pub curved_edges: bool,
    pub enabled: bool,
    pub allow_two_tracks: bool,
    pub on_pads_in_zones: bool,
}

impl Default for Teardrop {
    fn default() -> Teardrop {
        Teardrop {
            max_len: mm_to_iu(1.0),
            max_width: mm_to_iu(2.0),
            best_length_ratio: 0.5,
            best_width_ratio: 1.0,
            filter_ratio: 0.9,
            curved_edges: false,
            enabled: false,
            allow_two_tracks: true,
            on_pads_in_zones: false,
        }
    }
}

impl Teardrop {
    pub fn t_junction() -> Teardrop {
        Teardrop {
            max_len: mm_to_iu(2.0),
            max_width: mm_to_iu(6.0),
            best_length_ratio: 1.0,
            best_width_ratio: 3.0,
            filter_ratio: 1.0,
            curved_edges: true,
            enabled: false,
            allow_two_tracks: true,
            on_pads_in_zones: false,
        }
    }
}

impl Parser<'_> {
    pub fn parse_teardrop_parameters(&mut self, td: &mut Teardrop) -> Result<()> {
        td.enabled = false;
        td.allow_two_tracks = false;
        td.on_pads_in_zones = true;
        while self.next()? != Tok::Right {
            if self.lx.cur_tok() == Tok::Left {
                self.next()?;
            }
            let token = self.keyword();
            match token.as_str() {
                "enabled" => td.enabled = self.parse_maybe_absent_bool(true)?,
                "allow_two_segments" => td.allow_two_tracks = self.parse_maybe_absent_bool(true)?,
                "prefer_zone_connections" => td.on_pads_in_zones = !self.parse_maybe_absent_bool(false)?,
                "best_length_ratio" => td.best_length_ratio = self.closing(|p| p.parse_double("teardrop best length ratio"))?,
                "max_length" => td.max_len = self.closing(|p| p.parse_board_units("teardrop max length"))?,
                "best_width_ratio" => td.best_width_ratio = self.closing(|p| p.parse_double("teardrop best width ratio"))?,
                "max_width" => td.max_width = self.closing(|p| p.parse_board_units("teardrop max width"))?,
                "curve_points" => td.curved_edges = self.closing(|p| p.parse_int("teardrop curve points count"))? > 0,
                "curved_edges" => td.curved_edges = self.parse_maybe_absent_bool(true)?,
                "filter_ratio" => td.filter_ratio = self.closing(|p| p.parse_double("teardrop filter ratio"))?,
                _ => return Err(self.lx.expecting("enabled, allow_two_segments, prefer_zone_connections, best_length_ratio, max_length, best_width_ratio, max_width, curve_points or filter_ratio")),
            }
        }
        Ok(())
    }

    pub fn parse_front_back_opt_bool(&mut self, allow_legacy: bool) -> Result<(Option<bool>, Option<bool>)> {
        let mut tok = self.next()?;
        let (mut front, mut back) = (None, None);
        if tok != Tok::Left && allow_legacy {
            while tok != Tok::Right {
                if self.is("front") {
                    front = Some(true);
                } else if self.is("back") {
                    back = Some(true);
                } else if self.is("none") {
                    front = None;
                    back = None;
                } else {
                    return Err(self.lx.expecting("front, back or none"));
                }
                tok = self.next()?;
            }
            return Ok((front, back));
        }
        while tok != Tok::Right {
            if tok != Tok::Left {
                return Err(self.lx.expecting("("));
            }
            self.next()?;
            if self.is("front") {
                front = self.parse_opt_bool()?;
            } else if self.is("back") {
                back = self.parse_opt_bool()?;
            } else {
                return Err(self.lx.expecting("front or back"));
            }
            self.need_right()?;
            tok = self.next()?;
        }
        Ok((front, back))
    }

    pub(super) fn parse_drill_layers(&mut self, drill: &mut DrillProps, what: &str) -> Result<()> {
        while self.next_list()? {
            if self.is("size") {
                let size = self.parse_board_units(what)?;
                drill.size = V2 { x: size, y: size };
                self.need_right()?;
            } else if self.is("layers") {
                drill.start = self.parse_board_item_layer()?;
                drill.end = self.parse_board_item_layer()?;
                self.need_right()?;
            } else {
                return Err(self.lx.expecting("size or layers"));
            }
        }
        Ok(())
    }

    pub(super) fn parse_post_machining(&mut self, props: &mut PostMachining) -> Result<()> {
        self.next()?;
        props.mode = Some(if self.is("counterbore") {
            PostMachiningMode::Counterbore
        } else if self.is("countersink") {
            PostMachiningMode::Countersink
        } else {
            return Err(self.lx.expecting("counterbore or countersink"));
        });
        while self.next_list()? {
            if self.is("size") {
                props.size = self.parse_board_units("post machining size")?;
            } else if self.is("depth") {
                props.depth = self.parse_board_units("post machining depth")?;
            } else if self.is("angle") {
                props.angle = ki_round(self.parse_double("post machining angle")? * 10.0);
            } else {
                return Err(self.lx.expecting("size, depth, or angle"));
            }
            self.need_right()?;
        }
        Ok(())
    }
}

impl Out<'_> {
    pub(super) fn format_extra_drilling(&mut self, ps: &Padstack) {
        for (name, drill) in [("backdrill", &ps.secondary_drill), ("tertiary_drill", &ps.tertiary_drill)] {
            if drill.size.x > 0 {
                let (start, end) = (quote(&drill.start.name()), quote(&drill.end.name()));
                self.print(&format!("({name} (size {}) (layers {start} {end}))", iu(drill.size.x)));
            }
        }
        for (name, props) in [("front_post_machining", &ps.front_post_machining), ("back_post_machining", &ps.back_post_machining)] {
            let Some(mode) = props.mode else { continue };
            let mode = if mode == PostMachiningMode::Counterbore { "counterbore" } else { "countersink" };
            self.print(&format!("({name} {mode}"));
            if props.size > 0 {
                self.print(&format!(" (size {})", iu(props.size)));
            }
            if props.depth > 0 {
                self.print(&format!(" (depth {})", iu(props.depth)));
            }
            if props.angle > 0 {
                self.print(&format!(" (angle {})", format_double2str(f64::from(props.angle) / 10.0)));
            }
            self.print(")");
        }
    }

    pub fn format_teardrop_parameters(&mut self, td: &Teardrop) {
        self.print(&format!(
            "(teardrops (best_length_ratio {}) (max_length {}) (best_width_ratio {}) (max_width {})",
            format_double2str(td.best_length_ratio),
            iu(td.max_len),
            format_double2str(td.best_width_ratio),
            iu(td.max_width)
        ));
        self.format_bool("curved_edges", td.curved_edges);
        self.print(&format!("(filter_ratio {})", format_double2str(td.filter_ratio)));
        self.format_bool("enabled", td.enabled);
        self.format_bool("allow_two_segments", td.allow_two_tracks);
        self.format_bool("prefer_zone_connections", !td.on_pads_in_zones);
        self.print(")");
    }
}
