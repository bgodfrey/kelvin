// Port of KiCad 10.0.8 include/libeval_compiler/libeval_compiler.h and common/libeval_compiler/libeval_compiler.cpp (VALUE).

use std::any::Any;
use std::sync::{Arc, Mutex, OnceLock};

use super::units::{EdaUnits, is_same_as_nocase, wild_compare_string};

pub trait Comparison: Send + Sync {
    fn equal_to(&self, value: &Value, b: &Value) -> bool;
    fn not_equal_to(&self, value: &Value, b: &Value) -> bool;
    fn as_any(&self) -> &dyn Any;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VarType {
    String = 1,
    Numeric,
    NumericDouble,
    Undefined,
    ParseError,
    Null,
}

type DeferredNumber = Box<dyn FnOnce() -> f64 + Send>;
type DeferredString = Box<dyn FnOnce() -> String + Send>;

pub struct Value {
    ty: VarType,
    value_dbl: f64,
    value_str: String,
    string_is_wildcard: bool,
    deferred_dbl: Mutex<Option<DeferredNumber>>,
    deferred_str: Mutex<Option<DeferredString>>,
    resolved_dbl: OnceLock<f64>,
    resolved_str: OnceLock<String>,
    units: EdaUnits,
    comparison: Option<Arc<dyn Comparison>>,
}

impl Default for Value {
    fn default() -> Value {
        Value::undefined()
    }
}

impl std::fmt::Debug for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.ty {
            VarType::String => write!(f, "Value::String({:?})", self.as_string()),
            VarType::Numeric | VarType::NumericDouble => write!(f, "Value::Number({})", self.as_double()),
            other => write!(f, "Value::{other:?}"),
        }
    }
}

impl Value {
    pub fn undefined() -> Value {
        Value {
            ty: VarType::Undefined,
            value_dbl: 0.0,
            value_str: String::new(),
            string_is_wildcard: false,
            deferred_dbl: Mutex::new(None),
            deferred_str: Mutex::new(None),
            resolved_dbl: OnceLock::new(),
            resolved_str: OnceLock::new(),
            units: EdaUnits::Unscaled,
            comparison: None,
        }
    }

    pub fn with_comparison(mut self, comparison: Arc<dyn Comparison>) -> Value {
        self.comparison = Some(comparison);
        self
    }

    pub fn comparison(&self) -> Option<&dyn Comparison> {
        self.comparison.as_deref()
    }

    pub fn null() -> Value {
        Value { ty: VarType::Null, ..Value::undefined() }
    }

    pub fn from_f64(value: f64) -> Value {
        Value { ty: VarType::Numeric, value_dbl: value, ..Value::undefined() }
    }

    pub fn from_string(text: &str, is_wildcard: bool) -> Value {
        Value { ty: VarType::String, value_str: text.to_string(), string_is_wildcard: is_wildcard, ..Value::undefined() }
    }

    pub fn var_type(&self) -> VarType {
        self.ty
    }

    pub fn as_double(&self) -> f64 {
        *self.resolved_dbl.get_or_init(|| self.deferred_dbl.lock().expect("the lock is not poisoned").take().map_or(self.value_dbl, |lambda| lambda()))
    }

    pub fn as_str(&self) -> &str {
        self.resolved_str.get_or_init(|| self.deferred_str.lock().expect("the lock is not poisoned").take().map_or_else(|| self.value_str.clone(), |lambda| lambda()))
    }

    pub fn as_string(&self) -> String {
        self.as_str().to_owned()
    }

    pub fn equal_to(&self, b: &Value) -> bool {
        match &self.comparison {
            Some(comparison) => comparison.equal_to(self, b),
            None => self.base_equal_to(b),
        }
    }

    pub fn not_equal_to(&self, b: &Value) -> bool {
        match &self.comparison {
            Some(comparison) => comparison.not_equal_to(self, b),
            None => self.base_not_equal_to(b),
        }
    }

    pub fn base_equal_to(&self, b: &Value) -> bool {
        if self.ty == VarType::Undefined || b.ty == VarType::Undefined {
            return false;
        }
        if self.ty == VarType::Null && b.ty == VarType::Null {
            return true;
        }
        if self.ty == VarType::Numeric && b.ty == VarType::Numeric {
            return self.as_double() == b.as_double();
        }
        if self.ty == VarType::String && b.ty == VarType::String {
            return if b.string_is_wildcard {
                wild_compare_string(b.as_str(), self.as_str(), false)
            } else {
                is_same_as_nocase(self.as_str(), b.as_str())
            };
        }
        false
    }

    pub fn base_not_equal_to(&self, b: &Value) -> bool {
        if self.ty == VarType::Undefined || b.ty == VarType::Undefined {
            return false;
        }
        !self.equal_to(b)
    }

    pub fn set_f64(&mut self, value: f64) {
        self.ty = VarType::Numeric;
        self.value_dbl = value;
        self.resolved_dbl = OnceLock::new();
    }

    pub fn set_string(&mut self, text: &str) {
        self.ty = VarType::String;
        self.value_str = text.to_string();
        self.resolved_str = OnceLock::new();
    }

    pub fn set_from(&mut self, other: &Value) {
        self.ty = other.ty;
        self.value_dbl = other.resolved_dbl.get().copied().unwrap_or(other.value_dbl);
        self.resolved_dbl = OnceLock::new();
        self.string_is_wildcard = other.string_is_wildcard;
        self.units = other.units;
        if self.ty == VarType::String {
            self.value_str.clone_from(other.resolved_str.get().unwrap_or(&other.value_str));
            self.resolved_str = OnceLock::new();
        }
    }

    pub fn set_units(&mut self, units: EdaUnits) {
        self.units = units;
    }

    pub fn units(&self) -> EdaUnits {
        self.units
    }

    pub fn string_is_wildcard(&self) -> bool {
        self.string_is_wildcard
    }
}
