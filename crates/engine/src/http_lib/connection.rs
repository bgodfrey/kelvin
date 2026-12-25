// Port of KiCad 10.0.8 common/http_lib/http_lib_connection.cpp.

use std::collections::BTreeMap;
use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::de::{Deserializer, MapAccess, Visitor};
use serde::Deserialize;
use serde_json::Value;

use crate::io_error::IoError;
use crate::import::easyedapro::json::type_name;
use crate::sch::common::LibId;

use super::settings::{HttpLibCategory, HttpLibPart, HttpLibSource};
use super::transport::{Retriever, default_retriever};

fn now_seconds() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs() as i64)
}

#[derive(Debug, Default)]
pub struct OrderedFields(pub Vec<(String, Value)>);

impl<'de> Deserialize<'de> for OrderedFields {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<OrderedFields, D::Error> {
        struct InOrder;
        impl<'de> Visitor<'de> for InOrder {
            type Value = OrderedFields;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<OrderedFields, A::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry::<String, Value>()? {
                    entries.push(entry);
                }
                Ok(OrderedFields(entries))
            }
        }
        deserializer.deserialize_map(InOrder)
    }
}

#[derive(Deserialize, Default)]
struct DetailInDocumentOrder {
    #[serde(default)]
    fields: Option<OrderedFields>,
}

fn bool_from_string(value: &str, default: bool) -> bool {
    if value.is_empty() {
        return default;
    }
    match value.to_lowercase().as_str() {
        "true" | "yes" | "y" | "1" => true,
        "false" | "no" | "n" | "0" => false,
        _ => default,
    }
}

fn json_bool_field(value: &Value, default: bool) -> bool {
    match value {
        Value::Bool(flag) => *flag,
        Value::String(text) => bool_from_string(text, default),
        _ => default,
    }
}

fn json_str<'a>(json: &'a Value, key: &str) -> Result<&'a str, IoError> {
    match json.get(key) {
        Some(Value::String(text)) => Ok(text),
        Some(other) => Err(IoError::new(format!("[json.exception.type_error.302] type must be string, but is {}", type_name(other)))),
        None => Err(IoError::new(format!("[json.exception.out_of_range.403] key '{key}' not found"))),
    }
}

pub(crate) fn json_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Array(items) => items.is_empty(),
        Value::Object(members) => members.is_empty(),
        _ => false,
    }
}

fn set_part_id_name_and_metadata(part_json: &Value, part: &mut HttpLibPart) -> Result<(), IoError> {
    part.id = json_str(part_json, "id")?.to_string();
    part.name = if part_json.get("name").is_some() { json_str(part_json, "name")?.to_string() } else { part.id.clone() };
    part.name = LibId::fix_illegal_chars(&part.name);
    if part_json.get("description").is_some() {
        part.desc = json_str(part_json, "description")?.to_string();
    }
    if part_json.get("keywords").is_some() {
        part.keywords = json_str(part_json, "keywords")?.to_string();
    }
    if let Some(filters) = part_json.get("footprint_filters") {
        let one = |value: &Value| match value {
            Value::String(text) => Ok(text.clone()),
            other => Err(IoError::new(format!("[json.exception.type_error.302] type must be string, but is {}", type_name(other)))),
        };
        match filters {
            Value::Array(values) => {
                for value in values {
                    part.fp_filters.push(one(value)?);
                }
            }
            other => part.fp_filters.push(one(other)?),
        }
    }
    Ok(())
}

pub fn set_part_extended_data(part_json: &Value, fields_in_order: Option<&[(String, Value)]>, part: &mut HttpLibPart) -> bool {
    if let Some(Value::String(text)) = part_json.get("symbolIdStr") {
        part.symbol_id_str = text.clone();
    }
    if let Some(value) = part_json.get("exclude_from_bom") {
        part.exclude_from_bom = json_bool_field(value, false);
    }
    if let Some(value) = part_json.get("exclude_from_board") {
        part.exclude_from_board = json_bool_field(value, false);
    }
    if let Some(value) = part_json.get("exclude_from_sim") {
        part.exclude_from_sim = json_bool_field(value, false);
    }

    let Some(Value::Object(fields)) = part_json.get("fields") else { return false };
    part.fields.clear();
    let sorted: Vec<(String, Value)>;
    let entries: &[(String, Value)] = match fields_in_order {
        Some(entries) => entries,
        None => {
            sorted = fields.iter().map(|(name, value)| (name.clone(), value.clone())).collect();
            &sorted
        }
    };
    for (name, properties) in entries {
        let Value::Object(properties) = properties else { continue };
        let Some(Value::String(value)) = properties.get("value") else { continue };
        let visible = properties.get("visible").is_none_or(|visible| json_bool_field(visible, true));
        part.fields.push((name.clone(), (value.clone(), visible)));
    }
    true
}

pub fn http_error_code_description(code: u16) -> String {
    let description = match code {
        100 => "Continue",
        101 => "Switching Protocols",
        102 => "Processing",
        103 => "Early Hints",
        200 => "OK",
        201 => "Created",
        203 => "Non-Authoritative Information",
        204 => "No Content",
        205 => "Reset Content",
        206 => "Partial Content",
        207 => "Multi-Status",
        208 => "Already Reported",
        226 => "IM Used",
        300 => "Multiple Choices",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        305 => "Use Proxy (Deprecated)",
        306 => "Unused",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        402 => "Payment Required (Experimental)",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        406 => "Not Acceptable",
        407 => "Proxy Authentication Required",
        408 => "Request Timeout",
        409 => "Conflict",
        410 => "Gone",
        411 => "Length Required",
        412 => "Payload Too Large",
        414 => "URI Too Long",
        415 => "Unsupported Media Type",
        416 => "Range Not Satisfiable",
        417 => "Expectation Failed",
        418 => "I'm a teapot",
        421 => "Misdirected Request",
        422 => "Unprocessable Content",
        423 => "Locked",
        424 => "Failed Dependency",
        425 => "Too Early (Experimental)",
        426 => "Upgrade Required",
        428 => "Precondition Required",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        451 => "Unavailable For Legal Reasons",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        505 => "HTTP Version Not Supported",
        506 => "Variant Also Negotiates",
        507 => "Insufficient Storage",
        508 => "Loop Detected",
        510 => "Not Extended",
        511 => "Network Authentication Required",
        _ => "Unknown",
    };
    format!("{code}: {description}")
}

pub struct HttpLibConnection {
    source: HttpLibSource,
    retriever: Retriever,
    endpoint_valid: bool,
    last_error: String,
    categories: Vec<HttpLibCategory>,
    category_descriptions: BTreeMap<String, String>,
    cached_parts: BTreeMap<String, HttpLibPart>,
    cache: BTreeMap<String, (String, String)>,
}

impl fmt::Debug for HttpLibConnection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpLibConnection").field("source", &self.source).field("endpoint_valid", &self.endpoint_valid).finish()
    }
}

impl HttpLibConnection {
    pub fn new(source: &HttpLibSource, test_connection_now: bool) -> HttpLibConnection {
        HttpLibConnection::with_retriever(source, test_connection_now, default_retriever(source))
    }

    pub fn with_retriever(source: &HttpLibSource, test_connection_now: bool, retriever: Retriever) -> HttpLibConnection {
        let mut connection = HttpLibConnection {
            source: source.clone(),
            retriever,
            endpoint_valid: false,
            last_error: String::new(),
            categories: Vec::new(),
            category_descriptions: BTreeMap::new(),
            cached_parts: BTreeMap::new(),
            cache: BTreeMap::new(),
        };
        if test_connection_now {
            connection.validate_http_library_endpoints();
        }
        connection
    }

    pub fn is_valid_endpoint(&self) -> bool {
        self.endpoint_valid
    }

    pub fn last_error(&self) -> &str {
        &self.last_error
    }

    pub fn categories(&self) -> Vec<HttpLibCategory> {
        self.categories.clone()
    }

    pub fn category_description(&self, category_name: &str) -> String {
        self.category_descriptions.get(category_name).cloned().unwrap_or_default()
    }

    pub fn has_cached_parts(&self) -> bool {
        !self.cache.is_empty()
    }

    pub fn cached_part_relation(&self, part_name: &str) -> Option<(String, String)> {
        self.cache.get(part_name).cloned()
    }

    pub fn clear_part_cache(&mut self) {
        self.cached_parts.clear();
        self.cache.clear();
    }

    fn retrieve(&mut self, url: &str) -> Option<(u16, String)> {
        match (self.retriever)(url) {
            Ok(response) => Some(response),
            Err(error) => {
                self.last_error.push_str(error.message());
                None
            }
        }
    }

    fn check_server_response(&mut self, status_code: u16) -> bool {
        if status_code != 200 {
            self.last_error.push_str(&format!("API responded with error code: {}\n", http_error_code_description(status_code)));
            return false;
        }
        true
    }

    fn validate_http_library_endpoints(&mut self) -> bool {
        self.endpoint_valid = false;
        let root_url = self.source.root_url.clone();
        let Some((status, body)) = self.retrieve(&root_url) else { return false };
        if !self.check_server_response(status) {
            return false;
        }
        if body.is_empty() {
            self.last_error.push_str("KiCad received an empty response!\n");
        } else {
            let outcome: Result<bool, IoError> = serde_json::from_str::<Value>(&body).map_err(|error| IoError::new(error.to_string())).and_then(|response| {
                let categories = response.get("categories").ok_or(IoError::new("[json.exception.out_of_range.403] key 'categories' not found"))?;
                let parts = response.get("parts").ok_or(IoError::new("[json.exception.out_of_range.403] key 'parts' not found"))?;
                Ok(!json_empty(categories) && !json_empty(parts))
            });
            match outcome {
                Ok(valid) => self.endpoint_valid = valid,
                Err(error) => {
                    self.last_error.push_str(&format!("Error: {error}\nAPI Response:  {body}\n"));
                    self.endpoint_valid = false;
                }
            }
        }
        if self.endpoint_valid {
            self.sync_categories();
        }
        self.endpoint_valid
    }

    fn sync_categories(&mut self) -> bool {
        if !self.is_valid_endpoint() {
            return false;
        }
        let url = format!("{}categories.json", self.source.root_url);
        let Some((status, body)) = self.retrieve(&url) else { return false };
        if !self.check_server_response(status) {
            return false;
        }
        let parsed: Result<(Vec<HttpLibCategory>, BTreeMap<String, String>), IoError> = serde_json::from_str::<Value>(&body)
            .map_err(|error| IoError::new(error.to_string()))
            .and_then(|response| {
                let items: Vec<&Value> = match &response {
                    Value::Array(items) => items.iter().collect(),
                    Value::Object(members) => members.values().collect(),
                    other => vec![other],
                };
                let mut categories = Vec::new();
                let mut descriptions = BTreeMap::new();
                for item in items {
                    let mut category = HttpLibCategory { id: json_str(item, "id")?.to_string(), name: json_str(item, "name")?.to_string(), ..HttpLibCategory::default() };
                    if item.get("description").is_some() {
                        category.description = json_str(item, "description")?.to_string();
                        descriptions.insert(category.name.clone(), category.description.clone());
                    }
                    categories.push(category);
                }
                Ok((categories, descriptions))
            });
        match parsed {
            Ok((categories, descriptions)) => {
                self.categories.extend(categories);
                self.category_descriptions.extend(descriptions);
                true
            }
            Err(error) => {
                self.last_error.push_str(&format!("Error: {error}\nAPI Response:  {body}\n"));
                self.categories.clear();
                false
            }
        }
    }

    pub fn select_one(&mut self, part_id: &str) -> Option<HttpLibPart> {
        if !self.is_valid_endpoint() {
            return None;
        }
        if let Some(cached) = self.cached_parts.get(part_id) && ((now_seconds() - cached.last_cached) as f64) < f64::from(self.source.timeout_parts) {
            return Some(cached.clone());
        }

        let url = format!("{}parts/{part_id}.json", self.source.root_url);
        let (status, body) = self.retrieve(&url)?;
        if !self.check_server_response(status) {
            return None;
        }
        let mut fetched = HttpLibPart::default();
        let parsed: Result<(), IoError> = serde_json::from_str::<Value>(&body).map_err(|error| IoError::new(error.to_string())).and_then(|response| {
            fetched.last_cached = now_seconds();
            set_part_id_name_and_metadata(&response, &mut fetched)?;
            let in_order = serde_json::from_str::<DetailInDocumentOrder>(&body).ok().and_then(|detail| detail.fields);
            set_part_extended_data(&response, in_order.as_ref().map(|fields| fields.0.as_slice()), &mut fetched);
            fetched.details_loaded = true;
            Ok(())
        });
        if let Err(error) = parsed {
            self.last_error.push_str(&format!("Error: {error}\nAPI Response: {body}\n"));
            return None;
        }
        self.cached_parts.insert(fetched.id.clone(), fetched.clone());
        Some(fetched)
    }

    pub fn select_all(&mut self, category: &HttpLibCategory) -> Option<Vec<HttpLibPart>> {
        if !self.is_valid_endpoint() {
            return None;
        }
        let url = format!("{}parts/category/{}.json", self.source.root_url, category.id);
        let (_, body) = self.retrieve(&url)?;
        let parsed: Result<Vec<HttpLibPart>, IoError> = serde_json::from_str::<Value>(&body).map_err(|error| IoError::new(error.to_string())).and_then(|response| {
            let items: Vec<&Value> = match &response {
                Value::Array(items) => items.iter().collect(),
                Value::Object(members) => members.values().collect(),
                other => vec![other],
            };
            let mut parts = Vec::new();
            for item in items {
                let mut part = HttpLibPart::default();
                set_part_id_name_and_metadata(item, &mut part)?;
                part.details_loaded = set_part_extended_data(item, None, &mut part);
                self.cache.insert(part.name.clone(), (part.id.clone(), category.id.clone()));
                if part.details_loaded {
                    part.last_cached = now_seconds();
                    self.cached_parts.insert(part.id.clone(), part.clone());
                }
                parts.push(part);
            }
            Ok(parts)
        });
        match parsed {
            Ok(parts) => Some(parts),
            Err(error) => {
                self.last_error.push_str(&format!("Error: {error}\nAPI Response: {body}\n"));
                None
            }
        }
    }
}
