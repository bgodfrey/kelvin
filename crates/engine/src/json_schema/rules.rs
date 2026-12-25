// Port of KiCad 10.0.8 thirdparty/json_schema_validator/json-validator.cpp (the schema classes and their validate functions).
// Copyright (c) 2016-2019 Patrick Boettcher, SPDX-License-Identifier: MIT.

use std::collections::BTreeMap;

use regex::Regex;
use serde_json::Value;

use super::uri::escape_token;

#[derive(Debug, Clone, PartialEq)]
pub struct ValidationError {
    pub pointer: String,
    pub instance: Value,
    pub message: String,
}

pub type Errors = Vec<ValidationError>;

pub fn error(errors: &mut Errors, pointer: &str, instance: &Value, message: impl Into<String>) {
    errors.push(ValidationError { pointer: pointer.to_string(), instance: instance.clone(), message: message.into() });
}

pub enum Node {
    Reference { id: String, target: Option<usize> },
    Boolean(bool),
    Not(usize),
    Combination { kind: Combination, subschemata: Vec<usize> },
    Required(Vec<String>),
    Typed(Box<Typed>),
}

#[derive(Clone, Copy)]
pub enum Combination {
    AllOf,
    AnyOf,
    OneOf,
}

impl Combination {
    fn key(self) -> &'static str {
        match self {
            Combination::AllOf => "allOf",
            Combination::AnyOf => "anyOf",
            Combination::OneOf => "oneOf",
        }
    }
}

#[derive(Default)]
pub struct Typed {
    pub null: bool,
    pub boolean: bool,
    pub object: Option<ObjectRules>,
    pub array: Option<ArrayRules>,
    pub string: Option<StringRules>,
    pub integer: Option<IntegerSlot>,
    pub float: Option<Numeric<f64>>,
    pub enumeration: Option<Vec<Value>>,
    pub constant: Option<Value>,
    pub logic: Vec<usize>,
    pub condition: Option<usize>,
    pub then_branch: Option<usize>,
    pub else_branch: Option<usize>,
}

pub enum IntegerSlot {
    Own(Numeric<i64>),
    AsFloat,
}

#[derive(Default)]
pub struct StringRules {
    pub max_length: Option<usize>,
    pub min_length: Option<usize>,
    pub pattern: Option<(Regex, String)>,
}

#[derive(Default)]
pub struct ObjectRules {
    pub max_properties: Option<usize>,
    pub min_properties: Option<usize>,
    pub required: Vec<String>,
    pub properties: BTreeMap<String, usize>,
    pub pattern_properties: Vec<(Regex, usize)>,
    pub additional_properties: Option<usize>,
    pub dependencies: BTreeMap<String, usize>,
    pub property_names: Option<usize>,
}

#[derive(Default)]
pub struct ArrayRules {
    pub max_items: Option<usize>,
    pub min_items: Option<usize>,
    pub unique_items: bool,
    pub items_schema: Option<usize>,
    pub items: Vec<usize>,
    pub additional_items: Option<usize>,
    pub contains: Option<usize>,
}

pub trait Number: Copy + PartialOrd {
    fn to_f64(self) -> f64;
    fn to_json(self) -> Value;
    fn from_value(value: &Value) -> Option<Self>;
}

impl Number for i64 {
    fn to_f64(self) -> f64 {
        self as f64
    }

    fn to_json(self) -> Value {
        Value::from(self)
    }

    fn from_value(value: &Value) -> Option<i64> {
        let number = value.as_number()?;
        number.as_i64().or_else(|| number.as_u64().map(|unsigned| unsigned as i64)).or_else(|| number.as_f64().map(|float| float as i64))
    }
}

impl Number for f64 {
    fn to_f64(self) -> f64 {
        self
    }

    fn to_json(self) -> Value {
        Value::from(self)
    }

    fn from_value(value: &Value) -> Option<f64> {
        value.as_f64()
    }
}

pub struct Numeric<T: Number> {
    pub maximum: Option<T>,
    pub minimum: Option<T>,
    pub exclusive_maximum: bool,
    pub exclusive_minimum: bool,
    pub multiple_of: Option<f64>,
}

impl<T: Number> Default for Numeric<T> {
    fn default() -> Self {
        Numeric { maximum: None, minimum: None, exclusive_maximum: false, exclusive_minimum: false, multiple_of: None }
    }
}

fn ieee_remainder(x: f64, y: f64) -> f64 {
    let mut remainder = x % y;
    let half = y.abs() / 2.0;
    if remainder.abs() > half || (remainder.abs() == half && ((x - remainder) / y).round() % 2.0 != 0.0) {
        remainder -= y.abs().copysign(remainder);
    }
    remainder
}

fn next_toward_zero(x: f64) -> f64 {
    if x == 0.0 {
        return x;
    }
    f64::from_bits(x.to_bits() - 1)
}

fn violates_multiple_of(x: f64, multiple_of: f64) -> bool {
    let mut remainder = ieee_remainder(x, multiple_of);
    let multiple = (x / multiple_of).abs();
    if multiple > 1.0 {
        remainder /= multiple;
    }
    let epsilon = next_toward_zero(x) - x;
    remainder.abs() > epsilon.abs()
}

impl<T: Number> Numeric<T> {
    fn validate(&self, pointer: &str, instance: &Value, value: T, errors: &mut Errors) {
        let mut message = String::new();
        if let Some(multiple_of) = self.multiple_of && value.to_f64() != 0.0 && violates_multiple_of(value.to_f64(), multiple_of) {
            message.push_str(&format!("instance is not a multiple of {}", Value::from(multiple_of)));
        }
        if let Some(maximum) = self.maximum {
            if self.exclusive_maximum && value >= maximum {
                message.push_str(&format!("instance exceeds or equals maximum of {}", maximum.to_json()));
            } else if value > maximum {
                message.push_str(&format!("instance exceeds maximum of {}", maximum.to_json()));
            }
        }
        if let Some(minimum) = self.minimum {
            if self.exclusive_minimum && value <= minimum {
                message.push_str(&format!("instance is below or equals minimum of {}", minimum.to_json()));
            } else if value < minimum {
                message.push_str(&format!("instance is below minimum of {}", minimum.to_json()));
            }
        }
        if !message.is_empty() {
            error(errors, pointer, instance, message);
        }
    }
}

fn numbers_equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(a), Value::Number(b)) => {
            if a.is_f64() || b.is_f64() {
                a.as_f64() == b.as_f64()
            } else if let (Some(a), Some(b)) = (a.as_i64(), b.as_i64()) {
                a == b
            } else {
                a.as_u64() == b.as_u64() && a.as_u64().is_some()
            }
        }
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| numbers_equal(a, b)),
        (Value::Object(a), Value::Object(b)) => a.len() == b.len() && a.iter().all(|(key, a)| b.get(key).is_some_and(|b| numbers_equal(a, b))),
        _ => left == right,
    }
}

pub struct Schemas {
    pub nodes: Vec<Node>,
}

impl Schemas {
    pub fn validate(&self, node: usize, pointer: &str, instance: &Value, errors: &mut Errors) {
        match &self.nodes[node] {
            Node::Reference { id, target } => match target {
                Some(target) => self.validate(*target, pointer, instance, errors),
                None => error(errors, pointer, instance, format!("unresolved or freed schema-reference {id}")),
            },
            Node::Boolean(allowed) => {
                if !allowed {
                    error(errors, pointer, instance, "instance invalid as per false-schema");
                }
            }
            Node::Not(subschema) => {
                let mut sub = Errors::new();
                self.validate(*subschema, pointer, instance, &mut sub);
                if sub.is_empty() {
                    error(errors, pointer, instance, "the subschema has succeeded, but it is required to not validate");
                }
            }
            Node::Combination { kind, subschemata } => self.validate_combination(*kind, subschemata, pointer, instance, errors),
            Node::Required(required) => {
                for name in required {
                    if instance.get(name).is_none() {
                        error(errors, pointer, instance, format!("required property '{name}' not found in object as a dependency"));
                    }
                }
            }
            Node::Typed(typed) => self.validate_typed(typed, pointer, instance, errors),
        }
    }

    fn validate_combination(&self, kind: Combination, subschemata: &[usize], pointer: &str, instance: &Value, errors: &mut Errors) {
        let mut count = 0usize;
        let mut summary = Errors::new();
        for (index, subschema) in subschemata.iter().enumerate() {
            let mut sub = Errors::new();
            self.validate(*subschema, pointer, instance, &mut sub);
            if sub.is_empty() {
                count += 1;
            } else {
                summary.extend(sub.iter().map(|entry| ValidationError { message: format!("case#{index}] {}", entry.message), ..entry.clone() }));
            }
            let complete = match kind {
                Combination::AllOf => {
                    if let Some(first) = sub.first() {
                        error(errors, &first.pointer, &first.instance, format!("at least one subschema has failed, but all of them are required to validate - {}", first.message));
                        errors.extend(sub.iter().map(|entry| ValidationError { message: format!("[combination: allOf / case#{index}] {}", entry.message), ..entry.clone() }));
                    }
                    !sub.is_empty()
                }
                Combination::AnyOf => count == 1,
                Combination::OneOf => {
                    if count > 1 {
                        error(errors, pointer, instance, "more than one subschema has succeeded, but exactly one of them is required to validate");
                    }
                    count > 1
                }
            };
            if complete {
                return;
            }
        }
        if count == 0 {
            let key = kind.key();
            error(errors, pointer, instance, format!("no subschema has succeeded, but one of them is required to validate. Type: {key}, number of failed subschemas: {}", subschemata.len()));
            errors.extend(summary.iter().map(|entry| ValidationError { message: format!("[combination: {key} / {}", entry.message), ..entry.clone() }));
        }
    }

    fn validate_typed(&self, typed: &Typed, pointer: &str, instance: &Value, errors: &mut Errors) {
        let known = match instance {
            Value::Null => typed.null,
            Value::Bool(_) => typed.boolean,
            Value::Number(number) => {
                if number.is_f64() {
                    match &typed.float {
                        Some(rules) => {
                            rules.validate(pointer, instance, number.as_f64().unwrap_or_default(), errors);
                            true
                        }
                        None => false,
                    }
                } else {
                    match &typed.integer {
                        Some(IntegerSlot::Own(rules)) => {
                            rules.validate(pointer, instance, i64::from_value(instance).unwrap_or_default(), errors);
                            true
                        }
                        Some(IntegerSlot::AsFloat) => {
                            if let Some(rules) = &typed.float {
                                rules.validate(pointer, instance, number.as_f64().unwrap_or_default(), errors);
                            }
                            true
                        }
                        None => false,
                    }
                }
            }
            Value::String(text) => match &typed.string {
                Some(rules) => {
                    rules.validate(pointer, instance, text, errors);
                    true
                }
                None => false,
            },
            Value::Array(items) => match &typed.array {
                Some(rules) => {
                    self.validate_array(rules, pointer, instance, items, errors);
                    true
                }
                None => false,
            },
            Value::Object(_) => match &typed.object {
                Some(rules) => {
                    self.validate_object(rules, pointer, instance, errors);
                    true
                }
                None => false,
            },
        };
        if !known {
            error(errors, pointer, instance, "unexpected instance type");
        }
        if let Some(values) = &typed.enumeration && !values.iter().any(|value| numbers_equal(instance, value)) {
            error(errors, pointer, instance, "instance not found in required enum");
        }
        if let Some(constant) = &typed.constant && !numbers_equal(constant, instance) {
            error(errors, pointer, instance, "instance not const");
        }
        for logic in &typed.logic {
            self.validate(*logic, pointer, instance, errors);
        }
        if let Some(condition) = typed.condition {
            let mut sub = Errors::new();
            self.validate(condition, pointer, instance, &mut sub);
            let branch = if sub.is_empty() { typed.then_branch } else { typed.else_branch };
            if let Some(branch) = branch {
                self.validate(branch, pointer, instance, errors);
            }
        }
    }

    fn validate_object(&self, rules: &ObjectRules, pointer: &str, instance: &Value, errors: &mut Errors) {
        let Some(object) = instance.as_object() else { return };
        if rules.max_properties.is_some_and(|maximum| object.len() > maximum) {
            error(errors, pointer, instance, "too many properties");
        }
        if rules.min_properties.is_some_and(|minimum| object.len() < minimum) {
            error(errors, pointer, instance, "too few properties");
        }
        for name in &rules.required {
            if !object.contains_key(name) {
                error(errors, pointer, instance, format!("required property '{name}' not found in object"));
            }
        }
        for (key, value) in object {
            if let Some(names) = rules.property_names {
                self.validate(names, pointer, &Value::String(key.clone()), errors);
            }
            let child = format!("{pointer}/{}", escape_token(key));
            let mut matched = false;
            if let Some(property) = rules.properties.get(key) {
                matched = true;
                self.validate(*property, &child, value, errors);
            }
            for (pattern, subschema) in &rules.pattern_properties {
                if pattern.is_match(key) {
                    matched = true;
                    self.validate(*subschema, &child, value, errors);
                }
            }
            if let (false, Some(additional)) = (matched, rules.additional_properties) {
                let mut sub = Errors::new();
                self.validate(additional, &child, value, &mut sub);
                if let Some(first) = sub.first() {
                    error(errors, pointer, instance, format!("validation failed for additional property '{key}': {}", first.message));
                }
            }
        }
        for (key, dependency) in &rules.dependencies {
            if object.contains_key(key) {
                self.validate(*dependency, &format!("{pointer}/{}", escape_token(key)), instance, errors);
            }
        }
    }

    fn validate_array(&self, rules: &ArrayRules, pointer: &str, instance: &Value, items: &[Value], errors: &mut Errors) {
        if rules.max_items.is_some_and(|maximum| items.len() > maximum) {
            error(errors, pointer, instance, "array has too many items");
        }
        if rules.min_items.is_some_and(|minimum| items.len() < minimum) {
            error(errors, pointer, instance, "array has too few items");
        }
        if rules.unique_items {
            for (index, item) in items.iter().enumerate() {
                if items[index + 1..].iter().any(|other| numbers_equal(other, item)) {
                    error(errors, pointer, instance, "items have to be unique for this array");
                }
            }
        }
        if let Some(schema) = rules.items_schema {
            for (index, item) in items.iter().enumerate() {
                self.validate(schema, &format!("{pointer}/{index}"), item, errors);
            }
        } else {
            for (index, item) in items.iter().enumerate() {
                let Some(schema) = rules.items.get(index).copied().or(rules.additional_items) else { break };
                self.validate(schema, &format!("{pointer}/{index}"), item, errors);
            }
        }
        if let Some(contains) = rules.contains {
            let contained = items.iter().any(|item| {
                let mut sub = Errors::new();
                self.validate(contains, pointer, item, &mut sub);
                sub.is_empty()
            });
            if !contained {
                error(errors, pointer, instance, "array does not contain required element as per 'contains'");
            }
        }
    }
}

impl StringRules {
    fn validate(&self, pointer: &str, instance: &Value, text: &str, errors: &mut Errors) {
        let length = text.chars().count();
        if let Some(minimum) = self.min_length && length < minimum {
            error(errors, pointer, instance, format!("instance is too short as per minLength:{minimum}"));
        }
        if let Some(maximum) = self.max_length && length > maximum {
            error(errors, pointer, instance, format!("instance is too long as per maxLength: {maximum}"));
        }
        if let Some((regex, source)) = &self.pattern && !regex.is_match(text) {
            error(errors, pointer, instance, format!("instance does not match regex pattern: {source}"));
        }
    }
}
