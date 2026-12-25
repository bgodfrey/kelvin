// Port of KiCad 10.0.8 pcbnew/pcb_io/cadstar/cadstar_pcb_archive_parser.cpp (dimensions and the layout section).

use std::collections::BTreeMap;

use super::archive::*;
use super::archive_items::*;
use super::archive_parser::*;
use super::pcb_dimension::Dimension;
use super::pcb_library::{get_pad_side, PadExits, PadSide};

#[derive(Debug, Clone, Default)]
pub struct CadstarBoard {
    pub id: String,
    pub line_code_id: String,
    pub shape: Shape,
    pub attribute_values: BTreeMap<String, AttributeValue>,
    pub fixed: bool,
    pub group_id: String,
    pub reuse_block_ref: ReuseBlockRef,
}

#[derive(Debug, Clone)]
pub struct Area {
    pub id: String,
    pub line_code_id: String,
    pub name: String,
    pub layer_id: String,
    pub shape: Shape,
    pub rule_set_id: String,
    pub fixed: bool,
    pub placement: bool,
    pub routing: bool,
    pub keepout: bool,
    pub no_tracks: bool,
    pub no_vias: bool,
    pub area_height: i64,
    pub group_id: String,
    pub reuse_block_ref: ReuseBlockRef,
    pub attribute_values: BTreeMap<String, AttributeValue>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TestlandSide {
    #[default]
    None,
    Max,
    Min,
    Both,
}

pub fn parse_testland_side(node: &XNode, ctx: &mut ParserContext) -> Result<TestlandSide> {
    let side = attr(node, 0)?;
    Ok(match side.as_str() {
        "MIN_SIDE" => TestlandSide::Min,
        "MAX_SIDE" => TestlandSide::Max,
        "BOTH_SIDES" => TestlandSide::Both,
        _ => {
            ctx.log.warn_unknown_parameter(&side, &node.name);
            TestlandSide::None
        }
    })
}

#[derive(Debug, Clone, Default)]
pub struct PinAttribute {
    pub pin: i64,
    pub attribute_values: BTreeMap<String, AttributeValue>,
    pub testland_side: TestlandSide,
}

#[derive(Debug, Clone, Default)]
pub struct PadException {
    pub id: i64,
    pub pad_code: String,
    pub override_exits: bool,
    pub exits: PadExits,
    pub override_side: bool,
    pub side: PadSide,
    pub override_orientation: bool,
    pub orient_angle: i64,
}

#[derive(Debug, Clone, Default)]
pub struct Component {
    pub id: String,
    pub name: String,
    pub part_id: String,
    pub symdef_id: String,
    pub origin: Point,
    pub group_id: String,
    pub reuse_block_ref: ReuseBlockRef,
    pub variant_parent_component_id: String,
    pub variant_id: String,
    pub orient_angle: i64,
    pub test_point: bool,
    pub mirror: bool,
    pub fixed: bool,
    pub readability: Readability,
    pub text_locations: BTreeMap<String, TextLocation>,
    pub attribute_values: BTreeMap<String, AttributeValue>,
    pub pin_labels: BTreeMap<i64, String>,
    pub pin_attributes: BTreeMap<i64, PinAttribute>,
    pub pad_exceptions: BTreeMap<i64, PadException>,
}

impl Component {
    pub fn parse(node: &XNode, ctx: &mut ParserContext) -> Result<Component> {
        let mut comp = Component { id: attr(node, 0)?, name: attr(node, 1)?, part_id: attr(node, 2)?, symdef_id: attr(node, 3)?, ..Default::default() };
        let mut origin_parsed = false;
        for c in &node.children {
            match c.name.as_str() {
                "PT" if !origin_parsed => {
                    comp.origin.parse(c)?;
                    origin_parsed = true;
                }
                "GROUPREF" => comp.group_id = attr(c, 0)?,
                "REUSEBLOCKREF" => comp.reuse_block_ref.parse(c, ctx)?,
                "TESTPOINT" => comp.test_point = true,
                "FIX" => comp.fixed = true,
                "MIRROR" => comp.mirror = true,
                "READABILITY" => comp.readability = parse_readability(c, ctx)?,
                "ORIENT" => comp.orient_angle = attr_long(c, 0)?,
                "VCOMPMASTER" => {
                    comp.variant_parent_component_id = attr(c, 0)?;
                    comp.variant_id = attr(c, 1)?;
                }
                "TEXTLOC" => {
                    let mut location = TextLocation::default();
                    location.parse(c, ctx)?;
                    insert_first(&mut comp.text_locations, location.attribute_id.clone(), location);
                }
                "ATTR" => {
                    let value = AttributeValue::parse_new(c, ctx)?;
                    insert_first(&mut comp.attribute_values, value.attribute_id.clone(), value);
                }
                "PINATTR" => {
                    let mut pin_attr = PinAttribute { pin: attr_long(c, 0)?, ..Default::default() };
                    for p in &c.children {
                        match p.name.as_str() {
                            "ATTR" => {
                                let value = AttributeValue::parse_new(p, ctx)?;
                                insert_first(&mut pin_attr.attribute_values, value.attribute_id.clone(), value);
                            }
                            "TESTLAND" => pin_attr.testland_side = parse_testland_side(p, ctx)?,
                            _ => ctx.log.warn_unknown_node(&p.name, &c.name),
                        }
                    }
                    insert_first(&mut comp.pin_attributes, pin_attr.pin, pin_attr);
                }
                "COMPPINLABEL" => {
                    let pin_id = attr_long(c, 0)?;
                    let label = attr(c, 1)?;
                    insert_first(&mut comp.pin_labels, pin_id, label);
                }
                "PADEXCEPTION" => {
                    let mut exception = PadException { id: attr_long(c, 0)?, ..Default::default() };
                    for p in &c.children {
                        match p.name.as_str() {
                            "PADCODEREF" => exception.pad_code = attr(p, 0)?,
                            "EXITS" => {
                                exception.override_exits = true;
                                exception.exits.parse(p, ctx)?;
                            }
                            "SIDE" => {
                                exception.override_side = true;
                                exception.side = get_pad_side(&attr(p, 0)?);
                            }
                            "ORIENT" => {
                                exception.override_orientation = true;
                                exception.orient_angle = attr_long(p, 0)?;
                            }
                            _ => ctx.log.warn_unknown_node(&p.name, &c.name),
                        }
                    }
                    insert_first(&mut comp.pad_exceptions, exception.id, exception);
                }
                _ => ctx.log.warn_unknown_node(&c.name, &node.name),
            }
        }
        if !origin_parsed {
            return Err(missing_parameter("PT", &node.name));
        }
        Ok(comp)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Trunk {
    pub id: String,
    pub definition: String,
}

#[derive(Debug, Clone, Default)]
pub struct NetPin {
    pub id: String,
    pub component_id: String,
    pub pad_id: i64,
}

#[derive(Debug, Clone, Default)]
pub struct JunctionPcb {
    pub base: Junction,
    pub trunk_id: String,
}

#[derive(Debug, Clone, Default)]
pub struct NetVia {
    pub id: String,
    pub via_code_id: String,
    pub layer_pair_id: String,
    pub location: Point,
    pub trunk_id: String,
    pub group_id: String,
    pub reuse_block_ref: ReuseBlockRef,
    pub testland_side: TestlandSide,
    pub fixed: bool,
}

#[derive(Debug, Clone, Default)]
pub struct CopperTerminal {
    pub id: String,
    pub copper_id: String,
    pub copper_term_num: i64,
}

#[derive(Debug, Clone)]
pub struct RouteVertex {
    pub route_width: i64,
    pub route_width_is_explicit: bool,
    pub teardrop_at_start: bool,
    pub teardrop_at_end: bool,
    pub teardrop_at_start_angle: i64,
    pub teardrop_at_end_angle: i64,
    pub fixed: bool,
    pub vertex: Vertex,
}

impl Default for RouteVertex {
    fn default() -> RouteVertex {
        RouteVertex {
            route_width: 0,
            route_width_is_explicit: true,
            teardrop_at_start: false,
            teardrop_at_end: false,
            teardrop_at_start_angle: 0,
            teardrop_at_end_angle: 0,
            fixed: false,
            vertex: Vertex::default(),
        }
    }
}

impl RouteVertex {
    pub fn parse(&mut self, siblings: &[XNode], start: usize, ctx: &mut ParserContext) -> Result<usize> {
        let first = &siblings[start];
        let mut prev = start;
        let mut vertex_parsed = false;
        if first.name == "ROUTEWIDTH" {
            self.route_width = attr_long(first, 0)?;
        } else {
            self.route_width_is_explicit = false;
            self.vertex.parse(first, ctx)?;
            vertex_parsed = true;
        }
        for (i, next) in siblings.iter().enumerate().skip(start + 1) {
            match next.name.as_str() {
                "FIX" => self.fixed = true,
                "TDROPATSTART" => {
                    self.teardrop_at_start = true;
                    self.teardrop_at_start_angle = attr_long(next, 0)?;
                }
                "TDROPATEND" => {
                    self.teardrop_at_end = true;
                    self.teardrop_at_end_angle = attr_long(next, 0)?;
                }
                _ if Vertex::is_vertex(next) => {
                    if vertex_parsed {
                        return Ok(prev);
                    }
                    self.vertex.parse(next, ctx)?;
                    vertex_parsed = true;
                }
                "ROUTEWIDTH" => return Ok(prev),
                _ => ctx.log.warn_unknown_node(&next.name, "ROUTE"),
            }
            prev = i;
        }
        Ok(prev)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Route {
    pub layer_id: String,
    pub start_point: Point,
    pub route_vertices: Vec<RouteVertex>,
}

impl Route {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.layer_id = attr(node, 0)?;
        let mut start_point_parsed = false;
        let mut i = 0;
        while i < node.children.len() {
            let c = &node.children[i];
            if !start_point_parsed && c.name == "PT" {
                start_point_parsed = true;
                self.start_point.parse(c)?;
            } else if c.name == "ROUTEWIDTH" || Vertex::is_vertex(c) {
                let mut vertex = RouteVertex::default();
                i = vertex.parse(&node.children, i, ctx)?;
                self.route_vertices.push(vertex);
            } else {
                ctx.log.warn_unknown_node(&c.name, "ROUTE");
            }
            i += 1;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct ConnectionPcb {
    pub base: Connection,
    pub route: Route,
    pub unrouted: bool,
    pub unroute_layer_id: String,
    pub trunk_id: String,
}

impl ConnectionPcb {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.base.parse_identifiers(node)?;
        let mut route_parsed = false;
        for c in &node.children {
            if self.base.parse_sub_node(c, ctx)? {
                continue;
            }
            if !self.unrouted && !route_parsed && c.name == "ROUTE" {
                self.route.parse(c, ctx)?;
                route_parsed = true;
            } else if !route_parsed && c.name == "UNROUTE" {
                self.unrouted = true;
                self.unroute_layer_id = attr(c, 0)?;
            } else if c.name == "TRUNKREF" {
                self.trunk_id = attr(c, 0)?;
            } else {
                ctx.log.warn_unknown_node(&c.name, "CONN");
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct NetPcb {
    pub base: Net,
    pub pins: BTreeMap<String, NetPin>,
    pub junctions: BTreeMap<String, JunctionPcb>,
    pub vias: BTreeMap<String, NetVia>,
    pub copper_terminals: BTreeMap<String, CopperTerminal>,
    pub connections: Vec<ConnectionPcb>,
}

impl NetPcb {
    pub fn parse(node: &XNode, ctx: &mut ParserContext) -> Result<NetPcb> {
        let mut net = NetPcb::default();
        net.base.parse_identifiers(node)?;
        for c in &node.children {
            if c.name == "JPT" {
                let mut junction = JunctionPcb::default();
                junction.base.parse_identifiers(c)?;
                for j in &c.children {
                    if junction.base.parse_sub_node(j, ctx)? {
                        continue;
                    }
                    if j.name == "TRUNKREF" {
                        junction.trunk_id = attr(j, 0)?;
                    } else {
                        ctx.log.warn_unknown_node(&j.name, &c.name);
                    }
                }
                insert_first(&mut net.junctions, junction.base.id.clone(), junction);
                continue;
            }
            if net.base.parse_sub_node(c, ctx)? {
                continue;
            }
            match c.name.as_str() {
                "PIN" => {
                    let pin = NetPin { id: attr(c, 0)?, component_id: attr(c, 1)?, pad_id: attr_long(c, 2)? };
                    check_no_child_nodes(c, &mut ctx.log);
                    insert_first(&mut net.pins, pin.id.clone(), pin);
                }
                "VIA" => {
                    let mut via = NetVia { id: attr(c, 0)?, via_code_id: attr(c, 1)?, layer_pair_id: attr(c, 2)?, ..Default::default() };
                    for v in &c.children {
                        match v.name.as_str() {
                            "PT" => via.location.parse(v)?,
                            "FIX" => via.fixed = true,
                            "GROUPREF" => via.group_id = attr(v, 0)?,
                            "REUSEBLOCKREF" => via.reuse_block_ref.parse(v, ctx)?,
                            "TESTLAND" => via.testland_side = parse_testland_side(v, ctx)?,
                            "TRUNKREF" => via.trunk_id = attr(v, 0)?,
                            _ => ctx.log.warn_unknown_node(&v.name, &c.name),
                        }
                    }
                    insert_first(&mut net.vias, via.id.clone(), via);
                }
                "COPTERM" => {
                    let term = CopperTerminal { id: attr(c, 0)?, copper_id: attr(c, 1)?, copper_term_num: attr_long(c, 2)? };
                    insert_first(&mut net.copper_terminals, term.id.clone(), term);
                }
                "CONN" => {
                    let mut conn = ConnectionPcb::default();
                    conn.parse(c, ctx)?;
                    net.connections.push(conn);
                }
                _ => ctx.log.warn_unknown_node(&c.name, "NET"),
            }
        }
        Ok(net)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CopperFillType {
    #[default]
    Filled,
    Hatched,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ReliefType {
    #[default]
    Cross,
    Cutouts,
}

#[derive(Debug, Clone)]
pub struct Pouring {
    pub copper_code_id: String,
    pub relief_copper_code_id: String,
    pub clearance_width: i64,
    pub sliver_width: i64,
    pub additional_isolation: i64,
    pub thermal_relief_pads_angle: i64,
    pub thermal_relief_vias_angle: i64,
    pub min_isolated_copper: i64,
    pub min_disjoint_copper: i64,
    pub thermal_relief_on_pads: bool,
    pub thermal_relief_on_vias: bool,
    pub allow_in_no_routing: bool,
    pub box_isolated_pins: bool,
    pub automatic_repour: bool,
    pub target_for_autorouting: bool,
    pub relief_type: ReliefType,
    pub fill_type: CopperFillType,
    pub hatch_code_id: String,
}

impl Default for Pouring {
    fn default() -> Pouring {
        Pouring {
            copper_code_id: String::new(),
            relief_copper_code_id: String::new(),
            clearance_width: 0,
            sliver_width: 0,
            additional_isolation: 0,
            thermal_relief_pads_angle: 0,
            thermal_relief_vias_angle: 0,
            min_isolated_copper: UNDEFINED_VALUE,
            min_disjoint_copper: UNDEFINED_VALUE,
            thermal_relief_on_pads: true,
            thermal_relief_on_vias: true,
            allow_in_no_routing: false,
            box_isolated_pins: false,
            automatic_repour: false,
            target_for_autorouting: false,
            relief_type: ReliefType::Cross,
            fill_type: CopperFillType::Filled,
            hatch_code_id: String::new(),
        }
    }
}

impl Pouring {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.copper_code_id = attr(node, 0)?;
        self.relief_copper_code_id = attr(node, 1)?;
        self.clearance_width = attr_long(node, 2)?;
        self.sliver_width = attr_long(node, 3)?;
        self.additional_isolation = attr_long(node, 4)?;
        self.thermal_relief_pads_angle = attr_long(node, 5)?;
        self.thermal_relief_vias_angle = attr_long(node, 6)?;
        self.min_isolated_copper = if attr(node, 7)? == "NONE" { UNDEFINED_VALUE } else { attr_long(node, 7)? };
        self.min_disjoint_copper = if attr(node, 8)? == "NONE" { UNDEFINED_VALUE } else { attr_long(node, 8)? };
        for c in &node.children {
            match c.name.as_str() {
                "NOPINRELIEF" => self.thermal_relief_on_pads = false,
                "NOVIARELIEF" => self.thermal_relief_on_vias = false,
                "IGNORETRN" => self.allow_in_no_routing = true,
                "BOXPINS" => self.box_isolated_pins = true,
                "REGENERATE" => self.automatic_repour = true,
                "AUTOROUTETARGET" => self.target_for_autorouting = true,
                "THERMALCUTOUT" => self.relief_type = ReliefType::Cutouts,
                "FILLED" => self.fill_type = CopperFillType::Filled,
                "HATCHCODEREF" => {
                    self.fill_type = CopperFillType::Hatched;
                    self.hatch_code_id = attr(c, 0)?;
                }
                _ => ctx.log.warn_unknown_node(&c.name, "POURING"),
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct Template {
    pub id: String,
    pub line_code_id: String,
    pub name: String,
    pub net_id: String,
    pub layer_id: String,
    pub pouring: Pouring,
    pub shape: Shape,
    pub fixed: bool,
    pub group_id: String,
    pub reuse_block_ref: ReuseBlockRef,
    pub attribute_values: BTreeMap<String, AttributeValue>,
}

#[derive(Debug, Clone, Default)]
pub struct CopperTerm {
    pub id: i64,
    pub location: Point,
    pub fixed: bool,
}

#[derive(Debug, Clone, Default)]
pub struct NetRef {
    pub net_id: String,
    pub copper_terminals: BTreeMap<i64, CopperTerm>,
    pub fixed: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Copper {
    pub id: String,
    pub copper_code_id: String,
    pub layer_id: String,
    pub net_ref: NetRef,
    pub shape: Shape,
    pub poured_template_id: String,
    pub fixed: bool,
    pub group_id: String,
    pub reuse_block_ref: ReuseBlockRef,
    pub attribute_values: BTreeMap<String, AttributeValue>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum NetSynch {
    #[default]
    Undefined,
    Warning,
    Full,
}

#[derive(Debug, Clone, Default)]
pub struct DrillTable {
    pub id: String,
    pub layer_id: String,
    pub position: Point,
    pub orient_angle: i64,
    pub mirror: bool,
    pub fixed: bool,
    pub readability: Readability,
    pub group_id: String,
    pub reuse_block_ref: ReuseBlockRef,
}

#[derive(Debug, Clone, Default)]
pub struct Layout {
    pub net_synch: NetSynch,
    pub groups: BTreeMap<String, Group>,
    pub reuse_blocks: BTreeMap<String, ReuseBlock>,
    pub boards: BTreeMap<String, CadstarBoard>,
    pub figures: BTreeMap<String, Figure>,
    pub areas: BTreeMap<String, Area>,
    pub components: BTreeMap<String, Component>,
    pub documentation_symbols: BTreeMap<String, DocumentationSymbol>,
    pub trunks: BTreeMap<String, Trunk>,
    pub nets: BTreeMap<String, NetPcb>,
    pub templates: BTreeMap<String, Template>,
    pub coppers: BTreeMap<String, Copper>,
    pub texts: BTreeMap<String, Text>,
    pub dimensions: BTreeMap<String, Dimension>,
    pub drill_tables: BTreeMap<String, DrillTable>,
    pub variant_hierarchy: VariantHierarchy,
}

fn parse_attr_into(c: &XNode, ctx: &mut ParserContext, map: &mut BTreeMap<String, AttributeValue>) -> Result<()> {
    let value = AttributeValue::parse_new(c, ctx)?;
    insert_first(map, value.attribute_id.clone(), value);
    Ok(())
}

impl Layout {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        let mut net_synch_parsed = false;
        let mut dimensions_parsed = false;
        for c in &node.children {
            match c.name.as_str() {
                "NETSYNCH" if !net_synch_parsed => {
                    let value = attr(c, 0)?;
                    self.net_synch = match value.as_str() {
                        "WARNING" => NetSynch::Warning,
                        "FULL" => NetSynch::Full,
                        _ => {
                            ctx.log.warn_unknown_parameter(&value, &node.name);
                            NetSynch::Warning
                        }
                    };
                    net_synch_parsed = true;
                }
                "GROUP" => {
                    let mut group = Group::default();
                    group.parse(c, ctx)?;
                    insert_first(&mut self.groups, group.id.clone(), group);
                }
                "REUSEBLOCK" => {
                    let mut block = ReuseBlock::default();
                    block.parse(c, ctx)?;
                    insert_first(&mut self.reuse_blocks, block.id.clone(), block);
                }
                "BOARD" => {
                    let board = parse_board(c, ctx)?;
                    insert_first(&mut self.boards, board.id.clone(), board);
                }
                "FIGURE" => insert_figure(&mut self.figures, c, ctx)?,
                "AREA" => {
                    let area = parse_area(c, ctx)?;
                    insert_first(&mut self.areas, area.id.clone(), area);
                }
                "COMP" => {
                    let comp = Component::parse(c, ctx)?;
                    insert_first(&mut self.components, comp.id.clone(), comp);
                }
                "TRUNK" => {
                    let trunk = Trunk { id: attr(c, 0)?, definition: attr(c, 1)? };
                    insert_first(&mut self.trunks, trunk.id.clone(), trunk);
                }
                "NET" => {
                    let net = NetPcb::parse(c, ctx)?;
                    insert_first(&mut self.nets, net.base.id.clone(), net);
                }
                "TEMPLATE" => {
                    let template = parse_template(c, ctx)?;
                    insert_first(&mut self.templates, template.id.clone(), template);
                }
                "COPPER" => {
                    let copper = parse_copper(c, ctx)?;
                    insert_first(&mut self.coppers, copper.id.clone(), copper);
                }
                "TEXT" => {
                    let mut text = Text::default();
                    text.parse(c, ctx, true)?;
                    insert_first(&mut self.texts, text.id.clone(), text);
                }
                "DOCSYMBOL" => {
                    let symbol = DocumentationSymbol::parse(c, ctx)?;
                    insert_first(&mut self.documentation_symbols, symbol.id.clone(), symbol);
                }
                "DIMENSIONS" if !dimensions_parsed => {
                    for d in &c.children {
                        if Dimension::is_dimension(d) {
                            let dim = Dimension::parse(d, ctx)?;
                            insert_first(&mut self.dimensions, dim.id.clone(), dim);
                        } else {
                            ctx.log.warn_unknown_node(&d.name, &c.name);
                        }
                    }
                    dimensions_parsed = true;
                }
                "DRILLTABLE" => {
                    let table = parse_drill_table(c, ctx)?;
                    insert_first(&mut self.drill_tables, table.id.clone(), table);
                }
                "VHIERARCHY" => self.variant_hierarchy.parse(c, ctx)?,
                "ERRORMARK" => {}
                _ => ctx.log.warn_unknown_node(&c.name, &node.name),
            }
        }
        Ok(())
    }
}

fn parse_board(node: &XNode, ctx: &mut ParserContext) -> Result<CadstarBoard> {
    let mut board = CadstarBoard { id: attr(node, 0)?, line_code_id: attr(node, 1)?, ..Default::default() };
    let location = format!("BOARD {}", board.id);
    if node.children.is_empty() {
        return Err(missing_node("Shape", &location));
    }
    let mut shape_is_initialised = false;
    for c in &node.children {
        if !shape_is_initialised && Shape::is_shape(c) {
            board.shape.parse(c, ctx)?;
            shape_is_initialised = true;
            continue;
        }
        match c.name.as_str() {
            "ATTR" => parse_attr_into(c, ctx, &mut board.attribute_values)?,
            "FIX" => board.fixed = true,
            "GROUPREF" => board.group_id = attr(c, 0)?,
            "REUSEBLOCKREF" => board.reuse_block_ref.parse(c, ctx)?,
            _ => ctx.log.warn_unknown_node(&c.name, &location),
        }
    }
    Ok(board)
}

fn parse_area(node: &XNode, ctx: &mut ParserContext) -> Result<Area> {
    let mut area = Area {
        id: attr(node, 0)?,
        line_code_id: attr(node, 1)?,
        name: attr(node, 2)?,
        layer_id: attr(node, 4)?,
        shape: Shape::default(),
        rule_set_id: String::new(),
        fixed: false,
        placement: false,
        routing: false,
        keepout: false,
        no_tracks: false,
        no_vias: false,
        area_height: UNDEFINED_VALUE,
        group_id: String::new(),
        reuse_block_ref: ReuseBlockRef::default(),
        attribute_values: BTreeMap::new(),
    };
    let location = format!("AREA {}", area.id);
    if node.children.is_empty() {
        return Err(missing_node("Shape", &location));
    }
    let mut shape_is_initialised = false;
    for c in &node.children {
        if !shape_is_initialised && Shape::is_shape(c) {
            area.shape.parse(c, ctx)?;
            shape_is_initialised = true;
            continue;
        }
        match c.name.as_str() {
            "FIX" => area.fixed = true,
            "USAGE" => {
                for value in &c.attrs {
                    match value.as_str() {
                        "PLACEMENT" => area.placement = true,
                        "ROUTING" => area.routing = true,
                        "KEEPOUT" => area.keepout = true,
                        "NO_TRACKS" => area.no_tracks = true,
                        "NO_VIAS" => area.no_vias = true,
                        _ => ctx.log.warn_unknown_parameter(value, &location),
                    }
                }
                check_no_child_nodes(c, &mut ctx.log);
            }
            "AREAHEIGHT" => area.area_height = attr_long(c, 0)?,
            "GROUPREF" => area.group_id = attr(c, 0)?,
            "REUSEBLOCKREF" => area.reuse_block_ref.parse(c, ctx)?,
            "ATTR" => parse_attr_into(c, ctx, &mut area.attribute_values)?,
            _ => ctx.log.warn_unknown_node(&c.name, &location),
        }
    }
    Ok(area)
}

fn parse_template(node: &XNode, ctx: &mut ParserContext) -> Result<Template> {
    let mut template = Template {
        id: attr(node, 0)?,
        line_code_id: attr(node, 1)?,
        name: attr(node, 2)?,
        net_id: attr(node, 3)?,
        layer_id: attr(node, 4)?,
        ..Default::default()
    };
    let (mut shape_parsed, mut pouring_parsed) = (false, false);
    for c in &node.children {
        if !shape_parsed && Shape::is_shape(c) {
            template.shape.parse(c, ctx)?;
            shape_parsed = true;
            continue;
        }
        match c.name.as_str() {
            "POURING" if !pouring_parsed => {
                template.pouring.parse(c, ctx)?;
                pouring_parsed = true;
            }
            "FIX" => template.fixed = true,
            "GROUPREF" => template.group_id = attr(c, 0)?,
            "REUSEBLOCKREF" => template.reuse_block_ref.parse(c, ctx)?,
            "ATTR" => parse_attr_into(c, ctx, &mut template.attribute_values)?,
            _ => ctx.log.warn_unknown_node(&c.name, "TEMPLATE"),
        }
    }
    Ok(template)
}

fn parse_copper(node: &XNode, ctx: &mut ParserContext) -> Result<Copper> {
    let mut copper = Copper { id: attr(node, 0)?, copper_code_id: attr(node, 1)?, layer_id: attr(node, 2)?, ..Default::default() };
    let (mut shape_parsed, mut net_ref_parsed) = (false, false);
    for c in &node.children {
        if !shape_parsed && Shape::is_shape(c) {
            copper.shape.parse(c, ctx)?;
            shape_parsed = true;
            continue;
        }
        match c.name.as_str() {
            "NETREF" if !net_ref_parsed => {
                copper.net_ref.net_id = attr(c, 0)?;
                for t in &c.children {
                    match t.name.as_str() {
                        "TERM" => {
                            let mut term = CopperTerm { id: attr_long(t, 0)?, ..Default::default() };
                            let mut location_parsed = false;
                            for p in &t.children {
                                if !location_parsed && p.name == "PT" {
                                    term.location.parse(p)?;
                                    location_parsed = true;
                                } else if p.name == "FIX" {
                                    term.fixed = true;
                                } else {
                                    ctx.log.warn_unknown_node(&p.name, &t.name);
                                }
                            }
                            insert_first(&mut copper.net_ref.copper_terminals, term.id, term);
                        }
                        "FIX" => copper.net_ref.fixed = true,
                        _ => ctx.log.warn_unknown_node(&t.name, "NETREF"),
                    }
                }
                net_ref_parsed = true;
            }
            "FIX" => copper.fixed = true,
            "GROUPREF" => copper.group_id = attr(c, 0)?,
            "REUSEBLOCKREF" => copper.reuse_block_ref.parse(c, ctx)?,
            "POURED" => copper.poured_template_id = attr(c, 0)?,
            "ATTR" => parse_attr_into(c, ctx, &mut copper.attribute_values)?,
            _ => ctx.log.warn_unknown_node(&c.name, "TEMPLATE"),
        }
    }
    Ok(copper)
}

fn parse_drill_table(node: &XNode, ctx: &mut ParserContext) -> Result<DrillTable> {
    let mut table = DrillTable { id: attr(node, 0)?, layer_id: attr(node, 1)?, ..Default::default() };
    let mut position_parsed = false;
    for c in &node.children {
        match c.name.as_str() {
            "PT" if !position_parsed => {
                table.position.parse(c)?;
                position_parsed = true;
            }
            "ORIENT" => table.orient_angle = attr_long(c, 0)?,
            "MIRROR" => table.mirror = true,
            "FIX" => table.fixed = true,
            "READABILITY" => table.readability = parse_readability(c, ctx)?,
            "GROUPREF" => table.group_id = attr(c, 0)?,
            "REUSEBLOCKREF" => table.reuse_block_ref.parse(c, ctx)?,
            _ => ctx.log.warn_unknown_node(&c.name, &node.name),
        }
    }
    Ok(table)
}
