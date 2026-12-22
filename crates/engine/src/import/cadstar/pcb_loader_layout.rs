// Port of KiCad 10.0.8 pcbnew/pcb_io/cadstar/cadstar_pcb_archive_loader.cpp (loadGroups, loadBoards, loadFigures, loadTexts, loadDimensions, loadAreas, loadDocumentationSymbols, loadTemplates, loadCoppers, applyDimensionSettings, calculateZonePriorities, createUniqueGroupID).

use std::collections::{BTreeMap, BTreeSet};

use crate::geom::convert_basic_shapes_to_polygon::{transform_arc_to_polygon, transform_oval_to_polygon};
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::dimension::{Dimension as KicadDimension, DimensionKind};
use crate::pcb::group::Group;
use crate::pcb::item::Drawing;
use crate::pcb::layer::{Lset, PcbLayerId, EDGE_CUTS};
use crate::pcb::shape::{ShapeType, ARC_HIGH_DEF};
use crate::pcb::text::HAlign;
use crate::pcb::trigo::{EdaAngle, ANGLE_90};
use crate::pcb::zone::{HatchStyle, IslandRemovalMode, Zone, ZoneConnection, ZoneFill, ZoneFillMode};

use super::archive::{IoError, Result};
use super::archive_parser::{ShapeType as CadstarShapeType, Units};
use super::archive_text_fields::parse_text_fields;
use super::pcb_dimension::{Dimension, DimensionSubtype, DimensionType, LineStyleDim};
use super::pcb_layout::CopperFillType;
use super::pcb_loader::{CadstarPcbArchiveLoader, DEFAULT_EDGE_WIDTH};
use super::pcb_loader_draw::{model_poly_set, Transform};

const DIM_UNITS_FORMAT_NO_SUFFIX: i32 = 0;
const DIM_UNITS_FORMAT_BARE_SUFFIX: i32 = 1;
const DIM_UNITS_MODE_INCH: i32 = 0;
const DIM_UNITS_MODE_MILS: i32 = 1;
const DIM_UNITS_MODE_MM: i32 = 2;

pub(super) fn zone_outline(zone: &Zone) -> ShapePolySet {
    let mut poly = ShapePolySet::new();
    for (index, chain) in zone.outline.iter().enumerate() {
        let geom = crate::pcb::shape_geom::geom_chain(chain);
        if index == 0 {
            poly.add_outline(&geom);
        } else {
            poly.add_hole(&geom, -1);
        }
    }
    poly
}

fn zone_fill(zone: &Zone, layer: PcbLayerId) -> ShapePolySet {
    let mut poly = ShapePolySet::new();
    if let Some(fill) = zone.fills.get(&layer) {
        for chain in &fill.outlines {
            poly.add_outline(&crate::pcb::shape_geom::geom_chain(chain));
        }
    }
    poly
}

fn set_filled_polys_list(zone: &mut Zone, layer: PcbLayerId, fill: &ShapePolySet) {
    let outlines = model_poly_set(fill).into_iter().flatten().collect();
    zone.fills.insert(layer, ZoneFill { outlines, islands: BTreeSet::new() });
}

impl CadstarPcbArchiveLoader {
    pub(super) fn load_groups(&mut self) -> Result<()> {
        for cs_group in self.a.layout.groups.values() {
            let group = Group { name: cs_group.name.clone(), uuid: Kiid::random(), locked: cs_group.fixed, lib_id: None, members: Vec::new() };
            self.board.groups.push(group);
            self.group_map.entry(cs_group.id.clone()).or_insert(self.board.groups.len() - 1);
        }
        for cs_group in self.a.layout.groups.values() {
            if cs_group.group_id.is_empty() {
                continue;
            }
            if !self.group_map.contains_key(&cs_group.id) {
                return Err(IoError(format!("Unable to find group ID {} in the group definitions.", cs_group.id)));
            }
            let kicad_group = self.group_map[&cs_group.id];
            let parent = *self.group_map.get(&cs_group.group_id).ok_or_else(|| IoError(format!("map::at: group '{}'", cs_group.group_id)))?;
            let uuid = self.board.groups[kicad_group].uuid;
            for group in &mut self.board.groups {
                group.members.retain(|member| *member != uuid);
            }
            self.board.groups[parent].members.push(uuid);
        }
        Ok(())
    }

    pub(super) fn create_unique_group_id(&mut self, name: &str) -> String {
        let mut group_name = name.to_string();
        let mut num = 0;
        while self.group_map.contains_key(&group_name) {
            num += 1;
            group_name = format!("{name}_{num}");
        }
        self.board.groups.push(Group { name: group_name.clone(), uuid: Kiid::random(), locked: false, lib_id: None, members: Vec::new() });
        self.group_map.insert(group_name.clone(), self.board.groups.len() - 1);
        group_name
    }

    pub(super) fn load_boards(&mut self) {
        for board in self.a.layout.boards.values().cloned().collect::<Vec<_>>() {
            let board_group = self.create_unique_group_id("Board");
            let thickness = self.get_line_thickness(&board.line_code_id);
            let shapes = self.draw_cadstar_shape(&board.shape, EDGE_CUTS, thickness, &Transform::NONE);
            self.add_shapes_to_board(shapes, &board_group);
            if !board.group_id.is_empty() {
                let index = self.group_map[&board_group];
                let uuid = self.board.groups[index].uuid;
                self.add_to_group(&board.group_id, uuid);
            }
        }
    }

    pub(super) fn load_figures(&mut self) {
        for fig in self.a.layout.figures.values().cloned().collect::<Vec<_>>() {
            for layer in self.get_kicad_layer_set(&fig.layer_id).seq() {
                let thickness = self.get_line_thickness(&fig.line_code_id);
                let shapes = self.draw_cadstar_shape(&fig.shape, layer, thickness, &Transform::NONE);
                self.add_shapes_to_board(shapes, &fig.group_id);
            }
        }
    }

    pub(super) fn load_texts(&mut self) {
        for txt in self.a.layout.texts.values().cloned().collect::<Vec<_>>() {
            self.draw_cadstar_text(&txt, "", "", &Transform::NONE);
        }
    }

    pub(super) fn load_dimensions(&mut self) {
        for cs_dim in self.a.layout.dimensions.values().cloned().collect::<Vec<_>>() {
            match cs_dim.type_ {
                DimensionType::LinearDim => match cs_dim.subtype {
                    DimensionSubtype::Angled | DimensionSubtype::Direct | DimensionSubtype::Orthogonal => {
                        if cs_dim.subtype == DimensionSubtype::Angled {
                            self.warning(format!(
                                "Dimension ID {} is an angled dimension, which has no KiCad equivalent. An aligned dimension was loaded instead.",
                                cs_dim.id
                            ));
                        }
                        if cs_dim.line.style == LineStyleDim::External {
                            self.warning(format!(
                                "Dimension ID {} has 'External' style in CADSTAR. External dimension styles are not yet supported in KiCad. The dimension object was imported with an internal dimension style instead.",
                                cs_dim.id
                            ));
                        }
                        let orthogonal = cs_dim.subtype == DimensionSubtype::Orthogonal;
                        let horizontal = cs_dim.extension_line_params.start.x == cs_dim.line.start.x;
                        let kind = if orthogonal {
                            DimensionKind::Orthogonal { height: 0, extension_height: 0, vertical: !horizontal }
                        } else {
                            DimensionKind::Aligned { height: 0, extension_height: 0 }
                        };
                        let mut dimension = KicadDimension::new(kind);
                        self.apply_dimension_settings(&cs_dim, &mut dimension);
                        let overshoot = self.get_kicad_length(cs_dim.extension_line_params.overshoot);
                        let crossbar_start = self.get_kicad_point(cs_dim.line.start.v2());
                        let crossbar_end = self.get_kicad_point(cs_dim.line.end.v2());
                        let crossbar_vector = crossbar_end - crossbar_start;
                        let height_vector = crossbar_start - dimension.start;
                        let height = if orthogonal {
                            if horizontal {
                                height_vector.y as f64
                            } else {
                                height_vector.x as f64
                            }
                        } else {
                            let angle = EdaAngle::from_vector(crossbar_vector.x as f64, crossbar_vector.y as f64) + ANGLE_90;
                            height_vector.x as f64 * angle.cos() + height_vector.y as f64 * angle.sin()
                        };
                        match &mut dimension.kind {
                            DimensionKind::Aligned { height: h, extension_height } | DimensionKind::Orthogonal { height: h, extension_height, .. } => {
                                *extension_height = overshoot;
                                *h = height as i32;
                            }
                            _ => {}
                        }
                        dimension.update();
                        self.board.drawings.push(Drawing::Dimension(Box::new(dimension)));
                    }
                    _ => {
                        self.error(format!("Unexpected Dimension type (ID {}). This was not imported.", cs_dim.id));
                        continue;
                    }
                },
                DimensionType::LeaderDim => {
                    if cs_dim.line.style == LineStyleDim::Internal {
                        let mut dimension = KicadDimension::new(DimensionKind::Aligned { height: 0, extension_height: 0 });
                        self.apply_dimension_settings(&cs_dim, &mut dimension);
                        dimension.start = self.get_kicad_point(cs_dim.line.start.v2());
                        dimension.end = self.get_kicad_point(cs_dim.line.end.v2());
                        dimension.extension_offset = 0;
                        if let DimensionKind::Aligned { height, extension_height } = &mut dimension.kind {
                            *extension_height = 0;
                            *height = 0;
                        }
                        dimension.update();
                        self.board.drawings.push(Drawing::Dimension(Box::new(dimension)));
                    } else {
                        let mut leader_dim = KicadDimension::new(DimensionKind::Leader { text_border: 0 });
                        self.apply_dimension_settings(&cs_dim, &mut leader_dim);
                        leader_dim.start = self.get_kicad_point(cs_dim.line.end.v2());
                        let ang_rad = self.get_angle_degrees(cs_dim.line.leader_angle).to_radians();
                        let (start, end) = (cs_dim.line.start, cs_dim.line.end);
                        let (orient_x, orient_y) = match (end.x >= start.x, end.y >= start.y) {
                            (true, true) => (1.0, 1.0),
                            (true, false) => (1.0, -1.0),
                            (false, true) => (-1.0, 1.0),
                            (false, false) => (-1.0, -1.0),
                        };
                        let length = cs_dim.line.leader_line_length as f64;
                        let end_offset = V2::new((length * ang_rad.cos() * orient_x) as i32, (length * ang_rad.sin() * orient_y) as i32);
                        let end_point = end.v2() + end_offset;
                        let txt_point = V2::new((end_point.x as f64 + cs_dim.line.leader_line_extension_length as f64 * orient_x) as i32, end_point.y);
                        leader_dim.end = self.get_kicad_point(end_point);
                        leader_dim.text.base.pos = self.get_kicad_point(txt_point);
                        leader_dim.override_text = Some(parse_text_fields(&cs_dim.text.text, &mut self.a.context));
                        leader_dim.prefix = String::new();
                        leader_dim.suffix = String::new();
                        leader_dim.units_format = DIM_UNITS_FORMAT_NO_SUFFIX;
                        leader_dim.text.base.h_align = if orient_x == 1.0 { HAlign::Right } else { HAlign::Left };
                        leader_dim.extension_offset = 0;
                        leader_dim.update();
                        self.board.drawings.push(Drawing::Dimension(Box::new(leader_dim)));
                    }
                }
                DimensionType::AngleDim => {
                    self.error(format!(
                        "Dimension {} is an angular dimension which has no KiCad equivalent. The object was not imported.",
                        cs_dim.id
                    ));
                }
            }
        }
    }

    fn apply_dimension_settings(&mut self, cs_dim: &Dimension, dim: &mut KicadDimension) {
        let mut dimension_units = cs_dim.linear_units;
        let line_width = self.a.assignments.codedefs.base.line_codes.get(&cs_dim.line.line_code_id).map_or(0, |l| l.width);
        dim.text.layer = self.get_kicad_layer(&cs_dim.layer_id);
        dim.precision = cs_dim.precision as i32;
        dim.start = self.get_kicad_point(cs_dim.extension_line_params.start.v2());
        dim.end = self.get_kicad_point(cs_dim.extension_line_params.end.v2());
        dim.extension_offset = self.get_kicad_length(cs_dim.extension_line_params.offset);
        dim.line_thickness = self.get_kicad_length(line_width);
        self.apply_text_code(&mut dim.text.base, &cs_dim.text.text_code_id);
        let mut prefix = String::new();
        let mut suffix = String::new();
        let text: Vec<char> = cs_dim.text.text.chars().collect();
        let joined: String = text.iter().collect();
        if let Some(byte_pos) = joined.find("<@DISTANCE") {
            let startpos = joined[..byte_pos].chars().count();
            prefix = parse_text_fields(&text[..startpos].iter().collect::<String>(), &mut self.a.context);
            let remaining: String = text[startpos..].iter().collect();
            let after = match remaining.find("@>") {
                Some(endpos) => remaining[endpos + 2..].to_string(),
                None => remaining.chars().skip(1).collect(),
            };
            suffix = parse_text_fields(&after, &mut self.a.context);
        }
        if let Some(rest) = suffix.strip_prefix("mm") {
            dim.units_format = DIM_UNITS_FORMAT_BARE_SUFFIX;
            suffix = rest.to_string();
        } else {
            dim.units_format = DIM_UNITS_FORMAT_NO_SUFFIX;
        }
        dim.prefix = prefix;
        dim.suffix = suffix;
        if cs_dim.linear_units == Units::Design {
            dim.precision = self.a.assignments.technology.settings.unit_displ_precision as i32;
            dimension_units = self.a.assignments.technology.settings.units;
        }
        match dimension_units {
            Units::Meter | Units::Centimeter | Units::Micrometre => {
                self.warning(format!(
                    "Dimension ID {} uses a type of unit that is not supported in KiCad. Millimeters were applied instead.",
                    cs_dim.id
                ));
                dim.set_units_mode(DIM_UNITS_MODE_MM);
            }
            Units::Mm => dim.set_units_mode(DIM_UNITS_MODE_MM),
            Units::Inch => dim.set_units_mode(DIM_UNITS_MODE_INCH),
            Units::Thou => dim.set_units_mode(DIM_UNITS_MODE_MILS),
            Units::Design => {}
        }
    }

    pub(super) fn load_areas(&mut self) {
        for area in self.a.layout.areas.values().cloned().collect::<Vec<_>>() {
            if area.no_vias || area.no_tracks || area.keepout || area.routing {
                let mut zone = self.get_zone_from_cadstar_shape(&area.shape, 0);
                if self.is_layer_set(&area.layer_id) {
                    zone.set_layer_set(self.get_kicad_layer_set(&area.layer_id));
                } else {
                    zone.set_layer_set(Lset::of(&[self.get_kicad_layer(&area.layer_id)]));
                }
                zone.is_rule_area = true;
                zone.do_not_allow_pads = false;
                zone.name = area.name.clone();
                zone.do_not_allow_footprints = area.keepout;
                zone.do_not_allow_tracks = area.no_tracks;
                zone.do_not_allow_zone_fills = area.no_tracks;
                zone.do_not_allow_vias = area.no_vias;
                self.board.zones.push(zone.into());
                if area.placement {
                    self.warning(format!(
                        "The CADSTAR area '{}' is marked as a placement area in CADSTAR. Placement areas are not supported in KiCad. Only the supported elements for the area were imported.",
                        area.name
                    ));
                }
            } else {
                self.error(format!(
                    "The CADSTAR area '{}' does not have a KiCad equivalent. Pure Placement areas are not supported.",
                    area.name
                ));
            }
        }
    }

    pub(super) fn load_documentation_symbols(&mut self) -> Result<()> {
        for doc_sym_instance in self.a.layout.documentation_symbols.values().cloned().collect::<Vec<_>>() {
            let doc_sym_definition = self
                .a
                .library
                .component_definitions
                .get(&doc_sym_instance.symdef_id)
                .cloned()
                .ok_or_else(|| IoError(format!("Unable to find documentation symbol in the library (Symdef ID: '{}')", doc_sym_instance.symdef_id)))?;
            let origin = self.get_kicad_point(doc_sym_definition.base.origin.v2());
            let t = Transform {
                move_vector: self.get_kicad_point(doc_sym_instance.origin.v2()) - origin,
                rotation_angle: self.get_angle_tenth_degree(doc_sym_instance.orient_angle),
                scaling_factor: doc_sym_instance.scale_ratio_numerator as f64 / doc_sym_instance.scale_ratio_denominator as f64,
                centre: origin,
                mirror_invert: doc_sym_instance.mirror,
            };
            let mut group_name = doc_sym_definition.base.reference_name.clone();
            if !doc_sym_definition.base.alternate.is_empty() {
                group_name += &format!(" ({})", doc_sym_definition.base.alternate);
            }
            let group_id = self.create_unique_group_id(&group_name);
            for layer in self.get_kicad_layer_set(&doc_sym_instance.layer_id).seq() {
                for fig in doc_sym_definition.base.figures.values() {
                    let thickness = self.get_line_thickness(&fig.line_code_id);
                    let shapes = self.draw_cadstar_shape(&fig.shape, layer, thickness, &t);
                    self.add_shapes_to_board(shapes, &group_id);
                }
            }
            for txt in doc_sym_definition.base.texts.values() {
                self.draw_cadstar_text(txt, &group_id, &doc_sym_instance.layer_id, &t);
            }
        }
        Ok(())
    }

    pub(super) fn load_templates(&mut self) {
        for cs_template in self.a.layout.templates.values().cloned().collect::<Vec<_>>() {
            let mut zone = self.get_zone_from_cadstar_shape(&cs_template.shape, 0);
            zone.name = cs_template.name.clone();
            zone.set_layer_set(Lset::of(&[self.get_kicad_layer(&cs_template.layer_id)]));
            zone.priority = 1;
            if !(cs_template.net_id.is_empty() || cs_template.net_id == "NONE") {
                zone.net = self.get_kicad_net(&cs_template.net_id);
            }
            let pouring = &cs_template.pouring;
            let name = &cs_template.name;
            if pouring.allow_in_no_routing {
                self.warning(format!("The CADSTAR template '{name}' has the setting 'Allow in No Routing Areas' enabled. This setting has no KiCad equivalent, so it has been ignored."));
            }
            if pouring.box_isolated_pins {
                self.warning(format!("The CADSTAR template '{name}' has the setting 'Box Isolated Pins' enabled. This setting has no KiCad equivalent, so it has been ignored."));
            }
            if pouring.automatic_repour {
                self.warning(format!("The CADSTAR template '{name}' has the setting 'Automatic Repour' enabled. This setting has no KiCad equivalent, so it has been ignored."));
            }
            if pouring.sliver_width != 0 {
                self.warning(format!("The CADSTAR template '{name}' has a non-zero value defined for the 'Sliver Width' setting. There is no KiCad equivalent for this, so this setting was ignored."));
            }
            if pouring.min_isolated_copper != pouring.min_disjoint_copper {
                self.warning(format!("The CADSTAR template '{name}' has different settings for 'Retain Poured Copper - Disjoint' and 'Retain Poured Copper - Isolated'. KiCad does not distinguish between these two settings. The setting for disjoint copper has been applied as the minimum island area of the KiCad Zone."));
            }
            let mut min_island_area: i64 = -1;
            if pouring.min_disjoint_copper != super::archive::UNDEFINED_VALUE {
                let l = self.get_kicad_length(pouring.min_disjoint_copper) as i64;
                min_island_area = l * l;
                zone.island_removal_mode = IslandRemovalMode::Area;
            } else {
                zone.island_removal_mode = IslandRemovalMode::Always;
            }
            zone.min_island_area = min_island_area;
            zone.clearance = self.get_kicad_length(pouring.additional_isolation) + self.min_clearance;
            let min_thickness = self.get_kicad_length(self.get_copper_code(&pouring.copper_code_id).copper_width);
            zone.min_thickness = min_thickness;
            if pouring.fill_type == CopperFillType::Hatched {
                zone.fill_mode = ZoneFillMode::HatchPattern;
                zone.hatch_gap = self.get_kicad_hatch_code_gap(&pouring.hatch_code_id);
                zone.hatch_thickness = self.get_kicad_hatch_code_thickness(&pouring.hatch_code_id);
                zone.hatch_orientation = self.get_hatch_code_angle(&pouring.hatch_code_id).0;
            } else {
                zone.fill_mode = ZoneFillMode::Polygons;
            }
            if pouring.thermal_relief_on_pads != pouring.thermal_relief_on_vias || pouring.thermal_relief_pads_angle != pouring.thermal_relief_vias_angle {
                self.warning(format!("The CADSTAR template '{name}' has different settings for thermal relief in pads and vias. KiCad only supports one single setting for both. The setting for pads has been applied."));
            }
            let mut spoke_width = self.get_kicad_length(self.get_copper_code(&pouring.relief_copper_code_id).copper_width);
            let relief_width = self.get_kicad_length(pouring.clearance_width);
            if pouring.thermal_relief_on_pads && relief_width > 0 {
                if spoke_width < min_thickness {
                    self.warning(format!(
                        "The CADSTAR template '{name}' has thermal reliefs in the original design but the spoke width ({:.2} mm) is thinner than the minimum thickness of the zone ({:.2} mm). KiCad requires the minimum thickness of the zone to be preserved. Therefore the minimum thickness has been applied as the new spoke width and will be applied next time the zones are filled.",
                        self.get_kicad_length(spoke_width as i64) as f64 / 1e6,
                        self.get_kicad_length(min_thickness as i64) as f64 / 1e6
                    ));
                    spoke_width = min_thickness;
                }
                zone.thermal_gap = relief_width;
                zone.thermal_spoke_width = spoke_width;
                zone.pad_connection = ZoneConnection::Thermal;
            } else {
                zone.pad_connection = ZoneConnection::Full;
            }
            self.board.zones.push(zone.into());
            self.zones_map.entry(cs_template.id.clone()).or_insert(self.board.zones.len() - 1);
        }
        for layer in self.power_plane_layers.clone() {
            let power_plane_layer_name = self.a.assignments.layerdefs.layers[&layer].name.clone();
            let netid = self.a.layout.nets.values().find(|net| net.base.name == power_plane_layer_name).map(|net| net.base.id.clone());
            match netid {
                None => self.error(format!(
                    "The CADSTAR layer '{power_plane_layer_name}' is defined as a power plane layer. However no net with such name exists. The layer has been loaded but no copper zone was created."
                )),
                Some(netid) => {
                    for board in self.a.layout.boards.values().cloned().collect::<Vec<_>>() {
                        let mut zone = self.get_zone_from_cadstar_shape(&board.shape, DEFAULT_EDGE_WIDTH);
                        zone.name = power_plane_layer_name.clone();
                        zone.set_layer_set(Lset::of(&[self.get_kicad_layer(&layer)]));
                        zone.fill_mode = ZoneFillMode::Polygons;
                        zone.pad_connection = ZoneConnection::Full;
                        zone.min_island_area = -1;
                        zone.priority = 0;
                        zone.net = self.get_kicad_net(&netid);
                        self.board.zones.push(zone.into());
                    }
                }
            }
        }
    }

    pub(super) fn load_coppers(&mut self) {
        for cs_copper in self.a.layout.coppers.values().cloned().collect::<Vec<_>>() {
            let layer = self.get_kicad_layer(&cs_copper.layer_id);
            let copper_width = self.get_kicad_length(self.get_copper_code(&cs_copper.copper_code_id).copper_width);
            if !cs_copper.poured_template_id.is_empty() {
                let Some(&zone_index) = self.zones_map.get(&cs_copper.poured_template_id) else { continue };
                let mut fill = ShapePolySet::new();
                if cs_copper.shape.type_ == CadstarShapeType::OpenShape {
                    for vs in self.get_shapes_from_vertices(&cs_copper.shape.vertices, &Transform::NONE) {
                        let shape = &vs.shape.base;
                        let mut poly = ShapePolySet::new();
                        if shape.shape == ShapeType::Arc {
                            transform_arc_to_polygon(&mut poly, shape.start, shape.arc_mid(), shape.end, copper_width, ARC_HIGH_DEF, ErrorLoc::Inside);
                        } else {
                            transform_oval_to_polygon(&mut poly, shape.start, shape.end, copper_width, ARC_HIGH_DEF, ErrorLoc::Inside, 0);
                        }
                        poly.clear_arcs();
                        fill.boolean_add(&poly);
                    }
                } else {
                    fill = self.get_poly_set_from_cadstar_shape(&cs_copper.shape, -1, &Transform::NONE);
                    fill.clear_arcs();
                    fill.inflate(copper_width / 2, CornerStrategy::RoundAllCorners, ARC_HIGH_DEF, false);
                }
                let zone = &mut self.board.zones[zone_index];
                if zone.fills.contains_key(&layer) {
                    fill.boolean_add(&zone_fill(zone, layer));
                }
                fill.fracture(true);
                set_filled_polys_list(zone, layer, &fill);
                zone.is_filled = true;
                continue;
            }
            if !self.done_copper_warning {
                self.warning("The CADSTAR design contains COPPER elements, which have no direct KiCad equivalent. These have been imported as a KiCad Zone if solid or hatch filled, or as a KiCad Track if the shape was an unfilled outline (open or closed).".into());
                self.done_copper_warning = true;
            }
            if matches!(cs_copper.shape.type_, CadstarShapeType::OpenShape | CadstarShapeType::Outline) {
                let net = self.get_kicad_net(&cs_copper.net_ref.net_id);
                let outline_shapes = self.get_shapes_from_vertices(&cs_copper.shape.vertices, &Transform::NONE);
                self.make_tracks_from_shapes(&outline_shapes, net, layer, copper_width);
                for cutout in &cs_copper.shape.cutouts {
                    let net = self.get_kicad_net(&cs_copper.net_ref.net_id);
                    let cutout_shapes = self.get_shapes_from_vertices(&cutout.vertices, &Transform::NONE);
                    self.make_tracks_from_shapes(&cutout_shapes, net, layer, copper_width);
                }
            } else {
                let mut zone = self.get_zone_from_cadstar_shape(&cs_copper.shape, copper_width);
                zone.name = cs_copper.id.clone();
                zone.set_layer_set(Lset::of(&[layer]));
                zone.hatch_style = HatchStyle::NoHatch;
                if cs_copper.shape.type_ == CadstarShapeType::Hatched {
                    zone.fill_mode = ZoneFillMode::HatchPattern;
                    zone.hatch_gap = self.get_kicad_hatch_code_gap(&cs_copper.shape.hatch_code_id);
                    zone.hatch_thickness = self.get_kicad_hatch_code_thickness(&cs_copper.shape.hatch_code_id);
                    zone.hatch_orientation = self.get_hatch_code_angle(&cs_copper.shape.hatch_code_id).0;
                } else {
                    zone.fill_mode = ZoneFillMode::Polygons;
                }
                zone.island_removal_mode = IslandRemovalMode::Never;
                zone.pad_connection = ZoneConnection::Full;
                zone.net = self.get_kicad_net(&cs_copper.net_ref.net_id);
                zone.priority = self.zones_map.len() as u32 + 1;
                let mut fill = zone_outline(&zone);
                fill.fracture(true);
                set_filled_polys_list(&mut zone, layer, &fill);
                self.board.zones.push(zone.into());
            }
        }
    }

    pub(super) fn calculate_zone_priorities(&mut self, layer: PcbLayerId) -> bool {
        let mut winning_overlaps: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let extra = self
            .a
            .assignments
            .codedefs
            .spacing_codes
            .get("C_C")
            .map(|code| self.get_kicad_length(code.spacing) - self.min_clearance);
        let inflate_value = |a: &Zone, b: &Zone| a.clearance.max(b.clearance) + extra.expect("spacing code C_C");
        let error_area = |lower: &Zone, higher: &Zone| -> f64 {
            let mut intersect_shape = zone_outline(higher);
            intersect_shape.inflate(inflate_value(lower, higher), CornerStrategy::RoundAllCorners, ARC_HIGH_DEF, false);
            let mut lower_zone_fill = zone_fill(lower, layer);
            let mut lower_zone_outline = zone_outline(lower);
            lower_zone_outline.boolean_subtract(&intersect_shape);
            lower_zone_fill.boolean_subtract(&lower_zone_outline);
            lower_zone_fill.area()
        };
        let intersection_area_of_zone_outlines = |a: &Zone, b: &Zone| -> f64 {
            let mut outline_a = zone_outline(a);
            outline_a.inflate(inflate_value(a, b), CornerStrategy::RoundAllCorners, ARC_HIGH_DEF, false);
            let mut outline_b = zone_outline(a);
            outline_b.inflate(inflate_value(a, b), CornerStrategy::RoundAllCorners, ARC_HIGH_DEF, false);
            outline_a.boolean_intersection(&outline_b);
            outline_a.area()
        };
        let entries: Vec<(String, usize)> = self.zones_map.iter().map(|(id, index)| (id.clone(), *index)).collect();
        for (i1, (this_id, this_index)) in entries.iter().enumerate() {
            let this_zone = &self.board.zones[*this_index];
            if !this_zone.layers.contains(layer) {
                continue;
            }
            for (other_id, other_index) in &entries[i1..] {
                if this_id == other_id {
                    continue;
                }
                let other_zone = &self.board.zones[*other_index];
                if !other_zone.layers.contains(layer) {
                    continue;
                }
                if intersection_area_of_zone_outlines(this_zone, other_zone) == 0.0 {
                    continue;
                }
                let this_fill_area = zone_fill(this_zone, layer).area();
                let other_fill_area = zone_fill(other_zone, layer).area();
                if this_fill_area > 0.0 && other_fill_area > 0.0 {
                    let area_this = error_area(this_zone, other_zone);
                    let area_other = error_area(other_zone, this_zone);
                    if area_this > area_other {
                        winning_overlaps.entry(this_id.clone()).or_default().insert(other_id.clone());
                    } else {
                        winning_overlaps.entry(other_id.clone()).or_default().insert(this_id.clone());
                    }
                } else if this_fill_area > 0.0 {
                    winning_overlaps.entry(this_id.clone()).or_default().insert(other_id.clone());
                } else if other_fill_area > 0.0 {
                    winning_overlaps.entry(other_id.clone()).or_default().insert(this_id.clone());
                } else if intersection_area_of_zone_outlines(this_zone, other_zone) != 0.0 {
                    if zone_outline(this_zone).area() > zone_outline(other_zone).area() {
                        winning_overlaps.entry(other_id.clone()).or_default().insert(this_id.clone());
                    } else {
                        winning_overlaps.entry(this_id.clone()).or_default().insert(other_id.clone());
                    }
                }
            }
        }
        let is_lower_priority = |a: &str, b: &str| winning_overlaps.get(b).is_some_and(|set| set.contains(a));
        let mut intersecting_ids: BTreeSet<String> = BTreeSet::new();
        for (winner, losers) in &winning_overlaps {
            intersecting_ids.insert(winner.clone());
            intersecting_ids.extend(losers.iter().cloned());
        }
        let mut sorted_ids: Vec<String> = intersecting_ids.into_iter().collect();
        crate::geom::stl_sort::stable_sort_by_less(&mut sorted_ids, |a, b| is_lower_priority(a, b));
        let mut prev_id = String::new();
        for id in &sorted_ids {
            if prev_id.is_empty() {
                prev_id = id.clone();
                continue;
            }
            let mut new_priority = self.board.zones[self.zones_map[&prev_id]].priority;
            if is_lower_priority(&prev_id, id) {
                new_priority += 1;
            }
            let index = self.zones_map[id];
            self.board.zones[index].priority = new_priority;
            prev_id = id.clone();
        }
        for (winning_id, losers) in &winning_overlaps {
            for losing_id in losers {
                if self.board.zones[self.zones_map[losing_id]].priority > self.board.zones[self.zones_map[winning_id]].priority {
                    return false;
                }
            }
        }
        true
    }
}

