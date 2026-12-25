// Port of KiCad 10.0.8 common/io/easyedapro/easyedapro_parser.cpp: the records of the schematic side.

use serde_json::Value;

use crate::io_error::IoError;
use crate::geom::vector2d::V2D;

use super::json::{at, double, int, key, string, string_at, type_must_be};

pub const SYMBOL_TYPE_POWER_PORT: i32 = 18;
pub const SYMBOL_TYPE_NETPORT: i32 = 19;

fn flag(json: &Value) -> Option<bool> {
    match json {
        Value::Number(_) => int(json).ok().map(|value| value != 0),
        Value::Bool(value) => Some(*value),
        _ => None,
    }
}

#[derive(Debug, Clone, Default)]
pub struct SchAttr {
    pub parent_id: String,
    pub key: String,
    pub value: String,
    pub key_visible: bool,
    pub val_visible: bool,
    pub position: Option<V2D>,
    pub rotation: f64,
    pub font_style: String,
}

impl SchAttr {
    pub fn from_json(j: &Value) -> Result<SchAttr, IoError> {
        string_at(j, 1)?;
        let mut d = SchAttr { parent_id: string_at(j, 2)?, key: string_at(j, 3)?, ..SchAttr::default() };
        if at(j, 4)?.is_string() {
            d.value = string_at(j, 4)?;
        }
        if let Some(visible) = flag(at(j, 5)?) {
            d.key_visible = visible;
        }
        if let Some(visible) = flag(at(j, 6)?) {
            d.val_visible = visible;
        }
        if at(j, 7)?.is_number() && at(j, 8)?.is_number() {
            d.position = Some(V2D::new(double(at(j, 7)?)?, double(at(j, 8)?)?));
        }
        if at(j, 9)?.is_number() {
            d.rotation = double(at(j, 9)?)?;
        }
        if at(j, 10)?.is_string() {
            d.font_style = string_at(j, 10)?;
        }
        Ok(d)
    }
}

#[derive(Debug, Clone, Default)]
pub struct SchComponent {
    pub name: String,
    pub position: V2D,
    pub rotation: f64,
    pub mirror: bool,
}

impl SchComponent {
    pub fn from_json(j: &Value) -> Result<SchComponent, IoError> {
        string_at(j, 1)?;
        let mut d = SchComponent { name: string_at(j, 2)?, ..SchComponent::default() };
        if at(j, 3)?.is_number() && at(j, 4)?.is_number() {
            d.position = V2D::new(double(at(j, 3)?)?, double(at(j, 4)?)?);
        }
        if at(j, 5)?.is_number() {
            d.rotation = double(at(j, 5)?)?;
        }
        if at(j, 6)?.is_number() {
            d.mirror = int(at(j, 6)?)? != 0;
        }
        at(j, 7)?;
        at(j, 8)?;
        Ok(d)
    }
}

#[derive(Debug, Clone, Default)]
pub struct SchWire {
    pub geometry: Vec<Vec<f64>>,
}

impl SchWire {
    pub fn from_json(j: &Value) -> Result<SchWire, IoError> {
        string_at(j, 1)?;
        let Value::Array(rows) = at(j, 2)? else { return Err(type_must_be("array", at(j, 2)?)) };
        let mut geometry = Vec::new();
        for row in rows {
            let Value::Array(numbers) = row else { return Err(type_must_be("array", row)) };
            geometry.push(numbers.iter().map(double).collect::<Result<Vec<f64>, IoError>>()?);
        }
        at(j, 3)?;
        Ok(SchWire { geometry })
    }
}

#[derive(Debug, Clone, Default)]
pub struct SymPin {
    pub id: String,
    pub position: V2D,
    pub length: f64,
    pub rotation: f64,
}

impl SymPin {
    pub fn from_json(j: &Value) -> Result<SymPin, IoError> {
        let mut d = SymPin { id: string_at(j, 1)?, ..SymPin::default() };
        if at(j, 4)?.is_number() && at(j, 5)?.is_number() {
            d.position = V2D::new(double(at(j, 4)?)?, double(at(j, 5)?)?);
        }
        if at(j, 6)?.is_number() {
            d.length = double(at(j, 6)?)?;
        }
        if at(j, 7)?.is_number() {
            d.rotation = double(at(j, 7)?)?;
        }
        at(j, 9)?;
        Ok(d)
    }
}

fn config_number(config: &Value, name: &str) -> Result<f64, IoError> {
    match config.get(name) {
        None => Ok(0.0),
        Some(value) => double(value),
    }
}

pub fn symbol_type_of_head(j: &Value) -> Result<i32, IoError> {
    let config = at(j, 1)?;
    if !config.is_object() {
        return Ok(2);
    }
    config_number(config, "originX")?;
    config_number(config, "originY")?;
    config_number(config, "maxId")?;
    if let Some(version) = config.get("version") {
        string(version)?;
    }
    match config.get("symbolType") {
        None => Ok(2),
        Some(value) => int(value),
    }
}

#[derive(Debug, Clone, Default)]
pub struct PrjSheet {
    pub id: i32,
    pub name: String,
}

fn object_value<'a>(j: &'a Value, name: &str) -> Result<Option<&'a Value>, IoError> {
    match j {
        Value::Object(map) => Ok(map.get(name)),
        other => Err(IoError::new(format!("[json.exception.type_error.306] cannot use value() with {}", super::json::type_name(other)))),
    }
}

fn string_value(j: &Value, name: &str) -> Result<String, IoError> {
    object_value(j, name)?.map_or(Ok(String::new()), string)
}

impl PrjSheet {
    pub fn from_json(j: &Value) -> Result<PrjSheet, IoError> {
        let name = string_value(j, "name")?;
        string_value(j, "uuid")?;
        let id = object_value(j, "id")?.map_or(Ok(0), int)?;
        Ok(PrjSheet { id, name })
    }
}

#[derive(Debug, Clone, Default)]
pub struct PrjSchematic {
    pub name: String,
    pub sheets: Vec<PrjSheet>,
}

impl PrjSchematic {
    pub fn from_json(j: &Value) -> Result<PrjSchematic, IoError> {
        let name = string_value(j, "name")?;
        let sheets = match object_value(j, "sheets")? {
            None => Vec::new(),
            Some(Value::Array(items)) => items.iter().map(PrjSheet::from_json).collect::<Result<Vec<_>, _>>()?,
            Some(other) => return Err(type_must_be("array", other)),
        };
        Ok(PrjSchematic { name, sheets })
    }
}

pub fn prj_title(j: &Value) -> Result<String, IoError> {
    if key(j, "source")?.is_string() {
        string(key(j, "source")?)?;
    }
    if let Some(desc) = j.get("desc").or_else(|| j.get("description")) {
        string(desc)?;
    }
    let mut title = String::new();
    if let Some(value) = j.get("display_title").or_else(|| j.get("title")) {
        title = string(value)?;
    }
    if key(j, "version")?.is_string() {
        string(key(j, "version")?)?;
    }
    key(j, "type")?;
    Ok(title)
}
