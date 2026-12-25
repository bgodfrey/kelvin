// Port of KiCad 10.0.8 common/io/easyedapro/easyedapro_parser.cpp: the records of the board side.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::io_error::IoError;
use crate::geom::vector2d::V2D;

use super::import_utils::any_map_to_string_map;
use super::json::{at, boolean, double, int, key, string, string_at};

pub const IMPORT_POURED: bool = true;
pub const IMPORT_POURED_ECOP: bool = false;

fn flag(json: &Value) -> Option<bool> {
    match json {
        Value::Number(_) => int(json).ok().map(|value| value != 0),
        Value::Bool(value) => Some(*value),
        _ => None,
    }
}

#[derive(Debug, Clone, Default)]
pub struct PcbAttr {
    pub id: String,
    pub layer: i32,
    pub parent_id: String,
    pub text_origin: i32,
    pub position: V2D,
    pub key: String,
    pub value: String,
    pub key_visible: bool,
    pub val_visible: bool,
    pub font_name: String,
    pub height: f64,
    pub stroke_width: f64,
    pub rotation: f64,
    pub inverted: i32,
}

impl PcbAttr {
    pub fn from_json(j: &Value) -> Result<PcbAttr, IoError> {
        let mut d = PcbAttr { id: string_at(j, 1)?, parent_id: string_at(j, 3)?, layer: int(at(j, 4)?)?, ..PcbAttr::default() };
        if at(j, 5)?.is_number() && at(j, 6)?.is_number() {
            d.position = V2D::new(double(at(j, 5)?)?, double(at(j, 6)?)?);
        }
        d.key = string_at(j, 7)?;
        let value = at(j, 8)?;
        if value.is_string() {
            d.value = string(value)?;
        } else if value.is_i64() || value.is_u64() {
            d.value = int(value)?.to_string();
        }
        if let Some(visible) = flag(at(j, 9)?) {
            d.key_visible = visible;
        }
        if let Some(visible) = flag(at(j, 10)?) {
            d.val_visible = visible;
        }
        if at(j, 11)?.is_string() {
            d.font_name = string_at(j, 11)?;
        }
        if at(j, 12)?.is_number() {
            d.height = double(at(j, 12)?)?;
        }
        if at(j, 13)?.is_number() {
            d.stroke_width = double(at(j, 13)?)?;
        }
        if at(j, 16)?.is_number() {
            d.text_origin = int(at(j, 16)?)?;
        }
        if at(j, 17)?.is_number() {
            d.rotation = double(at(j, 17)?)?;
        }
        if at(j, 18)?.is_number() {
            d.inverted = int(at(j, 18)?)?;
        }
        Ok(d)
    }
}

#[derive(Debug, Clone, Default)]
pub struct PrjDevice {
    pub description: String,
    pub attributes: BTreeMap<String, String>,
}

impl PrjDevice {
    pub fn from_json(j: &Value) -> Result<PrjDevice, IoError> {
        if key(j, "source")?.is_string() {
            string(key(j, "source")?)?;
        }
        let mut d = PrjDevice::default();
        if let Some(desc) = j.get("desc").or_else(|| j.get("description")) {
            d.description = string(desc)?;
        }
        if let Some(title) = j.get("display_title").or_else(|| j.get("title")) {
            string(title)?;
        }
        if key(j, "version")?.is_string() {
            string(key(j, "version")?)?;
        }
        if let Value::Object(attributes) = key(j, "attributes")? {
            d.attributes = any_map_to_string_map(attributes);
        }
        Ok(d)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Blob {
    pub object_id: String,
    pub url: String,
}

impl Blob {
    pub fn from_json(j: &Value) -> Result<Blob, IoError> {
        Ok(Blob { object_id: string_at(j, 1)?, url: string_at(j, 3)? })
    }
}

#[derive(Debug, Clone)]
pub struct Poured {
    pub poured_id: String,
    pub parent_id: String,
    pub unki: i32,
    pub is_poly: bool,
    pub poly_data: Value,
}

impl Poured {
    pub fn from_json(j: &Value) -> Result<Poured, IoError> {
        Ok(Poured {
            poured_id: string_at(j, 1)?,
            parent_id: string_at(j, 2)?,
            unki: int(at(j, 3)?)?,
            is_poly: boolean(at(j, 4)?)?,
            poly_data: at(j, 5)?.clone(),
        })
    }
}

pub fn devices_map(j: &Value) -> Result<BTreeMap<String, PrjDevice>, IoError> {
    let Value::Object(map) = j else {
        return Err(IoError::new(format!("[json.exception.type_error.302] type must be object, but is {}", super::json::type_name(j))));
    };
    map.iter().map(|(uuid, device)| Ok((uuid.clone(), PrjDevice::from_json(device)?))).collect()
}
