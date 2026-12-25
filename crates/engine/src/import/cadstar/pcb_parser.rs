// Port of KiCad 10.0.8 pcbnew/pcb_io/cadstar/cadstar_pcb_archive_parser.cpp (header, assignments and library).

use std::collections::BTreeMap;

use super::archive::*;
use super::archive_items::*;
use super::archive_parser::*;
use super::archive_parts::Parts;
use super::pcb_layout::Layout;
use super::pcb_library::Library;

pub const UNDEFINED_PHYSICAL_LAYER: i64 = -1;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MaterialLayerType {
    Construction,
    Electrical,
    #[default]
    NonElectrical,
}

#[derive(Debug, Clone, Default)]
pub struct Material {
    pub id: String,
    pub name: String,
    pub type_: MaterialLayerType,
    pub permittivity: EValue,
    pub loss_tangent: EValue,
    pub resistivity: EValue,
}

impl Material {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.id = attr(node, 0)?;
        self.name = attr(node, 1)?;
        let location = format!("MATERIAL {}", self.name);
        let kind = attr(node, 2)?;
        match kind.as_str() {
            "CONSTRUCTION" => self.type_ = MaterialLayerType::Construction,
            "ELECTRICAL" => self.type_ = MaterialLayerType::Electrical,
            "NONELEC" => self.type_ = MaterialLayerType::NonElectrical,
            _ => ctx.log.warn_unknown_parameter(&kind, &location),
        }
        if node.children.is_empty() {
            return Err(missing_parameter("RESISTIVITY", &location));
        }
        for c in &node.children {
            match c.name.as_str() {
                "RELPERMIT" => parse_child_e_value(c, ctx, &mut self.permittivity)?,
                "LOSSTANGENT" => parse_child_e_value(c, ctx, &mut self.loss_tangent)?,
                "RESISTIVITY" => parse_child_e_value(c, ctx, &mut self.resistivity)?,
                _ => ctx.log.warn_unknown_node(&c.name, &location),
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LayerType {
    #[default]
    Undefined,
    AllLayer,
    AllElec,
    AllDoc,
    NoLayer,
    AssCompCopp,
    JumperLayer,
    Elec,
    Power,
    NonElec,
    Construction,
    Doc,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LayerSubtype {
    #[default]
    None,
    Silkscreen,
    Placement,
    Assembly,
    SolderResist,
    Paste,
    Clearance,
    Rout,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RoutingBias {
    #[default]
    Unbiased,
    X,
    Y,
    AntiRoute,
    Obstacle,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Embedding {
    #[default]
    None,
    Above,
    Below,
}

#[derive(Debug, Clone)]
pub struct Layer {
    pub id: String,
    pub name: String,
    pub description: String,
    pub type_: LayerType,
    pub sub_type: LayerSubtype,
    pub physical_layer: i64,
    pub swap_layer_id: String,
    pub routing_bias: RoutingBias,
    pub thickness: i64,
    pub material_id: String,
    pub embedding: Embedding,
    pub reference_plane: bool,
    pub variant_layer: bool,
}

impl Default for Layer {
    fn default() -> Layer {
        Layer {
            id: String::new(),
            name: String::new(),
            description: String::new(),
            type_: LayerType::Undefined,
            sub_type: LayerSubtype::None,
            physical_layer: UNDEFINED_PHYSICAL_LAYER,
            swap_layer_id: String::new(),
            routing_bias: RoutingBias::Unbiased,
            thickness: 0,
            material_id: String::new(),
            embedding: Embedding::None,
            reference_plane: false,
            variant_layer: false,
        }
    }
}

impl Layer {
    fn process_layer_material_details(&mut self, c: &XNode, ctx: &mut ParserContext) -> Result<()> {
        for t in &c.children {
            match t.name.as_str() {
                "MAKE" | "LAYERHEIGHT" => {
                    if t.name == "LAYERHEIGHT" {
                        self.thickness = attr_long(t, 0)?;
                    } else {
                        self.material_id = attr(t, 0)?;
                        self.thickness = attr_long(t, 1)?;
                    }
                    if let Some(child) = t.children.first() {
                        if child.name == "EMBEDS" {
                            let value = attr(child, 0)?;
                            match value.as_str() {
                                "UPWARDS" => self.embedding = Embedding::Above,
                                "DOWNWARDS" => self.embedding = Embedding::Below,
                                _ => ctx.log.warn_unknown_parameter(&value, &format!("LAYER {} -> EMBEDS", self.name)),
                            }
                        } else {
                            ctx.log.warn_unknown_node(&child.name, &format!("LAYER {}->MAKE", self.name));
                        }
                    }
                }
                "BIAS" => {
                    let bias = attr(t, 0)?;
                    match bias.as_str() {
                        "X_BIASED" => self.routing_bias = RoutingBias::X,
                        "Y_BIASED" => self.routing_bias = RoutingBias::Y,
                        "ANTITRACK" => self.routing_bias = RoutingBias::AntiRoute,
                        "OBSTACLE" => self.routing_bias = RoutingBias::Obstacle,
                        "UNBIASED" => self.routing_bias = RoutingBias::Unbiased,
                        _ => ctx.log.warn_unknown_parameter(&bias, &format!("LAYER {} -> BIAS", self.name)),
                    }
                }
                _ => ctx.log.warn_unknown_node(&t.name, &format!("LAYER {}", self.name)),
            }
        }
        Ok(())
    }

    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.id = attr(node, 0)?;
        self.name = attr(node, 1)?;
        for c in &node.children {
            match c.name.as_str() {
                "ALLDOC" => self.type_ = LayerType::AllDoc,
                "ALLELEC" => self.type_ = LayerType::AllElec,
                "ALLLAYER" => self.type_ = LayerType::AllLayer,
                "ASSCOMPCOPP" => self.type_ = LayerType::AssCompCopp,
                "JUMPERLAYER" => self.type_ = LayerType::JumperLayer,
                "NOLAYER" => self.type_ = LayerType::NoLayer,
                "POWER" | "ELEC" | "NONELEC" => {
                    self.type_ = match c.name.as_str() {
                        "POWER" => LayerType::Power,
                        "ELEC" => LayerType::Elec,
                        _ => LayerType::NonElec,
                    };
                    self.physical_layer = attr_long(c, 0)?;
                    self.process_layer_material_details(c, ctx)?;
                }
                "DOC" => self.type_ = LayerType::Doc,
                "CONSTRUCTION" => {
                    self.type_ = LayerType::Construction;
                    self.process_layer_material_details(c, ctx)?;
                }
                "DESCRIPTION" => self.description = attr(c, 0)?,
                "REFPLANE" => self.reference_plane = true,
                "VLAYER" => self.variant_layer = true,
                "LASUBTYP" => {
                    let sub = attr(c, 0)?;
                    match sub.as_str() {
                        "LAYERSUBTYPE_ASSEMBLY" => self.sub_type = LayerSubtype::Assembly,
                        "LAYERSUBTYPE_PASTE" => self.sub_type = LayerSubtype::Paste,
                        "LAYERSUBTYPE_PLACEMENT" => self.sub_type = LayerSubtype::Placement,
                        "LAYERSUBTYPE_SILKSCREEN" => self.sub_type = LayerSubtype::Silkscreen,
                        "LAYERSUBTYPE_SOLDERRESIST" => self.sub_type = LayerSubtype::SolderResist,
                        "LAYERSUBTYPE_CLEARANCE" => self.sub_type = LayerSubtype::Clearance,
                        "LAYERSUBTYPE_ROUT" => self.sub_type = LayerSubtype::Rout,
                        _ => ctx.log.warn_unknown_parameter(&sub, &format!("LAYER {} {}", self.name, c.name)),
                    }
                }
                _ => ctx.log.warn_unknown_node(&c.name, &format!("LAYER {}", self.name)),
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct LayerDefs {
    pub materials: BTreeMap<String, Material>,
    pub layers: BTreeMap<String, Layer>,
    pub layer_stack: Vec<String>,
}

impl LayerDefs {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        if node.children.is_empty() {
            return Err(missing_parameter("LAYERSTACK", "LAYERDEFS"));
        }
        for c in &node.children {
            match c.name.as_str() {
                "LAYERSTACK" => {
                    self.layer_stack.extend(c.attrs.iter().cloned());
                    check_no_child_nodes(c, &mut ctx.log);
                }
                "MATERIAL" => {
                    let mut material = Material::default();
                    material.parse(c, ctx)?;
                    insert_first(&mut self.materials, material.id.clone(), material);
                }
                "LAYER" => {
                    let mut layer = Layer::default();
                    layer.parse(c, ctx)?;
                    insert_first(&mut self.layers, layer.id.clone(), layer);
                }
                "SWAPPAIR" => {
                    let layer_id = attr(c, 0)?;
                    let swap_layer_id = attr(c, 1)?;
                    self.layers.entry(layer_id).or_default().swap_layer_id = swap_layer_id;
                }
                _ => ctx.log.warn_unknown_node(&c.name, &node.name),
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct CopReassign {
    pub layer_id: String,
    pub copper_width: i64,
}

#[derive(Debug, Clone, Default)]
pub struct CopperCode {
    pub id: String,
    pub name: String,
    pub copper_width: i64,
    pub reassigns: Vec<CopReassign>,
}

#[derive(Debug, Clone, Default)]
pub struct SpaceReassign {
    pub layer_id: String,
    pub spacing: i64,
}

#[derive(Debug, Clone, Default)]
pub struct SpacingCode {
    pub id: String,
    pub spacing: i64,
    pub reassigns: Vec<SpaceReassign>,
}

impl SpacingCode {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.id = attr(node, 0)?;
        self.spacing = attr_long(node, 1)?;
        for c in &node.children {
            if c.name == "SPACEREASSIGN" {
                let reassign = SpaceReassign { layer_id: attr(c, 0)?, spacing: attr_long(c, 1)? };
                check_no_child_nodes(c, &mut ctx.log);
                self.reassigns.push(reassign);
            } else {
                ctx.log.warn_unknown_node(&c.name, &node.name);
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PadShapeType {
    Annulus,
    Bullet,
    #[default]
    Circle,
    Diamond,
    Finger,
    Octagon,
    Rectangle,
    RoundedRect,
    Square,
}

#[derive(Debug, Clone, Copy)]
pub struct CadstarPadShape {
    pub shape_type: PadShapeType,
    pub size: i64,
    pub left_length: i64,
    pub right_length: i64,
    pub internal_feature: i64,
    pub orient_angle: i64,
}

impl Default for CadstarPadShape {
    fn default() -> CadstarPadShape {
        CadstarPadShape {
            shape_type: PadShapeType::Circle,
            size: UNDEFINED_VALUE,
            left_length: UNDEFINED_VALUE,
            right_length: UNDEFINED_VALUE,
            internal_feature: UNDEFINED_VALUE,
            orient_angle: 0,
        }
    }
}

impl CadstarPadShape {
    pub fn is_pad_shape(node: Option<&XNode>) -> bool {
        node.is_some_and(|n| {
            matches!(n.name.as_str(), "ANNULUS" | "BULLET" | "ROUND" | "DIAMOND" | "FINGER" | "OCTAGON" | "RECTANGLE" | "ROUNDED" | "SQUARE")
        })
    }

    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.shape_type = match node.name.as_str() {
            "ANNULUS" => PadShapeType::Annulus,
            "BULLET" => PadShapeType::Bullet,
            "ROUND" => PadShapeType::Circle,
            "DIAMOND" => PadShapeType::Diamond,
            "FINGER" => PadShapeType::Finger,
            "OCTAGON" => PadShapeType::Octagon,
            "RECTANGLE" => PadShapeType::Rectangle,
            "ROUNDED" => PadShapeType::RoundedRect,
            _ => PadShapeType::Square,
        };
        use PadShapeType::*;
        if self.shape_type == Annulus {
            self.size = attr_long(node, 0)?;
            self.internal_feature = attr_long(node, 1)?;
            return Ok(());
        }
        if self.shape_type == RoundedRect {
            self.internal_feature = attr_long(node, 3)?;
        }
        if matches!(self.shape_type, RoundedRect | Bullet | Finger | Rectangle) {
            self.right_length = attr_long(node, 2)?;
            self.left_length = attr_long(node, 1)?;
        }
        if self.shape_type != Circle && let Some(child) = node.children.first() {
            if child.name == "ORIENT" {
                self.orient_angle = attr_long(child, 0)?;
            } else {
                ctx.log.warn_unknown_node(&child.name, &node.name);
            }
            check_no_next_nodes(node, 0, &mut ctx.log);
        }
        self.size = attr_long(node, 0)?;
        Ok(())
    }
}

fn parse_shape_reassign(node: &XNode, ctx: &mut ParserContext) -> Result<(String, Option<CadstarPadShape>)> {
    let layer_id = attr(node, 0)?;
    let shape_node = node.children.first();
    let mut shape = None;
    if CadstarPadShape::is_pad_shape(shape_node) {
        let mut parsed = CadstarPadShape::default();
        parsed.parse(shape_node.expect("shape"), ctx)?;
        shape = Some(parsed);
    } else {
        ctx.log.warn_unknown_node(shape_node.map_or("(empty)", |n| n.name.as_str()), &node.name);
    }
    if shape_node.is_some() {
        check_no_next_nodes(node, 0, &mut ctx.log);
    }
    Ok((layer_id, shape))
}

#[derive(Debug, Clone)]
pub struct PadCode {
    pub id: String,
    pub name: String,
    pub shape: CadstarPadShape,
    pub relief_clearance: i64,
    pub relief_width: i64,
    pub plated: bool,
    pub drill_diameter: i64,
    pub drill_oversize: i64,
    pub slot_length: i64,
    pub slot_orientation: i64,
    pub drill_xoffset: i64,
    pub drill_yoffset: i64,
    pub reassigns: BTreeMap<String, CadstarPadShape>,
}

impl Default for PadCode {
    fn default() -> PadCode {
        PadCode {
            id: String::new(),
            name: String::new(),
            shape: CadstarPadShape::default(),
            relief_clearance: UNDEFINED_VALUE,
            relief_width: UNDEFINED_VALUE,
            plated: true,
            drill_diameter: UNDEFINED_VALUE,
            drill_oversize: UNDEFINED_VALUE,
            slot_length: UNDEFINED_VALUE,
            slot_orientation: 0,
            drill_xoffset: 0,
            drill_yoffset: 0,
            reassigns: BTreeMap::new(),
        }
    }
}

impl PadCode {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.id = attr(node, 0)?;
        self.name = attr(node, 1)?;
        let location = format!("PADCODE -> {}", self.name);
        for c in &node.children {
            if CadstarPadShape::is_pad_shape(Some(c)) {
                self.shape.parse(c, ctx)?;
                continue;
            }
            match c.name.as_str() {
                "CLEARANCE" => self.relief_clearance = attr_long(c, 0)?,
                "RELIEFWIDTH" => self.relief_width = attr_long(c, 0)?,
                "DRILL" => {
                    self.drill_diameter = attr_long(c, 0)?;
                    for s in &c.children {
                        match s.name.as_str() {
                            "NONPLATED" => self.plated = false,
                            "OVERSIZE" => self.drill_oversize = attr_long(s, 0)?,
                            _ => ctx.log.warn_unknown_node(&s.name, &location),
                        }
                    }
                }
                "DRILLLENGTH" => self.slot_length = attr_long(c, 0)?,
                "DRILLORIENTATION" => self.slot_orientation = attr_long(c, 0)?,
                "DRILLXOFFSET" => self.drill_xoffset = attr_long(c, 0)?,
                "DRILLYOFFSET" => self.drill_yoffset = attr_long(c, 0)?,
                "PADREASSIGN" => {
                    if let (layer, Some(shape)) = parse_shape_reassign(c, ctx)? {
                        insert_first(&mut self.reassigns, layer, shape);
                    }
                }
                _ => ctx.log.warn_unknown_node(&c.name, &location),
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct ViaCode {
    pub id: String,
    pub name: String,
    pub shape: CadstarPadShape,
    pub relief_clearance: i64,
    pub relief_width: i64,
    pub drill_diameter: i64,
    pub drill_oversize: i64,
    pub reassigns: BTreeMap<String, CadstarPadShape>,
}

impl Default for ViaCode {
    fn default() -> ViaCode {
        ViaCode {
            id: String::new(),
            name: String::new(),
            shape: CadstarPadShape::default(),
            relief_clearance: UNDEFINED_VALUE,
            relief_width: UNDEFINED_VALUE,
            drill_diameter: UNDEFINED_VALUE,
            drill_oversize: UNDEFINED_VALUE,
            reassigns: BTreeMap::new(),
        }
    }
}

impl ViaCode {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        self.id = attr(node, 0)?;
        self.name = attr(node, 1)?;
        let location = format!("VIACODE -> {}", self.name);
        for c in &node.children {
            if CadstarPadShape::is_pad_shape(Some(c)) {
                self.shape.parse(c, ctx)?;
                continue;
            }
            match c.name.as_str() {
                "CLEARANCE" => self.relief_clearance = attr_long(c, 0)?,
                "RELIEFWIDTH" => self.relief_width = attr_long(c, 0)?,
                "DRILL" => {
                    self.drill_diameter = attr_long(c, 0)?;
                    for s in &c.children {
                        if s.name == "OVERSIZE" {
                            self.drill_oversize = attr_long(s, 0)?;
                        } else {
                            ctx.log.warn_unknown_node(&s.name, &location);
                        }
                    }
                }
                "VIAREASSIGN" => {
                    if let (layer, Some(shape)) = parse_shape_reassign(c, ctx)? {
                        insert_first(&mut self.reassigns, layer, shape);
                    }
                }
                _ => ctx.log.warn_unknown_node(&c.name, &location),
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct LayerPair {
    pub id: String,
    pub name: String,
    pub physical_layer_start: i64,
    pub physical_layer_end: i64,
    pub viacode_id: String,
}

#[derive(Debug, Clone, Default)]
pub struct SpcClassSpace {
    pub spacing_class_id1: String,
    pub spacing_class_id2: String,
    pub layer_id: String,
    pub spacing: i64,
}

#[derive(Debug, Clone, Default)]
pub struct Ruleset {
    pub id: String,
    pub name: String,
    pub area_route_code_id: String,
    pub area_via_code_id: String,
    pub spacing_codes: BTreeMap<String, SpacingCode>,
}

#[derive(Debug, Clone, Default)]
pub struct CodeDefsPcb {
    pub base: CodeDefs,
    pub copper_codes: BTreeMap<String, CopperCode>,
    pub spacing_codes: BTreeMap<String, SpacingCode>,
    pub rulesets: BTreeMap<String, Ruleset>,
    pub pad_codes: BTreeMap<String, PadCode>,
    pub via_codes: BTreeMap<String, ViaCode>,
    pub layer_pairs: BTreeMap<String, LayerPair>,
    pub spacing_classes: Vec<SpcClassSpace>,
}

impl CodeDefsPcb {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        for c in &node.children {
            if self.base.parse_sub_node(c, ctx)? {
                continue;
            }
            match c.name.as_str() {
                "COPPERCODE" => {
                    let mut code = CopperCode { id: attr(c, 0)?, name: attr(c, 1)?, copper_width: attr_long(c, 2)?, reassigns: Vec::new() };
                    for r in &c.children {
                        if r.name == "COPREASSIGN" {
                            code.reassigns.push(CopReassign { layer_id: attr(r, 0)?, copper_width: attr_long(r, 1)? });
                        } else {
                            ctx.log.warn_unknown_node(&r.name, &c.name);
                        }
                    }
                    insert_first(&mut self.copper_codes, code.id.clone(), code);
                }
                "SPACINGCODE" => {
                    let mut code = SpacingCode::default();
                    code.parse(c, ctx)?;
                    insert_first(&mut self.spacing_codes, code.id.clone(), code);
                }
                "RULESET" => {
                    let mut ruleset = Ruleset { id: attr(c, 0)?, name: attr(c, 1)?, ..Default::default() };
                    for r in &c.children {
                        match r.name.as_str() {
                            "ROUCODEREF" => ruleset.area_route_code_id = attr(r, 0)?,
                            "VIACODEREF" => ruleset.area_via_code_id = attr(r, 0)?,
                            "SPACINGCODE" => {
                                let mut code = SpacingCode::default();
                                code.parse(r, ctx)?;
                                insert_first(&mut ruleset.spacing_codes, code.id.clone(), code);
                            }
                            _ => ctx.log.warn_unknown_node(&r.name, &c.name),
                        }
                    }
                    insert_first(&mut self.rulesets, ruleset.id.clone(), ruleset);
                }
                "PADCODE" => {
                    let mut code = PadCode::default();
                    code.parse(c, ctx)?;
                    insert_first(&mut self.pad_codes, code.id.clone(), code);
                }
                "VIACODE" => {
                    let mut code = ViaCode::default();
                    code.parse(c, ctx)?;
                    insert_first(&mut self.via_codes, code.id.clone(), code);
                }
                "LAYERPAIR" => {
                    let mut pair = LayerPair {
                        id: attr(c, 0)?,
                        name: attr(c, 1)?,
                        physical_layer_start: attr_long(c, 2)?,
                        physical_layer_end: attr_long(c, 3)?,
                        viacode_id: String::new(),
                    };
                    let location = format!("LAYERPAIR -> {}", pair.name);
                    if let Some(child) = c.children.first() {
                        if child.name == "VIACODEREF" {
                            pair.viacode_id = attr(child, 0)?;
                        } else {
                            ctx.log.warn_unknown_node(&child.name, &location);
                        }
                        check_no_next_nodes(c, 0, &mut ctx.log);
                    }
                    insert_first(&mut self.layer_pairs, pair.id.clone(), pair);
                }
                "SPCCLASSSPACE" => self.spacing_classes.push(SpcClassSpace {
                    spacing_class_id1: attr(c, 0)?,
                    spacing_class_id2: attr(c, 1)?,
                    layer_id: attr(c, 2)?,
                    spacing: attr_long(c, 3)?,
                }),
                _ => ctx.log.warn_unknown_node(&c.name, &node.name),
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct TechnologySection {
    pub settings: Settings,
    pub min_route_width: i64,
    pub min_necked_length: i64,
    pub min_unnecked_length: i64,
    pub min_mitre: i64,
    pub max_mitre: i64,
    pub max_physical_layer: i64,
    pub track_grid: i64,
    pub via_grid: i64,
    pub back_off_junctions: bool,
    pub back_off_width_change: bool,
}

impl TechnologySection {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        for c in &node.children {
            if self.settings.parse_sub_node(c, ctx)? {
                continue;
            }
            match c.name.as_str() {
                "MINROUTEWIDTH" => self.min_route_width = attr_long(c, 0)?,
                "MINNECKED" => self.min_necked_length = attr_long(c, 0)?,
                "MINUNNECKED" => self.min_unnecked_length = attr_long(c, 0)?,
                "MINMITER" => self.min_mitre = attr_long(c, 0)?,
                "MAXMITER" => self.max_mitre = attr_long(c, 0)?,
                "MAXPHYSLAYER" => self.max_physical_layer = attr_long(c, 0)?,
                "TRACKGRID" => self.track_grid = attr_long(c, 0)?,
                "VIAGRID" => self.via_grid = attr_long(c, 0)?,
                "BACKOFFJCTS" => self.back_off_junctions = true,
                "BCKOFFWIDCHANGE" => self.back_off_width_change = true,
                _ => ctx.log.warn_unknown_node(&c.name, "TECHNOLOGY"),
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct Assignments {
    pub layerdefs: LayerDefs,
    pub codedefs: CodeDefsPcb,
    pub technology: TechnologySection,
    pub grids: Grids,
    pub netclass_edit_attribute_settings: bool,
    pub spacingclass_edit_attribute_settings: bool,
}

impl Assignments {
    pub fn parse(&mut self, node: &XNode, ctx: &mut ParserContext) -> Result<()> {
        if node.children.is_empty() {
            return Err(missing_node("TECHNOLOGY", "ASSIGNMENTS"));
        }
        for c in &node.children {
            match c.name.as_str() {
                "LAYERDEFS" => self.layerdefs.parse(c, ctx)?,
                "CODEDEFS" => self.codedefs.parse(c, ctx)?,
                "TECHNOLOGY" => self.technology.parse(c, ctx)?,
                "GRIDS" => self.grids.parse(c, ctx)?,
                "NETCLASSEDITATTRIBSETTINGS" => self.netclass_edit_attribute_settings = true,
                "SPCCLASSEDITATTRIBSETTINGS" => self.spacingclass_edit_attribute_settings = true,
                _ => ctx.log.warn_unknown_node(&c.name, &node.name),
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct CadstarPcbArchive {
    pub header: Header,
    pub assignments: Assignments,
    pub library: Library,
    pub parts: Parts,
    pub layout: Layout,
    pub kicad_unit_multiplier: i32,
    pub context: ParserContext,
}

impl CadstarPcbArchive {
    pub fn parse(bytes: &[u8], library: bool) -> Result<CadstarPcbArchive> {
        let root = load_archive_file(&decode_windows_1252(bytes), "CADSTARPCB")?;
        let mut archive = CadstarPcbArchive { kicad_unit_multiplier: 10, ..Default::default() };
        let ctx = &mut archive.context;
        if root.children.is_empty() {
            return Err(missing_node("HEADER", "CADSTARPCB"));
        }
        for c in &root.children {
            match c.name.as_str() {
                "HEADER" => {
                    archive.header.parse(c, ctx)?;
                    archive.kicad_unit_multiplier = (crate::pcb::units::IU_PER_MM / 1e5) as i32;
                    let format_type = archive.header.format.type_.as_str();
                    if library && format_type != "LIBRARY" {
                        return Err(IoError("The selected file is not a valid CADSTAR library file.".to_string()));
                    }
                    if !library && format_type != "LAYOUT" {
                        if format_type == "LIBRARY" {
                            return Err(IoError(
                                "The selected file is a CADSTAR library file (as opposed to a layout file). You can import this library by adding it to the library table."
                                    .to_string(),
                            ));
                        }
                        return Err(IoError("The selected file is an unknown CADSTAR format so cannot be imported into KiCad.".to_string()));
                    }
                }
                "ASSIGNMENTS" => archive.assignments.parse(c, ctx)?,
                "LIBRARY" => archive.library.parse(c, ctx)?,
                "DEFAULTS" | "DISPLAY" => {}
                "PARTS" => archive.parts.parse(c, ctx)?,
                "LAYOUT" => archive.layout.parse(c, ctx)?,
                _ => ctx.log.warn_unknown_node(&c.name, "[root]"),
            }
        }
        Ok(archive)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(name: &str, attrs: &[&str], children: Vec<XNode>) -> XNode {
        XNode { name: name.into(), attrs: attrs.iter().map(|a| a.to_string()).collect(), children }
    }

    #[test]
    fn unknown_reassign_shape_is_skipped() {
        let mut ctx = ParserContext::default();
        for name in ["PADREASSIGN", "VIAREASSIGN"] {
            let reassign = node(name, &["TOP"], vec![node("FUTURE_SHAPE", &[], Vec::new())]);
            let (layer, shape) = parse_shape_reassign(&reassign, &mut ctx).expect("no error");
            assert_eq!(layer, "TOP");
            assert!(shape.is_none());
        }
        let empty = node("PADREASSIGN", &["TOP"], Vec::new());
        assert!(parse_shape_reassign(&empty, &mut ctx).expect("no error").1.is_none());
    }
}
