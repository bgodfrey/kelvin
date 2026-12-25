// Port of KiCad 10.0.8 include/settings/parameters.h and common/settings/parameters.cpp.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use crate::project::json;

use super::color4d::Color4d;

pub trait ParamValue: Sized + Clone + PartialEq {
    fn from_json(json: &Value) -> Option<Self>;
    fn to_json(&self) -> Value;
    const KEEP_ON_INVALID: bool = false;

    fn equals_file(&self, json: &Value) -> Option<bool> {
        Self::from_json(json).map(|value| value == *self)
    }

    fn outside(&self, _min: &Self, _max: &Self) -> bool {
        false
    }

    fn is_empty_list(&self) -> bool {
        false
    }
}

fn number_as_i64(json: &Value) -> Option<i64> {
    match json {
        Value::Number(number) => number.as_i64().or_else(|| number.as_u64().map(|value| value as i64)).or_else(|| number.as_f64().map(|value| value as i64)),
        Value::Bool(flag) => Some(i64::from(*flag)),
        _ => None,
    }
}

fn number_as_f64(json: &Value) -> Option<f64> {
    match json {
        Value::Number(number) => number.as_f64(),
        Value::Bool(flag) => Some(f64::from(u8::from(*flag))),
        _ => None,
    }
}

impl ParamValue for bool {
    fn from_json(json: &Value) -> Option<bool> {
        json.as_bool()
    }
    fn to_json(&self) -> Value {
        Value::Bool(*self)
    }
}

impl ParamValue for i32 {
    fn outside(&self, min: &i32, max: &i32) -> bool {
        *self > *max || *self < *min
    }
    fn from_json(json: &Value) -> Option<i32> {
        number_as_i64(json).map(|value| value as i32)
    }
    fn to_json(&self) -> Value {
        Value::from(*self)
    }
}

impl ParamValue for u32 {
    fn outside(&self, min: &u32, max: &u32) -> bool {
        *self > *max || *self < *min
    }
    fn from_json(json: &Value) -> Option<u32> {
        number_as_i64(json).map(|value| value as u32)
    }
    fn to_json(&self) -> Value {
        Value::from(*self)
    }
}

impl ParamValue for u64 {
    fn outside(&self, min: &u64, max: &u64) -> bool {
        *self > *max || *self < *min
    }
    fn from_json(json: &Value) -> Option<u64> {
        match json {
            Value::Number(number) => number.as_u64().or_else(|| number.as_i64().map(|value| value as u64)).or_else(|| number.as_f64().map(|value| value as u64)),
            Value::Bool(flag) => Some(u64::from(*flag)),
            _ => None,
        }
    }
    fn to_json(&self) -> Value {
        Value::from(*self)
    }
}

impl ParamValue for f64 {
    fn outside(&self, min: &f64, max: &f64) -> bool {
        *self > *max || *self < *min
    }
    fn from_json(json: &Value) -> Option<f64> {
        number_as_f64(json)
    }
    fn to_json(&self) -> Value {
        Value::from(*self)
    }
}

impl ParamValue for f32 {
    fn outside(&self, min: &f32, max: &f32) -> bool {
        *self > *max || *self < *min
    }
    fn from_json(json: &Value) -> Option<f32> {
        number_as_f64(json).map(|value| value as f32)
    }
    fn to_json(&self) -> Value {
        Value::from(f64::from(*self))
    }
}

impl ParamValue for String {
    fn from_json(json: &Value) -> Option<String> {
        json.as_str().map(String::from)
    }
    fn to_json(&self) -> Value {
        Value::String(self.clone())
    }
}

impl ParamValue for Value {
    fn from_json(json: &Value) -> Option<Value> {
        Some(json.clone())
    }
    fn to_json(&self) -> Value {
        self.clone()
    }
}

impl ParamValue for Color4d {
    fn from_json(json: &Value) -> Option<Color4d> {
        Color4d::from_json(json)
    }
    fn to_json(&self) -> Value {
        Color4d::to_json(self)
    }
}

impl<T: ParamValue> ParamValue for Vec<T> {
    const KEEP_ON_INVALID: bool = true;

    fn from_json(json: &Value) -> Option<Vec<T>> {
        match json {
            Value::Array(items) => items.iter().map(T::from_json).collect(),
            _ => Some(Vec::new()),
        }
    }
    fn to_json(&self) -> Value {
        Value::Array(self.iter().map(T::to_json).collect())
    }
    fn is_empty_list(&self) -> bool {
        self.is_empty()
    }
    fn equals_file(&self, json: &Value) -> Option<bool> {
        let Value::Array(items) = json else {
            return None;
        };
        let parsed: Vec<T> = items.iter().filter_map(T::from_json).collect();
        Some(parsed == *self)
    }
}

impl<T: ParamValue + Ord> ParamValue for BTreeSet<T> {
    const KEEP_ON_INVALID: bool = true;

    fn from_json(json: &Value) -> Option<BTreeSet<T>> {
        match json {
            Value::Array(items) => items.iter().map(T::from_json).collect(),
            _ => Some(BTreeSet::new()),
        }
    }
    fn to_json(&self) -> Value {
        Value::Array(self.iter().map(T::to_json).collect())
    }
    fn equals_file(&self, json: &Value) -> Option<bool> {
        let Value::Array(_) = json else {
            return None;
        };
        Self::from_json(json).map(|value| value == *self)
    }
}

impl<T: ParamValue> ParamValue for BTreeMap<String, T> {
    const KEEP_ON_INVALID: bool = true;

    fn from_json(json: &Value) -> Option<BTreeMap<String, T>> {
        let Value::Object(members) = json else {
            return None;
        };
        members.iter().map(|(key, value)| T::from_json(value).map(|value| (key.clone(), value))).collect()
    }
    fn to_json(&self) -> Value {
        Value::Object(self.iter().map(|(key, value)| (key.clone(), value.to_json())).collect::<Map<String, Value>>())
    }
    fn equals_file(&self, json: &Value) -> Option<bool> {
        let Value::Object(members) = json else {
            return None;
        };
        if members.len() != self.len() {
            return Some(false);
        }
        Self::from_json(json).map(|value| value == *self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub width: i32,
    pub height: i32,
}

impl ParamValue for Point {
    fn from_json(json: &Value) -> Option<Point> {
        Some(Point { x: i32::from_json(json.get("x")?)?, y: i32::from_json(json.get("y")?)? })
    }
    fn to_json(&self) -> Value {
        serde_json::json!({ "x": self.x, "y": self.y })
    }
}

impl ParamValue for Size {
    fn from_json(json: &Value) -> Option<Size> {
        Some(Size { width: i32::from_json(json.get("width")?)?, height: i32::from_json(json.get("height")?)? })
    }
    fn to_json(&self) -> Value {
        serde_json::json!({ "width": self.width, "height": self.height })
    }
}

pub trait Spec {
    type Value;

    fn path(&self) -> &str;
    fn clears_unknown_keys(&self) -> bool {
        false
    }
    fn default_value(&self) -> Self::Value;
    fn load(&self, field: &mut Self::Value, doc: &Value, reset_if_missing: bool);
    fn store(&self, field: &Self::Value, doc: &mut Value);
    fn matches_file(&self, field: &Self::Value, doc: &Value, resets_params_if_missing: bool) -> bool;
}

pub struct Param<T: ParamValue> {
    path: Cow<'static, str>,
    default: T,
    limits: Option<(T, T)>,
    clear_unknown_keys: bool,
    reset_if_empty: bool,
}

impl<T: ParamValue> Param<T> {
    pub fn new(path: impl Into<Cow<'static, str>>, default: T) -> Param<T> {
        Param { path: path.into(), default, limits: None, clear_unknown_keys: false, reset_if_empty: false }
    }

    pub fn limits(mut self, min: T, max: T) -> Param<T> {
        self.limits = Some((min, max));
        self
    }

    pub fn clear_unknown_keys(mut self) -> Param<T> {
        self.clear_unknown_keys = true;
        self
    }

    pub fn reset_if_empty(mut self) -> Param<T> {
        self.reset_if_empty = true;
        self
    }
}

impl Param<String> {
    pub fn text(path: impl Into<Cow<'static, str>>, default: &str) -> Param<String> {
        Param::new(path, default.to_owned())
    }
}

impl<T: ParamValue> Spec for Param<T> {
    type Value = T;

    fn path(&self) -> &str {
        &self.path
    }

    fn clears_unknown_keys(&self) -> bool {
        self.clear_unknown_keys
    }

    fn default_value(&self) -> T {
        self.default.clone()
    }

    fn load(&self, field: &mut T, doc: &Value, reset_if_missing: bool) {
        match json::at(doc, &self.path) {
            Some(json) => match T::from_json(json) {
                Some(mut value) => {
                    if let Some((min, max)) = &self.limits && value.outside(min, max) {
                        value = self.default.clone();
                    }
                    if self.reset_if_empty && value.is_empty_list() {
                        value = self.default.clone();
                    }
                    *field = value;
                }
                None if T::KEEP_ON_INVALID => {}
                None if reset_if_missing => *field = self.default.clone(),
                None => {}
            },
            None if reset_if_missing => *field = self.default.clone(),
            None => {}
        }
    }

    fn store(&self, field: &T, doc: &mut Value) {
        json::set(doc, &self.path, field.to_json());
    }

    fn matches_file(&self, field: &T, doc: &Value, resets_params_if_missing: bool) -> bool {
        match json::at(doc, &self.path).and_then(|json| field.equals_file(json)) {
            Some(equal) => equal,
            None => resets_params_if_missing && *field == self.default,
        }
    }
}

pub struct ParamEnum {
    path: Cow<'static, str>,
    default: i32,
    min: i32,
    max: i32,
}

impl ParamEnum {
    pub fn new(path: impl Into<Cow<'static, str>>, default: i32, min: i32, max: i32) -> ParamEnum {
        ParamEnum { path: path.into(), default, min, max }
    }
}

impl Spec for ParamEnum {
    type Value = i32;

    fn path(&self) -> &str {
        &self.path
    }

    fn default_value(&self) -> i32 {
        self.default
    }

    fn load(&self, field: &mut i32, doc: &Value, reset_if_missing: bool) {
        match json::at(doc, &self.path).and_then(i32::from_json) {
            Some(value) if value >= self.min && value <= self.max => *field = value,
            _ if reset_if_missing => *field = self.default,
            _ => {}
        }
    }

    fn store(&self, field: &i32, doc: &mut Value) {
        json::set(doc, &self.path, Value::from(*field));
    }

    fn matches_file(&self, field: &i32, doc: &Value, resets_params_if_missing: bool) -> bool {
        match json::at(doc, &self.path).and_then(i32::from_json) {
            Some(value) => value == *field,
            None => resets_params_if_missing && *field == self.default,
        }
    }
}

pub struct ParamScaled {
    path: Cow<'static, str>,
    default: i32,
    limits: Option<(i32, i32)>,
    inv_scale: f64,
}

impl ParamScaled {
    pub fn new(path: impl Into<Cow<'static, str>>, default: i32, scale: f64) -> ParamScaled {
        ParamScaled { path: path.into(), default, limits: None, inv_scale: 1.0 / scale }
    }

    pub fn limits(mut self, min: i32, max: i32) -> ParamScaled {
        self.limits = Some((min, max));
        self
    }
}

impl Spec for ParamScaled {
    type Value = i32;

    fn path(&self) -> &str {
        &self.path
    }

    fn default_value(&self) -> i32 {
        self.default
    }

    fn load(&self, field: &mut i32, doc: &Value, reset_if_missing: bool) {
        let mut file_value = f64::from(self.default) / self.inv_scale;
        match json::at(doc, &self.path).and_then(f64::from_json) {
            Some(value) => file_value = value,
            None if !reset_if_missing => return,
            None => {}
        }
        let mut value = ki_round(file_value * self.inv_scale);
        if let Some((min, max)) = self.limits && (value > max || value < min) {
            value = self.default;
        }
        *field = value;
    }

    fn store(&self, field: &i32, doc: &mut Value) {
        json::set(doc, &self.path, Value::from(f64::from(*field) / self.inv_scale));
    }

    fn matches_file(&self, field: &i32, doc: &Value, resets_params_if_missing: bool) -> bool {
        match json::at(doc, &self.path).and_then(f64::from_json) {
            Some(value) => value == f64::from(*field) / self.inv_scale,
            None => resets_params_if_missing && *field == self.default,
        }
    }
}

use crate::ctext::ki_round;

fn to_file_format(path: &str) -> String {
    path.replace('\\', "/")
}

fn from_file_format(path: &str) -> String {
    if cfg!(windows) && !path.contains("://") { path.replace('/', "\\") } else { path.to_string() }
}

pub struct ParamPath {
    path: Cow<'static, str>,
    default: String,
}

impl ParamPath {
    pub fn new(path: impl Into<Cow<'static, str>>, default: &str) -> ParamPath {
        ParamPath { path: path.into(), default: default.to_string() }
    }
}

impl Spec for ParamPath {
    type Value = String;

    fn path(&self) -> &str {
        &self.path
    }

    fn default_value(&self) -> String {
        self.default.clone()
    }

    fn load(&self, field: &mut String, doc: &Value, reset_if_missing: bool) {
        match json::at(doc, &self.path).and_then(String::from_json) {
            Some(value) => *field = from_file_format(&value),
            None if reset_if_missing => *field = from_file_format(&self.default),
            None => *field = from_file_format(field),
        }
    }

    fn store(&self, field: &String, doc: &mut Value) {
        json::set(doc, &self.path, Value::String(to_file_format(field)));
    }

    fn matches_file(&self, field: &String, doc: &Value, resets_params_if_missing: bool) -> bool {
        match json::at(doc, &self.path).and_then(String::from_json) {
            Some(value) => from_file_format(&value) == *field,
            None => resets_params_if_missing && *field == from_file_format(&self.default),
        }
    }
}

pub struct ParamPathList {
    path: Cow<'static, str>,
    default: Vec<String>,
}

impl ParamPathList {
    pub fn new(path: impl Into<Cow<'static, str>>, default: &[&str]) -> ParamPathList {
        ParamPathList { path: path.into(), default: default.iter().map(|item| item.to_string()).collect() }
    }
}

impl Spec for ParamPathList {
    type Value = Vec<String>;

    fn path(&self) -> &str {
        &self.path
    }

    fn default_value(&self) -> Vec<String> {
        self.default.clone()
    }

    fn load(&self, field: &mut Vec<String>, doc: &Value, reset_if_missing: bool) {
        match json::at(doc, &self.path) {
            Some(json) => {
                if let Some(items) = Vec::<String>::from_json(json) {
                    *field = items;
                }
            }
            None if reset_if_missing => *field = self.default.clone(),
            None => {}
        }
        for item in field.iter_mut() {
            *item = from_file_format(item);
        }
    }

    fn store(&self, field: &Vec<String>, doc: &mut Value) {
        json::set(doc, &self.path, Value::Array(field.iter().map(|item| Value::String(to_file_format(item))).collect()));
    }

    fn matches_file(&self, field: &Vec<String>, doc: &Value, resets_params_if_missing: bool) -> bool {
        if let Some(Value::Array(items)) = json::at(doc, &self.path) {
            let parsed: Option<Vec<String>> = items.iter().map(|item| item.as_str().map(from_file_format)).collect();
            if let Some(parsed) = parsed {
                return parsed == *field;
            }
        }
        resets_params_if_missing && *field == self.default
    }
}

pub struct Lambda<T: Clone> {
    path: Cow<'static, str>,
    default: T,
    get: fn(&T) -> Value,
    set: fn(&Value) -> T,
    clear_unknown_keys: bool,
}

impl<T: Clone> Lambda<T> {
    pub fn new(path: impl Into<Cow<'static, str>>, default: T, get: fn(&T) -> Value, set: fn(&Value) -> T) -> Lambda<T> {
        Lambda { path: path.into(), default, get, set, clear_unknown_keys: false }
    }

    pub fn clear_unknown_keys(mut self) -> Lambda<T> {
        self.clear_unknown_keys = true;
        self
    }
}

pub fn lambda_json(path: impl Into<Cow<'static, str>>, default: Value) -> Lambda<Value> {
    Lambda::new(path, default, Value::clone, |json| json.clone())
}

impl<T: Clone> Spec for Lambda<T> {
    type Value = T;

    fn path(&self) -> &str {
        &self.path
    }

    fn clears_unknown_keys(&self) -> bool {
        self.clear_unknown_keys
    }

    fn default_value(&self) -> T {
        self.default.clone()
    }

    fn load(&self, field: &mut T, doc: &Value, _reset_if_missing: bool) {
        *field = match json::at(doc, &self.path) {
            Some(json) => (self.set)(json),
            None => self.default.clone(),
        };
    }

    fn store(&self, field: &T, doc: &mut Value) {
        json::set(doc, &self.path, (self.get)(field));
    }

    fn matches_file(&self, field: &T, doc: &Value, resets_params_if_missing: bool) -> bool {
        let current = (self.get)(field);
        if let Some(file_value) = json::at(doc, &self.path) {
            return *file_value == current;
        }
        if !resets_params_if_missing {
            return false;
        }
        let default = (self.get)(&self.default);
        if current == default {
            return true;
        }
        let empty = |value: &Value| match value {
            Value::Null => true,
            Value::Array(items) => items.is_empty(),
            Value::Object(members) => members.is_empty(),
            _ => false,
        };
        empty(&current) && empty(&default)
    }
}

pub trait Params {
    fn load(&mut self, doc: &Value, reset_if_missing: bool);
    fn store(&self, doc: &mut Value, resets_params_if_missing: bool) -> bool;
    fn set_defaults(&mut self);
    fn clear_unknown_key_paths(&self, prefix: &str, out: &mut Vec<String>);
}

impl Params for () {
    fn load(&mut self, _doc: &Value, _reset_if_missing: bool) {}
    fn store(&self, _doc: &mut Value, _resets_params_if_missing: bool) -> bool {
        false
    }
    fn set_defaults(&mut self) {}
    fn clear_unknown_key_paths(&self, _prefix: &str, _out: &mut Vec<String>) {}
}

#[derive(Debug, Clone, PartialEq)]
pub struct Prefixed<T> {
    pub prefix: String,
    pub inner: T,
}

impl<T> Prefixed<T> {
    pub fn new(prefix: impl Into<String>, inner: T) -> Prefixed<T> {
        Prefixed { prefix: prefix.into(), inner }
    }
}

impl<T: Params> Params for Prefixed<T> {
    fn load(&mut self, doc: &Value, reset_if_missing: bool) {
        let sub = json::at(doc, &self.prefix).cloned().unwrap_or(Value::Null);
        self.inner.load(&sub, reset_if_missing);
    }

    fn store(&self, doc: &mut Value, resets_params_if_missing: bool) -> bool {
        let mut sub = json::at(doc, &self.prefix).cloned().unwrap_or_else(|| Value::Object(Map::new()));
        let modified = self.inner.store(&mut sub, resets_params_if_missing);
        json::set(doc, &self.prefix, sub);
        modified
    }

    fn set_defaults(&mut self) {
        self.inner.set_defaults();
    }

    fn clear_unknown_key_paths(&self, prefix: &str, out: &mut Vec<String>) {
        self.inner.clear_unknown_key_paths(&format!("{prefix}{}.", self.prefix), out);
    }
}

#[macro_export]
macro_rules! settings_struct {
    (
        $(#[$meta:meta])*
        pub struct $name:ident {
            $(group $group:ident : $group_ty:ty = $group_init:expr,)*
            $(param $field:ident : $ty:ty = $spec:expr,)*
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq)]
        pub struct $name {
            $(pub $group: $group_ty,)*
            $(pub $field: $ty,)*
        }

        impl Default for $name {
            fn default() -> $name {
                use $crate::settings::params::Spec;
                $name {
                    $($group: $group_init,)*
                    $($field: $spec.default_value(),)*
                }
            }
        }

        impl $crate::settings::params::Params for $name {
            fn load(&mut self, doc: &serde_json::Value, reset_if_missing: bool) {
                use $crate::settings::params::Spec;
                $($crate::settings::params::Params::load(&mut self.$group, doc, reset_if_missing);)*
                $($spec.load(&mut self.$field, doc, reset_if_missing);)*
            }

            fn store(&self, doc: &mut serde_json::Value, resets_params_if_missing: bool) -> bool {
                use $crate::settings::params::Spec;
                let mut modified = false;
                $(modified |= $crate::settings::params::Params::store(&self.$group, doc, resets_params_if_missing);)*
                $(
                    let spec = $spec;
                    modified |= !spec.matches_file(&self.$field, doc, resets_params_if_missing);
                    spec.store(&self.$field, doc);
                )*
                modified
            }

            fn set_defaults(&mut self) {
                use $crate::settings::params::Spec;
                $($crate::settings::params::Params::set_defaults(&mut self.$group);)*
                $(self.$field = $spec.default_value();)*
            }

            fn clear_unknown_key_paths(&self, prefix: &str, out: &mut Vec<String>) {
                use $crate::settings::params::Spec;
                $($crate::settings::params::Params::clear_unknown_key_paths(&self.$group, prefix, out);)*
                $(
                    let spec = $spec;
                    if spec.clears_unknown_keys() {
                        out.push(format!("{prefix}{}", spec.path()));
                    }
                )*
            }
        }
    };
}
