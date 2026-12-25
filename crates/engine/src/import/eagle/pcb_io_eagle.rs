// Port of KiCad 10.0.8 pcbnew/pcb_io/eagle/pcb_io_eagle.cpp: board loading, layers, plain items, classes, and signals,
// and DIALOG_MAP_LAYERS::OnAutoMatchLayersClicked of pcbnew/dialogs/dialog_map_layers.cpp.

use std::collections::BTreeMap;

use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::trigo::calc_arc_mid;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::libeval::units::{EdaDataType, EdaUnits, PCB_IU_SCALE};
use crate::pcb::board::Board;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::dimension::{DimUnits, Dimension, DimensionKind};
use crate::pcb::footprint::{Footprint, LibId};
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::net_settings::NetSettings;
use crate::pcb::netclass::{NetClass, DEFAULT};
use crate::pcb::polyline::{arc_to_segment_count, LineChain};
use crate::pcb::shape::{FillType, LineStyle, Shape, ShapeType, Stroke, ARC_HIGH_DEF};
use crate::pcb::text::{FieldId, Text};
use crate::pcb::track::{BoardTrack, Track, Via, ViaType};
use crate::pcb::trigo::{rotate_point, EdaAngle, ANGLE_0, ANGLE_360};
use crate::pcb::units::{ki_round, mils_to_iu, mm_to_iu};
use crate::pcb::zone::{HatchStyle, IslandRemovalMode, Zone, ZoneConnection, ZoneFillMode};
use crate::properties::units::string_from_value;

pub(super) use crate::import::common::board::line_thickness;

use super::parser::*;
use super::pcb_io_eagle_load::text_size;
use super::pcb_io_eagle_elements::*;
use super::xml::XmlNode;
use super::super::common::wx_log::WxLog;
use super::xpath::Xpath;

pub(super) const UNSELECTED_LAYER: PcbLayerId = PcbLayerId(-2);
const ZONE_THICKNESS_MIN_VALUE_MM: f64 = 0.025;

#[derive(Debug, Clone)]
pub(super) struct Erules {
    pub ps_elongation_long: i32,
    pub ps_elongation_offset: i32,
    pub mv_stop_frame: f64,
    pub mv_cream_frame: f64,
    pub ml_min_stop_frame: i32,
    pub ml_max_stop_frame: i32,
    pub ml_min_cream_frame: i32,
    pub ml_max_cream_frame: i32,
    pub ps_top: i32,
    pub ps_bottom: i32,
    pub ps_first: i32,
    pub sr_roundness: f64,
    pub sr_min_roundness: i32,
    pub sr_max_roundness: i32,
    pub rv_pad_top: f64,
    pub rl_min_pad_top: f64,
    pub rl_max_pad_top: f64,
    pub rl_min_pad_inner: f64,
    pub rl_max_pad_inner: f64,
    pub rl_min_pad_bottom: f64,
    pub rl_max_pad_bottom: f64,
    pub rv_via_outer: f64,
    pub rl_min_via_outer: f64,
    pub rl_max_via_outer: f64,
    pub md_wire_wire: f64,
}

impl Default for Erules {
    fn default() -> Erules {
        Erules {
            ps_elongation_long: 100,
            ps_elongation_offset: 0,
            mv_stop_frame: 1.0,
            mv_cream_frame: 0.0,
            ml_min_stop_frame: mils_to_iu(4.0),
            ml_max_stop_frame: mils_to_iu(4.0),
            ml_min_cream_frame: 0,
            ml_max_cream_frame: 0,
            ps_top: PAD_UNDEF,
            ps_bottom: PAD_UNDEF,
            ps_first: PAD_UNDEF,
            sr_roundness: 0.0,
            sr_min_roundness: 0,
            sr_max_roundness: 0,
            rv_pad_top: 0.25,
            rl_min_pad_top: f64::from(mils_to_iu(10.0)),
            rl_max_pad_top: f64::from(mils_to_iu(20.0)),
            rl_min_pad_inner: 0.0,
            rl_max_pad_inner: 0.0,
            rl_min_pad_bottom: 0.0,
            rl_max_pad_bottom: 0.0,
            rv_via_outer: 0.25,
            rl_min_via_outer: f64::from(mils_to_iu(10.0)),
            rl_max_via_outer: f64::from(mils_to_iu(20.0)),
            md_wire_wire: 0.0,
        }
    }
}

fn parse_eagle(distance: &str) -> Result<i32> {
    let unit = if distance.contains("mil") { EagleUnit::Mil } else { EagleUnit::Mm };
    Ok(Ecoord::parse(distance, unit)?.to_pcb_units())
}

impl Erules {
    fn parse(&mut self, rules: &XmlNode) -> Result<()> {
        let double = |value: &str, target: &mut f64| {
            if let Some(v) = to_c_double(value) {
                *target = v;
            }
        };
        for child in rules.children.iter().filter(|c| c.name == "param") {
            let value = child.attr("value");
            match child.attr("name") {
                "psElongationLong" => self.ps_elongation_long = atoi(value),
                "psElongationOffset" => self.ps_elongation_offset = atoi(value),
                "mvStopFrame" => double(value, &mut self.mv_stop_frame),
                "mvCreamFrame" => double(value, &mut self.mv_cream_frame),
                "mlMinStopFrame" => self.ml_min_stop_frame = parse_eagle(value)?,
                "mlMaxStopFrame" => self.ml_max_stop_frame = parse_eagle(value)?,
                "mlMinCreamFrame" => self.ml_min_cream_frame = parse_eagle(value)?,
                "mlMaxCreamFrame" => self.ml_max_cream_frame = parse_eagle(value)?,
                "srRoundness" => double(value, &mut self.sr_roundness),
                "srMinRoundness" => self.sr_min_roundness = parse_eagle(value)?,
                "srMaxRoundness" => self.sr_max_roundness = parse_eagle(value)?,
                "psTop" => self.ps_top = atoi(value),
                "psBottom" => self.ps_bottom = atoi(value),
                "psFirst" => self.ps_first = atoi(value),
                "rvPadTop" => double(value, &mut self.rv_pad_top),
                "rlMinPadTop" => self.rl_min_pad_top = f64::from(parse_eagle(value)?),
                "rlMaxPadTop" => self.rl_max_pad_top = f64::from(parse_eagle(value)?),
                "rlMinPadInner" => self.rl_min_pad_inner = f64::from(parse_eagle(value)?),
                "rlMaxPadInner" => self.rl_max_pad_inner = f64::from(parse_eagle(value)?),
                "rlMinPadBottom" => self.rl_min_pad_bottom = f64::from(parse_eagle(value)?),
                "rlMaxPadBottom" => self.rl_max_pad_bottom = f64::from(parse_eagle(value)?),
                "rvViaOuter" => double(value, &mut self.rv_via_outer),
                "rlMinViaOuter" => self.rl_min_via_outer = f64::from(parse_eagle(value)?),
                "rlMaxViaOuter" => self.rl_max_via_outer = f64::from(parse_eagle(value)?),
                "mdWireWire" => self.md_wire_wire = f64::from(parse_eagle(value)?),
                _ => {}
            }
        }
        Ok(())
    }
}

pub(super) fn eagle_clamp<T: PartialOrd>(min: T, value: T, max: T) -> T {
    let ret = if value < min { min } else { value };
    if max < ret { max } else { ret }
}

pub(super) fn make_key(first: &str, second: &str) -> String {
    format!("{first}\u{2}{second}")
}

pub struct PcbIoEagle {
    pub(super) cu_map: [i32; 17],
    pub(super) eagle_layers: BTreeMap<i32, Elayer>,
    pub(super) eagle_layers_ids: BTreeMap<String, i32>,
    pub(super) layer_map: BTreeMap<String, PcbLayerId>,
    pub(super) class_map: BTreeMap<String, String>,
    pub(super) net_settings: NetSettings,
    pub(super) min_trace: i32,
    pub(super) min_hole: i32,
    pub(super) min_via: i32,
    pub(super) min_annulus: i32,
    pub(super) custom_rules: String,
    pub(super) rules: Erules,
    pub(super) hole_count: i32,
    pub(super) pads_to_nets: BTreeMap<String, i32>,
    pub(super) templates: BTreeMap<String, Footprint>,
    pub(super) board: Board,
    pub(super) xpath: Xpath,
    pub(super) library_cache: bool,
    pub(super) auto_match_layers: bool,
    pub(super) kept_layers: Option<std::cell::RefCell<BTreeMap<i32, PcbLayerId>>>,
    pub(super) log: WxLog,
    pub(super) file_name: String,
}

impl PcbIoEagle {
    pub(super) fn new() -> PcbIoEagle {
        PcbIoEagle {
            cu_map: [-1; 17],
            eagle_layers: BTreeMap::new(),
            eagle_layers_ids: BTreeMap::new(),
            layer_map: BTreeMap::new(),
            class_map: BTreeMap::new(),
            net_settings: NetSettings::default(),
            min_trace: 0,
            min_hole: 0,
            min_via: 0,
            min_annulus: 0,
            custom_rules: String::new(),
            rules: Erules::default(),
            hole_count: 0,
            pads_to_nets: BTreeMap::new(),
            templates: BTreeMap::new(),
            board: Board::default(),
            xpath: Xpath::default(),
            library_cache: false,
            auto_match_layers: false,
            kept_layers: None,
            log: WxLog::default(),
            file_name: String::new(),
        }
    }

    pub(super) fn kicad_x(x: Ecoord) -> i32 {
        x.to_pcb_units()
    }

    pub(super) fn kicad_y(y: Ecoord) -> i32 {
        -y.to_pcb_units()
    }

    pub(super) fn point(x: Ecoord, y: Ecoord) -> V2 {
        V2 { x: Self::kicad_x(x), y: Self::kicad_y(y) }
    }

    pub(super) fn kicad_fontsize(d: Ecoord, thickness: i32) -> V2 {
        let kz = d.to_pcb_units();
        V2 { x: kz - thickness, y: kz - thickness }
    }

    pub(super) fn kicad_layer(&self, eagle_layer: i32) -> PcbLayerId {
        self.noted(eagle_layer, self.layer_map.get(self.eagle_layer_name(eagle_layer)).copied().unwrap_or(UNDEFINED_LAYER))
    }

    pub(super) fn eagle_layer_name(&self, layer: i32) -> &str {
        self.eagle_layers.get(&layer).map_or("unknown", |l| l.name.as_str())
    }

    fn eagle_layer_id(&self, name: &str) -> i32 {
        self.eagle_layers_ids.get(name).copied().unwrap_or(-1)
    }

    pub(super) fn log_unmapped(&mut self, item: &str, layer: i32) {
        let text = format!("Ignoring a {item} since Eagle layer '{}' ({layer}) was not mapped", self.eagle_layer_name(layer));
        self.log.message(&text);
    }

    fn log_skipped_polygon(&mut self, layer: i32, reason: &str) {
        let text = format!("Skipping a polygon on layer '{}' ({layer}): {reason}", self.eagle_layer_name(layer));
        self.log.message(&text);
    }

    pub(super) fn load_layer_defs(&mut self, layers: Option<&XmlNode>) -> Result<()> {
        let Some(layers) = layers else { return Ok(()) };
        let mut cu = Vec::new();
        self.eagle_layers.clear();
        self.eagle_layers_ids.clear();
        for node in &layers.children {
            let elayer = Elayer::parse(node)?;
            self.eagle_layers.entry(elayer.number).or_insert_with(|| elayer.clone());
            self.eagle_layers_ids.entry(elayer.name.clone()).or_insert(elayer.number);
            if (1..=16).contains(&elayer.number) && elayer.active != Some(false) {
                cu.push(elayer);
            }
        }
        let count = cu.len();
        for (index, layer) in cu.iter().enumerate() {
            self.cu_map[layer.number as usize] = if index == 0 {
                F_CU.0
            } else if index == count - 1 {
                B_CU.0
            } else {
                board_layer_from_legacy_id(index as i32).0
            };
        }
        if !self.library_cache {
            set_copper_layer_count(&mut self.board, count as i32);
        }
        Ok(())
    }

    pub(super) fn default_kicad_layer(&self, eagle_layer: i32, is_library_cache: bool) -> PcbLayerId {
        use super::parser::layer::*;
        if (1..17).contains(&eagle_layer) {
            return PcbLayerId(self.cu_map[eagle_layer as usize]);
        }
        match eagle_layer {
            DIMENSION => EDGE_CUTS,
            TPLACE | TNAMES => F_SILKS,
            BPLACE | BNAMES => B_SILKS,
            TVALUES | TDOCU => F_FAB,
            BVALUES | BDOCU => B_FAB,
            TSTOP | TFINISH => F_MASK,
            BSTOP | BFINISH => B_MASK,
            TCREAM => F_PASTE,
            BCREAM => B_PASTE,
            TGLUE => F_ADHES,
            BGLUE => B_ADHES,
            DOCUMENT | REFERENCELC | REFERENCELS => CMTS_USER,
            USERLAYER1 => ECO1_USER,
            USERLAYER2 => ECO2_USER,
            USERDRAWINGS | UNROUTED => DWGS_USER,
            USERMARGIN => MARGIN,
            USER1..=USER9 => PcbLayerId(USER_1.0 + 2 * (eagle_layer - USER1)),
            TKEEPOUT => F_CRTYD,
            BKEEPOUT => B_CRTYD,
            _ if is_library_cache => UNDEFINED_LAYER,
            _ => UNSELECTED_LAYER,
        }
    }

    pub(super) fn map_eagle_layers_to_kicad(&mut self, is_library_cache: bool) {
        let mut map = BTreeMap::new();
        for layer in self.eagle_layers.values() {
            if self.default_kicad_layer(layer.number, is_library_cache) == UNDEFINED_LAYER {
                continue;
            }
            let id = self.default_kicad_layer(self.eagle_layer_id(&layer.name), false);
            map.entry(layer.name.clone()).or_insert(id);
        }
        self.keep_layers(&mut map);
        if self.auto_match_layers {
            map.retain(|_, id| *id != UNSELECTED_LAYER && *id != UNDEFINED_LAYER);
        }
        self.layer_map = map;
    }

    pub(super) fn minimum_copper_layer_count(&self) -> i32 {
        let mut min = 2;
        for layer in self.layer_map.values() {
            if !layer.is_copper() || *layer == F_CU || *layer == B_CU {
                continue;
            }
            let ordinal = copper_layer_to_ordinal(*layer);
            if ordinal + 2 > min {
                min = ordinal + 2;
            }
        }
        if min % 2 != 0 {
            min += 1;
        }
        min
    }

    pub(super) fn set_keepout_settings_to_zone(&self, zone: &mut Zone, layer: i32) {
        use super::parser::layer::{BRESTRICT, TRESTRICT, VRESTRICT};
        zone.is_rule_area = true;
        if layer == TRESTRICT || layer == BRESTRICT {
            (zone.do_not_allow_vias, zone.do_not_allow_tracks, zone.do_not_allow_zone_fills) = (true, true, true);
            (zone.do_not_allow_pads, zone.do_not_allow_footprints) = (true, false);
            zone.set_layer_set(Lset::of(&[if layer == TRESTRICT { F_CU } else { B_CU }]));
        } else if layer == VRESTRICT {
            (zone.do_not_allow_vias, zone.do_not_allow_tracks, zone.do_not_allow_zone_fills) = (true, false, false);
            (zone.do_not_allow_pads, zone.do_not_allow_footprints) = (false, false);
            zone.set_layer_set(Lset::all_cu());
        } else {
            (zone.do_not_allow_vias, zone.do_not_allow_tracks, zone.do_not_allow_zone_fills) = (false, false, true);
            (zone.do_not_allow_pads, zone.do_not_allow_footprints) = (false, false);
            let kicad = self.kicad_layer(layer);
            zone.set_layer_set(if kicad.0 >= 0 { Lset::of(&[kicad]) } else { Lset::EMPTY });
        }
    }

    pub(super) fn load_all_sections(&mut self, doc: &XmlNode) -> Result<()> {
        let drawing = doc.mapped_child("drawing");
        let board = drawing.and_then(|d| d.mapped_child("board"));
        let board_child = |name: &str| board.and_then(|b| b.mapped_child(name));
        self.xpath.push("eagle.drawing", "");
        self.xpath.push("board", "");
        if let Some(rules) = board_child("designrules") {
            self.xpath.push("designrules", "");
            self.rules.parse(rules)?;
            self.xpath.pop();
        }
        self.xpath.pop();
        self.xpath.push("layers", "");
        self.load_layer_defs(drawing.and_then(|d| d.mapped_child("layers")))?;
        self.map_eagle_layers_to_kicad(false);
        self.xpath.pop();
        self.xpath.push("board", "");
        self.load_plain(board_child("plain"))?;
        self.load_classes(board_child("classes"))?;
        self.load_signals(board_child("signals"))?;
        self.load_libraries(board_child("libraries"))?;
        self.load_elements(board_child("elements"))?;
        self.xpath.pop();
        self.xpath.pop();
        Ok(())
    }

    fn load_libraries(&mut self, libraries: Option<&XmlNode>) -> Result<()> {
        let Some(libraries) = libraries else { return Ok(()) };
        self.xpath.push("libraries.library", "name");
        for library in &libraries.children {
            let name = library.attr("name").to_string();
            self.xpath.value(&name);
            self.load_library(library, Some(&name))?;
        }
        self.xpath.pop();
        Ok(())
    }

    fn load_plain(&mut self, plain: Option<&XmlNode>) -> Result<()> {
        use super::parser::layer::{BRESTRICT, TRESTRICT, VRESTRICT};
        let Some(plain) = plain else { return Ok(()) };
        self.xpath.push("plain", "");
        for gr in &plain.children {
            let segment = xpath_segment(&gr.name, &["wire", "text", "circle", "rectangle", "hole", "polygon"]);
            if let Some(segment) = segment {
                self.xpath.push(segment, "");
            }
            match gr.name.as_str() {
                "wire" => {
                    let w = Ewire::parse(gr)?;
                    let layer = self.kicad_layer(w.layer);
                    let start = Self::point(w.x1, w.y1);
                    let end = Self::point(w.x2, w.y2);
                    if layer != UNDEFINED_LAYER {
                        let mut width = w.width.to_pcb_units();
                        if width <= 0 {
                            width = line_thickness(layer);
                        }
                        let mut shape = Shape::new(ShapeType::Segment);
                        match w.curve {
                            None => {
                                shape.base.start = start;
                                shape.base.end = end;
                            }
                            Some(curve) => {
                                shape.base.shape = ShapeType::Arc;
                                shape.base.arc_center = convert_arc_center(start, end, curve).map_err(EagleError::Io)?;
                                shape.base.start = start;
                                shape.base.set_arc_angle_and_end(-EdaAngle(curve), true);
                            }
                        }
                        shape.set_layer(layer);
                        shape.base.stroke = Stroke::new(width, LineStyle::Solid);
                        self.board.drawings.push(Drawing::Shape(shape));
                    }
                }
                "text" => {
                    let t = Etext::parse(gr)?;
                    let layer = self.kicad_layer(t.layer);
                    if layer != UNDEFINED_LAYER {
                        let mut text = Text::new_on_board();
                        text.layer = layer;
                        text.base.text = interpret_text(&t.text);
                        let ratio = t.ratio.unwrap_or(8.0);
                        let thickness = ki_round(f64::from(t.size.to_pcb_units()) * ratio / 100.0);
                        text.base.stroke_width = thickness;
                        text.base.set_text_size(Self::kicad_fontsize(t.size, thickness));
                        text.base.keep_upright = false;
                        text.base.pos = Self::point(t.x, t.y);
                        let rot = t.rot.unwrap_or_default();
                        eagle_pcb_text_to_kicad_alignment(
                            &mut text,
                            t.align.unwrap_or(BOTTOM_LEFT),
                            rot.degrees,
                            rot.mirror,
                            rot.spin,
                            0.0,
                            false,
                            false,
                        );
                        self.board.drawings.push(Drawing::Text(Box::new(text)));
                    }
                }
                "circle" => {
                    let c = Ecircle::parse(gr)?;
                    let width = c.width.to_pcb_units();
                    let radius = c.radius.to_pcb_units();
                    if c.layer == TRESTRICT || c.layer == BRESTRICT || c.layer == VRESTRICT {
                        let mut zone = Zone::new();
                        self.set_keepout_settings_to_zone(&mut zone, c.layer);
                        append_circle_zone(&mut zone, Self::point(c.x, c.y), radius, width);
                        set_border_display_style(&mut zone, HatchStyle::DiagonalEdge);
                        self.board.zones.push(zone.into());
                    } else {
                        let layer = self.kicad_layer(c.layer);
                        if layer != UNDEFINED_LAYER {
                            let mut shape = Shape::new(ShapeType::Circle);
                            shape.base.fill = FillType::NoFill;
                            shape.set_layer(layer);
                            shape.base.start = Self::point(c.x, c.y);
                            shape.base.end = V2 { x: Self::kicad_x(c.x) + radius, y: Self::kicad_y(c.y) };
                            shape.base.stroke = Stroke::new(width, LineStyle::Solid);
                            self.board.drawings.push(Drawing::Shape(shape));
                        }
                    }
                }
                "rectangle" => {
                    let r = Erect::parse(gr)?;
                    let layer = self.kicad_layer(r.layer);
                    if layer != UNDEFINED_LAYER {
                        let mut zone = Zone::new();
                        set_zone_layer(&mut zone, layer);
                        zone.net = 0;
                        append_rect_corners(&mut zone, &r);
                        if let Some(rot) = r.rot {
                            rotate_zone(&mut zone, rect_center(&r), EdaAngle(rot.degrees));
                        }
                        set_border_display_style(&mut zone, HatchStyle::DiagonalEdge);
                        self.board.zones.push(zone.into());
                    }
                }
                "hole" => {
                    let mut footprint = Footprint::new();
                    let hole_count = self.hole_count;
                    self.hole_count += 1;
                    set_field_text(&mut footprint, FieldId::Reference, &format!("UNK_HOLE_{hole_count}"));
                    field_mut(&mut footprint, FieldId::Reference).text.base.visible = false;
                    footprint.fpid = LibId { library: String::new(), item: format!("dummyfp{hole_count}") };
                    self.package_hole(&mut footprint, gr, true)?;
                    self.board.footprints.push(footprint.into());
                }
                "polygon" => {
                    if let Some(zone) = self.load_polygon(gr)? {
                        self.board.zones.push(zone.into());
                    }
                }
                "dimension" => {
                    let d = Edimension::parse(gr)?;
                    self.load_dimension(&d);
                }
                _ => {}
            }
            if segment.is_some() {
                self.xpath.pop();
            }
        }
        self.xpath.pop();
        Ok(())
    }

    fn load_dimension(&mut self, d: &Edimension) {
        let layer = self.kicad_layer(d.layer);
        let mut pt1 = Self::point(d.x1, d.y1);
        let mut pt2 = Self::point(d.x2, d.y2);
        let pt3 = Self::point(d.x3, d.y3);
        let mut text_size = text_size(layer);
        let mut text_thickness = line_thickness(layer);
        if let Some(size) = d.textsize {
            text_thickness = ki_round(f64::from(size.to_pcb_units()) * 8.0 / 100.0);
            text_size = Self::kicad_fontsize(size, text_thickness);
        }
        if layer == UNDEFINED_LAYER {
            return;
        }
        let kind = d.dimension_type.as_deref();
        let mut dimension = match kind {
            Some("angle") => return,
            Some("radius") => Dimension::new(DimensionKind::Radial { leader_length: 0 }),
            Some("leader") => Dimension::new(DimensionKind::Leader { text_border: 0 }),
            _ => Dimension::new(DimensionKind::Aligned { height: 0, extension_height: 0 }),
        };
        if kind == Some("horizontal") {
            let y = (pt1.y + pt2.y) / 2;
            (pt1.y, pt2.y) = (y, y);
        } else if kind == Some("vertical") {
            let x = (pt1.x + pt2.x) / 2;
            (pt1.x, pt2.x) = (x, x);
        }
        dimension.text.layer = layer;
        dimension.precision = 2;
        dimension.start = pt1;
        dimension.end = pt2;
        if matches!(kind, Some("radius" | "leader")) {
            dimension.text.base.pos = pt3;
        }
        dimension.text.base.set_text_size(text_size);
        dimension.update();
        dimension.text.base.stroke_width = text_thickness;
        dimension.update();
        if kind == Some("leader") {
            dimension.override_text = Some(String::new());
        }
        dimension.line_thickness = line_thickness(layer);
        if kind != Some("leader") {
            (dimension.auto_units, dimension.units) = (false, DimUnits::Mm);
        }
        if let DimensionKind::Aligned { height, .. } = &mut dimension.kind {
            *height = if (pt1.x - pt2.x).abs() < 50000 {
                let offset = pt3.x - pt1.x;
                if pt1.y > pt2.y { offset } else { -offset }
            } else if (pt1.y - pt2.y).abs() < 50000 {
                let offset = pt3.y - pt1.y;
                if pt1.x > pt2.x { -offset } else { offset }
            } else {
                let dx = f64::from(pt3.x - pt1.x);
                let dy = f64::from(pt3.y - pt1.y);
                let offset = ki_round((dx * dx + dy * dy).sqrt());
                if pt1.y > pt2.y { offset } else { -offset }
            };
        }
        self.board.drawings.push(Drawing::Dimension(Box::new(dimension)));
    }

    fn load_polygon(&mut self, node: &XmlNode) -> Result<Option<Zone>> {
        use super::parser::layer::{BRESTRICT, TRESTRICT, VRESTRICT};
        let p = Epolygon::parse(node)?;
        let layer = self.kicad_layer(p.layer);
        let keepout = p.layer == TRESTRICT || p.layer == BRESTRICT || p.layer == VRESTRICT;
        if layer == UNDEFINED_LAYER {
            self.log_unmapped("polygon", p.layer);
            return Ok(None);
        }
        let mut zone = Zone::new();
        if !keepout {
            set_zone_layer(&mut zone, layer);
        } else {
            self.set_keepout_settings_to_zone(&mut zone, p.layer);
        }
        zone.island_removal_mode = if p.orphans == Some(true) { IslandRemovalMode::Never } else { IslandRemovalMode::Always };
        if p.vertices.len() < 3 {
            self.log_skipped_polygon(p.layer, "less than 3 vertices");
            return Ok(None);
        }
        let mut polygon = ShapePolySet::new();
        polygon.new_outline();
        let mut vertices = p.vertices.clone();
        vertices.push(vertices[0].clone());
        for i in 0..vertices.len() - 1 {
            let v1 = &vertices[i];
            let (x1, y1) = (Self::kicad_x(v1.x), Self::kicad_y(v1.y));
            polygon.append_xy(x1, y1, -1, -1, false);
            if let Some(curve) = v1.curve {
                let v2 = &vertices[i + 1];
                let end = Self::point(v2.x, v2.y);
                let center = convert_arc_center(V2 { x: x1, y: y1 }, end, curve).map_err(EagleError::Io)?;
                let angle = curve.to_radians();
                let end_angle = f64::from(end.y - center.y).atan2(f64::from(end.x - center.x));
                let radius = (f64::from(center.x - x1).powi(2) + f64::from(center.y - y1).powi(2)).sqrt();
                let seg_count = arc_to_segment_count(ki_round(radius), ARC_HIGH_DEF, EdaAngle(curve));
                let delta = angle / f64::from(seg_count);
                let mut a = end_angle + angle;
                while (a - end_angle).abs() > delta.abs() {
                    polygon.append_xy(ki_round(radius * a.cos()) + center.x, ki_round(radius * a.sin()) + center.y, -1, -1, false);
                    a -= delta;
                }
            }
        }
        if p.width.to_pcb_units() > 0 {
            polygon.inflate(p.width.to_pcb_units() / 2, CornerStrategy::AllowAcuteCorners, ARC_HIGH_DEF, true);
        }
        if polygon.outline_count() != 1 {
            self.log_skipped_polygon(p.layer, "outline count is not 1");
            return Ok(None);
        }
        add_zone_polygon(&mut zone, polygon.coutline(0));
        if p.pour == POUR_CUTOUT {
            zone.is_rule_area = true;
            (zone.do_not_allow_vias, zone.do_not_allow_tracks, zone.do_not_allow_pads) = (false, false, false);
            (zone.do_not_allow_footprints, zone.do_not_allow_zone_fills) = (false, true);
            zone.hatch_style = HatchStyle::NoHatch;
        } else if p.pour == POUR_HATCH {
            let spacing = p.spacing.map_or(mils_to_iu(50.0), Ecoord::to_pcb_units);
            zone.fill_mode = ZoneFillMode::HatchPattern;
            zone.hatch_thickness = p.width.to_pcb_units();
            zone.hatch_gap = spacing - p.width.to_pcb_units();
            zone.hatch_orientation = 0.0;
        }
        zone.min_thickness = ((ZONE_THICKNESS_MIN_VALUE_MM * 1_000_000.0) as i32).max(p.width.to_pcb_units() / 2);
        zone.clearance = p.isolate.map_or(1, Ecoord::to_pcb_units);
        let thermals = p.thermals != Some(false);
        zone.pad_connection = if thermals { ZoneConnection::Thermal } else { ZoneConnection::Full };
        if thermals {
            zone.thermal_gap = p.width.to_pcb_units() + 50000;
            zone.thermal_spoke_width = p.width.to_pcb_units() + 50000;
        }
        let rank = p.rank.map_or(POLYGON_MAX_PRIORITY, |r| POLYGON_MAX_PRIORITY - r);
        zone.priority = rank as u32;
        Ok(Some(zone))
    }

    fn load_classes(&mut self, classes: Option<&XmlNode>) -> Result<()> {
        let Some(classes) = classes else { return Ok(()) };
        self.xpath.push("classes.class", "number");
        let mut eclasses = Vec::new();
        for node in &classes.children {
            let eclass = Eclass::parse(node)?;
            let name = if eclass.name.eq_ignore_ascii_case("default") { DEFAULT.to_string() } else { eclass.name.clone() };
            if name != DEFAULT {
                self.net_settings.net_classes.insert(name.clone(), NetClass::new(&name, true));
            }
            let netclass = self.net_class_mut(&name);
            netclass.track_width.set(i32::MAX, &name);
            netclass.via_diameter.set(i32::MAX, &name);
            netclass.via_drill.set(i32::MAX, &name);
            if let Some(clearance) = eclass.clearance_map.get("0") {
                netclass.clearance.set(clearance.to_pcb_units(), &name);
            }
            self.class_map.insert(eclass.number.clone(), name);
            eclasses.push(eclass);
        }
        self.custom_rules = "(version 1)".to_string();
        for eclass in &eclasses {
            for (class_name, pt) in &eclass.clearance_map {
                if class_name == "0" {
                    continue;
                }
                if let Some(other) = self.class_map.get(class_name) {
                    let value = string_from_value(
                        &PCB_IU_SCALE,
                        EdaUnits::Mm,
                        f64::from(pt.to_pcb_units()),
                        false,
                        EdaDataType::Distance,
                    );
                    self.custom_rules.push_str(&format!(
                        "\n(rule \"class {}:{class_name}\"\n  (condition \"A.NetClass == '{}' && B.NetClass == '{other}'\")\n  (constraint clearance (min {value}mm)))\n",
                        eclass.number, eclass.name
                    ));
                }
            }
        }
        self.xpath.pop();
        Ok(())
    }

    pub(super) fn take_design_settings(&mut self) {
        let defaults = BoardDesignSettings::from_board(&self.board);
        let legacy = &mut self.board.legacy;
        if self.min_trace < defaults.track_min_width {
            legacy.track_min_width = Some(self.min_trace);
        }
        if self.min_via < defaults.vias_min_size {
            legacy.vias_min_size = Some(self.min_via);
        }
        if self.min_hole < defaults.min_through_drill {
            legacy.min_through_drill = Some(self.min_hole);
        }
        if self.min_annulus < defaults.vias_min_annular_width {
            legacy.vias_min_annular_width = Some(self.min_annulus);
        }
        let mut min_clearance = defaults.min_clearance;
        if self.rules.md_wire_wire != 0.0 {
            min_clearance = ki_round(self.rules.md_wire_wire);
            legacy.min_clearance = Some(min_clearance);
        }
        self.finish_net_classes(min_clearance);
        self.board.legacy.loaded_net_settings = Some(self.net_settings.loaded());
        self.board.legacy.design_settings_loaded = true;
    }

    pub(super) fn net_class_mut(&mut self, name: &str) -> &mut NetClass {
        if name == DEFAULT {
            &mut self.net_settings.default_net_class
        } else {
            self.net_settings.net_classes.get_mut(name).expect("a class of the class map is in the net settings")
        }
    }

    pub(super) fn finish_net_classes(&mut self, min_clearance: i32) {
        let defaults = NetClass::new("dummy", true);
        let finish = |netclass: &mut NetClass| {
            let name = netclass.name();
            if !netclass.clearance.has() {
                netclass.clearance.set(min_clearance, &name);
            }
            if netclass.track_width.value == Some(i32::MAX) {
                netclass.track_width.set(defaults.track_width.get(), &name);
            }
            if netclass.via_diameter.value == Some(i32::MAX) {
                netclass.via_diameter.set(defaults.via_diameter.get(), &name);
            }
            if netclass.via_drill.value == Some(i32::MAX) {
                netclass.via_drill.set(defaults.via_drill.get(), &name);
            }
        };
        finish(&mut self.net_settings.default_net_class);
        self.net_settings.net_classes.values_mut().for_each(finish);
    }

    fn load_signals(&mut self, signals: Option<&XmlNode>) -> Result<()> {
        let Some(signals) = signals else { return Ok(()) };
        self.xpath.push("signals.signal", "name");
        let mut net_code = 1;
        for net in &signals.children {
            let mut saw_pad = false;
            let mut zones = Vec::new();
            let net_name = escape_name(net.attr("name"));
            let mut net_class = None;
            if net.has_attribute("class") && let Some(class_name) = self.class_map.get(net.attr("class")).cloned() {
                self.net_settings.set_netclass_pattern_assignment(&net_name, &class_name);
                net_class = Some(class_name);
            }
            self.xpath.value(&net_name);
            self.board.nets.push(net_name);
            for item in &net.children {
                let segment = xpath_segment(&item.name, &["wire", "via", "contactref", "polygon"]);
                if let Some(segment) = segment {
                    self.xpath.push(segment, "");
                }
                match item.name.as_str() {
                    "wire" => {
                        let w = Ewire::parse(item)?;
                        let layer = self.kicad_layer(w.layer);
                        if layer.is_copper() {
                            let start = Self::point(w.x1, w.y1);
                            let end = Self::point(w.x2, w.y2);
                            let width = w.width.to_pcb_units();
                            self.min_trace = self.min_trace.min(width);
                            if let Some(class_name) = &net_class {
                                let netclass = self.net_class_mut(class_name);
                                if width < netclass.track_width.get() {
                                    netclass.track_width.set(width, class_name);
                                }
                            }
                            let mid = match w.curve {
                                Some(curve) => {
                                    let center = convert_arc_center(start, end, curve).map_err(EagleError::Io)?;
                                    let radius = (f64::from(center.x - start.x).powi(2) + f64::from(center.y - start.y).powi(2)).sqrt();
                                    let mut mid = calc_arc_mid(start, end, center, true);
                                    let mut other = calc_arc_mid(start, end, center, false);
                                    let norm = |p: V2| (f64::from(p.x - center.x).powi(2) + f64::from(p.y - center.y).powi(2)).sqrt();
                                    if (norm(mid) - radius).abs() > (norm(other) - radius).abs() {
                                        std::mem::swap(&mut mid, &mut other);
                                    }
                                    Some(mid)
                                }
                                None => None,
                            };
                            self.board.tracks.push(BoardTrack::Track(Track {
                                start,
                                mid,
                                end,
                                width,
                                layer,
                                has_solder_mask: false,
                                local_solder_mask_margin: None,
                                net: net_code,
                                locked: false,
                                uuid: Kiid::random(),
                            }));
                        }
                    }
                    "via" => {
                        let mut v = Evia::parse(item)?;
                        if v.layer_front_most > v.layer_back_most {
                            std::mem::swap(&mut v.layer_front_most, &mut v.layer_back_most);
                        }
                        let front = self.kicad_layer(v.layer_front_most);
                        let back = self.kicad_layer(v.layer_back_most);
                        if front.is_copper() && back.is_copper() && front != back {
                            let (via, kidiam) = self.make_via(&v, front, back, net_code);
                            let drillz = v.drill.to_pcb_units();
                            self.min_via = self.min_via.min(kidiam);
                            self.min_hole = self.min_hole.min(drillz);
                            self.min_annulus = self.min_annulus.min((kidiam - drillz) / 2);
                            if let Some(class_name) = &net_class {
                                let netclass = self.net_class_mut(class_name);
                                if kidiam < netclass.via_diameter.get() {
                                    netclass.via_diameter.set(kidiam, class_name);
                                }
                                if drillz < netclass.via_drill.get() {
                                    netclass.via_drill.set(drillz, class_name);
                                }
                            }
                            self.board.tracks.push(BoardTrack::Via(via));
                        }
                    }
                    "contactref" => {
                        let key = make_key(item.attr("element"), item.attr("pad"));
                        self.pads_to_nets.insert(key, net_code);
                        saw_pad = true;
                    }
                    "polygon" => {
                        if let Some(mut zone) = self.load_polygon(item)? {
                            if !zone.is_rule_area {
                                zone.net = net_code;
                            }
                            self.board.zones.push(zone.into());
                            zones.push(self.board.zones.len() - 1);
                        }
                    }
                    _ => {}
                }
                if segment.is_some() {
                    self.xpath.pop();
                }
            }
            if !zones.is_empty() && !saw_pad {
                for index in zones {
                    self.board.zones[index].net = 0;
                }
            }
            net_code += 1;
        }
        self.xpath.pop();
        Ok(())
    }

    fn make_via(&self, v: &Evia, front: PcbLayerId, back: PcbLayerId, net_code: i32) -> (Via, i32) {
        let rules = &self.rules;
        let drillz = v.drill.to_pcb_units();
        let mut via = Via::new();
        let kidiam = match v.diam {
            Some(diam) => diam.to_pcb_units(),
            None => {
                let annulus = eagle_clamp(rules.rl_min_via_outer, f64::from(drillz) * rules.rv_via_outer, rules.rl_max_via_outer);
                ki_round(f64::from(drillz) + 2.0 * annulus)
            }
        };
        via.padstack.set_size(V2 { x: kidiam, y: kidiam }, F_CU);
        via.padstack.drill.size = V2 { x: drillz, y: drillz };
        let via_width = via.padstack.copper_layer(F_CU).shape.size.x;
        if v.diam.is_none() || via_width <= drillz {
            let annular = f64::from(via_width - drillz) / 2.0;
            let clamped = eagle_clamp(rules.rl_min_via_outer, annular, rules.rl_max_via_outer);
            let width = (f64::from(drillz) + 2.0 * clamped) as i32;
            via.padstack.set_size(V2 { x: width, y: width }, F_CU);
        }
        via.via_type = if front == F_CU && back == B_CU {
            ViaType::Through
        } else if front == F_CU || back == B_CU {
            ViaType::Blind
        } else {
            ViaType::Buried
        };
        via.padstack.drill.start = front;
        via.padstack.drill.end = back;
        via.pos = Self::point(v.x, v.y);
        via.net = net_code;
        (via, kidiam)
    }
}

fn xpath_segment(name: &str, pushed: &[&'static str]) -> Option<&'static str> {
    pushed.iter().copied().find(|segment| *segment == name)
}

fn board_layer_from_legacy_id(legacy: i32) -> PcbLayerId {
    PcbLayerId(IN1_CU.0 + 2 * (legacy - 1))
}

fn copper_layer_to_ordinal(layer: PcbLayerId) -> i32 {
    match layer {
        F_CU => 0,
        B_CU => i32::MAX,
        _ => (layer.0 - IN1_CU.0) / 2 + 1,
    }
}

pub(super) fn set_zone_layer(zone: &mut Zone, layer: PcbLayerId) {
    if layer.0 >= 0 {
        zone.set_layer_set(Lset::of(&[layer]));
    }
}

pub(super) fn set_border_display_style(zone: &mut Zone, style: HatchStyle) {
    zone.hatch_style = style;
    zone.hatch_pitch = mm_to_iu(0.5);
}

pub(super) fn rotate_zone(zone: &mut Zone, centre: V2, angle: EdaAngle) {
    for chain in &mut zone.outline {
        chain.rotate(angle, centre);
    }
}

pub(super) fn append_corner(zone: &mut Zone, position: V2, hole: i32) {
    if zone.outline.is_empty() {
        let mut chain = LineChain::default();
        chain.set_closed(true);
        zone.outline.push(chain);
    }
    let index = if hole < 0 { 0 } else { zone.outline.len() - 1 };
    zone.outline[index].append(position);
}

pub(super) fn new_hole(zone: &mut Zone) {
    let mut chain = LineChain::default();
    chain.set_closed(true);
    zone.outline.push(chain);
}

pub(super) fn pcb_chain(chain: &ShapeLineChain) -> LineChain {
    LineChain {
        points: chain.cpoints().to_vec(),
        shapes: crate::geom::point_shapes::PointShapes::plain(chain.cpoints().len()),
        arcs: Vec::new(),
        closed: chain.is_closed(),
    }
}

pub(super) fn add_zone_polygon(zone: &mut Zone, chain: &ShapeLineChain) {
    zone.outline.push(pcb_chain(chain));
}

pub(super) fn append_rect_corners(zone: &mut Zone, r: &Erect) {
    let p = PcbIoEagle::point;
    append_corner(zone, p(r.x1, r.y1), -1);
    append_corner(zone, p(r.x2, r.y1), -1);
    append_corner(zone, p(r.x2, r.y2), -1);
    append_corner(zone, p(r.x1, r.y2), -1);
}

pub(super) fn rect_center(r: &Erect) -> V2 {
    let (x1, x2) = (PcbIoEagle::kicad_x(r.x1), PcbIoEagle::kicad_x(r.x2));
    let (y1, y2) = (PcbIoEagle::kicad_y(r.y1), PcbIoEagle::kicad_y(r.y2));
    V2 { x: (x1 + x2) / 2, y: (y1 + y2) / 2 }
}

pub(super) fn set_copper_layer_count(board: &mut Board, count: i32) {
    board.copper_layer_count = count;
    board.enabled_layers = board.enabled_layers.without(Lset::all_cu());
    if count > 0 {
        board.enabled_layers = board.enabled_layers.or(Lset::all_cu_mask(count));
    }
}

pub(super) fn append_circle_zone(zone: &mut Zone, center: V2, radius: i32, width: i32) {
    let ring = |zone: &mut Zone, r: i32, hole: i32| {
        let segments = arc_to_segment_count(r, ARC_HIGH_DEF, ANGLE_360);
        let delta = 360.0 / f64::from(segments);
        let mut angle = ANGLE_0;
        while angle.degrees() < ANGLE_360.degrees() {
            append_corner(zone, center + rotate_point(V2 { x: r, y: 0 }, angle), hole);
            angle = EdaAngle(angle.degrees() + delta);
        }
    };
    ring(zone, radius + width / 2, -1);
    if width > 0 {
        new_hole(zone);
        ring(zone, radius - width / 2, 0);
    }
}

pub use super::pcb_io_eagle_load::{can_read_board, check_header, load_board, load_board_keeping_layers, load_board_with_templates};
