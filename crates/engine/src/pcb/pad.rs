// Port of KiCad 10.0.8 pcbnew/pad.cpp and the pad parts of pcbnew/pcb_io/kicad_sexpr.

use crate::geom::V2;
use crate::kiid::Kiid;

use super::layer::*;
use super::lexer::{Lexer, Result, Tok};
use super::out::{iu, quote, xy, Out, CTL_OMIT_PAD_NETS};
use super::padstack::*;
use super::parser::{FpFrame, Parser};
use super::shape::{FillType, ShapeType};
use super::trigo::{rotate_point, EdaAngle, ANGLE_45, ANGLE_90};
pub use super::zone_layer_overrides::{ZoneLayerOverride, ZoneLayerOverrides};
use super::units::{format_angle, format_double2str, mils_to_iu, mm_to_iu};

pub const RECT_CHAMFER_TOP_LEFT: i32 = 1;
pub const RECT_CHAMFER_TOP_RIGHT: i32 = 2;
pub const RECT_CHAMFER_BOTTOM_LEFT: i32 = 4;
pub const RECT_CHAMFER_BOTTOM_RIGHT: i32 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadAttrib {
    Pth,
    Smd,
    Conn,
    Npth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadProp {
    None,
    Bga,
    FiducialGlbl,
    FiducialLocal,
    Testpoint,
    Heatsink,
    Castellated,
    Mechanical,
    Pressfit,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pad {
    pub number: String,
    pub pos: V2,
    pub attribute: PadAttrib,
    pub property: PadProp,
    pub padstack: Padstack,
    pub net: i32,
    pub pin_function: String,
    pub pin_type: String,
    pub pad_to_die_length: i32,
    pub pad_to_die_delay: i32,
    pub zone_layer_overrides: ZoneLayerOverrides,
    pub teardrop: Teardrop,
    pub uuid: Kiid,
    pub entered: bool,
}

impl Pad {
    pub fn new(fp_pos: V2, board_copper_layers: i32) -> Pad {
        let mut padstack = Padstack::new();
        padstack.copper_layer_mut(F_CU).shape.size = V2 { x: mils_to_iu(60.0), y: mils_to_iu(60.0) };
        padstack.drill.size = V2 { x: mils_to_iu(30.0), y: mils_to_iu(30.0) };
        {
            let shape = &mut padstack.copper_layer_mut(F_CU).shape;
            shape.shape = PadShape::Circle;
            shape.anchor_shape = PadShape::Circle;
            shape.round_rect_radius_ratio = 0.25;
            shape.chamfered_rect_ratio = 0.2;
            shape.chamfered_rect_positions = 0;
        }
        padstack.layer_set = Pad::pth_mask();
        Pad {
            number: String::new(),
            pos: fp_pos,
            attribute: PadAttrib::Pth,
            property: PadProp::None,
            padstack,
            net: 0,
            pin_function: String::new(),
            pin_type: String::new(),
            pad_to_die_length: 0,
            pad_to_die_delay: 0,
            zone_layer_overrides: copper_stack(board_copper_layers).into_iter().map(|l| (l, ZoneLayerOverride::None)).collect(),
            teardrop: Teardrop::default(),
            uuid: Kiid::random(),
            entered: false,
        }
    }

    pub fn pth_mask() -> Lset {
        Lset::all_cu().or(Lset::of(&[F_MASK, B_MASK]))
    }

    pub fn shape(&self, layer: PcbLayerId) -> PadShape {
        self.padstack.copper_layer(layer).shape.shape
    }

    pub fn size(&self, layer: PcbLayerId) -> V2 {
        self.padstack.copper_layer(layer).shape.size
    }

    pub fn is_aperture_pad(&self) -> bool {
        !self.padstack.layer_set.and(Lset::all_cu()).any()
    }

    pub fn can_have_number(&self) -> bool {
        !self.is_aperture_pad() && self.attribute != PadAttrib::Npth
    }

    pub fn set_size_x(&mut self, x: i32) {
        if x > 0 {
            let y = if self.shape(F_CU) == PadShape::Circle { x } else { self.size(F_CU).y };
            self.padstack.set_size(V2 { x, y }, F_CU);
        }
    }

    pub fn set_size_y(&mut self, y: i32) {
        if y > 0 {
            let x = if self.shape(F_CU) == PadShape::Circle { y } else { self.size(F_CU).x };
            self.padstack.set_size(V2 { x, y }, F_CU);
        }
    }

    pub fn default_ipc_rounding_ratio(&self, layer: PcbLayerId) -> f64 {
        let size = self.size(layer);
        let min_size = size.x.min(size.y);
        f64::from(mm_to_iu(0.25)).min(f64::from(min_size) * 0.25) / f64::from(min_size)
    }

    pub fn has_meaningful_rounding_radius(&self, layer: PcbLayerId) -> bool {
        matches!(self.shape(layer), PadShape::RoundRect | PadShape::ChamferedRect)
    }

    pub fn swap_shape_positions(lhs: &mut Pad, rhs: &mut Pad) {
        let (lhs_shape_pos, rhs_shape_pos) = (lhs.shape_pos(F_CU), rhs.shape_pos(F_CU));
        let (lhs_offset, rhs_offset) = (lhs_shape_pos - lhs.pos, rhs_shape_pos - rhs.pos);
        lhs.pos = rhs_shape_pos - lhs_offset;
        rhs.pos = lhs_shape_pos - rhs_offset;
    }

    pub fn set_attribute(&mut self, attribute: PadAttrib) {
        if self.attribute == attribute {
            return;
        }
        self.attribute = attribute;
        let mask = &mut self.padstack.layer_set;
        match attribute {
            PadAttrib::Pth => *mask = mask.or(Lset::all_cu()),
            PadAttrib::Smd | PadAttrib::Conn => {
                let copper = mask.and(Lset::all_cu());
                if copper.count() > 1 {
                    *mask = mask.without(Lset::all_cu());
                    if copper.contains(B_CU) {
                        mask.set(B_CU);
                    } else {
                        mask.set(copper.first());
                    }
                }
                self.padstack.drill.size = V2::default();
            }
            PadAttrib::Npth => {
                self.number.clear();
                self.net = 0;
            }
        }
    }

    pub fn set_orientation(&mut self, angle: EdaAngle) {
        self.padstack.orientation = angle.normalized();
    }

    pub fn rotate(&mut self, centre: V2, angle: EdaAngle) {
        self.pos = super::trigo::rotate_point_about(self.pos, centre, angle);
        self.set_orientation(self.padstack.orientation + angle);
    }

    pub fn fp_relative_position(&self, frame: Option<&FpFrame>) -> V2 {
        match frame {
            Some(frame) => rotate_point(self.pos - frame.pos, -frame.orient),
            None => self.pos,
        }
    }

    fn set_net_code(&mut self, code: i32, net_count: usize) -> bool {
        let code = if self.is_on_copper_layer() { code } else { 0 };
        if code < 0 || net_count == 0 {
            self.net = 0;
            true
        } else if (code as usize) < net_count {
            self.net = code;
            true
        } else {
            self.net = -1;
            false
        }
    }
}

fn parse_pad_shape(text: &str) -> Option<PadShape> {
    Some(match text {
        "circle" => PadShape::Circle,
        "rect" => PadShape::Rectangle,
        "oval" => PadShape::Oval,
        "trapezoid" => PadShape::Trapezoid,
        "roundrect" => PadShape::RoundRect,
        "custom" => PadShape::Custom,
        _ => return None,
    })
}

impl Parser<'_> {
    fn parse_chamfer_positions(&mut self) -> Result<i32> {
        let mut chamfers = 0;
        loop {
            if self.next()? == Tok::Right {
                return Ok(chamfers);
            }
            chamfers |= match self.lx.text() {
                "top_left" => RECT_CHAMFER_TOP_LEFT,
                "top_right" => RECT_CHAMFER_TOP_RIGHT,
                "bottom_left" => RECT_CHAMFER_BOTTOM_LEFT,
                "bottom_right" => RECT_CHAMFER_BOTTOM_RIGHT,
                _ => return Err(self.lx.expecting("chamfer_top_left chamfer_top_right chamfer_bottom_left or chamfer_bottom_right")),
            };
        }
    }

    fn parse_primitives(&mut self) -> Result<Vec<Primitive>> {
        let mut primitives = Vec::new();
        while self.next()? != Tok::Right {
            if self.lx.cur_tok() == Tok::Left {
                self.next()?;
            }
            let proxy = match self.lx.text() {
                "gr_arc" | "gr_line" | "gr_circle" | "gr_rect" | "gr_poly" | "gr_curve" => false,
                "gr_bbox" | "gr_vector" => true,
                _ => return Err(self.lx.expecting("gr_line, gr_arc, gr_circle, gr_curve, gr_rect, gr_bbox or gr_poly")),
            };
            let shape = self.parse_pcb_shape(None)?;
            primitives.push(Primitive { shape, proxy });
        }
        Ok(primitives)
    }

    pub fn parse_pad(&mut self, frame: &FpFrame) -> Result<Pad> {
        let copper_count = self.board.as_ref().map(|b| b.copper_layer_count).unwrap_or(MAX_CU_LAYERS);
        let mut pad = Pad::new(frame.pos, copper_count);
        let mut found_net = false;
        let mut found_netcode = false;
        self.lx.need_symbol_or_number()?;
        pad.number = self.text();
        self.next()?;
        match self.lx.text() {
            "thru_hole" => {
                pad.set_attribute(PadAttrib::Pth);
                pad.padstack.drill.size = V2 { x: 1, y: 1 };
            }
            "smd" => {
                pad.set_attribute(PadAttrib::Smd);
                pad.padstack.drill.size = V2::default();
            }
            "connect" => {
                pad.set_attribute(PadAttrib::Conn);
                pad.padstack.drill.size = V2::default();
            }
            "np_thru_hole" => pad.set_attribute(PadAttrib::Npth),
            _ => return Err(self.lx.expecting("thru_hole, smd, connect, or np_thru_hole")),
        }
        self.next()?;
        let shape = parse_pad_shape(self.lx.text()).ok_or_else(|| self.lx.expecting("circle, rectangle, roundrect, oval, trapezoid or custom"))?;
        pad.padstack.copper_layer_mut(F_CU).shape.shape = shape;
        let mut thermal_angle_override = None;

        while self.next()? != Tok::Right {
            if self.is("locked") {
                self.next()?;
            }
            if self.lx.cur_tok() != Tok::Left {
                return Err(self.lx.expecting("("));
            }
            self.next()?;
            let token = self.keyword();
            match token.as_str() {
                "size" => {
                    let size = self.parse_xy_values()?;
                    pad.padstack.copper_layer_mut(F_CU).shape.size = V2 { x: size.x.max(0), y: size.y.max(0) };
                    self.need_right()?;
                }
                "at" => {
                    let pt = self.parse_xy_values()?;
                    pad.pos = rotate_point(pt, frame.orient) + frame.pos;
                    self.next()?;
                    if self.lx.cur_tok() == Tok::Number {
                        pad.set_orientation(EdaAngle(self.lx.parse_double_cur()?));
                        self.need_right()?;
                    } else if self.lx.cur_tok() != Tok::Right {
                        return Err(self.lx.expecting(") or angle value"));
                    }
                }
                "rect_delta" => pad.padstack.copper_layer_mut(F_CU).shape.trapezoid_delta_size = self.closing(Self::parse_xy_values)?,
                "drill" => {
                    let mut have_width = false;
                    let mut drill = pad.padstack.drill.size;
                    while self.next()? != Tok::Right {
                        if self.lx.cur_tok() == Tok::Left {
                            self.next()?;
                        }
                        if self.is("oval") {
                            pad.padstack.drill.shape = DrillShape::Oblong;
                        } else if self.lx.cur_tok() == Tok::Number {
                            let value = self.parse_board_units_cur()?;
                            if !have_width {
                                drill = V2 { x: value, y: value };
                                have_width = true;
                            } else {
                                drill.y = value;
                            }
                        } else if self.is("offset") {
                            pad.padstack.copper_layer_mut(F_CU).shape.offset = self.parse_xy_values()?;
                            self.need_right()?;
                        } else {
                            return Err(self.lx.expecting("oval, size, or offset"));
                        }
                    }
                    pad.padstack.drill.size = if matches!(pad.attribute, PadAttrib::Smd | PadAttrib::Conn) { V2::default() } else { drill };
                }
                "backdrill" => {
                    let mut drill = pad.padstack.secondary_drill;
                    self.parse_drill_layers(&mut drill, "backdrill size")?;
                    pad.padstack.secondary_drill = drill;
                }
                "tertiary_drill" => {
                    let mut drill = pad.padstack.tertiary_drill;
                    self.parse_drill_layers(&mut drill, "tertiary drill size")?;
                    pad.padstack.tertiary_drill = drill;
                }
                "layers" => pad.padstack.layer_set = self.parse_board_item_layers_as_mask()?,
                "net" => {
                    found_net = true;
                    let mut tok = self.next()?;
                    if tok == Tok::Number {
                        let code = self.get_net_code(self.lx.parse_int_cur());
                        let net_count = self.net_count(code).unwrap_or(0);
                        found_netcode = pad.set_net_code(code, net_count);
                        tok = self.next()?;
                    }
                    if !Lexer::is_symbol(tok) {
                        return Err(self.lx.expecting("net name"));
                    }
                    let mut name = self.text();
                    if self.required_version < 20210606 {
                        name = super::overbar::convert_to_new_overbar_notation(&name);
                    }
                    if let Some(board) = &self.board {
                        if found_netcode {
                            if board.net_name(pad.net) != name {
                                pad.net = 0;
                            }
                        } else {
                            pad.net = self.find_or_add_net(&name);
                        }
                    }
                    self.need_right()?;
                }
                "pinfunction" => pad.pin_function = self.closing(Self::parse_text)?,
                "pintype" => pad.pin_type = self.closing(Self::parse_text)?,
                "die_length" => pad.pad_to_die_length = self.closing(|p| p.parse_board_units("die_length"))?,
                "die_delay" => pad.pad_to_die_delay = self.closing(|p| p.parse_board_units("die_delay"))?,
                "solder_mask_margin" => {
                    let value = self.closing(|p| p.parse_board_units("local solder mask margin value"))?;
                    pad.padstack.solder_mask_margin = Some(value).filter(|v| !(self.required_version <= 20240201 && *v == 0));
                    pad.padstack.back_solder_mask_margin = pad.padstack.solder_mask_margin;
                }
                "solder_paste_margin" => {
                    let value = self.closing(|p| p.parse_board_units("local solder paste margin value"))?;
                    pad.padstack.solder_paste_margin = Some(value).filter(|v| !(self.required_version <= 20240201 && *v == 0));
                    pad.padstack.back_solder_paste_margin = pad.padstack.solder_paste_margin;
                }
                "solder_paste_margin_ratio" => {
                    let value = self.closing(|p| p.parse_double("local solder paste margin ratio value"))?;
                    pad.padstack.solder_paste_margin_ratio = Some(value).filter(|v| !(self.required_version <= 20240201 && *v == 0.0));
                    pad.padstack.back_solder_paste_margin_ratio = pad.padstack.solder_paste_margin_ratio;
                }
                "clearance" => {
                    let value = self.closing(|p| p.parse_board_units("local clearance value"))?;
                    let keep = !(self.required_version <= 20240201 && value == 0);
                    pad.padstack.copper_layer_mut(F_CU).clearance = Some(value).filter(|_| keep);
                }
                "teardrops" => {
                    let mut td = pad.teardrop;
                    self.parse_teardrop_parameters(&mut td)?;
                    pad.teardrop = td;
                }
                "zone_connect" => pad.padstack.copper_layer_mut(F_CU).zone_connection = Some(self.closing(|p| p.parse_int("zone connection value"))?),
                "thermal_width" | "thermal_bridge_width" => pad.padstack.copper_layer_mut(F_CU).thermal_spoke_width = Some(self.closing(|p| p.parse_board_units(&token))?),
                "thermal_bridge_angle" => thermal_angle_override = Some(EdaAngle(self.closing(|p| p.parse_double("thermal spoke angle"))?)),
                "thermal_gap" => pad.padstack.copper_layer_mut(F_CU).thermal_gap = Some(self.closing(|p| p.parse_board_units("thermal relief gap value"))?),
                "roundrect_rratio" | "chamfer_ratio" | "chamfer" => self.parse_pad_corner(pad.padstack.copper_layer_mut(F_CU), &token)?,
                "property" => loop {
                    if self.next()? == Tok::Right {
                        break;
                    }
                    pad.property = match self.lx.text() {
                        "pad_prop_bga" => PadProp::Bga,
                        "pad_prop_fiducial_glob" => PadProp::FiducialGlbl,
                        "pad_prop_fiducial_loc" => PadProp::FiducialLocal,
                        "pad_prop_testpoint" => PadProp::Testpoint,
                        "pad_prop_castellated" => PadProp::Castellated,
                        "pad_prop_heatsink" => PadProp::Heatsink,
                        "pad_prop_mechanical" => PadProp::Mechanical,
                        "pad_prop_pressfit" => PadProp::Pressfit,
                        "none" => PadProp::None,
                        _ => pad.property,
                    };
                },
                "options" => self.parse_pad_option(&mut pad)?,
                "padstack" => self.parse_padstack(&mut pad)?,
                "primitives" => {
                    let primitives = self.parse_primitives()?;
                    pad.padstack.copper_layer_mut(F_CU).custom_shapes.extend(primitives);
                }
                "remove_unused_layers" => {
                    let remove = self.parse_maybe_absent_bool(true)?;
                    pad.padstack.set_remove_unconnected(remove);
                }
                "keep_end_layers" => {
                    let keep = self.parse_maybe_absent_bool(true)?;
                    pad.padstack.set_keep_start_end(keep);
                }
                "tenting" => {
                    let (front, back) = self.parse_front_back_opt_bool(true)?;
                    pad.padstack.front_mask = front;
                    pad.padstack.back_mask = back;
                }
                "zone_layer_connections" => {
                    for layer in pad.padstack.layer_set.and(Lset::all_cu()).seq() {
                        pad.zone_layer_overrides.insert(layer, ZoneLayerOverride::ForceNoZoneConnection);
                    }
                    while self.next()? != Tok::Right {
                        let layer = self.layer_indices.get(self.lx.text()).copied().unwrap_or(RESCUE);
                        if !layer.is_copper() {
                            return Err(self.lx.expecting("copper layer name"));
                        }
                        pad.zone_layer_overrides.insert(layer, ZoneLayerOverride::ForceFlashed);
                    }
                }
                "locked" => {
                    self.parse_maybe_absent_bool(true)?;
                }
                "tstamp" | "uuid" => pad.uuid = self.parse_uuid()?,
                "front_post_machining" => {
                    let mut props = pad.padstack.front_post_machining;
                    self.parse_post_machining(&mut props)?;
                    pad.padstack.front_post_machining = props;
                }
                "back_post_machining" => {
                    let mut props = pad.padstack.back_post_machining;
                    self.parse_post_machining(&mut props)?;
                    pad.padstack.back_post_machining = props;
                }
                _ => return Err(self.lx.expecting("at, locked, drill, layers, net, die_length, roundrect_rratio, solder_mask_margin, solder_paste_margin, solder_paste_margin_ratio, uuid, clearance, tstamp, primitives, remove_unused_layers, keep_end_layers, pinfunction, pintype, zone_connect, thermal_width, thermal_gap, padstack, teardrops, front_post_machining, or back_post_machining")),
            }
        }

        if !found_net {
            let net_count = self.board.as_ref().map(|b| b.nets.len()).unwrap_or(1);
            pad.set_net_code(0, net_count);
        }
        let angle = match thermal_angle_override {
            Some(angle) => angle,
            None => {
                let shape = &pad.padstack.copper_layer(F_CU).shape;
                if shape.shape == PadShape::Circle {
                    ANGLE_45
                } else if shape.shape == PadShape::Custom && shape.anchor_shape == PadShape::Circle {
                    if self.required_version <= 20211014 { ANGLE_90 } else { ANGLE_45 }
                } else {
                    ANGLE_90
                }
            }
        };
        pad.padstack.copper_layer_mut(F_CU).thermal_spoke_angle = Some(angle);
        if !pad.can_have_number() {
            pad.number.clear();
        }
        let size = pad.size(F_CU);
        if size.x <= 0 || size.y <= 0 {
            pad.padstack.copper_layer_mut(F_CU).shape.size = V2 { x: mm_to_iu(0.001), y: mm_to_iu(0.001) };
        }
        Ok(pad)
    }

    fn parse_pad_option(&mut self, pad: &mut Pad) -> Result<()> {
        while self.next_list()? {
            if self.is("anchor") {
                self.next()?;
                let anchor = match self.lx.text() {
                    "circle" => PadShape::Circle,
                    "rect" => PadShape::Rectangle,
                    _ => return Err(self.lx.expecting("circle or rect")),
                };
                pad.padstack.copper_layer_mut(F_CU).shape.anchor_shape = anchor;
                self.need_right()?;
            } else if self.is("clearance") {
                self.next()?;
                pad.padstack.custom_shape_in_zone_convexhull = match self.lx.text() {
                    "outline" => false,
                    "convexhull" => true,
                    _ => return Err(self.lx.expecting("outline or convexhull")),
                };
                self.need_right()?;
            } else {
                return Err(self.lx.expecting("anchor or clearance"));
            }
        }
        Ok(())
    }

    fn parse_pad_corner(&mut self, props: &mut CopperLayerProps, token: &str) -> Result<()> {
        let shape = &mut props.shape;
        let chamfered = match token {
            "roundrect_rratio" => {
                shape.round_rect_radius_ratio = self.closing(|p| p.parse_double("roundrect radius ratio"))?.clamp(0.0, 0.5);
                false
            }
            "chamfer_ratio" => {
                shape.chamfered_rect_ratio = self.closing(|p| p.parse_double("chamfer ratio"))?;
                shape.chamfered_rect_ratio > 0.0
            }
            _ => {
                shape.chamfered_rect_positions = self.parse_chamfer_positions()?;
                shape.chamfered_rect_positions != 0
            }
        };
        if chamfered {
            shape.shape = PadShape::ChamferedRect;
        }
        Ok(())
    }

    fn parse_padstack(&mut self, pad: &mut Pad) -> Result<()> {
        while self.next_list()? {
            if self.is("mode") {
                self.next()?;
                pad.padstack.mode = match self.lx.text() {
                    "front_inner_back" => PadstackMode::FrontInnerBack,
                    "custom" => PadstackMode::Custom,
                    _ => return Err(self.lx.expecting("front_inner_back or custom")),
                };
                self.need_right()?;
            } else if self.is("layer") {
                self.next()?;
                let layer = if self.lx.text() == "Inner" {
                    if pad.padstack.mode != PadstackMode::FrontInnerBack {
                        return Err(self.lx.error("Invalid padstack layer"));
                    }
                    INNER_LAYERS
                } else {
                    self.layer_indices.get(self.lx.text()).copied().unwrap_or(RESCUE)
                };
                if !layer.is_copper() {
                    return Err(self.lx.error(format!("Invalid padstack layer '{}'", self.lx.text())));
                }
                {
                    let props = pad.padstack.copper_layer_mut(layer);
                    props.shape.offset = V2::default();
                    props.shape.trapezoid_delta_size = V2::default();
                }
                self.parse_padstack_layer(pad, layer)?;
            } else {
                return Err(self.lx.expecting("mode or layer"));
            }
        }
        Ok(())
    }

    fn parse_padstack_layer(&mut self, pad: &mut Pad, layer: PcbLayerId) -> Result<()> {
        while self.next_list()? {
            let token = self.keyword();
            match token.as_str() {
                "shape" => {
                    self.next()?;
                    let shape = parse_pad_shape(self.lx.text()).ok_or_else(|| self.lx.expecting("circle, rectangle, roundrect, oval, trapezoid or custom"))?;
                    pad.padstack.copper_layer_mut(layer).shape.shape = shape;
                    self.need_right()?;
                }
                "size" => {
                    let size = self.parse_xy_values()?;
                    pad.padstack.copper_layer_mut(layer).shape.size = V2 { x: size.x.max(0), y: size.y.max(0) };
                    self.need_right()?;
                }
                "offset" => pad.padstack.copper_layer_mut(layer).shape.offset = self.closing(Self::parse_xy_values)?,
                "rect_delta" => pad.padstack.copper_layer_mut(layer).shape.trapezoid_delta_size = self.closing(Self::parse_xy_values)?,
                "roundrect_rratio" | "chamfer_ratio" | "chamfer" => self.parse_pad_corner(pad.padstack.copper_layer_mut(layer), &token)?,
                "thermal_bridge_width" => pad.padstack.copper_layer_mut(layer).thermal_spoke_width = Some(self.closing(|p| p.parse_board_units("thermal relief spoke width"))?),
                "thermal_gap" => pad.padstack.copper_layer_mut(layer).thermal_gap = Some(self.closing(|p| p.parse_board_units("thermal relief gap value"))?),
                "thermal_bridge_angle" => {
                    let angle = EdaAngle(self.parse_double("thermal spoke angle")?);
                    pad.padstack.copper_layer_mut(F_CU).thermal_spoke_angle = Some(angle);
                    self.need_right()?;
                }
                "zone_connect" => {
                    let value = self.parse_int("zone connection value")?;
                    pad.padstack.copper_layer_mut(layer).zone_connection = (-1..=4).contains(&value).then_some(value);
                    self.need_right()?;
                }
                "clearance" => pad.padstack.copper_layer_mut(layer).clearance = Some(self.closing(|p| p.parse_board_units("local clearance value"))?),
                "tenting" => {
                    let (front, back) = self.parse_front_back_opt_bool(true)?;
                    pad.padstack.front_mask = front;
                    pad.padstack.back_mask = back;
                }
                "options" => {
                    while self.next_list()? {
                        if self.is("anchor") {
                            self.next()?;
                            let anchor = match self.lx.text() {
                                "circle" => Some(PadShape::Circle),
                                "rect" => Some(PadShape::Rectangle),
                                _ => None,
                            };
                            if let Some(anchor) = anchor {
                                pad.padstack.copper_layer_mut(layer).shape.anchor_shape = anchor;
                            }
                            self.need_right()?;
                        } else if self.is("clearance") {
                            self.next()?;
                            self.need_right()?;
                        } else {
                            while self.next()? != Tok::Right {}
                        }
                    }
                }
                "primitives" => {
                    let primitives = self.parse_primitives()?;
                    pad.padstack.copper_layer_mut(layer).custom_shapes.extend(primitives);
                }
                _ => continue,
            }
        }
        Ok(())
    }
}

fn shape_name(shape: PadShape) -> &'static str {
    match shape {
        PadShape::Circle => "circle",
        PadShape::Rectangle => "rect",
        PadShape::Oval => "oval",
        PadShape::Trapezoid => "trapezoid",
        PadShape::ChamferedRect | PadShape::RoundRect => "roundrect",
        PadShape::Custom => "custom",
    }
}

fn anchor_name(shape: PadShape) -> &'static str {
    if shape == PadShape::Rectangle { "rect" } else { "circle" }
}

impl Out<'_> {
    fn format_corner_properties(&mut self, props: &ShapeProps) {
        if matches!(props.shape, PadShape::RoundRect | PadShape::ChamferedRect) {
            self.print(&format!("(roundrect_rratio {})", format_double2str(props.round_rect_radius_ratio)));
        }
        if props.shape == PadShape::ChamferedRect {
            self.print(&format!("(chamfer_ratio {})", format_double2str(props.chamfered_rect_ratio)));
            self.print("(chamfer");
            for (bit, name) in [
                (RECT_CHAMFER_TOP_LEFT, " top_left"),
                (RECT_CHAMFER_TOP_RIGHT, " top_right"),
                (RECT_CHAMFER_BOTTOM_LEFT, " bottom_left"),
                (RECT_CHAMFER_BOTTOM_RIGHT, " bottom_right"),
            ] {
                if props.chamfered_rect_positions & bit != 0 {
                    self.print(name);
                }
            }
            self.print(")");
        }
    }

    fn format_primitives(&mut self, primitives: &[Primitive]) {
        self.print("(primitives");
        for primitive in primitives {
            let s = &primitive.shape.base;
            match s.shape {
                ShapeType::Segment => {
                    let name = if primitive.proxy { "gr_vector" } else { "gr_line" };
                    self.print(&format!("({name} (start {}) (end {})", xy(s.start), xy(s.end)));
                }
                ShapeType::Rectangle => {
                    if primitive.proxy {
                        self.print(&format!("(gr_bbox (start {}) (end {})", xy(s.start), xy(s.end)));
                    } else {
                        self.print(&format!("(gr_rect (start {}) (end {})", xy(s.start), xy(s.end)));
                        if s.corner_radius > 0 {
                            self.print(&format!(" (radius {})", iu(s.corner_radius)));
                        }
                    }
                }
                ShapeType::Arc => self.print(&format!("(gr_arc (start {}) (mid {}) (end {})", xy(s.start), xy(s.arc_mid()), xy(s.end))),
                ShapeType::Circle => self.print(&format!("(gr_circle (center {}) (end {})", xy(s.start), xy(s.end))),
                ShapeType::Bezier => self.print(&format!(
                    "(gr_curve (pts (xy {}) (xy {}) (xy {}) (xy {}))",
                    xy(s.start),
                    xy(s.bezier_c1),
                    xy(s.bezier_c2),
                    xy(s.end)
                )),
                ShapeType::Ellipse | ShapeType::EllipseArc => continue,
                ShapeType::Poly => {
                    if s.is_poly_shape_valid() {
                        self.print("(gr_poly");
                        self.format_poly_pts(&s.poly[0][0], None);
                    }
                }
            }
            if !primitive.proxy {
                self.print(&format!("(width {})", iu(s.stroke.width)));
            }
            if matches!(s.shape, ShapeType::Poly | ShapeType::Rectangle | ShapeType::Circle) {
                self.format_bool("fill", s.fill == FillType::FilledShape);
            }
            self.print(")");
        }
        self.print(")");
    }

    fn format_pad_layer(&mut self, pad: &Pad, layer: PcbLayerId) {
        let props = pad.padstack.copper_layer(layer);
        self.print(&format!("(shape {})", shape_name(props.shape.shape)));
        self.print(&format!("(size {})", xy(props.shape.size)));
        let delta = props.shape.trapezoid_delta_size;
        if delta != V2::default() {
            self.print(&format!("(rect_delta {})", xy(delta)));
        }
        if props.shape.offset != V2::default() {
            self.print(&format!("(offset {})", xy(props.shape.offset)));
        }
        self.format_corner_properties(&props.shape);
        if props.shape.shape == PadShape::Custom {
            self.print("(options");
            self.print(&format!("(anchor {})", anchor_name(props.shape.anchor_shape)));
            self.print(")");
            self.format_primitives(&props.custom_shapes);
        }
        let angle = pad.padstack.thermal_spoke_angle(layer);
        if angle != default_spoke_angle(&props.shape) {
            self.print(&format!("(thermal_bridge_angle {})", format_angle(angle.0)));
        }
        if let Some(gap) = props.thermal_gap {
            self.print(&format!("(thermal_gap {})", iu(gap)));
        }
        if let Some(width) = props.thermal_spoke_width {
            self.print(&format!("(thermal_bridge_width {})", iu(width)));
        }
        if let Some(clearance) = props.clearance {
            self.print(&format!("(clearance {})", iu(clearance)));
        }
        if let Some(zc) = props.zone_connection {
            self.print(&format!("(zone_connect {zc})"));
        }
    }

    pub fn format_pad(&mut self, pad: &Pad, frame: Option<&FpFrame>, board_cu_stack: Option<&[PcbLayerId]>) {
        let ps = &pad.padstack;
        let all = ps.copper_layer(F_CU);
        let kind = match pad.attribute {
            PadAttrib::Pth => "thru_hole",
            PadAttrib::Smd => "smd",
            PadAttrib::Conn => "connect",
            PadAttrib::Npth => "np_thru_hole",
        };
        let property = match pad.property {
            PadProp::None => None,
            PadProp::Bga => Some("pad_prop_bga"),
            PadProp::FiducialGlbl => Some("pad_prop_fiducial_glob"),
            PadProp::FiducialLocal => Some("pad_prop_fiducial_loc"),
            PadProp::Testpoint => Some("pad_prop_testpoint"),
            PadProp::Heatsink => Some("pad_prop_heatsink"),
            PadProp::Castellated => Some("pad_prop_castellated"),
            PadProp::Mechanical => Some("pad_prop_mechanical"),
            PadProp::Pressfit => Some("pad_prop_pressfit"),
        };
        self.print(&format!("(pad {} {kind} {}", quote(&pad.number), shape_name(all.shape.shape)));
        let angle = if ps.orientation.is_zero() { String::new() } else { format_angle(ps.orientation.0) };
        self.print(&format!("(at {} {angle})", xy(pad.fp_relative_position(frame))));
        self.print(&format!("(size {})", xy(all.shape.size)));
        if all.shape.trapezoid_delta_size != V2::default() {
            self.print(&format!("(rect_delta {})", xy(all.shape.trapezoid_delta_size)));
        }
        let drill = ps.drill.size;
        let shape_offset = all.shape.offset;
        let force_offset = ps.unique_layers().iter().any(|l| ps.copper_layer(*l).shape.offset != shape_offset);
        if drill.x > 0 || drill.y > 0 || shape_offset != V2::default() || force_offset {
            self.print("(drill");
            if ps.drill.shape == DrillShape::Oblong {
                self.print(" oval");
            }
            if drill.x > 0 {
                self.print(&format!(" {}", iu(drill.x)));
            }
            if drill.y > 0 && drill.x != drill.y {
                self.print(&format!(" {}", iu(drill.y)));
            }
            if shape_offset != V2::default() || force_offset {
                self.print(&format!("(offset {})", xy(shape_offset)));
            }
            self.print(")");
        }
        self.format_extra_drilling(ps);
        if let Some(property) = property {
            self.print(&format!("(property {property})"));
        }
        self.format_layers(ps.layer_set, false, false);
        if pad.attribute == PadAttrib::Pth {
            self.format_bool("remove_unused_layers", ps.remove_unconnected());
            if ps.remove_unconnected() {
                self.format_bool("keep_end_layers", ps.keep_start_end());
                if let Some(stack) = board_cu_stack {
                    self.print("(zone_layer_connections");
                    for layer in stack {
                        if pad.zone_layer_overrides.get(*layer) == Some(ZoneLayerOverride::ForceFlashed) {
                            self.print(&format!(" {}", quote(&layer.name())));
                        }
                    }
                    self.print(")");
                }
            }
        }
        self.format_corner_properties(&all.shape);
        if self.ctl & CTL_OMIT_PAD_NETS == 0 {
            if pad.net > 0 {
                let name = quote(self.net_name(pad.net));
                self.print(&format!("(net {name})"));
            }
            if !pad.pin_function.is_empty() {
                self.print(&format!("(pinfunction {})", quote(&pad.pin_function)));
            }
            if !pad.pin_type.is_empty() {
                self.print(&format!("(pintype {})", quote(&pad.pin_type)));
            }
        }
        if pad.pad_to_die_length != 0 {
            self.print(&format!("(die_length {})", iu(pad.pad_to_die_length)));
        }
        if pad.pad_to_die_delay != 0 {
            self.print(&format!("(die_delay {})", iu(pad.pad_to_die_delay)));
        }
        if let Some(v) = ps.solder_mask_margin {
            self.print(&format!("(solder_mask_margin {})", iu(v)));
        }
        if let Some(v) = ps.solder_paste_margin {
            self.print(&format!("(solder_paste_margin {})", iu(v)));
        }
        if let Some(v) = ps.solder_paste_margin_ratio {
            self.print(&format!("(solder_paste_margin_ratio {})", format_double2str(v)));
        }
        if let Some(v) = all.clearance {
            self.print(&format!("(clearance {})", iu(v)));
        }
        if let Some(zc) = all.zone_connection.filter(|zc| *zc != ZONE_CONNECTION_INHERITED) {
            self.print(&format!("(zone_connect {zc})"));
        }
        if let Some(v) = all.thermal_spoke_width {
            self.print(&format!("(thermal_bridge_width {})", iu(v)));
        }
        let spoke_angle = ps.thermal_spoke_angle(F_CU);
        if spoke_angle != default_spoke_angle(&all.shape) {
            self.print(&format!("(thermal_bridge_angle {})", format_angle(spoke_angle.0)));
        }
        if let Some(v) = all.thermal_gap {
            self.print(&format!("(thermal_gap {})", iu(v)));
        }
        if all.shape.shape == PadShape::Custom {
            self.print("(options");
            self.print(if ps.custom_shape_in_zone_convexhull { "(clearance convexhull)" } else { "(clearance outline)" });
            self.print(&format!("(anchor {})", anchor_name(all.shape.anchor_shape)));
            self.print(")");
            self.format_primitives(&all.custom_shapes);
        }
        if pad.teardrop != Teardrop::default() {
            self.format_teardrop_parameters(&pad.teardrop);
        }
        if ps.front_mask.is_some() || ps.back_mask.is_some() {
            self.print(" (tenting ");
            self.format_opt_bool("front", ps.front_mask);
            self.format_opt_bool("back", ps.back_mask);
            self.print(")");
        }
        self.format_uuid(&pad.uuid);
        match ps.mode {
            PadstackMode::Normal => {}
            PadstackMode::FrontInnerBack => {
                self.print("(padstack (mode front_inner_back)");
                self.print("(layer \"Inner\"");
                self.format_pad_layer(pad, INNER_LAYERS);
                self.print(")");
                self.print("(layer \"B.Cu\"");
                self.format_pad_layer(pad, B_CU);
                self.print(")");
                self.print(")");
            }
            PadstackMode::Custom => {
                self.print("(padstack (mode custom)");
                let count = self.copper_layer_count.unwrap_or(MAX_CU_LAYERS);
                for layer in copper_stack(count) {
                    if layer == F_CU {
                        continue;
                    }
                    self.print(&format!("(layer {}", quote(&layer.name())));
                    self.format_pad_layer(pad, layer);
                    self.print(")");
                }
                self.print(")");
            }
        }
        self.print(")");
    }
}
