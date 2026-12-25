// Port of KiCad 10.0.8 eeschema/sch_io/cadstar/cadstar_sch_archive_parser.cpp (symbols, buses, blocks, nets and the schematic section).

use std::collections::BTreeMap;

use super::archive::*;
use super::archive_items::*;
use super::archive_parser::*;
use super::sch_parser::Terminal;

#[derive(Debug, Clone, Default)]
pub struct Comp {
    pub designator: String,
    pub read_only: bool,
    pub has_location: bool,
    pub attr_loc: AttributeLocation,
}

impl Comp {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.designator = attr(node, 0)?;
        for c in &node.children {
            match c.name.as_str() {
                "READONLY" => self.read_only = true,
                "ATTRLOC" => {
                    self.attr_loc.parse(c, ctx)?;
                    self.has_location = true;
                }
                _ => ctx.log.warn_unknown_node(&c.name, &node.name),
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct PartRef {
    pub ref_id: String,
    pub read_only: bool,
    pub has_location: bool,
    pub attr_loc: AttributeLocation,
}

impl PartRef {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.ref_id = attr(node, 0)?;
        for c in &node.children {
            match c.name.as_str() {
                "READONLY" => self.read_only = true,
                "ATTRLOC" => {
                    self.attr_loc.parse(c, ctx)?;
                    self.has_location = true;
                }
                _ => ctx.log.warn_unknown_node(&c.name, &node.name),
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct TermAttr {
    pub terminal_id: i64,
    pub attributes: Vec<AttributeValue>,
}

impl TermAttr {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.terminal_id = attr_long(node, 0)?;
        for c in &node.children {
            if c.name == "ATTR" {
                self.attributes.push(AttributeValue::parse_new(c, ctx)?);
            } else {
                ctx.log.warn_unknown_node(&c.name, &node.name);
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct SymPinNameLabel {
    pub terminal_id: i64,
    pub name_or_label: String,
    pub has_location: bool,
    pub attr_loc: AttributeLocation,
}

impl SymPinNameLabel {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.terminal_id = attr_long(node, 0)?;
        self.name_or_label = attr(node, 1)?;
        self.has_location = parse_only_child(node, "ATTRLOC", ctx, |c, ctx| self.attr_loc.parse(c, ctx))?;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SymbolVariantType {
    #[default]
    GlobalSignal,
    SignalRef,
    Testpoint,
}

#[derive(Debug, Clone, Default)]
pub struct SymbolVariant {
    pub type_: SymbolVariantType,
    pub reference: String,
}

impl SymbolVariant {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        for (index, c) in node.children.iter().enumerate() {
            match c.name.as_str() {
                "SIGNALREF" => {
                    self.type_ = SymbolVariantType::SignalRef;
                    check_no_next_nodes(node, index, &mut ctx.log);
                }
                "GLOBALSIGNAL" => {
                    self.type_ = SymbolVariantType::GlobalSignal;
                    self.reference = attr(c, 0)?;
                }
                "TESTPOINT" => {
                    self.type_ = SymbolVariantType::Testpoint;
                    check_no_next_nodes(node, index, &mut ctx.log);
                }
                _ => ctx.log.warn_unknown_node(&c.name, &node.name),
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct SignalReferenceLink {
    pub base: AttributeLocation,
    pub text: String,
}

impl SignalReferenceLink {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.base.text_code_id = attr(node, 0)?;
        self.base.layer_id = attr(node, 2)?;
        for c in &node.children {
            if self.base.parse_sub_node(c, ctx)? {
                continue;
            }
            if c.name == "SIGREFTEXT" {
                self.text = attr(node, 0)?;
            } else {
                ctx.log.warn_unknown_node(&c.name, &node.name);
            }
        }
        if self.base.position.x == UNDEFINED_VALUE as i32 || self.base.position.y == UNDEFINED_VALUE as i32 {
            return Err(missing_node("PT", &node.name));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct PinNum {
    pub terminal_id: i64,
    pub pin_num: i64,
    pub has_location: bool,
    pub attr_loc: AttributeLocation,
}

impl PinNum {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.terminal_id = attr_long(node, 0)?;
        self.pin_num = attr_long(node, 1)?;
        self.has_location = parse_only_child(node, "ATTRLOC", ctx, |c, ctx| self.attr_loc.parse(c, ctx))?;
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct Symbol {
    pub id: String,
    pub symdef_id: String,
    pub layer_id: String,
    pub origin: Point,
    pub group_id: String,
    pub reuse_block_ref: ReuseBlockRef,
    pub orient_angle: i64,
    pub mirror: bool,
    pub fixed: bool,
    pub scale_ratio_numerator: i64,
    pub scale_ratio_denominator: i64,
    pub readability: Readability,
    pub is_component: bool,
    pub component_ref: Comp,
    pub has_part_ref: bool,
    pub part_ref: PartRef,
    pub part_name_visible: bool,
    pub gate_id: String,
    pub is_symbol_variant: bool,
    pub symbol_variant: SymbolVariant,
    pub sig_ref_link: SignalReferenceLink,
    pub variant_parent_symbol_id: String,
    pub variant_id: String,
    pub terminal_attributes: BTreeMap<i64, TermAttr>,
    pub pin_labels: BTreeMap<i64, SymPinNameLabel>,
    pub pin_names: BTreeMap<i64, SymPinNameLabel>,
    pub pin_numbers: BTreeMap<i64, PinNum>,
    pub attribute_values: BTreeMap<String, AttributeValue>,
}

impl Default for Symbol {
    fn default() -> Symbol {
        Symbol {
            id: String::new(),
            symdef_id: String::new(),
            layer_id: String::new(),
            origin: Point::default(),
            group_id: String::new(),
            reuse_block_ref: ReuseBlockRef::default(),
            orient_angle: 0,
            mirror: false,
            fixed: false,
            scale_ratio_numerator: 1,
            scale_ratio_denominator: 1,
            readability: Readability::BottomToTop,
            is_component: false,
            component_ref: Comp::default(),
            has_part_ref: false,
            part_ref: PartRef::default(),
            part_name_visible: true,
            gate_id: String::new(),
            is_symbol_variant: false,
            symbol_variant: SymbolVariant::default(),
            sig_ref_link: SignalReferenceLink::default(),
            variant_parent_symbol_id: String::new(),
            variant_id: String::new(),
            terminal_attributes: BTreeMap::new(),
            pin_labels: BTreeMap::new(),
            pin_names: BTreeMap::new(),
            pin_numbers: BTreeMap::new(),
            attribute_values: BTreeMap::new(),
        }
    }
}

impl Symbol {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.id = attr(node, 0)?;
        self.symdef_id = attr(node, 1)?;
        self.layer_id = attr(node, 2)?;
        let mut origin_parsed = false;
        let location = format!("SYMBOL -> {}", self.id);
        for c in &node.children {
            match c.name.as_str() {
                "PT" if !origin_parsed => {
                    self.origin.parse(c)?;
                    origin_parsed = true;
                }
                "COMP" => {
                    self.component_ref.parse(c, ctx)?;
                    self.is_component = true;
                }
                "PARTREF" => {
                    self.part_ref.parse(c, ctx)?;
                    self.has_part_ref = true;
                }
                "PARTNAMENOTVISIBLE" => self.part_name_visible = false,
                "VSYMMASTER" => {
                    self.variant_parent_symbol_id = attr(c, 0)?;
                    self.variant_id = attr(c, 1)?;
                }
                "GROUPREF" => self.group_id = attr(c, 0)?,
                "REUSEBLOCKREF" => self.reuse_block_ref.parse(c, ctx)?,
                "SIGNALREFERENCELINK" => self.sig_ref_link.parse(c, ctx)?,
                "ORIENT" => self.orient_angle = attr_long(c, 0)?,
                "MIRROR" => self.mirror = true,
                "FIX" => self.fixed = true,
                "SCALE" => {
                    self.scale_ratio_numerator = attr_long(c, 0)?;
                    self.scale_ratio_denominator = attr_long(c, 1)?;
                }
                "READABILITY" => self.readability = parse_readability(c, ctx)?,
                "GATE" => self.gate_id = attr(c, 0)?,
                "SYMBOLVARIANT" => {
                    self.is_symbol_variant = true;
                    self.symbol_variant.parse(c, ctx)?;
                }
                "TERMATTR" => {
                    let mut termattr = TermAttr::default();
                    termattr.parse(c, ctx)?;
                    insert_first(&mut self.terminal_attributes, termattr.terminal_id, termattr);
                }
                "SYMPINLABEL" => {
                    let mut label = SymPinNameLabel::default();
                    label.parse(c, ctx)?;
                    insert_first(&mut self.pin_labels, label.terminal_id, label);
                }
                "SYMPINNAME" => {
                    let mut name = SymPinNameLabel::default();
                    name.parse(c, ctx)?;
                    insert_first(&mut self.pin_names, name.terminal_id, name);
                }
                "PINNUM" => {
                    let mut pin_num = PinNum::default();
                    pin_num.parse(c, ctx)?;
                    insert_first(&mut self.pin_numbers, pin_num.terminal_id, pin_num);
                }
                "ATTR" => insert_attribute(&mut self.attribute_values, c, ctx)?,
                _ => ctx.log.warn_unknown_node(&c.name, &location),
            }
        }
        if !origin_parsed {
            return Err(missing_parameter("PT", &node.name));
        }
        Ok(())
    }
}

fn parse_only_child(node: &XNode, name: &str, ctx: &mut ParserContext, mut parse: impl FnMut(&XNode, &mut ParserContext) -> Result<()>) -> Result<bool> {
    let mut found = false;
    for c in &node.children {
        if c.name == name {
            parse(c, ctx)?;
            found = true;
        } else {
            ctx.log.warn_unknown_node(&c.name, &node.name);
        }
    }
    Ok(found)
}

pub fn parse_sig_loc(label: &mut AttributeLocation, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
    label.text_code_id = attr(node, 0)?;
    for c in &node.children {
        if !label.parse_sub_node(c, ctx)? {
            ctx.log.warn_unknown_node(&c.name, &node.name);
        }
    }
    if label.position.x == UNDEFINED_VALUE as i32 || label.position.y == UNDEFINED_VALUE as i32 {
        return Err(missing_node("PT", &node.name));
    }
    Ok(())
}

#[derive(Debug, Clone, Default)]
pub struct Bus {
    pub id: String,
    pub line_code_id: String,
    pub layer_id: String,
    pub shape: Shape,
    pub name: String,
    pub has_bus_label: bool,
    pub bus_label: AttributeLocation,
}

impl Bus {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.id = attr(node, 0)?;
        self.line_code_id = attr(node, 1)?;
        self.layer_id = attr(node, 2)?;
        for c in &node.children {
            if Shape::is_shape(c) {
                self.shape.parse(c, ctx)?;
            } else if c.name == "BUSNAME" {
                self.name = attr(c, 0)?;
                if let Some(sub) = c.children.first() {
                    if sub.name == "SIGLOC" {
                        parse_sig_loc(&mut self.bus_label, sub, ctx)?;
                        self.has_bus_label = true;
                    } else {
                        ctx.log.warn_unknown_node(&sub.name, &c.name);
                    }
                }
            } else {
                ctx.log.warn_unknown_node(&c.name, &node.name);
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BlockType {
    #[default]
    Clone,
    Parent,
    Child,
}

#[derive(Debug, Clone, Default)]
pub struct Block {
    pub id: String,
    pub type_: BlockType,
    pub layer_id: String,
    pub assoc_layer_id: String,
    pub name: String,
    pub has_block_label: bool,
    pub block_label: AttributeLocation,
    pub terminals: BTreeMap<i64, Terminal>,
    pub figures: BTreeMap<String, Figure>,
}

impl Block {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.id = attr(node, 0)?;
        self.layer_id = attr(node, 2)?;
        for c in &node.children {
            match c.name.as_str() {
                "CLONE" => self.type_ = BlockType::Clone,
                "PARENT" => {
                    self.type_ = BlockType::Parent;
                    self.assoc_layer_id = attr(c, 0)?;
                }
                "CHILD" => {
                    self.type_ = BlockType::Child;
                    self.assoc_layer_id = attr(c, 0)?;
                }
                "BLOCKNAME" => {
                    self.name = attr(c, 0)?;
                    if let Some(sub) = c.children.first() {
                        if sub.name == "ATTRLOC" {
                            self.block_label.parse(sub, ctx)?;
                            self.has_block_label = true;
                        } else {
                            ctx.log.warn_unknown_node(&sub.name, &c.name);
                        }
                    }
                }
                "TERMINAL" => {
                    let mut term = Terminal::default();
                    term.parse(c, ctx)?;
                    insert_first(&mut self.terminals, term.id, term);
                }
                "FIGURE" => insert_figure(&mut self.figures, c, ctx)?,
                _ => ctx.log.warn_unknown_node(&c.name, &node.name),
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct JunctionSch {
    pub base: Junction,
    pub terminal_code_id: String,
    pub has_net_label: bool,
    pub net_label: AttributeLocation,
}

impl JunctionSch {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.base.parse_identifiers(node)?;
        self.terminal_code_id = attr(node, 1)?;
        self.base.layer_id = attr(node, 2)?;
        for c in &node.children {
            if self.base.parse_sub_node(c, ctx)? {
                continue;
            }
            if c.name == "SIGLOC" {
                parse_sig_loc(&mut self.net_label, c, ctx)?;
                self.has_net_label = true;
            } else {
                ctx.log.warn_unknown_node(&c.name, &node.name);
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct SymTerm {
    pub id: String,
    pub symbol_id: String,
    pub terminal_id: i64,
    pub has_net_label: bool,
    pub net_label: AttributeLocation,
}

impl SymTerm {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.id = attr(node, 0)?;
        self.symbol_id = attr(node, 1)?;
        self.terminal_id = attr_long(node, 2)?;
        self.has_net_label = parse_only_child(node, "SIGLOC", ctx, |c, ctx| parse_sig_loc(&mut self.net_label, c, ctx))?;
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct BusTerm {
    pub id: String,
    pub bus_id: String,
    pub first_point: Point,
    pub second_point: Point,
    pub has_net_label: bool,
    pub net_label: AttributeLocation,
}

impl BusTerm {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.id = attr(node, 0)?;
        self.bus_id = attr(node, 1)?;
        let mut first_point_parsed = false;
        let mut second_point_parsed = false;
        for c in &node.children {
            match c.name.as_str() {
                "SIGLOC" => {
                    parse_sig_loc(&mut self.net_label, c, ctx)?;
                    self.has_net_label = true;
                }
                "PT" if !first_point_parsed => {
                    self.first_point.parse(c)?;
                    first_point_parsed = true;
                }
                "PT" if !second_point_parsed => {
                    self.second_point.parse(c)?;
                    second_point_parsed = true;
                }
                _ => ctx.log.warn_unknown_node(&c.name, &node.name),
            }
        }
        if !first_point_parsed || !second_point_parsed {
            return Err(missing_node("PT", &node.name));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct BlockTerm {
    pub id: String,
    pub block_id: String,
    pub terminal_id: i64,
    pub has_net_label: bool,
    pub net_label: AttributeLocation,
}

impl BlockTerm {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.id = attr(node, 0)?;
        self.block_id = attr(node, 1)?;
        self.terminal_id = attr_long(node, 2)?;
        self.has_net_label = parse_only_child(node, "SIGLOC", ctx, |c, ctx| parse_sig_loc(&mut self.net_label, c, ctx))?;
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct Dangler {
    pub id: String,
    pub terminal_code_id: String,
    pub layer_id: String,
    pub position: Point,
    pub has_net_label: bool,
    pub net_label: AttributeLocation,
}

impl Dangler {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.id = attr(node, 0)?;
        self.terminal_code_id = attr(node, 1)?;
        self.layer_id = attr(node, 2)?;
        let mut position_parsed = false;
        for c in &node.children {
            match c.name.as_str() {
                "SIGLOC" => {
                    parse_sig_loc(&mut self.net_label, c, ctx)?;
                    self.has_net_label = true;
                }
                "PT" if !position_parsed => {
                    self.position.parse(c)?;
                    position_parsed = true;
                }
                _ => ctx.log.warn_unknown_node(&c.name, &node.name),
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct ConnectionSch {
    pub base: Connection,
    pub layer_id: String,
    pub path: Vec<Vertex>,
    pub connection_line_code: String,
}

impl ConnectionSch {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.base.parse_identifiers(node)?;
        self.layer_id = attr(node, 3)?;
        for c in &node.children {
            if self.base.parse_sub_node(c, ctx)? {
                continue;
            }
            match c.name.as_str() {
                "PATH" => self.path = parse_all_child_vertices(c, ctx, true)?,
                "CONLINECODE" => self.connection_line_code = attr(c, 0)?,
                _ => ctx.log.warn_unknown_node(&c.name, "CONN"),
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct NetSch {
    pub base: Net,
    pub junctions: BTreeMap<String, JunctionSch>,
    pub terminals: BTreeMap<String, SymTerm>,
    pub bus_terminals: BTreeMap<String, BusTerm>,
    pub block_terminals: BTreeMap<String, BlockTerm>,
    pub danglers: BTreeMap<String, Dangler>,
    pub connections: Vec<ConnectionSch>,
}

impl NetSch {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.base.parse_identifiers(node)?;
        for c in &node.children {
            if c.name == "JPT" {
                let mut jpt = JunctionSch::default();
                jpt.parse(c, ctx)?;
                insert_first(&mut self.junctions, jpt.base.id.clone(), jpt);
                continue;
            }
            if self.base.parse_sub_node(c, ctx)? {
                continue;
            }
            match c.name.as_str() {
                "TERM" => {
                    let mut pin = SymTerm::default();
                    pin.parse(c, ctx)?;
                    insert_first(&mut self.terminals, pin.id.clone(), pin);
                }
                "BUSTERM" => {
                    let mut bt = BusTerm::default();
                    bt.parse(c, ctx)?;
                    insert_first(&mut self.bus_terminals, bt.id.clone(), bt);
                }
                "BLOCKTERM" => {
                    let mut bt = BlockTerm::default();
                    bt.parse(c, ctx)?;
                    insert_first(&mut self.block_terminals, bt.id.clone(), bt);
                }
                "DANGLER" => {
                    let mut dang = Dangler::default();
                    dang.parse(c, ctx)?;
                    insert_first(&mut self.danglers, dang.id.clone(), dang);
                }
                "CONN" => {
                    let mut conn = ConnectionSch::default();
                    conn.parse(c, ctx)?;
                    self.connections.push(conn);
                }
                _ => ctx.log.warn_unknown_node(&c.name, "NET"),
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct CadstarSchematic {
    pub groups: BTreeMap<String, Group>,
    pub reuse_blocks: BTreeMap<String, ReuseBlock>,
    pub figures: BTreeMap<String, Figure>,
    pub symbols: BTreeMap<String, Symbol>,
    pub buses: BTreeMap<String, Bus>,
    pub blocks: BTreeMap<String, Block>,
    pub nets: BTreeMap<String, NetSch>,
    pub texts: BTreeMap<String, Text>,
    pub documentation_symbols: BTreeMap<String, DocumentationSymbol>,
    pub variant_hierarchy: VariantHierarchy,
}

impl CadstarSchematic {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        for c in &node.children {
            match c.name.as_str() {
                "GROUP" => {
                    let mut group = Group::default();
                    group.parse(c, ctx)?;
                    insert_first(&mut self.groups, group.id.clone(), group);
                }
                "REUSEBLOCK" => {
                    let mut reuseblock = ReuseBlock::default();
                    reuseblock.parse(c, ctx)?;
                    insert_first(&mut self.reuse_blocks, reuseblock.id.clone(), reuseblock);
                }
                "FIGURE" => insert_figure(&mut self.figures, c, ctx)?,
                "SYMBOL" => {
                    let mut sym = Symbol::default();
                    sym.parse(c, ctx)?;
                    insert_first(&mut self.symbols, sym.id.clone(), sym);
                }
                "BUS" => {
                    let mut bus = Bus::default();
                    bus.parse(c, ctx)?;
                    insert_first(&mut self.buses, bus.id.clone(), bus);
                }
                "BLOCK" => {
                    let mut block = Block::default();
                    block.parse(c, ctx)?;
                    insert_first(&mut self.blocks, block.id.clone(), block);
                }
                "NET" => {
                    let mut net = NetSch::default();
                    net.parse(c, ctx)?;
                    insert_first(&mut self.nets, net.base.id.clone(), net);
                }
                "TEXT" => {
                    let mut txt = Text::default();
                    txt.parse(c, ctx, true)?;
                    insert_first(&mut self.texts, txt.id.clone(), txt);
                }
                "DOCSYMBOL" => {
                    let docsym = DocumentationSymbol::parse(c, ctx)?;
                    insert_first(&mut self.documentation_symbols, docsym.id.clone(), docsym);
                }
                "VHIERARCHY" => self.variant_hierarchy.parse(c, ctx)?,
                _ => ctx.log.warn_unknown_node(&c.name, &node.name),
            }
        }
        Ok(())
    }
}
