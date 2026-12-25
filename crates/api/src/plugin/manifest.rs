// Port of KiCad 10.0.8 common/api/api_plugin.cpp.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

use kelvin_engine::import::easyedapro::json::type_name;
use kelvin_engine::json_schema::JsonSchemaValidator;
use regex::Regex;
use serde_json::Value;

const SCHEMA_URI: &str = "#/definitions/Plugin";
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginRuntimeType {
    Invalid,
    Python,
    Exec,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PluginActionScope {
    Invalid,
    Pcb,
    Schematic,
    Footprint,
    Symbol,
    ProjectManager,
}

impl PluginActionScope {
    fn from_name(name: &str) -> PluginActionScope {
        match name.to_ascii_lowercase().as_str() {
            "pcb" => PluginActionScope::Pcb,
            "schematic" => PluginActionScope::Schematic,
            "footprint" => PluginActionScope::Footprint,
            "symbol" => PluginActionScope::Symbol,
            "project_manager" => PluginActionScope::ProjectManager,
            _ => PluginActionScope::Invalid,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginAction {
    pub identifier: String,
    pub name: String,
    pub description: String,
    pub show_button: bool,
    pub entrypoint: String,
    pub scopes: BTreeSet<PluginActionScope>,
    pub args: Vec<String>,
    pub icon_light: Vec<PathBuf>,
    pub icon_dark: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiPlugin {
    pub config_file: PathBuf,
    pub valid: bool,
    pub error_message: String,
    pub schema_messages: Vec<String>,
    pub identifier: String,
    pub name: String,
    pub description: String,
    pub runtime: PluginRuntimeType,
    pub actions: Vec<PluginAction>,
}

impl ApiPlugin {
    pub fn base_path(&self) -> &Path {
        self.config_file.parent().unwrap_or(Path::new(""))
    }

    pub fn is_valid_identifier(identifier: &str) -> bool {
        let pattern = Regex::new(r"^[a-zA-Z]{2,}(\.([a-zA-Z0-9][a-zA-Z0-9-]*[a-zA-Z0-9]|[a-zA-Z0-9])){2,}$").expect("the identifier pattern is valid");
        pattern.is_match(identifier)
    }

    pub fn load(config_file: &Path, validator: &JsonSchemaValidator) -> ApiPlugin {
        let mut plugin = ApiPlugin {
            config_file: config_file.to_path_buf(),
            valid: false,
            error_message: String::new(),
            schema_messages: Vec::new(),
            identifier: String::new(),
            name: String::new(),
            description: String::new(),
            runtime: PluginRuntimeType::Invalid,
            actions: Vec::new(),
        };
        plugin.read(validator);
        plugin
    }

    fn read(&mut self, validator: &JsonSchemaValidator) {
        let Ok(text) = fs::read(&self.config_file) else {
            self.error_message = "could not read plugin configuration file".to_string();
            return;
        };
        let json = match serde_json::from_str::<Value>(&strip_comments(&String::from_utf8_lossy(&text))) {
            Ok(json) => json,
            Err(error) => {
                self.error_message = format!("plugin configuration file error: {error}");
                return;
            }
        };
        match validator.validate(&json, SCHEMA_URI) {
            Ok(errors) => {
                for entry in errors {
                    let location = if entry.pointer.is_empty() { "/" } else { entry.pointer.as_str() };
                    self.schema_messages.push(format!("invalid plugin configuration at '{location}': {}", entry.message));
                }
            }
            Err(error) => self.schema_messages.push(error.to_string()),
        }
        if !self.schema_messages.is_empty() {
            self.error_message = self.schema_messages.join("\n");
        }
        if let Err(message) = self.read_required_keys(&json) {
            self.error_message = message;
            return;
        }
        if !ApiPlugin::is_valid_identifier(&self.identifier) {
            self.error_message = format!("identifier '{}' is invalid", self.identifier);
            return;
        }
        match at(&json, "actions") {
            Ok(Value::Array(actions)) => {
                for action in actions {
                    if let Some(mut action) = self.create_action(action) {
                        action.identifier = format!("{}.{}", self.identifier, action.identifier);
                        self.actions.push(action);
                    }
                }
            }
            Ok(_) => {}
            Err(error) => {
                self.error_message = format!("actions section is invalid: {error}");
                return;
            }
        }
        self.valid = true;
        self.error_message.clear();
    }

    fn read_required_keys(&mut self, json: &Value) -> Result<(), String> {
        let missing = |error: String| format!("missing or invalid required keys: {error}");
        self.identifier = string_at(json, "identifier").map_err(missing)?;
        self.name = string_at(json, "name").map_err(missing)?;
        self.description = string_at(json, "description").map_err(missing)?;
        let runtime = at(json, "runtime").map_err(missing)?;
        match at(runtime, "type").and_then(|kind| string_of(kind)) {
            Ok(kind) => {
                self.runtime = match kind.to_ascii_lowercase().as_str() {
                    "python" => PluginRuntimeType::Python,
                    "exec" => PluginRuntimeType::Exec,
                    _ => PluginRuntimeType::Invalid,
                }
            }
            Err(error) => return Err(format!("invalid plugin runtime: {error}")),
        }
        Ok(())
    }

    fn create_action(&self, json: &Value) -> Option<PluginAction> {
        let identifier = string_at(json, "identifier").ok()?;
        let name = string_at(json, "name").ok()?;
        let description = string_at(json, "description").ok()?;
        let entrypoint = string_at(json, "entrypoint").ok()?;
        let show_button = match json.get("show-button") {
            None => false,
            Some(Value::Bool(show)) => *show,
            Some(_) => return None,
        };
        if is_absolute(&entrypoint) {
            return None;
        }
        let mut action = PluginAction {
            identifier,
            name,
            description,
            show_button,
            entrypoint,
            scopes: BTreeSet::new(),
            args: Vec::new(),
            icon_light: Vec::new(),
            icon_dark: Vec::new(),
        };
        if let Some(Value::Array(args)) = json.get("args") {
            action.args = args.iter().filter_map(|arg| arg.as_str().map(str::to_string)).collect();
        }
        if let Some(Value::Array(scopes)) = json.get("scopes") {
            action.scopes = scopes.iter().filter_map(|scope| scope.as_str().map(PluginActionScope::from_name)).collect();
        }
        action.icon_light = self.load_icons(json, "icons-light");
        action.icon_dark = self.load_icons(json, "icons-dark");
        Some(action)
    }

    fn load_icons(&self, json: &Value, key: &str) -> Vec<PathBuf> {
        let Some(Value::Array(icons)) = json.get(key) else { return Vec::new() };
        icons
            .iter()
            .filter_map(Value::as_str)
            .map(|icon| self.base_path().join(icon))
            .filter(|path| fs::read(path).is_ok_and(|bytes| bytes.starts_with(&PNG_SIGNATURE) && bytes.get(12..16) == Some(b"IHDR".as_slice())))
            .collect()
    }
}

pub fn is_absolute(path: &str) -> bool {
    let path = Path::new(path);
    path.is_absolute() || path.has_root() || matches!(path.components().next(), Some(Component::Prefix(_)))
}

fn at<'a>(json: &'a Value, key: &str) -> Result<&'a Value, String> {
    match json {
        Value::Object(map) => map.get(key).ok_or_else(|| format!("[json.exception.out_of_range.403] key '{key}' not found")),
        other => Err(format!("[json.exception.type_error.304] cannot use at() with {}", type_name(other))),
    }
}

fn string_of(value: &Value) -> Result<String, String> {
    value.as_str().map(str::to_string).ok_or_else(|| format!("[json.exception.type_error.302] type must be string, but is {}", type_name(value)))
}

fn string_at(json: &Value, key: &str) -> Result<String, String> {
    at(json, key).and_then(string_of)
}

fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if c == '\\' {
                out.extend(chars.next());
            } else if c == '"' {
                in_string = false;
            }
        } else if c == '"' {
            in_string = true;
            out.push(c);
        } else if c == '/' && chars.peek() == Some(&'/') {
            for skipped in chars.by_ref() {
                if skipped == '\n' {
                    out.push('\n');
                    break;
                }
            }
        } else if c == '/' && chars.peek() == Some(&'*') {
            chars.next();
            let mut previous = ' ';
            for skipped in chars.by_ref() {
                if previous == '*' && skipped == '/' {
                    break;
                }
                previous = skipped;
            }
        } else {
            out.push(c);
        }
    }
    out
}
