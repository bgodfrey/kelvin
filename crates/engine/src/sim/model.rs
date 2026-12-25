// Port of KiCad 10.0.8 eeschema/sim/sim_model.cpp: SIM_MODEL creation, field reading and writing, pins and
// parameters. The type tables are in `types.rs`, InferSimModel and MigrateSimModel in `infer.rs` and `migrate.rs`.

use std::borrow::Cow;
use std::sync::Arc;

use crate::io_error::IoError;
use crate::sch::lib_symbol::str_num_cmp_ignore_case;
use crate::sch::std_sort;

use super::types::{DeviceInfo, DeviceType, SpiceInfo, Type, TypeInfo, device_info, spice_info, type_info};
use super::value::{self, Notation, ValueType};
use super::{Reporter, Severity};

pub const SIM_REFERENCE_FIELD: &str = "Reference";
pub const SIM_VALUE_FIELD: &str = "Value";
pub const SIM_DEVICE_FIELD: &str = "Sim.Device";
pub const SIM_DEVICE_SUBTYPE_FIELD: &str = "Sim.Type";
pub const SIM_PINS_FIELD: &str = "Sim.Pins";
pub const SIM_PARAMS_FIELD: &str = "Sim.Params";
pub const SIM_LIBRARY_FIELD: &str = "Sim.Library";
pub const SIM_NAME_FIELD: &str = "Sim.Name";
pub const SIM_NODES_FORMAT_FIELD: &str = "Sim.NodesFormat";
pub const SIM_LEGACY_ENABLE_FIELD_V7: &str = "Sim.Enable";
pub const SIM_LEGACY_PRIMITIVE_FIELD: &str = "Spice_Primitive";
pub const SIM_LEGACY_MODEL_FIELD: &str = "Spice_Model";
pub const SIM_LEGACY_PINS_FIELD: &str = "Spice_Node_Sequence";
pub const SIM_LEGACY_ENABLE_FIELD: &str = "Spice_Netlist_Enabled";
pub const SIM_LEGACY_LIBRARY_FIELD: &str = "Spice_Lib_File";
pub const IBIS_PIN_FIELD: &str = "Sim.Ibis.Pin";
pub const IBIS_MODEL_FIELD: &str = "Sim.Ibis.Model";
pub const IBIS_DIFF_FIELD: &str = "Sim.Ibis.Diff";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Dir {
    In,
    Out,
    #[default]
    InOut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Category {
    #[default]
    Principal,
    Geometry,
    Ac,
    Dc,
    Capacitance,
    Temperature,
    Noise,
    DistributedQuantities,
    LimitingValues,
    SParam,
    Advanced,
    Flags,
    Waveform,
    InitialConditions,
    Superfluous,
}

#[derive(Debug, Clone)]
pub struct ParamInfo {
    pub name: Cow<'static, str>,
    pub id: u32,
    pub dir: Dir,
    pub value_type: ValueType,
    pub unit: Cow<'static, str>,
    pub category: Category,
    pub default_value: Cow<'static, str>,
    pub description: Cow<'static, str>,
    pub is_spice_instance_param: bool,
    pub is_instance_param: bool,
    pub spice_model_name: Cow<'static, str>,
    pub spice_instance_name: Cow<'static, str>,
    pub enum_values: &'static [&'static str],
}

impl Default for ParamInfo {
    fn default() -> ParamInfo {
        ParamInfo {
            name: Cow::Borrowed(""),
            id: 0,
            dir: Dir::InOut,
            value_type: ValueType::Float,
            unit: Cow::Borrowed(""),
            category: Category::Principal,
            default_value: Cow::Borrowed(""),
            description: Cow::Borrowed(""),
            is_spice_instance_param: false,
            is_instance_param: false,
            spice_model_name: Cow::Borrowed(""),
            spice_instance_name: Cow::Borrowed(""),
            enum_values: &[],
        }
    }
}

impl ParamInfo {
    pub fn matches(&self, name: &str) -> bool {
        self.name.eq_ignore_ascii_case(name)
    }
}

#[derive(Debug, Clone)]
pub struct Param {
    pub value: String,
    pub info: Arc<ParamInfo>,
}

impl Param {
    pub fn matches(&self, name: &str) -> bool {
        self.info.matches(name)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SimModelPin {
    pub model_pin_name: String,
    pub symbol_pin_number: String,
}

impl SimModelPin {
    pub fn new(model_pin_name: &str, symbol_pin_number: &str) -> SimModelPin {
        SimModelPin { model_pin_name: model_pin_name.to_string(), symbol_pin_number: symbol_pin_number.to_string() }
    }
}

#[derive(Debug, Clone, Default)]
pub struct IbisData {
    pub enable_diff: bool,
    pub source_model: Option<Arc<SimModel>>,
    pub ibis_models: Vec<String>,
    pub ibis_pins: Vec<(String, String)>,
    pub component_name: String,
}

#[derive(Debug, Clone)]
pub enum Kind {
    Ideal,
    Behavioral,
    RPot,
    LMutual,
    Tline,
    Switch,
    Source,
    Subckt,
    Xspice,
    Ibis(Box<IbisData>),
    RawSpice,
    Ngspice,
    SpiceFallback,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SimField {
    pub name: String,
    pub text: String,
    pub is_reference: bool,
}

impl SimField {
    pub fn new(name: &str, text: &str) -> SimField {
        SimField { name: name.to_string(), text: text.to_string(), is_reference: false }
    }
}

pub fn reference_field_value(fields: &[SimField]) -> String {
    fields.iter().find(|f| f.is_reference).map_or(String::new(), |f| f.text.clone())
}

pub type Resolve<'a> = Option<&'a dyn Fn(&str, i32) -> String>;

pub fn get_field_value(fields: Option<&[SimField]>, name: &str, resolve: Resolve, depth: i32) -> String {
    let Some(field) = fields.and_then(|fields| fields.iter().find(|f| f.name == name)) else { return String::new() };
    match resolve {
        Some(resolve) => resolve(&field.text, depth),
        None => field.text.clone(),
    }
}

pub fn set_field_value(fields: &mut Vec<SimField>, name: &str, value: &str) {
    if value.is_empty() {
        fields.retain(|f| f.name != name);
        return;
    }
    if let Some(field) = fields.iter_mut().find(|f| f.name == name) {
        field.text = value.to_string();
        return;
    }
    fields.push(SimField::new(name, value));
}

#[derive(Debug, Clone)]
pub struct SimModel {
    pub kind: Kind,
    model_type: Type,
    pub params: Vec<Param>,
    pub model_pins: Vec<SimModelPin>,
    pub base_model: Option<Arc<SimModel>>,
    is_enabled: bool,
    is_stored_in_value: bool,
    pub spice_code: String,
}

impl SimModel {
    pub(super) fn with_kind(kind: Kind, model_type: Type, infos: Vec<Arc<ParamInfo>>) -> SimModel {
        let mut model = SimModel {
            kind,
            model_type,
            params: Vec::new(),
            model_pins: Vec::new(),
            base_model: None,
            is_enabled: true,
            is_stored_in_value: false,
            spice_code: String::new(),
        };
        for info in infos {
            model.add_param(info);
        }
        model
    }

    pub fn create_type(model_type: Type) -> SimModel {
        use Type::*;
        match model_type {
            R | C | L => SimModel::with_kind(Kind::Ideal, model_type, super::ideal::param_infos(model_type)),
            RPot => SimModel::with_kind(Kind::RPot, model_type, super::r_pot::param_infos()),
            K => SimModel::with_kind(Kind::LMutual, model_type, super::l_mutual::param_infos()),
            RBehavioral | CBehavioral | LBehavioral | VBehavioral | IBehavioral => {
                SimModel::with_kind(Kind::Behavioral, model_type, super::behavioral::param_infos(model_type))
            }
            TlineZ0 | TlineRlgc => SimModel::with_kind(Kind::Tline, model_type, super::tline::param_infos(model_type)),
            SwV | SwI => SimModel::with_kind(Kind::Switch, model_type, super::switch::param_infos(model_type)),
            V | I | VSin | ISin | VPulse | IPulse | VExp | IExp | VAm | IAm | VSffm | ISffm | VVcl | VCcl | VPwl | IVcl | ICcl | IPwl
            | VWhitenoise | IWhitenoise | VPinknoise | IPinknoise | VBurstnoise | IBurstnoise | VRanduniform | IRanduniform
            | VRandgaussian | IRandgaussian | VRandexp | IRandexp | VRandpoisson | IRandpoisson => {
                SimModel::with_kind(Kind::Source, model_type, super::source::param_infos(model_type))
            }
            Subckt => SimModel::with_kind(Kind::Subckt, model_type, Vec::new()),
            Xspice => SimModel::with_kind(Kind::Xspice, model_type, Vec::new()),
            KibisDevice | KibisDriverDc | KibisDriverRect | KibisDriverPrbs => super::ibis::create(model_type),
            Rawspice => SimModel::raw_spice(""),
            _ => SimModel::with_kind(Kind::Ngspice, model_type, super::ngspice::param_infos(model_type)),
        }
    }

    pub fn raw_spice(spice_source: &str) -> SimModel {
        let mut model = SimModel::with_kind(Kind::RawSpice, Type::Rawspice, super::raw_spice::param_infos());
        model.spice_code = spice_source.to_string();
        model.set_param_value_by_name("model", spice_source, Notation::Si).expect("a raw SPICE model has a model parameter");
        model
    }

    pub fn spice_fallback(model_type: Type, raw_spice_code: &str) -> SimModel {
        let mut model = SimModel::with_kind(Kind::SpiceFallback, model_type, Vec::new());
        model.spice_code = raw_spice_code.to_string();
        model
    }

    pub fn create_with_pins(model_type: Type, pins: &[String]) -> SimModel {
        let mut model = SimModel::create_type(model_type);
        let _ = model.read_data_fields(None, None, 0, pins);
        model
    }

    fn create_from_base(base: Option<&Arc<SimModel>>, model_type: Type) -> SimModel {
        match base {
            Some(base) => {
                let mut model = match base.kind {
                    Kind::SpiceFallback => SimModel::spice_fallback(model_type, ""),
                    Kind::RawSpice => SimModel::raw_spice(""),
                    _ => SimModel::create_type(model_type),
                };
                model.set_base_model(base.clone());
                model
            }
            None => SimModel::spice_fallback(model_type, ""),
        }
    }

    pub fn create_with_base_and_fields(
        base: Option<&Arc<SimModel>>,
        pins: &[String],
        fields: &[SimField],
        resolve: Resolve,
        depth: i32,
        reporter: &mut Reporter,
    ) -> SimModel {
        let mut model = match base {
            Some(b) => {
                let mut model_type = b.get_type();
                let type_override = read_type_from_fields(fields, resolve, depth, &mut Reporter::default());
                if matches!(b.kind, Kind::Ibis(_)) && type_override != Type::None {
                    model_type = type_override;
                }
                SimModel::create_from_base(base, model_type)
            }
            None => {
                let model_type = read_type_from_fields(fields, resolve, depth, reporter);
                SimModel::spice_fallback(model_type, "")
            }
        };
        if let Err(error) = model.read_data_fields(Some(fields), resolve, depth, pins) {
            reporter.report(
                &format!(
                    "Error reading simulation model from symbol '{}':\n{error}",
                    reference_field_value(fields)
                ),
                Severity::Error,
            );
        }
        model
    }

    pub fn create_from_fields(fields: &[SimField], resolve: Resolve, depth: i32, pins: &[String], reporter: &mut Reporter) -> SimModel {
        let model_type = read_type_from_fields(fields, resolve, depth, reporter);
        let mut model = SimModel::create_type(model_type);
        if let Err(error) = model.read_data_fields(Some(fields), resolve, depth, pins) {
            if resolve.is_none() {
                reporter.report(error.message(), Severity::Error);
                return model;
            }
            let mut model_data = get_field_value(Some(fields), SIM_PARAMS_FIELD, resolve, depth);
            if model_data.is_empty() {
                model_data = get_field_value(Some(fields), SIM_VALUE_FIELD, resolve, depth);
            }
            model = SimModel::raw_spice(&model_data);
            model.create_pins(pins);
            if let Err(error) = model.parse_pins(&get_field_value(Some(fields), SIM_PINS_FIELD, resolve, depth)) {
                reporter.report(
                    &format!(
                        "Error reading simulation model from symbol '{}':\n{error}",
                        reference_field_value(fields)
                    ),
                    Severity::Error,
                );
            }
        }
        model
    }

    pub fn read_data_fields(&mut self, fields: Option<&[SimField]>, resolve: Resolve, depth: i32, pins: &[String]) -> Result<(), IoError> {
        let diff_mode = get_field_value(fields, IBIS_DIFF_FIELD, resolve, depth) == "1";
        self.switch_single_ended_diff(diff_mode);
        self.parse_enable(&get_field_value(fields, SIM_LEGACY_ENABLE_FIELD_V7, resolve, depth));
        self.create_pins(pins);
        self.parse_pins(&get_field_value(fields, SIM_PINS_FIELD, resolve, depth))?;
        let params_field = get_field_value(fields, SIM_PARAMS_FIELD, resolve, depth);
        if !self.parse_params(&params_field)? {
            self.parse_value(&get_field_value(fields, SIM_VALUE_FIELD, resolve, depth))?;
        }
        Ok(())
    }

    pub fn write_fields(&self, fields: &mut Vec<SimField>) {
        let mut ii = fields.len().saturating_sub(1);
        while ii > 0 {
            let name = fields[ii].name.clone();
            if fields[..ii - 1].iter().any(|f| f.name == name) {
                fields.remove(ii);
            }
            ii -= 1;
        }
        set_field_value(fields, SIM_DEVICE_FIELD, &self.generate_device());
        set_field_value(fields, SIM_DEVICE_SUBTYPE_FIELD, &self.generate_device_subtype());
        set_field_value(fields, SIM_LEGACY_ENABLE_FIELD_V7, &self.generate_enable());
        set_field_value(fields, SIM_PINS_FIELD, &self.generate_pins());
        set_field_value(fields, SIM_PARAMS_FIELD, &self.generate_params());
        if self.is_stored_in_value() {
            set_field_value(fields, SIM_VALUE_FIELD, &self.generate_value());
        }
    }

    pub fn get_type(&self) -> Type {
        self.model_type
    }

    pub fn get_type_info(&self) -> TypeInfo {
        type_info(self.model_type)
    }

    pub fn get_device_type(&self) -> DeviceType {
        self.get_type_info().device_type
    }

    pub fn get_device_info(&self) -> DeviceInfo {
        device_info(self.get_device_type())
    }

    pub fn get_spice_info(&self) -> SpiceInfo {
        spice_info(self.model_type)
    }

    pub fn get_base_model(&self) -> Option<&Arc<SimModel>> {
        self.base_model.as_ref()
    }

    pub fn set_base_model(&mut self, base: Arc<SimModel>) {
        match &mut self.kind {
            Kind::Ibis(data) => {
                if matches!(base.kind, Kind::Ibis(_)) {
                    data.source_model = Some(base);
                }
            }
            Kind::Subckt => {
                for pin in base.get_pins() {
                    self.model_pins.push(pin.clone());
                }
                for ii in 0..base.get_param_count() {
                    self.add_param(base.get_param(ii).info.clone());
                }
                self.base_model = Some(base);
            }
            _ => self.base_model = Some(base),
        }
    }

    pub fn get_pin_names(&self) -> Vec<String> {
        let names: Vec<&str> = match &self.kind {
            Kind::Ideal | Kind::Behavioral => vec!["+", "-"],
            Kind::RPot => vec!["r0", "wiper", "r1"],
            Kind::Tline => vec!["1+", "1-", "2+", "2-"],
            Kind::Switch => vec!["ctrl+", "ctrl-", "no+", "no-"],
            Kind::Source => super::source::pin_names(self.get_device_type()),
            Kind::Ngspice => super::ngspice::pin_names(self.model_type),
            Kind::SpiceFallback => return SimModel::create_type(self.model_type).get_pin_names(),
            Kind::LMutual | Kind::Subckt | Kind::Xspice | Kind::Ibis(_) | Kind::RawSpice => Vec::new(),
        };
        names.into_iter().map(str::to_string).collect()
    }

    pub fn get_pin_count(&self) -> usize {
        self.model_pins.len()
    }

    pub fn get_pin(&self, index: usize) -> &SimModelPin {
        &self.model_pins[index]
    }

    pub fn get_pins(&self) -> Vec<&SimModelPin> {
        self.model_pins.iter().collect()
    }

    pub fn add_pin(&mut self, pin: SimModelPin) {
        self.model_pins.push(pin);
    }

    pub fn clear_pins(&mut self) {
        self.model_pins.clear();
    }

    pub fn find_model_pin_index(&self, symbol_pin_number: &str) -> Option<usize> {
        self.model_pins.iter().position(|pin| pin.symbol_pin_number == symbol_pin_number)
    }

    pub fn assign_symbol_pin_number_to_model_pin_index(&mut self, index: usize, symbol_pin_number: &str) {
        if let Some(pin) = self.model_pins.get_mut(index) {
            pin.symbol_pin_number = symbol_pin_number.to_string();
        }
    }

    pub fn assign_symbol_pin_number_to_model_pin(&mut self, model_pin_name: &str, symbol_pin_number: &str) -> Result<(), IoError> {
        match self.kind {
            Kind::RawSpice => {
                let pin_index = strtol(model_pin_name);
                if pin_index > 0 {
                    while (self.model_pins.len() as i64) < pin_index {
                        let name = (self.model_pins.len() + 1).to_string();
                        self.model_pins.push(SimModelPin::new(&name, ""));
                    }
                    self.model_pins[pin_index as usize - 1].symbol_pin_number = symbol_pin_number.to_string();
                }
                Ok(())
            }
            Kind::SpiceFallback => {
                if self.base_assign_pin(model_pin_name, symbol_pin_number).is_err() {
                    self.model_pins.push(SimModelPin::new(model_pin_name, symbol_pin_number));
                }
                Ok(())
            }
            _ => self.base_assign_pin(model_pin_name, symbol_pin_number),
        }
    }

    fn base_assign_pin(&mut self, model_pin_name: &str, symbol_pin_number: &str) -> Result<(), IoError> {
        if let Some(pin) = self.model_pins.iter_mut().find(|pin| pin.model_pin_name == model_pin_name) {
            pin.symbol_pin_number = symbol_pin_number.to_string();
            return Ok(());
        }
        let pin_index = strtol(model_pin_name);
        if pin_index < 1 || pin_index > self.model_pins.len() as i64 {
            return Err(IoError::new(format!("Unknown simulation model pin '{model_pin_name}'")));
        }
        self.model_pins[pin_index as usize - 1].symbol_pin_number = symbol_pin_number.to_string();
        Ok(())
    }

    pub fn create_pins(&mut self, symbol_pins: &[String]) {
        for (index, pin_name) in self.get_pin_names().iter().enumerate() {
            let optional = pin_name.starts_with('<') && pin_name.ends_with('>');
            if let Some(number) = symbol_pins.get(index) {
                self.add_pin(SimModelPin::new(pin_name, number));
            } else if !optional {
                self.add_pin(SimModelPin::new(pin_name, ""));
            }
        }
    }

    pub fn add_param(&mut self, info: Arc<ParamInfo>) {
        let value = if info.enum_values.is_empty() { String::new() } else { info.default_value.clone().into_owned() };
        self.params.push(Param { value, info });
    }

    pub fn get_param_count(&self) -> usize {
        self.params.len()
    }

    pub fn get_param(&self, index: usize) -> &Param {
        if matches!(self.kind, Kind::Ibis(_)) {
            return &self.params[index];
        }
        match &self.base_model {
            Some(base) if self.params[index].value.is_empty() => base.get_param(index),
            _ => &self.params[index],
        }
    }

    pub fn get_param_override(&self, index: usize) -> &Param {
        &self.params[index]
    }

    pub fn find_param_index(&self, name: &str) -> Option<usize> {
        let count = self.get_param_count();
        if let Some(found) = (0..count).find(|&ii| self.get_param(ii).matches(name)) {
            return Some(found);
        }
        if matches!(self.kind, Kind::Ngspice | Kind::SpiceFallback) {
            let escaped = format!("{name}_");
            return (0..count).find(|&ii| {
                let param = self.get_param(ii);
                param.info.name.ends_with('_') && param.matches(&escaped)
            });
        }
        None
    }

    pub fn find_param(&self, name: &str) -> Option<&Param> {
        self.find_param_index(name).map(|index| self.get_param(index))
    }

    pub fn set_param_value(&mut self, index: usize, value: &str, notation: Notation) {
        let plain_number = value.bytes().all(|c| c == b'.' || c.is_ascii_digit());
        if value.contains(',') || (notation != Notation::Si && !plain_number) {
            let converted = value::convert_notation(value, notation, Notation::Si);
            self.do_set_param_value(index, &converted);
        } else {
            self.do_set_param_value(index, value);
        }
    }

    pub fn set_param_value_by_name(&mut self, name: &str, value: &str, notation: Notation) -> Result<(), IoError> {
        let index = self.find_param_index(name).ok_or_else(|| IoError::new(format!("Unknown simulation model parameter '{name}'")))?;
        self.set_param_value(index, value, notation);
        Ok(())
    }

    fn do_set_param_value(&mut self, index: usize, value: &str) {
        if matches!(self.kind, Kind::Source) {
            if value.is_empty() {
                for _ in index..self.get_param_count() {
                    self.params[index].value.clear();
                }
            } else {
                for param_index in 0..index {
                    if self.get_param(param_index).value.is_empty() {
                        let info = Arc::clone(&self.params[index].info);
                        let default = if wx_to_double(&info.default_value) { &info.default_value } else { "0" };
                        self.params[index].value = default.to_owned();
                        self.set_param_value(param_index, default, Notation::Si);
                    }
                }
            }
        }
        self.params[index].value = value.to_string();
    }

    pub fn has_autofill(&self) -> bool {
        matches!(self.kind, Kind::Source)
    }

    pub fn has_primary_value(&self) -> bool {
        match self.kind {
            Kind::Ideal | Kind::RPot => true,
            Kind::Source => matches!(self.model_type, Type::V | Type::I),
            _ => false,
        }
    }

    pub fn get_tuner_param(&self) -> Option<&Param> {
        match self.kind {
            Kind::Ideal => Some(self.get_param(0)),
            Kind::RPot => self.find_param("pos"),
            Kind::Source if matches!(self.model_type, Type::V | Type::I) => Some(self.get_param(0)),
            _ => None,
        }
    }

    pub fn set_is_enabled(&mut self, enabled: bool) {
        self.is_enabled = enabled;
    }

    pub fn is_enabled(&self) -> bool {
        self.is_enabled
    }

    pub fn set_is_stored_in_value(&mut self, stored: bool) {
        if self.has_primary_value() {
            self.is_stored_in_value = stored;
        }
    }

    pub fn is_stored_in_value(&self) -> bool {
        self.is_stored_in_value
    }

    pub fn switch_single_ended_diff(&mut self, diff: bool) {
        if matches!(self.kind, Kind::Ibis(_)) {
            super::ibis::switch_single_ended_diff(self, diff);
        }
    }

    pub fn requires_spice_model_line(&self, base_model_name: &str) -> bool {
        match self.kind {
            Kind::Switch | Kind::Ibis(_) => return true,
            Kind::RawSpice => return false,
            _ => {}
        }
        if self.model_type == Type::Subckt {
            return false;
        }
        let Some(base) = self.base_model.as_ref().filter(|_| !base_model_name.is_empty()) else { return true };
        for (ii, param) in self.params.iter().enumerate() {
            if param.info.is_spice_instance_param || param.value.is_empty() {
                continue;
            }
            let base_value = &base.params[ii].value;
            if param.value == *base_value || param.value == value::normalize(value::to_double(base_value, f64::NAN)) {
                continue;
            }
            return true;
        }
        false
    }

    pub fn subckt_spice_code(&self) -> String {
        if !self.spice_code.is_empty() {
            return self.spice_code.clone();
        }
        match &self.base_model {
            Some(base) if matches!(base.kind, Kind::Subckt) => base.subckt_spice_code(),
            _ => String::new(),
        }
    }

    pub fn ibis(&self) -> Option<&IbisData> {
        match &self.kind {
            Kind::Ibis(data) => Some(data),
            _ => None,
        }
    }

    pub fn ibis_mut(&mut self) -> Option<&mut IbisData> {
        match &mut self.kind {
            Kind::Ibis(data) => Some(data),
            _ => None,
        }
    }

    pub fn generate_pins(&self) -> String {
        let mut pins = self.get_pins();
        std_sort::sort_by(&mut pins, |a, b| str_num_cmp_ignore_case(&a.symbol_pin_number, &b.symbol_pin_number).is_lt());
        let mut result = String::new();
        for pin in pins {
            if !pin.symbol_pin_number.is_empty() {
                if !result.is_empty() {
                    result.push(' ');
                }
                result.push_str(&format!("{}={}", pin.symbol_pin_number, pin.model_pin_name));
            }
        }
        result
    }
}

pub fn strtol(text: &str) -> i64 {
    let t = text.trim_start();
    let (sign, digits) = match t.as_bytes().first() {
        Some(b'-') => (-1, &t[1..]),
        Some(b'+') => (1, &t[1..]),
        _ => (1, t),
    };
    let end = digits.bytes().position(|c| !c.is_ascii_digit()).unwrap_or(digits.len());
    digits[..end].parse::<i64>().map_or(0, |v| sign * v)
}

pub fn wx_to_double(text: &str) -> bool {
    let t = text.trim_start();
    !t.is_empty() && t.parse::<f64>().is_ok() && !t.eq_ignore_ascii_case("inf") && !t.eq_ignore_ascii_case("nan")
}

pub fn read_type_from_fields(fields: &[SimField], resolve: Resolve, depth: i32, reporter: &mut Reporter) -> Type {
    let device_type_value = get_field_value(Some(fields), SIM_DEVICE_FIELD, resolve, depth);
    let type_value = get_field_value(Some(fields), SIM_DEVICE_SUBTYPE_FIELD, resolve, depth);
    if !device_type_value.is_empty() {
        for model_type in super::types::ALL_TYPES {
            let info = type_info(model_type);
            if type_value == info.field_value && device_type_value == device_info(info.device_type).field_value {
                return model_type;
            }
        }
    }
    if type_value.is_empty() {
        return Type::None;
    }
    let reference = reference_field_value(fields);
    if reference.is_empty() {
        reporter.report("No simulation model definition found.", Severity::Error);
    } else {
        reporter.report(&format!("No simulation model definition found for symbol '{reference}'."), Severity::Error);
    }
    Type::None
}
