// Port of KiCad 10.0.8 common/io/easyeda/easyeda_parser_structs.cpp.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::io_error::IoError;
use super::base::to_c_double;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocType {
    Unknown,
    SchematicSheet,
    Symbol,
    Pcb,
    PcbComponent,
    SchematicList,
    PcbModule,
    Other(i64),
}

impl DocType {
    fn from_int(value: i64) -> DocType {
        match value {
            0 => DocType::Unknown,
            1 => DocType::SchematicSheet,
            2 => DocType::Symbol,
            3 => DocType::Pcb,
            4 => DocType::PcbComponent,
            5 => DocType::SchematicList,
            14 => DocType::PcbModule,
            other => DocType::Other(other),
        }
    }

    fn from_json(json: &Value) -> Option<DocType> {
        match json {
            Value::String(text) => Some(DocType::from_int(wx_to_int(text).unwrap_or(0))),
            Value::Number(number) => Some(DocType::from_int(number.as_i64().unwrap_or_else(|| number.as_f64().unwrap_or(0.0) as i64))),
            _ => None,
        }
    }
}

fn wx_to_int(text: &str) -> Option<i64> {
    let trimmed = text.trim_start();
    let value = trimmed.parse::<i64>().ok()?;
    i32::try_from(value).ok().map(i64::from)
}

fn type_error(what: &str) -> IoError {
    IoError::new(format!("[json.exception.type_error.302] type must be {what}"))
}

pub fn json_string(json: &Value) -> Result<String, IoError> {
    json.as_str().map(str::to_string).ok_or_else(|| type_error("string"))
}

pub fn json_string_map(json: &Value) -> Result<BTreeMap<String, String>, IoError> {
    let Value::Object(map) = json else { return Err(type_error("object")) };
    map.iter().map(|(key, value)| Ok((key.clone(), json_string(value)?))).collect()
}

pub fn json_string_array(json: &Value) -> Result<Vec<String>, IoError> {
    let Value::Array(items) = json else { return Err(type_error("array")) };
    items.iter().map(json_string).collect()
}

fn parse_to_double(json: &Value, name: &str, default: f64, current: f64) -> f64 {
    match json.get(name) {
        None => default,
        Some(Value::String(text)) => to_c_double(text).unwrap_or(0.0),
        Some(Value::Number(number)) => number.as_f64().unwrap_or(0.0),
        Some(_) => current,
    }
}

#[derive(Debug, Clone)]
pub struct Head {
    pub doc_type: DocType,
    pub editor_version: String,
    pub title: String,
    pub description: String,
    pub x: f64,
    pub y: f64,
    pub c_para: Option<BTreeMap<String, String>>,
}

impl Default for Head {
    fn default() -> Head {
        Head {
            doc_type: DocType::Unknown,
            editor_version: String::new(),
            title: String::new(),
            description: String::new(),
            x: 0.0,
            y: 0.0,
            c_para: None,
        }
    }
}

impl Head {
    pub fn from_json(json: &Value) -> Result<Head, IoError> {
        let mut head = Head::default();
        if let Some(value) = json.get("docType") && let Some(doc_type) = DocType::from_json(value) {
            head.doc_type = doc_type;
        }
        if let Some(value) = json.get("editorVersion") {
            head.editor_version = json_string(value)?;
        }
        if let Some(value) = json.get("title") {
            head.title = json_string(value)?;
        }
        if let Some(value) = json.get("description") {
            head.description = json_string(value)?;
        }
        if let Some(value @ Value::Object(_)) = json.get("c_para") {
            head.c_para = Some(json_string_map(value)?);
        }
        head.x = parse_to_double(json, "x", 0.0, head.x);
        head.y = parse_to_double(json, "y", 0.0, head.y);
        Ok(head)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Document {
    pub doc_type: Option<DocType>,
    pub head: Head,
    pub canvas: String,
    pub title: String,
    pub shape: Vec<String>,
    pub data_str: Option<Value>,
}

impl Document {
    pub fn from_json(json: &Value) -> Result<Document, IoError> {
        let mut doc = Document::default();
        if let Some(value) = json.get("docType") {
            doc.doc_type = DocType::from_json(value);
        }
        if let Some(value) = json.get("head") {
            doc.head = Head::from_json(value)?;
        }
        if let Some(value) = json.get("canvas") {
            doc.canvas = json_string(value)?;
        }
        if let Some(value) = json.get("title") {
            doc.title = json_string(value)?;
        }
        if let Some(value) = json.get("shape") {
            doc.shape = json_string_array(value)?;
        }
        if let Some(value) = json.get("dataStr") {
            doc.data_str = Some(value.clone());
        }
        Ok(doc)
    }
}

pub fn json_optional_string_map(json: Option<&Value>) -> Result<Option<BTreeMap<String, String>>, IoError> {
    match json {
        None | Some(Value::Null) => Ok(None),
        Some(value) => json_string_map(value).map(Some),
    }
}

pub fn document_sym_c_para(json: &Value) -> Result<Option<BTreeMap<String, String>>, IoError> {
    json_optional_string_map(json.get("c_para"))
}

pub fn document_schematics(json: &Value) -> Result<Option<Vec<Document>>, IoError> {
    let Some(value) = json.get("schematics") else { return Ok(None) };
    let Value::Array(items) = value else { return Err(type_error("array")) };
    items.iter().map(Document::from_json).collect::<Result<Vec<_>, _>>().map(Some)
}
