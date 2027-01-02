// Port of KiCad 10.0.8 pcbnew/pcbexpr_evaluator.cpp (PCBEXPR_UCODE, PCBEXPR_VAR_REF and its subclasses, and the
// value classes PCBEXPR_LAYER_VALUE, PCBEXPR_PINTYPE_VALUE, PCBEXPR_NETCLASS_VALUE, PCBEXPR_COMPONENT_CLASS_VALUE and
// PCBEXPR_NET_VALUE).

use std::any::Any;
use std::sync::Arc;

use crate::libeval::units::{is_same_as_nocase, try_double_value_from_string, wild_compare_string, PCB_IU_SCALE};
use crate::libeval::value::{Comparison, Value, VarType};
use crate::libeval::vm::{FuncCall, Resolver, VarRef};
use crate::properties::{self, Choices, ItemRef, Kind, Listed, ValueKind};

use super::super::component_class::ComponentClass;
use super::super::item::PCB_FOOTPRINT_T;
use super::super::layer::{PcbLayerId, UNDEFINED_LAYER};
use super::super::netclass::NetClass;
use super::super::zone::ZoneFillMode;
use super::functions;
use super::item::ItemId;
use super::{LayerChoices, PcbContext, PcbExpr};

#[derive(Default)]
pub struct PcbUcode {
    has_geometry_dependent_functions: bool,
    reads_beyond_item_classes: bool,
    reads_beyond_places: bool,
    reads_peer_identity: bool,
}

const ITEM_CLASS_FIELDS: [&str; 5] = ["netclass", "netname", "type", "layer", "net"];
const ITEM_CLASS_FUNCTIONS: [&str; 7] = ["hasnetchain", "innetchain", "innetchainclass", "indiffpair", "iscoupleddiffpair", "hasnetclass", "hasexactnetclass"];
const PLACE_FUNCTIONS: [&str; 9] = [
    "insidecourtyard",
    "insidefrontcourtyard",
    "insidebackcourtyard",
    "intersectscourtyard",
    "intersectsfrontcourtyard",
    "intersectsbackcourtyard",
    "insidearea",
    "intersectsarea",
    "intersectskeepout",
];

impl Resolver<PcbExpr> for PcbUcode {
    fn create_var_ref(&mut self, var: &str, field: &str) -> Option<Box<dyn VarRef<PcbExpr>>> {
        self.reads_peer_identity |= var.eq_ignore_ascii_case("AB")
            || (var.eq_ignore_ascii_case("B") && !field.eq_ignore_ascii_case("type") && !field.eq_ignore_ascii_case("layer"));
        let is_null = var.eq_ignore_ascii_case("null");
        let known_var = matches!(var, "A" | "B" | "AB" | "L");
        let known_field = field.is_empty() || ITEM_CLASS_FIELDS.iter().any(|name| field.eq_ignore_ascii_case(name));
        if !is_null && !(known_var && known_field) {
            self.reads_beyond_item_classes = true;
            self.reads_beyond_places |= !(known_var && field.eq_ignore_ascii_case("name"));
        }
        create_var_ref(var, field).map(|vref| Box::new(vref) as Box<dyn VarRef<PcbExpr>>)
    }

    fn create_func_call(&mut self, name: &str) -> Option<FuncCall<PcbExpr>> {
        let lower = name.to_lowercase();
        self.reads_peer_identity |= lower == "iscoupleddiffpair";
        if !ITEM_CLASS_FUNCTIONS.contains(&lower.as_str()) {
            self.reads_beyond_item_classes = true;
            self.reads_beyond_places |= !PLACE_FUNCTIONS.contains(&lower.as_str());
        }
        if functions::is_geometry_dependent(&lower) {
            self.has_geometry_dependent_functions = true;
        }
        functions::get(&lower)
    }

    fn has_geometry_dependent_functions(&self) -> bool {
        self.has_geometry_dependent_functions
    }

    fn reads_only_item_classes(&self) -> bool {
        !self.reads_beyond_item_classes
    }

    fn reads_peer_identity(&self) -> bool {
        self.reads_peer_identity
    }

    fn reads_only_places(&self) -> bool {
        !self.reads_beyond_places
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RefKind {
    Property,
    NetClass,
    ComponentClass,
    NetName,
    Type,
}

pub struct PcbVarRef {
    item_index: usize,
    kind: RefKind,
    ty: VarType,
    is_enum: bool,
    is_optional: bool,
    matching: Vec<(Kind, Listed)>,
}

impl PcbVarRef {
    fn new(item_index: usize, kind: RefKind) -> PcbVarRef {
        let ty = if kind == RefKind::Property { VarType::Undefined } else { VarType::String };
        PcbVarRef { item_index, kind, ty, is_enum: false, is_optional: false, matching: Vec::new() }
    }

    pub fn object(&self, ctx: &PcbContext) -> Option<ItemId> {
        if self.item_index < 2 { ctx.env.item(self.item_index) } else { None }
    }
}

pub fn object_of(ctx: &PcbContext, vref: Option<&dyn VarRef<PcbExpr>>) -> Option<ItemId> {
    vref.and_then(|v| v.as_any().downcast_ref::<PcbVarRef>()).and_then(|v| v.object(ctx))
}

const BOARD_ITEM_KINDS: [Kind; 23] = [
    Kind::Footprint,
    Kind::Pad,
    Kind::PcbShape,
    Kind::PcbText,
    Kind::PcbField,
    Kind::PcbTextBox,
    Kind::PcbTableCell,
    Kind::PcbTable,
    Kind::PcbTrack,
    Kind::PcbArc,
    Kind::PcbVia,
    Kind::Zone,
    Kind::DimAligned,
    Kind::DimOrthogonal,
    Kind::DimRadial,
    Kind::DimLeader,
    Kind::DimCenter,
    Kind::PcbGroup,
    Kind::ReferenceImage,
    Kind::Barcode,
    Kind::Target,
    Kind::TuningPattern,
    Kind::Point,
];

fn create_var_ref(var: &str, field: &str) -> Option<PcbVarRef> {
    if var.eq_ignore_ascii_case("null") {
        let mut vref = PcbVarRef::new(0, RefKind::Property);
        vref.ty = VarType::Null;
        return Some(vref);
    }
    let special = [
        ("NetClass", RefKind::NetClass),
        ("ComponentClass", RefKind::ComponentClass),
        ("NetName", RefKind::NetName),
        ("Type", RefKind::Type),
    ];
    if let Some((_, kind)) = special.iter().find(|(name, _)| field.eq_ignore_ascii_case(name)) {
        return match var {
            "A" => Some(PcbVarRef::new(0, *kind)),
            "B" => Some(PcbVarRef::new(1, *kind)),
            _ => None,
        };
    }
    let mut vref = match var {
        "A" | "AB" => PcbVarRef::new(0, RefKind::Property),
        "B" => PcbVarRef::new(1, RefKind::Property),
        "L" => PcbVarRef::new(2, RefKind::Property),
        _ => return None,
    };
    if field.is_empty() {
        return Some(vref);
    }
    let mut field = field.replace('_', " ");
    if field.eq_ignore_ascii_case("Origin X") {
        field = "Start X".to_string();
    } else if field.eq_ignore_ascii_case("Origin Y") {
        field = "Start Y".to_string();
    }
    for kind in BOARD_ITEM_KINDS {
        let Some(listed) = properties::find(kind, &field) else { continue };
        vref.matching.push((kind, listed));
        match listed.prop.kind {
            ValueKind::Int | ValueKind::Bool | ValueKind::Enum(Choices::Nets) => vref.ty = VarType::Numeric,
            ValueKind::OptInt => {
                vref.ty = VarType::Numeric;
                vref.is_optional = true;
            }
            ValueKind::Double => vref.ty = VarType::NumericDouble,
            ValueKind::OptDouble => {
                vref.ty = VarType::NumericDouble;
                vref.is_optional = true;
            }
            ValueKind::Str => vref.ty = VarType::String,
            ValueKind::Enum(_) => {
                vref.ty = VarType::String;
                vref.is_enum = true;
            }
            ValueKind::Long | ValueKind::Uint | ValueKind::Color | ValueKind::Angle => {}
        }
    }
    if vref.ty == VarType::Undefined {
        vref.ty = VarType::ParseError;
    }
    Some(vref)
}

impl VarRef<PcbExpr> for PcbVarRef {
    fn var_type(&self) -> VarType {
        self.ty
    }

    fn get_value(&self, ctx: &mut PcbContext) -> Value {
        match self.kind {
            RefKind::Property => self.property_value(ctx),
            RefKind::NetClass => {
                let (Some(item), Some(board)) = (self.object(ctx), ctx.env.board) else { return Value::undefined() };
                if !item.is_connected_item(board.board) {
                    return Value::undefined();
                }
                net_class_value(board.effective_net_class(item).clone())
            }
            RefKind::ComponentClass => {
                let (Some(item), Some(board)) = (self.object(ctx), ctx.env.board) else { return Value::undefined() };
                let footprint = match item {
                    ItemId::Footprint(index) => Some(index as usize),
                    other => other.parent_footprint(),
                };
                match footprint {
                    Some(footprint) => component_class_value(board.component_class(footprint)),
                    None => Value::undefined(),
                }
            }
            RefKind::NetName => {
                let (Some(item), Some(board)) = (self.object(ctx), ctx.env.board) else { return Value::undefined() };
                match item.net(board.board) {
                    Some(net) => net_value(net, &item.net_name(board.board)),
                    None => Value::undefined(),
                }
            }
            RefKind::Type => {
                let (Some(item), Some(board)) = (self.object(ctx), ctx.env.board) else { return Value::undefined() };
                Value::from_string(type_name(ctx.env.effective_type(item, board.board)), false)
            }
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl PcbVarRef {
    fn property_value(&self, ctx: &mut PcbContext) -> Value {
        if self.ty == VarType::Null {
            return Value::null();
        }
        if self.item_index == 2 {
            let choices = ctx.env.board.map(|b| b.layer_choices.clone());
            return layer_value(ctx.env.layer, choices);
        }
        let (Some(mut item), Some(board)) = (self.object(ctx), ctx.env.board) else { return Value::undefined() };
        let mut found = self.matching.iter().find(|(kind, _)| *kind == item.view(board.board).kind());
        if found.is_none() {
            if let Some(footprint) = item.parent_footprint() {
                if let Some(entry) = self.matching.iter().find(|(kind, _)| *kind == Kind::Footprint) {
                    item = ItemId::Footprint(footprint as u32);
                    found = Some(entry);
                }
            }
        }
        let Some((_, listed)) = found else { return Value::undefined() };
        let view = item.view(board.board);
        let thieving = matches!(view, ItemRef::Zone(zone) if zone.fill_mode == ZoneFillMode::CopperThieving);
        let modern = board.board.kicad11.is_some() || crate::backplane::compatible();
        if modern && view.kind() == Kind::Zone && !thieving && listed.prop.name == "Layer" {
            return Value::undefined();
        }
        let cx = item.property_cx(board.board);
        let Some(value) = properties::core::accessor_of(listed).and_then(|a| (a.get)(&cx, &view).ok()) else {
            return Value::undefined();
        };
        use properties::Value as P;
        match self.ty {
            VarType::Numeric => match (self.is_optional, value) {
                (true, P::OptInt(Some(v))) => Value::from_f64(f64::from(v)),
                (true, P::OptInt(None)) => Value::null(),
                (false, P::Int(v) | P::Enum(v)) => Value::from_f64(f64::from(v)),
                (false, P::Bool(v)) => Value::from_f64(if v { 1.0 } else { 0.0 }),
                _ => {
                    ctx.throw();
                    Value::undefined()
                }
            },
            VarType::NumericDouble => match (self.is_optional, value) {
                (true, P::OptDouble(Some(v))) => Value::from_f64(v),
                (true, P::OptDouble(None)) => Value::null(),
                (false, P::Double(v)) => Value::from_f64(v),
                _ => {
                    ctx.throw();
                    Value::undefined()
                }
            },
            _ if !self.is_enum => match value {
                P::Str(text) => {
                    if listed.prop.name == "Pin Type" {
                        return pin_type_value(&text);
                    }
                    match try_double_value_from_string(&PCB_IU_SCALE, &text) {
                        Some(number) => Value::from_f64(number),
                        None => Value::from_string(&text, false),
                    }
                }
                _ => {
                    ctx.throw();
                    Value::undefined()
                }
            },
            _ if matches!(listed.prop.name, "Layer" | "Layer Top" | "Layer Bottom") => match value {
                P::Enum(layer) => layer_value(PcbLayerId(layer), Some(board.layer_choices.clone())),
                P::Str(name) => {
                    let layer = board.layer_choices.layer_id(&name).unwrap_or(UNDEFINED_LAYER);
                    layer_value(layer, Some(board.layer_choices.clone()))
                }
                _ => Value::undefined(),
            },
            _ => match (value, listed.prop.kind) {
                (P::Enum(v), ValueKind::Enum(Choices::Fixed(choices))) => match choices.iter().find(|(c, _)| *c == v) {
                    Some((_, name)) => Value::from_string(name, false),
                    None => Value::from_string("UNDEFINED", false),
                },
                (P::Str(text), _) => Value::from_string(&text, false),
                _ => Value::undefined(),
            },
        }
    }
}

fn type_name(ty: i32) -> &'static str {
    const OFFSET: i32 = 3 - PCB_FOOTPRINT_T;
    let value = ty + OFFSET;
    properties::enums::KICAD_T.iter().find(|(v, _)| *v == value).map_or("UNDEFINED", |(_, name)| name)
}

fn layer_display_name(layer: PcbLayerId) -> String {
    if layer.0 < 0 { "undefined".to_string() } else { layer.name() }
}

struct LayerValue {
    layer: PcbLayerId,
    choices: Option<Arc<LayerChoices>>,
}

impl Comparison for LayerValue {
    fn equal_to(&self, _value: &Value, b: &Value) -> bool {
        self.choices.as_ref().is_some_and(|choices| choices.matching(b.as_str()).contains(self.layer))
    }

    fn not_equal_to(&self, value: &Value, b: &Value) -> bool {
        value.base_not_equal_to(b)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

pub fn layer_value(layer: PcbLayerId, choices: Option<Arc<LayerChoices>>) -> Value {
    Value::from_string(&layer_display_name(layer), false).with_comparison(Arc::new(LayerValue { layer, choices }))
}

struct PinTypeValue;

impl Comparison for PinTypeValue {
    fn equal_to(&self, value: &Value, b: &Value) -> bool {
        let (this, other) = (value.as_str(), b.as_str());
        if is_same_as_nocase(this, other) || wild_compare_string(other, this, true) {
            return true;
        }
        let alt = match this {
            "tri_state" => "Tri-state",
            "power_in" => "Power input",
            "power_out" => "Power output",
            "no_connect" => "Unconnected",
            _ => return false,
        };
        is_same_as_nocase(alt, other) || wild_compare_string(other, alt, true)
    }

    fn not_equal_to(&self, value: &Value, b: &Value) -> bool {
        value.base_not_equal_to(b)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn pin_type_value(name: &str) -> Value {
    Value::from_string(name, false).with_comparison(Arc::new(PinTypeValue))
}

fn constituent_matches(names: &[String], b: &Value) -> bool {
    let pattern = b.as_str();
    names.iter().any(|name| {
        if b.string_is_wildcard() { wild_compare_string(pattern, name, false) } else { is_same_as_nocase(name, pattern) }
    })
}

pub struct NetClassValue(pub Arc<NetClass>);

impl Comparison for NetClassValue {
    fn equal_to(&self, value: &Value, b: &Value) -> bool {
        if let Some(other) = b.comparison().and_then(|c| c.as_any().downcast_ref::<NetClassValue>()) {
            return self.0.same_as(&other.0);
        }
        if b.var_type() == VarType::String && constituent_matches(self.0.constituent_names(), b) {
            return true;
        }
        value.base_equal_to(b)
    }

    fn not_equal_to(&self, value: &Value, b: &Value) -> bool {
        if let Some(other) = b.comparison().and_then(|c| c.as_any().downcast_ref::<NetClassValue>()) {
            return !self.0.same_as(&other.0);
        }
        if b.var_type() == VarType::String {
            let in_constituents = constituent_matches(self.0.constituent_names(), b);
            return !in_constituents && !value.base_equal_to(b);
        }
        value.base_not_equal_to(b)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

pub(crate) fn net_class_value(net_class: Arc<NetClass>) -> Value {
    Value::from_string(&net_class.shared_name(), false).with_comparison(Arc::new(NetClassValue(net_class)))
}

pub struct ComponentClassValue(pub Arc<ComponentClass>);

impl Comparison for ComponentClassValue {
    fn equal_to(&self, value: &Value, b: &Value) -> bool {
        if let Some(other) = b.comparison().and_then(|c| c.as_any().downcast_ref::<ComponentClassValue>()) {
            return self.0.name() == other.0.name();
        }
        if b.var_type() == VarType::String && constituent_matches(self.0.constituents(), b) {
            return true;
        }
        value.base_equal_to(b)
    }

    fn not_equal_to(&self, value: &Value, b: &Value) -> bool {
        if let Some(other) = b.comparison().and_then(|c| c.as_any().downcast_ref::<ComponentClassValue>()) {
            return self.0.name() != other.0.name();
        }
        if b.var_type() == VarType::String {
            let in_constituents = constituent_matches(self.0.constituents(), b);
            return !in_constituents && !value.base_equal_to(b);
        }
        value.base_not_equal_to(b)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

pub(crate) fn component_class_value(class: Arc<ComponentClass>) -> Value {
    Value::from_string(&class.name(), false).with_comparison(Arc::new(ComponentClassValue(class)))
}

struct NetValue(i32);

impl Comparison for NetValue {
    fn equal_to(&self, value: &Value, b: &Value) -> bool {
        match b.comparison().and_then(|c| c.as_any().downcast_ref::<NetValue>()) {
            Some(other) => self.0 == other.0,
            None => value.base_equal_to(b),
        }
    }

    fn not_equal_to(&self, value: &Value, b: &Value) -> bool {
        match b.comparison().and_then(|c| c.as_any().downcast_ref::<NetValue>()) {
            Some(other) => self.0 != other.0,
            None => value.base_not_equal_to(b),
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn net_value(net: i32, name: &str) -> Value {
    Value::from_string(name, false).with_comparison(Arc::new(NetValue(net)))
}
