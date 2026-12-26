// Port of KiCad 10.0.8 pcbnew/zone.cpp and pcbnew/zone_settings.cpp (the fields a file holds), with parseZONE and parseZoneLayerProperty from pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr_parser.cpp and format( const ZONE* ) of pcb_io_kicad_sexpr.cpp.

use std::collections::{BTreeMap, BTreeSet};

use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::shape::ARC_HIGH_DEF;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::kiid::Kiid;

use super::layer::*;
use super::lexer::{Result, Tok};
use super::out::{iu, quote, xy, Out, CTL_OMIT_PAD_NETS};
use super::parser::Parser;
use super::polyline::LineChain;
use super::units::{format_double2str, mm_to_iu};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HatchStyle {
    NoHatch,
    DiagonalEdge,
    DiagonalFull,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoneConnection {
    Inherited = -1,
    None,
    Thermal,
    Full,
    ThtThermal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoneFillMode {
    Polygons,
    HatchPattern,
    CopperThieving,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThievingPattern {
    Dots,
    Squares,
    Hatch,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thieving {
    pub pattern: ThievingPattern,
    pub element_size: i32,
    pub gap: i32,
    pub line_width: i32,
    pub stagger: bool,
    pub orientation: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CornerSmoothing {
    None,
    Chamfer,
    Fillet,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IslandRemovalMode {
    Always,
    Never,
    Area,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacementSource {
    Sheetname,
    ComponentClass,
    GroupPlacement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TeardropType {
    None,
    Unspecified,
    ViaPad,
    TrackEnd,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ZoneFill {
    pub outlines: Vec<LineChain>,
    pub islands: BTreeSet<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Zone {
    pub net: i32,
    pub locked: bool,
    pub layers: Lset,
    pub uuid: Kiid,
    pub name: String,
    pub hatch_style: HatchStyle,
    pub hatch_pitch: i32,
    pub priority: u32,
    pub teardrop_type: TeardropType,
    pub t_junction: bool,
    pub pad_connection: ZoneConnection,
    pub clearance: i32,
    pub min_thickness: i32,
    pub is_rule_area: bool,
    pub do_not_allow_tracks: bool,
    pub do_not_allow_vias: bool,
    pub do_not_allow_pads: bool,
    pub do_not_allow_zone_fills: bool,
    pub do_not_allow_footprints: bool,
    pub placement_enabled: bool,
    pub placement_source_type: PlacementSource,
    pub placement_source: String,
    pub is_filled: bool,
    pub fill_mode: ZoneFillMode,
    pub thieving: Thieving,
    pub thermal_gap: i32,
    pub thermal_spoke_width: i32,
    pub corner_smoothing: CornerSmoothing,
    pub corner_radius: i32,
    pub island_removal_mode: IslandRemovalMode,
    pub min_island_area: i64,
    pub hatch_thickness: i32,
    pub hatch_gap: i32,
    pub hatch_orientation: f64,
    pub hatch_smoothing_level: i32,
    pub hatch_smoothing_value: f64,
    pub hatch_border_algorithm: i32,
    pub hatch_hole_min_area: f64,
    pub layer_properties: BTreeMap<PcbLayerId, Option<V2>>,
    pub outline: Vec<LineChain>,
    pub fills: BTreeMap<PcbLayerId, ZoneFill>,
}

impl Zone {
    pub fn un_fill(&mut self) {
        for fill in self.fills.values_mut() {
            *fill = ZoneFill::default();
        }
        self.is_filled = false;
    }

    pub fn new() -> Zone {
        let min_thickness = mm_to_iu(0.25);
        Zone {
            net: 0,
            locked: false,
            layers: Lset::EMPTY,
            uuid: Kiid::random(),
            name: String::new(),
            hatch_style: HatchStyle::DiagonalEdge,
            hatch_pitch: mm_to_iu(0.5),
            priority: 0,
            teardrop_type: TeardropType::None,
            t_junction: false,
            pad_connection: ZoneConnection::Thermal,
            clearance: mm_to_iu(0.5),
            min_thickness,
            is_rule_area: false,
            do_not_allow_tracks: true,
            do_not_allow_vias: true,
            do_not_allow_pads: true,
            do_not_allow_zone_fills: false,
            do_not_allow_footprints: false,
            placement_enabled: false,
            placement_source_type: PlacementSource::Sheetname,
            placement_source: String::new(),
            is_filled: false,
            fill_mode: ZoneFillMode::Polygons,
            thieving: Thieving { pattern: ThievingPattern::Dots, element_size: mm_to_iu(0.5), gap: mm_to_iu(1.0), line_width: min_thickness.max(mm_to_iu(0.3)), stagger: false, orientation: 0.0 },
            thermal_gap: mm_to_iu(0.5),
            thermal_spoke_width: mm_to_iu(0.5),
            corner_smoothing: CornerSmoothing::None,
            corner_radius: 0,
            island_removal_mode: IslandRemovalMode::Always,
            min_island_area: 10_000_000_000_000,
            hatch_thickness: (min_thickness * 4).max(mm_to_iu(1.0)),
            hatch_gap: (min_thickness * 6).max(mm_to_iu(1.5)),
            hatch_orientation: 0.0,
            hatch_smoothing_level: 0,
            hatch_smoothing_value: 0.1,
            hatch_border_algorithm: 1,
            hatch_hole_min_area: 0.15,
            layer_properties: BTreeMap::new(),
            outline: Vec::new(),
            fills: BTreeMap::new(),
        }
    }

    pub fn is_on_copper_layer(&self) -> bool {
        self.layers.and(Lset::all_cu()).any()
    }

    pub fn first_layer(&self) -> PcbLayerId {
        let ui = self.layers.cu_stack().into_iter().chain(self.layers.tech_and_user_ui_order()).next();
        ui.unwrap_or_else(|| self.layers.first())
    }

    pub(crate) fn make_thieving(&mut self) {
        self.fill_mode = ZoneFillMode::CopperThieving;
        self.net = 0;
        self.pad_connection = ZoneConnection::None;
        self.set_layer_set(Lset::of(&[self.first_layer()]));
    }

    pub fn set_layer_set(&mut self, layers: Lset) {
        if !layers.any() {
            return;
        }
        if self.layers != layers {
            for fill in self.fills.values_mut() {
                fill.islands.clear();
            }
            self.layer_properties.retain(|layer, _| layers.contains(*layer));
        }
        self.layers = layers;
    }

    pub fn is_island(&self, layer: PcbLayerId, index: usize) -> bool {
        self.net < 1 || self.fills.get(&layer).is_some_and(|fill| fill.islands.contains(&index))
    }

    pub fn total_vertices(&self) -> usize {
        self.outline.iter().map(LineChain::point_count).sum()
    }

    pub fn has_keepout_parameters_set(&self) -> bool {
        self.do_not_allow_tracks || self.do_not_allow_vias || self.do_not_allow_pads || self.do_not_allow_footprints || self.do_not_allow_zone_fills
    }

    pub fn is_teardrop_area(&self) -> bool {
        self.teardrop_type != TeardropType::None
    }

    pub fn is_track_keepout(&self) -> bool {
        self.is_rule_area && self.do_not_allow_tracks && !self.is_teardrop_area()
    }
}

pub fn ptr_cmp_zones(a: &&Zone, b: &&Zone) -> bool {
    if a.layers != b.layers {
        return a.layers.seq().lt(b.layers.seq());
    }
    a.uuid < b.uuid
}

pub fn cmp_footprint_zones(a: &&Zone, b: &&Zone) -> bool {
    if a.priority != b.priority {
        return a.priority < b.priority;
    }
    if a.layers != b.layers {
        return a.layers.seq().lt(b.layers.seq());
    }
    if a.total_vertices() != b.total_vertices() {
        return a.total_vertices() < b.total_vertices();
    }
    let vertices = |zone: &Zone| zone.outline.iter().flat_map(|chain| chain.points.clone()).collect::<Vec<V2>>();
    for (pa, pb) in vertices(a).into_iter().zip(vertices(b)) {
        if pa.x != pb.x {
            return pa.x < pb.x;
        }
        if pa.y != pb.y {
            return pa.y < pb.y;
        }
    }
    a.uuid < b.uuid
}

fn inflate_legacy_fill(outlines: &[LineChain], radius: i32) -> Vec<LineChain> {
    let mut set = ShapePolySet::new();
    for chain in outlines {
        let outline = set.new_outline();
        for point in &chain.points {
            set.append(*point, outline, -1);
        }
    }
    set.inflate_with_linked_holes(radius, CornerStrategy::RoundAllCorners, ARC_HIGH_DEF / 2);
    (0..set.outline_count())
        .map(|index| {
            let mut chain = LineChain { closed: true, ..LineChain::default() };
            for point in set.coutline(index).cpoints() {
                chain.append(*point);
            }
            chain
        })
        .collect()
}

impl Parser<'_> {
    pub fn parse_zone_layer_property(&mut self, properties: &mut BTreeMap<PcbLayerId, Option<V2>>) -> Result<()> {
        let mut layer = UNDEFINED_LAYER;
        let mut hatching_offset = None;
        while self.next_list()? {
            if self.is("layer") {
                layer = self.parse_board_item_layer()?;
                self.need_right()?;
            } else if self.is("hatch_position") {
                hatching_offset = Some(self.parse_xy()?);
                self.need_right()?;
            } else {
                return Err(self.lx.unexpected());
            }
        }
        properties.entry(layer).or_insert(hatching_offset);
        Ok(())
    }

    fn parse_allowed(&mut self) -> Result<bool> {
        self.next()?;
        if !self.is("allowed") && !self.is("not_allowed") {
            return Err(self.lx.expecting("allowed or not_allowed"));
        }
        Ok(self.is("not_allowed"))
    }

    pub fn parse_zone(&mut self) -> Result<Zone> {
        let mut zone = Zone::new();
        let mut hatch_style = HatchStyle::NoHatch;
        let mut hatch_pitch = mm_to_iu(0.5);
        let mut legacy_net_name = String::new();
        let mut filled: BTreeMap<PcbLayerId, ZoneFill> = BTreeMap::new();
        let mut added_filled_polygons = false;
        let mut has_legacy_segments = false;
        let mut is_stroked_fill = self.required_version < 20250210;
        loop {
            let mut tok = self.next()?;
            if tok == Tok::Right {
                break;
            }
            if self.is("locked") {
                zone.locked = true;
                tok = self.next()?;
            }
            if tok == Tok::Left {
                self.next()?;
            }
            let key = self.keyword();
            match key.as_str() {
                "net" => {
                    let on_copper = zone.is_on_copper_layer();
                    zone.net = self.parse_net(on_copper)?.unwrap_or(-1);
                }
                "net_name" => legacy_net_name = self.closing(Self::parse_text)?,
                "layer" => {
                    let layer = self.parse_board_item_layer()?;
                    zone.set_layer_set(Lset::of(&[layer]));
                    self.need_right()?;
                }
                "layers" => {
                    let layers = self.parse_board_item_layers_as_mask()?;
                    zone.set_layer_set(layers);
                }
                "property" => self.parse_zone_layer_property(&mut zone.layer_properties)?,
                "tstamp" | "uuid" => zone.uuid = self.parse_uuid()?,
                "hatch" => {
                    self.next()?;
                    hatch_style = match self.lx.text() {
                        "none" => HatchStyle::NoHatch,
                        "edge" => HatchStyle::DiagonalEdge,
                        "full" => HatchStyle::DiagonalFull,
                        _ => return Err(self.lx.expecting("none, edge, or full")),
                    };
                    hatch_pitch = self.parse_board_units("hatch pitch")?;
                    self.need_right()?;
                }
                "priority" => zone.priority = self.closing(|p| p.parse_int("zone priority"))? as u32,
                "connect_pads" => {
                    while self.next()? != Tok::Right {
                        if self.lx.cur_tok() == Tok::Left {
                            self.next()?;
                        }
                        match self.lx.text() {
                            "yes" => zone.pad_connection = ZoneConnection::Full,
                            "no" => zone.pad_connection = ZoneConnection::None,
                            "thru_hole_only" => zone.pad_connection = ZoneConnection::ThtThermal,
                            "clearance" => zone.clearance = self.closing(|p| p.parse_board_units("zone clearance"))?,
                            _ => return Err(self.lx.expecting("yes, no, or clearance")),
                        }
                    }
                }
                "min_thickness" => zone.min_thickness = self.closing(|p| p.parse_board_units("min_thickness"))?,
                "filled_areas_thickness" => {
                    if !self.parse_bool()? {
                        is_stroked_fill = false;
                    }
                    self.need_right()?;
                }
                "fill" => self.parse_zone_fill(&mut zone)?,
                "placement" => {
                    zone.is_rule_area = true;
                    while self.next()? != Tok::Right {
                        if self.lx.cur_tok() == Tok::Left {
                            self.next()?;
                        }
                        let source = match self.lx.text() {
                            "sheetname" => Some(PlacementSource::Sheetname),
                            "component_class" => Some(PlacementSource::ComponentClass),
                            "group" => Some(PlacementSource::GroupPlacement),
                            "enabled" => {
                                self.next()?;
                                zone.placement_enabled = match self.lx.text() {
                                    "yes" => true,
                                    "no" => false,
                                    _ => return Err(self.lx.expecting("yes or no")),
                                };
                                None
                            }
                            _ => return Err(self.lx.expecting("enabled, sheetname, component_class, or group")),
                        };
                        if let Some(source) = source {
                            zone.placement_source_type = source;
                            self.lx.need_symbol()?;
                            zone.placement_source = self.text();
                        }
                        self.need_right()?;
                    }
                }
                "keepout" => {
                    zone.is_rule_area = true;
                    zone.do_not_allow_pads = false;
                    zone.do_not_allow_footprints = false;
                    while self.next()? != Tok::Right {
                        if self.lx.cur_tok() == Tok::Left {
                            self.next()?;
                        }
                        let rule = self.text();
                        let not_allowed = match rule.as_str() {
                            "tracks" | "vias" | "copperpour" | "pads" | "footprints" => self.parse_allowed()?,
                            _ => return Err(self.lx.expecting("tracks, vias or copperpour")),
                        };
                        match rule.as_str() {
                            "tracks" => zone.do_not_allow_tracks = not_allowed,
                            "vias" => zone.do_not_allow_vias = not_allowed,
                            "copperpour" => zone.do_not_allow_zone_fills = not_allowed,
                            "pads" => zone.do_not_allow_pads = not_allowed,
                            _ => zone.do_not_allow_footprints = not_allowed,
                        }
                        self.need_right()?;
                    }
                }
                "polygon" => {
                    let mut outline = LineChain::default();
                    self.need_keyword("pts")?;
                    while self.next()? != Tok::Right {
                        self.parse_outline_points(&mut outline)?;
                    }
                    self.need_right()?;
                    outline.set_closed(true);
                    if outline.point_count() > 0 {
                        zone.outline.push(outline);
                    }
                }
                "filled_polygon" => {
                    self.need_left()?;
                    self.next()?;
                    let layer = if self.is("layer") {
                        let layer = self.closing(Self::parse_board_item_layer)?;
                        if self.next()? != Tok::Left {
                            return Err(self.lx.expecting("("));
                        }
                        self.next()?;
                        layer
                    } else {
                        zone.first_layer()
                    };
                    let mut island = false;
                    if self.is("island") {
                        island = self.parse_maybe_absent_bool(true)?;
                        self.need_left()?;
                        self.next()?;
                    }
                    if !self.is("pts") {
                        return Err(self.lx.expecting("pts"));
                    }
                    let fill = filled.entry(layer).or_default();
                    let index = fill.outlines.len();
                    if island {
                        zone.fills.entry(layer).or_default().islands.insert(index);
                    }
                    let mut chain = LineChain { closed: true, ..LineChain::default() };
                    while self.next()? != Tok::Right {
                        self.parse_outline_points(&mut chain)?;
                    }
                    chain.points.shrink_to_fit();
                    chain.shapes.shrink_to_fit();
                    fill.outlines.push(chain);
                    self.need_right()?;
                    added_filled_polygons = true;
                }
                "fill_segments" => {
                    has_legacy_segments = true;
                    self.skip_current()?;
                }
                "name" => {
                    self.next()?;
                    zone.name = self.text();
                    self.need_right()?;
                }
                "attr" => self.parse_zone_attr(&mut zone)?,
                "locked" => zone.locked = self.closing(Self::parse_bool)?,
                _ => {
                    return Err(self.lx.expecting(
                        "net, layer/layers, tstamp, hatch, priority, connect_pads, min_thickness, fill, polygon, filled_polygon, fill_segments, attr, locked, uuid, or name",
                    ))
                }
            }
        }

        if zone.total_vertices() > 2 {
            if !zone.is_on_copper_layer() {
                zone.net = 0;
            }
            zone.hatch_style = hatch_style;
            zone.hatch_pitch = hatch_pitch.clamp(mm_to_iu(0.1), mm_to_iu(2.0));
        }
        if added_filled_polygons {
            if is_stroked_fill && !zone.is_rule_area && zone.min_thickness > 0 {
                for fill in filled.values_mut() {
                    fill.outlines = inflate_legacy_fill(&fill.outlines, zone.min_thickness / 2);
                }
            }
            for (layer, fill) in filled {
                zone.fills.entry(layer).or_default().outlines = fill.outlines;
            }
        } else if has_legacy_segments {
            return Err(self.lx.error("a legacy segment zone fill needs polygon booleans, which are not ported"));
        }
        if !(zone.is_on_copper_layer() && !zone.is_rule_area) {
            zone.net = 0;
        }
        if self.board.is_some() && !legacy_net_name.is_empty() && self.board_mut().net_name(zone.net) != legacy_net_name {
            let known = self.net_index.contains_key(&legacy_net_name);
            self.unsure |= !known && self.piece_nets.is_some();
            let code = self.find_or_add_net(&legacy_net_name);
            if !known {
                self.push_value_into_map(code, code);
            }
            zone.net = if zone.is_on_copper_layer() { code } else { 0 };
        }
        if zone.teardrop_type != TeardropType::None && self.required_version < 20230517 {
            if let Some(board) = self.board.as_mut() {
                board.legacy_teardrops = true;
            }
        }
        if zone.fill_mode == ZoneFillMode::CopperThieving {
            zone.net = 0;
            zone.set_layer_set(Lset::of(&[zone.first_layer()]));
        }
        Ok(zone)
    }

    fn parse_thieving(&mut self, thieving: &mut Thieving) -> Result<()> {
        while self.next()? != Tok::Right {
            if self.lx.cur_tok() == Tok::Left {
                self.next()?;
            }
            match self.keyword().as_str() {
                "type" => {
                    self.next()?;
                    thieving.pattern = match self.lx.text() {
                        "dots" => ThievingPattern::Dots,
                        "squares" => ThievingPattern::Squares,
                        "hatch" => ThievingPattern::Hatch,
                        _ => return Err(self.lx.expecting("dots, squares or hatch")),
                    };
                    self.need_right()?;
                }
                "size" => set_positive(&mut thieving.element_size, self.closing(|p| p.parse_board_units("size"))?),
                "gap" => set_positive(&mut thieving.gap, self.closing(|p| p.parse_board_units("gap"))?),
                "width" => set_positive(&mut thieving.line_width, self.closing(|p| p.parse_board_units("width"))?),
                "stagger" => thieving.stagger = self.closing(Self::parse_bool)?,
                "orientation" => thieving.orientation = self.closing(|p| p.parse_double("orientation"))?,
                _ => return Err(self.lx.expecting("type, size, gap, width, stagger or orientation")),
            }
        }
        Ok(())
    }

    fn parse_zone_fill(&mut self, zone: &mut Zone) -> Result<()> {
        while self.next()? != Tok::Right {
            if self.lx.cur_tok() == Tok::Left {
                self.next()?;
            }
            let key = self.keyword();
            match key.as_str() {
                "yes" => zone.is_filled = true,
                "mode" => {
                    self.next()?;
                    zone.fill_mode = match self.lx.text() {
                        "hatch" => ZoneFillMode::HatchPattern,
                        "segment" | "polygon" => ZoneFillMode::Polygons,
                        "thieving" => ZoneFillMode::CopperThieving,
                        _ => return Err(self.lx.expecting("segment, hatch, polygon or thieving")),
                    };
                    self.need_right()?;
                }
                "thieving" => self.parse_thieving(&mut zone.thieving)?,
                "hatch_thickness" => zone.hatch_thickness = self.closing(|p| p.parse_board_units("hatch_thickness"))?,
                "hatch_gap" => zone.hatch_gap = self.closing(|p| p.parse_board_units("hatch_gap"))?,
                "hatch_orientation" => zone.hatch_orientation = self.closing(|p| p.parse_double("hatch_orientation"))?,
                "hatch_smoothing_level" => zone.hatch_smoothing_level = self.closing(|p| p.parse_double("hatch_smoothing_level"))? as i32,
                "hatch_smoothing_value" => zone.hatch_smoothing_value = self.closing(|p| p.parse_double("hatch_smoothing_value"))?,
                "hatch_border_algorithm" => {
                    self.next()?;
                    zone.hatch_border_algorithm = match self.lx.text() {
                        "hatch_thickness" => 1,
                        "min_thickness" => 0,
                        _ => return Err(self.lx.expecting("hatch_thickness or min_thickness")),
                    };
                    self.need_right()?;
                }
                "hatch_min_hole_area" => zone.hatch_hole_min_area = self.closing(|p| p.parse_double("hatch_min_hole_area"))?,
                "arc_segments" => {
                    self.parse_int("arc segment count")?;
                    self.need_right()?;
                }
                "thermal_gap" => zone.thermal_gap = self.closing(|p| p.parse_board_units("thermal_gap"))?,
                "thermal_bridge_width" => zone.thermal_spoke_width = self.closing(|p| p.parse_board_units("thermal_bridge_width"))?,
                "smoothing" => {
                    self.next()?;
                    match self.lx.text() {
                        "none" => zone.corner_smoothing = CornerSmoothing::None,
                        "chamfer" if !zone.is_rule_area => zone.corner_smoothing = CornerSmoothing::Chamfer,
                        "fillet" if !zone.is_rule_area => zone.corner_smoothing = CornerSmoothing::Fillet,
                        "chamfer" | "fillet" => {}
                        _ => return Err(self.lx.expecting("none, chamfer, or fillet")),
                    }
                    self.need_right()?;
                }
                "radius" => {
                    let radius = self.parse_board_units("corner radius")?;
                    if !zone.is_rule_area {
                        zone.corner_radius = radius;
                    }
                    self.need_right()?;
                }
                "island_removal_mode" => {
                    match self.parse_int("island_removal_mode")? {
                        0 => zone.island_removal_mode = IslandRemovalMode::Always,
                        1 => zone.island_removal_mode = IslandRemovalMode::Never,
                        2 => zone.island_removal_mode = IslandRemovalMode::Area,
                        _ => {}
                    }
                    self.need_right()?;
                }
                "island_area_min" => {
                    let area = self.parse_board_units("island_area_min")?;
                    zone.min_island_area = (f64::from(area) * 1_000_000.0) as i64;
                    self.need_right()?;
                }
                _ => {
                    return Err(self.lx.expecting(
                        "mode, arc_segments, thermal_gap, thermal_bridge_width, hatch_thickness, hatch_gap, hatch_orientation, hatch_smoothing_level, hatch_smoothing_value, hatch_border_algorithm, hatch_min_hole_area, smoothing, radius, island_removal_mode, or island_area_min",
                    ))
                }
            }
        }
        Ok(())
    }

    fn parse_zone_attr(&mut self, zone: &mut Zone) -> Result<()> {
        while self.next()? != Tok::Right {
            if self.lx.cur_tok() == Tok::Left {
                self.next()?;
            }
            if !self.is("teardrop") {
                return Err(self.lx.expecting("teardrop"));
            }
            while self.next()? != Tok::Right {
                if self.lx.cur_tok() == Tok::Left {
                    self.next()?;
                }
                if !self.is("type") {
                    return Err(self.lx.expecting("type"));
                }
                self.next()?;
                zone.teardrop_type = match self.lx.text() {
                    "padvia" => TeardropType::ViaPad,
                    "track_end" => TeardropType::TrackEnd,
                    _ => return Err(self.lx.expecting("padvia or track_end")),
                };
                self.need_right()?;
            }
        }
        Ok(())
    }
}

impl Out<'_> {
    pub fn format_zone(&mut self, zone: &Zone) {
        let board_layers = self.board_layers;
        self.print("(zone");
        if self.ctl & CTL_OMIT_PAD_NETS == 0 && zone.is_on_copper_layer() && !zone.is_rule_area && zone.net > 0 {
            let name = quote(self.net_name(zone.net));
            self.print(&format!("(net {name})"));
        }
        if zone.locked || self.group_locked.contains(&zone.uuid) {
            self.format_bool("locked", true);
        }
        let layers = board_layers.map_or(zone.layers, |enabled| zone.layers.and(enabled));
        if layers.count() > 1 {
            self.format_layers(layers, zone.is_on_copper_layer(), true);
        } else {
            self.format_layer(zone.first_layer(), false);
        }
        let teardrop = zone.teardrop_type != TeardropType::None;
        if !teardrop {
            self.format_uuid(&zone.uuid);
            if !zone.name.is_empty() {
                self.print(&format!("(name {})", quote(&zone.name)));
            }
        }
        let hatch = match zone.hatch_style {
            HatchStyle::NoHatch => "none",
            HatchStyle::DiagonalEdge => "edge",
            HatchStyle::DiagonalFull => "full",
        };
        self.print(&format!("(hatch {hatch} {})", iu(zone.hatch_pitch)));
        if zone.priority > 0 {
            self.print(&format!("(priority {})", zone.priority as i32));
        }
        if teardrop {
            let kind = if zone.teardrop_type == TeardropType::ViaPad { "padvia" } else { "track_end" };
            self.print(&format!("(attr (teardrop (type {kind})))"));
        }
        self.print("(connect_pads");
        match zone.pad_connection {
            ZoneConnection::Inherited | ZoneConnection::Thermal => {}
            ZoneConnection::ThtThermal => self.print(" thru_hole_only"),
            ZoneConnection::Full => self.print(" yes"),
            ZoneConnection::None => self.print(" no"),
        }
        let clearance = if zone.is_rule_area { 0 } else { zone.clearance };
        self.print(&format!("(clearance {}))", iu(clearance)));
        self.print(&format!("(min_thickness {})", iu(zone.min_thickness)));
        if zone.is_rule_area {
            let rule = |not_allowed: bool| if not_allowed { "not_allowed" } else { "allowed" };
            self.print(&format!(
                "(keepout (tracks {}) (vias {}) (pads {}) (copperpour {}) (footprints {}))",
                rule(zone.do_not_allow_tracks),
                rule(zone.do_not_allow_vias),
                rule(zone.do_not_allow_pads),
                rule(zone.do_not_allow_zone_fills),
                rule(zone.do_not_allow_footprints)
            ));
            self.print("(placement");
            self.format_bool("enabled", zone.placement_enabled);
            let source = match zone.placement_source_type {
                PlacementSource::Sheetname => "sheetname",
                PlacementSource::ComponentClass => "component_class",
                PlacementSource::GroupPlacement => "group",
            };
            self.print(&format!("({source} {}))", quote(&zone.placement_source)));
        }
        self.format_zone_fill(zone, teardrop);
        for (layer, offset) in &zone.layer_properties {
            if let Some(offset) = offset {
                self.print(&format!("(property (layer {}) (hatch_position (xy {})))", quote(&layer.name()), xy(*offset)));
            }
        }
        for chain in &zone.outline {
            self.print("(polygon");
            self.format_poly_pts(chain, None);
            self.print(")");
        }
        for layer in zone.layers.seq() {
            let Some(fill) = zone.fills.get(&layer) else { continue };
            for (index, chain) in fill.outlines.iter().enumerate() {
                self.print(&format!("(filled_polygon (layer {})", quote(&layer.name())));
                if zone.is_island(layer, index) {
                    self.format_bool("island", true);
                }
                self.format_poly_pts(chain, None);
                self.print(")");
            }
        }
        self.print(")");
    }

    fn format_zone_fill(&mut self, zone: &Zone, teardrop: bool) {
        self.print("(fill");
        if zone.is_filled {
            self.print(" yes");
        }
        let hatched = zone.fill_mode == ZoneFillMode::HatchPattern;
        if hatched {
            self.print("(mode hatch)");
        }
        if zone.fill_mode == ZoneFillMode::CopperThieving {
            self.print("(mode thieving)");
        }
        if !teardrop {
            self.print(&format!("(thermal_gap {}) (thermal_bridge_width {})", iu(zone.thermal_gap), iu(zone.thermal_spoke_width)));
        }
        if zone.corner_smoothing != CornerSmoothing::None {
            self.print(if zone.corner_smoothing == CornerSmoothing::Chamfer { "(smoothing chamfer)" } else { "(smoothing fillet)" });
            if zone.corner_radius != 0 {
                self.print(&format!("(radius {})", iu(zone.corner_radius)));
            }
        }
        let mode = match zone.island_removal_mode {
            IslandRemovalMode::Always => 0,
            IslandRemovalMode::Never => 1,
            IslandRemovalMode::Area => 2,
        };
        self.print(&format!("(island_removal_mode {mode})"));
        if zone.island_removal_mode == IslandRemovalMode::Area {
            self.print(&format!("(island_area_min {})", iu((zone.min_island_area as f64 / 1_000_000.0) as i32)));
        }
        if hatched {
            self.print(&format!(
                "(hatch_thickness {}) (hatch_gap {}) (hatch_orientation {})",
                iu(zone.hatch_thickness),
                iu(zone.hatch_gap),
                format_double2str(zone.hatch_orientation)
            ));
            if zone.hatch_smoothing_level > 0 {
                self.print(&format!(
                    "(hatch_smoothing_level {}) (hatch_smoothing_value {})",
                    zone.hatch_smoothing_level,
                    format_double2str(zone.hatch_smoothing_value)
                ));
            }
            let algorithm = if zone.hatch_border_algorithm != 0 { "hatch_thickness" } else { "min_thickness" };
            self.print(&format!(
                "(hatch_border_algorithm {algorithm}) (hatch_min_hole_area {})",
                format_double2str(zone.hatch_hole_min_area)
            ));
        }
        if zone.fill_mode == ZoneFillMode::CopperThieving {
            let thieving = zone.thieving;
            let pattern = match thieving.pattern {
                ThievingPattern::Dots => "dots",
                ThievingPattern::Squares => "squares",
                ThievingPattern::Hatch => "hatch",
            };
            self.print(&format!(
                "(thieving (type {pattern}) (size {}) (gap {}) (width {}) (stagger {}) (orientation {}))",
                iu(thieving.element_size),
                iu(thieving.gap),
                iu(thieving.line_width),
                if thieving.stagger { "yes" } else { "no" },
                format_double2str(thieving.orientation)
            ));
        }
        self.print(")");
    }
}

fn set_positive(value: &mut i32, parsed: i32) {
    if parsed > 0 {
        *value = parsed;
    }
}
