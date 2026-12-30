// Port of KiCad 10.0.8 pcbnew/drc/drc_rule.h, pcbnew/drc/drc_rule.cpp, pcbnew/drc/drc_rule_condition.cpp, libs/core/include/core/minoptmax.h, include/widgets/report_severity.h, and the evaluator parts of pcbnew/pcbexpr_evaluator.cpp (PCBEXPR_EVALUATOR, PCBEXPR_COMPILER).

use std::sync::{Arc, Mutex};

use super::compiler::Compiler;
use super::layers::LayerSet;
use super::units::{EdaUnits, PcbUnitResolver, ki_round};
use super::value::VarType;
use super::vm::{Context, EnvFamily, Resolver, Ucode};
use crate::kiid::Kiid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Undefined = 0x01,
    Info = 0x02,
    Exclusion = 0x04,
    Action = 0x08,
    Warning = 0x10,
    Error = 0x20,
    Ignore = 0x40,
    Debug = 0x80,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DrcConstraintType {
    Null,
    Clearance,
    Creepage,
    HoleClearance,
    HoleToHole,
    EdgeClearance,
    HoleSize,
    CourtyardClearance,
    SilkClearance,
    TextHeight,
    TextThickness,
    TrackWidth,
    TrackSegmentLength,
    AnnularWidth,
    ZoneConnection,
    ThermalReliefGap,
    ThermalSpokeWidth,
    MinResolvedSpokes,
    SolderMaskExpansion,
    SolderPasteAbsMargin,
    SolderPasteRelMargin,
    Disallow,
    ViaDiameter,
    Length,
    Skew,
    DiffPairGap,
    MaxUncoupled,
    DiffPairIntraSkew,
    ViaCount,
    PhysicalClearance,
    PhysicalHoleClearance,
    Assertion,
    ConnectionWidth,
    TrackAngle,
    ViaDangling,
    BridgedMask,
    SolderMaskSliver,
    StubLength,
    ReturnPath,
    MicroviaStackDepth,
    HoleAspectRatio,
}

pub const DRC_DISALLOW_THROUGH_VIAS: i32 = 1 << 0;
pub const DRC_DISALLOW_MICRO_VIAS: i32 = 1 << 1;
pub const DRC_DISALLOW_BLIND_VIAS: i32 = 1 << 2;
pub const DRC_DISALLOW_BURIED_VIAS: i32 = 1 << 3;
pub const DRC_DISALLOW_TRACKS: i32 = 1 << 4;
pub const DRC_DISALLOW_PADS: i32 = 1 << 5;
pub const DRC_DISALLOW_ZONES: i32 = 1 << 6;
pub const DRC_DISALLOW_TEXTS: i32 = 1 << 7;
pub const DRC_DISALLOW_GRAPHICS: i32 = 1 << 8;
pub const DRC_DISALLOW_HOLES: i32 = 1 << 9;
pub const DRC_DISALLOW_FOOTPRINTS: i32 = 1 << 10;
pub const DRC_DISALLOW_VIAS: i32 = DRC_DISALLOW_THROUGH_VIAS;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrcImplicitSource {
    None,
    BoardSetupConstraint,
    BarcodeDefaults,
    Keepout,
    NetClass,
    TuningProfile,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoneConnection {
    Inherited,
    None,
    Thermal,
    Full,
    ThtThermal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConstraintOption {
    SkewWithinDiffPairs,
    SpaceDomain,
    TimeDomain,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MinOptMax<T> {
    is_null: bool,
    min: T,
    opt: T,
    max: T,
    has_min: bool,
    has_opt: bool,
    has_max: bool,
}

pub trait MinOptMaxValue: Copy {
    const ZERO: Self;
    const MAX: Self;
}

impl MinOptMaxValue for i32 {
    const ZERO: i32 = 0;
    const MAX: i32 = i32::MAX;
}

impl MinOptMaxValue for i64 {
    const ZERO: i64 = 0;
    const MAX: i64 = i64::MAX;
}

impl<T: MinOptMaxValue> Default for MinOptMax<T> {
    fn default() -> Self {
        MinOptMax { is_null: true, min: T::ZERO, opt: T::ZERO, max: T::ZERO, has_min: false, has_opt: false, has_max: false }
    }
}

impl<T: MinOptMaxValue> MinOptMax<T> {
    pub fn min(&self) -> T {
        if self.has_min { self.min } else { T::ZERO }
    }

    pub fn max(&self) -> T {
        if self.has_max { self.max } else { T::MAX }
    }

    pub fn opt(&self) -> T {
        if self.has_opt { self.opt } else { self.min() }
    }

    pub fn has_min(&self) -> bool {
        self.has_min
    }

    pub fn has_max(&self) -> bool {
        self.has_max
    }

    pub fn has_opt(&self) -> bool {
        self.has_opt
    }

    pub fn set_min(&mut self, v: T) {
        self.is_null = false;
        self.min = v;
        self.has_min = true;
    }

    pub fn set_max(&mut self, v: T) {
        self.is_null = false;
        self.max = v;
        self.has_max = true;
    }

    pub fn set_opt(&mut self, v: T) {
        self.is_null = false;
        self.opt = v;
        self.has_opt = true;
    }

    pub fn is_null(&self) -> bool {
        self.is_null
    }
}

pub trait ExprHost<F: EnvFamily> {
    fn resolver(&self) -> Box<dyn Resolver<F>>;
    fn preflight_env(&self) -> F::Env<'_>;
}

#[derive(Clone, Default)]
pub struct Reporter(Arc<Mutex<Vec<(Severity, String)>>>);

impl Reporter {
    pub fn report(&self, message: &str, severity: Severity) {
        self.0.lock().expect("the lock is not poisoned").push((severity, message.to_string()));
    }

    pub fn has_message(&self) -> bool {
        !self.0.lock().expect("the lock is not poisoned").is_empty()
    }

    pub fn messages(&self) -> Vec<(Severity, String)> {
        self.0.lock().expect("the lock is not poisoned").clone()
    }
}

pub fn split_at_bar(message: &str) -> (&str, &str) {
    message.split_once('|').unwrap_or((message, ""))
}

pub struct DrcRuleCondition<F: EnvFamily> {
    expression: String,
    ucode: Option<Ucode<F>>,
}

impl<F: EnvFamily> DrcRuleCondition<F> {
    pub fn new(expression: &str) -> DrcRuleCondition<F> {
        DrcRuleCondition { expression: expression.to_string(), ucode: None }
    }

    pub fn expression(&self) -> &str {
        &self.expression
    }

    pub fn ucode(&self) -> Option<&Ucode<F>> {
        self.ucode.as_ref()
    }

    pub fn compile(&mut self, host: &dyn ExprHost<F>, reporter: Option<&Reporter>, source_line: i32, source_offset: i32) -> bool {
        let mut compiler: Compiler<F> = Compiler::new(Box::new(PcbUnitResolver));

        if let Some(reporter) = reporter {
            let reporter = reporter.clone();
            compiler.set_error_callback(Box::new(move |message, offset| {
                let (first, rest) = split_at_bar(message);
                reporter.report(&format!("ERROR: <a href='{}:{}'>{}</a>{}", source_line, source_offset + offset, first, rest), Severity::Error);
            }));
        }

        let mut ucode = Ucode::new(host.resolver());
        let mut preflight = Context::new(host.preflight_env());
        let ok = compiler.compile(&self.expression, &mut ucode, &mut preflight);
        self.ucode = Some(ucode);
        ok
    }

    pub fn evaluate(&self, ctx: &mut Context<'_, F>) -> bool {
        if self.expression.is_empty() {
            return true;
        }
        match &self.ucode {
            Some(ucode) => ucode.run(ctx).as_double() != 0.0,
            None => false,
        }
    }

    pub fn has_geometry_dependent_functions(&self) -> bool {
        self.ucode.as_ref().is_some_and(|ucode| ucode.resolver().has_geometry_dependent_functions())
    }

    pub fn reads_only_item_classes(&self) -> bool {
        self.ucode.as_ref().is_some_and(|ucode| ucode.resolver().reads_only_item_classes())
    }

    pub fn reads_only_places(&self) -> bool {
        self.ucode.as_ref().is_some_and(|ucode| ucode.resolver().reads_only_places())
    }
}

pub struct DrcConstraint<F: EnvFamily> {
    pub ty: DrcConstraintType,
    pub value: MinOptMax<i32>,
    pub disallow_flags: i32,
    pub zone_connection: ZoneConnection,
    pub test: Option<DrcRuleCondition<F>>,
    pub reference_layer: String,
    pub reference_net: String,
    pub implicit_min: bool,
    name: String,
    options: u8,
}

impl<F: EnvFamily> DrcConstraint<F> {
    pub fn new(ty: DrcConstraintType) -> DrcConstraint<F> {
        DrcConstraint {
            ty,
            value: MinOptMax::default(),
            disallow_flags: 0,
            zone_connection: ZoneConnection::Inherited,
            test: None,
            reference_layer: String::new(),
            reference_net: String::new(),
            implicit_min: false,
            name: String::new(),
            options: 0,
        }
    }

    pub fn is_null(&self) -> bool {
        self.ty == DrcConstraintType::Null
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn set_option(&mut self, option: ConstraintOption) {
        self.options |= 1 << option as u8;
    }

    pub fn clear_option(&mut self, option: ConstraintOption) {
        self.options &= !(1 << option as u8);
    }

    pub fn get_option(&self, option: ConstraintOption) -> bool {
        self.options >> option as u8 & 1 == 1
    }

    pub fn options(&self) -> u8 {
        self.options
    }
}

pub struct DrcRule<F: EnvFamily> {
    pub unary: bool,
    pub implicit_item_id: Kiid,
    pub name: String,
    pub layer_source: String,
    pub layer_condition: LayerSet,
    pub condition: Option<DrcRuleCondition<F>>,
    pub constraints: Vec<DrcConstraint<F>>,
    pub severity: Severity,
    pub implicit_source: DrcImplicitSource,
}

impl<F: EnvFamily> Default for DrcRule<F> {
    fn default() -> Self {
        DrcRule {
            unary: false,
            implicit_item_id: Kiid::NIL,
            name: String::new(),
            layer_source: String::new(),
            layer_condition: LayerSet::all_layers_mask(),
            condition: None,
            constraints: Vec::new(),
            severity: Severity::Undefined,
            implicit_source: DrcImplicitSource::None,
        }
    }
}

impl<F: EnvFamily> DrcRule<F> {
    pub fn is_implicit(&self) -> bool {
        self.implicit_source != DrcImplicitSource::None
    }

    pub fn find_constraint(&self, ty: DrcConstraintType) -> Option<&DrcConstraint<F>> {
        self.constraints.iter().find(|c| c.ty == ty)
    }

    pub fn constraint_name(&self) -> String {
        if self.is_implicit() { self.name.clone() } else { format!("rule '{}'", self.name) }
    }
}

pub struct ComponentClassAssignmentRule<F: EnvFamily> {
    pub component_class: String,
    pub condition: Option<DrcRuleCondition<F>>,
}

pub fn is_component_class_selector(token: &str) -> bool {
    token.to_uppercase().starts_with("CLASS:")
}

pub struct ExprEvaluator<F: EnvFamily> {
    pub result: i32,
    pub result_as_double: f64,
    pub units: EdaUnits,
    compiler: Compiler<F>,
}

impl<F: EnvFamily> ExprEvaluator<F> {
    pub fn new(compiler: Compiler<F>) -> ExprEvaluator<F> {
        ExprEvaluator { result: 0, result_as_double: 0.0, units: EdaUnits::Mm, compiler }
    }

    pub fn set_error_callback(&mut self, callback: super::vm::ErrorCallback) {
        self.compiler.set_error_callback(callback);
    }

    pub fn evaluate(&mut self, expression: &str, host: &dyn ExprHost<F>) -> bool {
        let mut ucode = Ucode::new(host.resolver());
        let mut preflight = Context::new(host.preflight_env());

        if !self.compiler.compile(expression, &mut ucode, &mut preflight) {
            return false;
        }

        let mut context = Context::new(host.preflight_env());
        let result = ucode.run(&mut context);

        if result.var_type() == VarType::Numeric {
            self.result_as_double = result.as_double();
            self.result = ki_round(self.result_as_double);
            self.units = result.units();
        }

        true
    }
}
