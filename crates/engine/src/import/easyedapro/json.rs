// Port of the parts of nlohmann::json that KiCad 10.0.8 common/io/easyedapro/ and pcbnew/pcb_io/easyedapro/ use:
// `at`, `value`, and the conversions of `get`, with the texts of their exceptions.

use crate::io_error::IoError;
use serde_json::Value;


pub use crate::core::args::json_type as type_name;

pub fn type_must_be(what: &str, json: &Value) -> IoError {
    IoError::new(format!("[json.exception.type_error.302] type must be {what}, but is {}", type_name(json)))
}

pub fn at(json: &Value, index: usize) -> Result<&Value, IoError> {
    match json {
        Value::Array(items) => {
            items.get(index).ok_or_else(|| IoError::new(format!("[json.exception.out_of_range.401] array index {index} is out of range")))
        }
        other => Err(IoError::new(format!("[json.exception.type_error.304] cannot use at() with {}", type_name(other)))),
    }
}

pub fn key<'a>(json: &'a Value, name: &str) -> Result<&'a Value, IoError> {
    match json {
        Value::Object(map) => map.get(name).ok_or_else(|| IoError::new(format!("[json.exception.out_of_range.403] key '{name}' not found"))),
        other => Err(IoError::new(format!("[json.exception.type_error.304] cannot use at() with {}", type_name(other)))),
    }
}

pub fn size(json: &Value) -> usize {
    match json {
        Value::Null => 0,
        Value::Array(items) => items.len(),
        Value::Object(map) => map.len(),
        _ => 1,
    }
}

pub fn double(json: &Value) -> Result<f64, IoError> {
    match json {
        Value::Number(number) => Ok(number.as_f64().unwrap_or(0.0)),
        Value::Bool(flag) => Ok(f64::from(u8::from(*flag))),
        other => Err(type_must_be("number", other)),
    }
}

pub fn int(json: &Value) -> Result<i32, IoError> {
    match json {
        Value::Number(number) => Ok(match number.as_i64() {
            Some(value) => value as i32,
            None => number.as_f64().unwrap_or(0.0) as i32,
        }),
        Value::Bool(flag) => Ok(i32::from(*flag)),
        other => Err(type_must_be("number", other)),
    }
}

pub fn boolean(json: &Value) -> Result<bool, IoError> {
    match json {
        Value::Bool(flag) => Ok(*flag),
        other => Err(type_must_be("boolean", other)),
    }
}

pub fn string(json: &Value) -> Result<String, IoError> {
    match json {
        Value::String(text) => Ok(text.clone()),
        other => Err(type_must_be("string", other)),
    }
}

pub fn double_at(json: &Value, index: usize) -> Result<f64, IoError> {
    double(at(json, index)?)
}

pub fn int_at(json: &Value, index: usize) -> Result<i32, IoError> {
    int(at(json, index)?)
}

pub fn string_at(json: &Value, index: usize) -> Result<String, IoError> {
    string(at(json, index)?)
}
