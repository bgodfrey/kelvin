// Port of KiCad 10.0.8 common/io/cadstar/cadstar_archive_parser.cpp (parts).

use std::collections::BTreeMap;

use super::archive::*;
use super::archive_items::*;
use super::archive_parser::*;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CadstarPinType {
    #[default]
    Uncommitted,
    PinInput,
    OutputOr,
    OutputNotOr,
    OutputNotNormOr,
    Power,
    Ground,
    TristateBidir,
    TristateInput,
    TristateDriver,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CadstarPinPosition {
    #[default]
    TopRight,
    TopLeft,
    BottomLeft,
    BottomRight,
}

impl CadstarPinPosition {
    pub fn from_long(value: i64) -> CadstarPinPosition {
        match value {
            1 => CadstarPinPosition::TopLeft,
            2 => CadstarPinPosition::BottomLeft,
            3 => CadstarPinPosition::BottomRight,
            _ => CadstarPinPosition::TopRight,
        }
    }
}

pub fn get_pin_type(node: &XNode, ctx: &mut ParserContext) -> Result<CadstarPinType> {
    let value = attr(node, 0)?;
    use CadstarPinType::*;
    Ok(match value.as_str() {
        "INPUT" => PinInput,
        "OUTPUT_OR" => OutputOr,
        "OUTPUT_NOT_OR" => OutputNotOr,
        "OUTPUT_NOT_NORM_OR" => OutputNotNormOr,
        "POWER" => Power,
        "GROUND" => Ground,
        "TRISTATE_BIDIR" => TristateBidir,
        "TRISTATE_INPUT" => TristateInput,
        "TRISTATE_DRIVER" => TristateDriver,
        _ => {
            ctx.log.warn_unknown_parameter(&value, &node.name);
            Uncommitted
        }
    })
}

#[derive(Debug, Clone, Default)]
pub struct Gate {
    pub id: String,
    pub name: String,
    pub alternate: String,
    pub pin_count: i64,
}

#[derive(Debug, Clone)]
pub struct DefinitionPin {
    pub id: i64,
    pub identifier: String,
    pub name: String,
    pub label: String,
    pub signal: String,
    pub terminal_gate: String,
    pub terminal_pin: i64,
    pub type_: CadstarPinType,
    pub load: i64,
    pub position: CadstarPinPosition,
}

impl Default for DefinitionPin {
    fn default() -> DefinitionPin {
        DefinitionPin {
            id: UNDEFINED_VALUE,
            identifier: String::new(),
            name: String::new(),
            label: String::new(),
            signal: String::new(),
            terminal_gate: String::new(),
            terminal_pin: 0,
            type_: CadstarPinType::Uncommitted,
            load: UNDEFINED_VALUE,
            position: CadstarPinPosition::TopRight,
        }
    }
}

impl DefinitionPin {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.id = attr_long(node, 0)?;
        for c in &node.children {
            match c.name.as_str() {
                "PINNAME" => self.name = attr(c, 0)?,
                "PINLABEL" => self.label = attr(c, 0)?,
                "PINSIGNAL" => self.signal = attr(c, 0)?,
                "PINTERM" => {
                    self.terminal_gate = attr(c, 0)?;
                    self.terminal_pin = attr_long(c, 1)?;
                }
                "PINTYPE" => self.type_ = get_pin_type(c, ctx)?,
                "PINLOAD" => self.load = attr_long(c, 0)?,
                "PINPOSITION" => self.position = CadstarPinPosition::from_long(attr_long(c, 0)?),
                "PINIDENTIFIER" => self.identifier = attr(c, 0)?,
                _ => ctx.log.warn_unknown_node(&c.name, &node.name),
            }
        }
        Ok(())
    }
}

fn parse_pin_id_list(node: &XNode, ctx: &mut ParserContext) -> Result<Vec<i64>> {
    let mut ids = Vec::new();
    for value in &node.attrs {
        ids.push(to_long(value).ok_or_else(|| unknown_parameter(value, &node.name))?);
    }
    check_no_child_nodes(node, &mut ctx.log);
    Ok(ids)
}

#[derive(Debug, Clone, Default)]
pub struct SwapGroup {
    pub gate_name: String,
    pub external: bool,
    pub swap_gates: Vec<Vec<i64>>,
}

#[derive(Debug, Clone)]
pub struct PartDefinition {
    pub name: String,
    pub hide_pin_names: bool,
    pub max_pin_count: i64,
    pub gate_symbols: BTreeMap<String, Gate>,
    pub pins: BTreeMap<i64, DefinitionPin>,
    pub attribute_values: BTreeMap<String, AttributeValue>,
    pub pin_equivalences: Vec<Vec<i64>>,
    pub swap_groups: Vec<SwapGroup>,
}

impl Default for PartDefinition {
    fn default() -> PartDefinition {
        PartDefinition {
            name: String::new(),
            hide_pin_names: false,
            max_pin_count: UNDEFINED_VALUE,
            gate_symbols: BTreeMap::new(),
            pins: BTreeMap::new(),
            attribute_values: BTreeMap::new(),
            pin_equivalences: Vec::new(),
            swap_groups: Vec::new(),
        }
    }
}

impl PartDefinition {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.name = attr(node, 0)?;
        for c in &node.children {
            match c.name.as_str() {
                "HIDEPINNAMES" => self.hide_pin_names = true,
                "MAXPIN" => self.max_pin_count = attr_long(c, 0)?,
                "GATEDEFINITION" => {
                    let gate = Gate { id: attr(c, 0)?, name: attr(c, 1)?, alternate: attr(c, 2)?, pin_count: attr_long(c, 3)? };
                    check_no_child_nodes(c, &mut ctx.log);
                    insert_first(&mut self.gate_symbols, gate.id.clone(), gate);
                }
                "PARTDEFINITIONPIN" => {
                    let mut pin = DefinitionPin::default();
                    pin.parse(c, ctx)?;
                    insert_first(&mut self.pins, pin.id, pin);
                }
                "ATTR" => insert_attribute(&mut self.attribute_values, c, ctx)?,
                "PINEQUIVALENCE" => self.pin_equivalences.push(parse_pin_id_list(c, ctx)?),
                "SWAPGROUP" => {
                    let mut group = SwapGroup { gate_name: attr(c, 0)?, ..Default::default() };
                    for g in &c.children {
                        match g.name.as_str() {
                            "EXTERNAL" => group.external = true,
                            "SWAPGATE" => group.swap_gates.push(parse_pin_id_list(g, ctx)?),
                            _ => ctx.log.warn_unknown_node(&g.name, &c.name),
                        }
                    }
                    self.swap_groups.push(group);
                }
                _ => ctx.log.warn_unknown_node(&c.name, &node.name),
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct PartPin {
    pub id: i64,
    pub name: String,
    pub type_: CadstarPinType,
    pub identifier: String,
}

#[derive(Debug, Clone, Default)]
pub struct Part {
    pub id: String,
    pub name: String,
    pub version: i64,
    pub definition: PartDefinition,
    pub part_pins: BTreeMap<i64, PartPin>,
    pub hide_pin_names: bool,
    pub attribute_values: BTreeMap<String, AttributeValue>,
}

impl Part {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.id = attr(node, 0)?;
        self.name = attr(node, 1)?;
        for c in &node.children {
            match c.name.as_str() {
                "VERSION" => self.version = attr_long(c, 0)?,
                "HIDEPINNAMES" => self.hide_pin_names = true,
                "PARTDEFINITION" => self.definition.parse(c, ctx)?,
                "PARTPIN" => {
                    let mut pin = PartPin { id: attr_long(c, 0)?, ..Default::default() };
                    for p in &c.children {
                        match p.name.as_str() {
                            "PINNAME" => pin.name = attr(p, 0)?,
                            "PINTYPE" => pin.type_ = get_pin_type(p, ctx)?,
                            "PINIDENTIFIER" => pin.identifier = attr(p, 0)?,
                            _ => ctx.log.warn_unknown_node(&p.name, &c.name),
                        }
                    }
                    insert_first(&mut self.part_pins, pin.id, pin);
                }
                "ATTR" => insert_attribute(&mut self.attribute_values, c, ctx)?,
                _ => ctx.log.warn_unknown_node(&c.name, &node.name),
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct Parts {
    pub part_definitions: BTreeMap<String, Part>,
}

impl Parts {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        for c in &node.children {
            if c.name == "PART" {
                let mut part = Part::default();
                part.parse(c, ctx)?;
                insert_first(&mut self.part_definitions, part.id.clone(), part);
            } else {
                ctx.log.warn_unknown_node(&c.name, &node.name);
            }
        }
        Ok(())
    }
}
