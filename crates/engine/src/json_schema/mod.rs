// Port of KiCad 10.0.8 thirdparty/json_schema_validator/json-validator.cpp (root_schema, schema::make) and common/json_schema_validator.cpp.
// Copyright (c) 2016-2019 Patrick Boettcher, SPDX-License-Identifier: MIT.

mod build;
mod rules;
mod uri;

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

pub use rules::{Errors, ValidationError};
pub use uri::{JsonUri, SchemaError};

use rules::{error, Node, Schemas};

#[derive(Default)]
struct SchemaFile {
    schemas: BTreeMap<String, usize>,
    unresolved: BTreeMap<String, usize>,
    unknown_keywords: Value,
}

pub struct JsonSchemaValidator {
    schemas: Schemas,
    files: BTreeMap<String, SchemaFile>,
    root: usize,
}

impl JsonSchemaValidator {
    pub fn new(schema: &Value) -> Result<JsonSchemaValidator, SchemaError> {
        let mut validator = JsonSchemaValidator { schemas: Schemas { nodes: Vec::new() }, files: BTreeMap::new(), root: 0 };
        validator.set_root_schema(schema.clone())?;
        Ok(validator)
    }

    pub fn from_file(schema_file: &Path) -> Result<JsonSchemaValidator, SchemaError> {
        let text = std::fs::read_to_string(schema_file).map_err(|_| SchemaError(format!("schema file '{}' not found", schema_file.display())))?;
        let schema = serde_json::from_str(&text).map_err(|error| SchemaError(format!("Error loading schema: {error}")))?;
        JsonSchemaValidator::new(&schema).map_err(|error| SchemaError(format!("Error loading schema: {error}")))
    }

    pub fn validate(&self, instance: &Value, initial_uri: &str) -> Result<Errors, SchemaError> {
        let initial = JsonUri::parse(initial_uri)?;
        let mut errors = Errors::new();
        let empty = Value::String(String::new());
        let location = initial.location();
        let Some(file) = self.files.get(&location) else {
            error(&mut errors, "", &empty, format!("no file found serving requested root-URI. {location}"));
            return Ok(errors);
        };
        let Some(&node) = file.schemas.get(&initial.fragment()) else {
            error(&mut errors, "", &empty, format!("no schema find for request initial URI: {initial}"));
            return Ok(errors);
        };
        self.schemas.validate(node, "", instance, &mut errors);
        Ok(errors)
    }

    fn set_root_schema(&mut self, mut schema: Value) -> Result<(), SchemaError> {
        self.files.clear();
        self.root = self.make(&mut schema, &[], vec![JsonUri::parse("#")?])?;
        if let Some((location, _)) = self.files.iter().find(|(_, file)| file.schemas.is_empty()) {
            return Err(SchemaError(format!("external schema reference '{location}' needs loading, but no loader callback given")));
        }
        for (location, file) in &self.files {
            if !file.unresolved.is_empty() {
                let references: Vec<&str> = file.unresolved.keys().map(String::as_str).collect();
                let name = if location.is_empty() { "<root>" } else { location };
                return Err(SchemaError(format!("after all files have been parsed, '{name}' has still the following undefined references: [{}]", references.join(", "))));
            }
        }
        Ok(())
    }

    fn file(&mut self, location: String) -> &mut SchemaFile {
        self.files.entry(location).or_default()
    }

    fn add(&mut self, node: Node) -> usize {
        self.schemas.nodes.push(node);
        self.schemas.nodes.len() - 1
    }

    fn insert(&mut self, uri: &JsonUri, node: usize) -> Result<(), SchemaError> {
        let fragment = uri.fragment();
        let file = self.file(uri.location());
        if file.schemas.contains_key(&fragment) {
            return Err(SchemaError(format!("schema with {uri} already inserted")));
        }
        file.schemas.insert(fragment.clone(), node);
        if let Some(waiting) = file.unresolved.remove(&fragment) && let Node::Reference { target, .. } = &mut self.schemas.nodes[waiting] {
            *target = Some(node);
        }
        Ok(())
    }

    fn insert_unknown_keyword(&mut self, uri: &JsonUri, key: &str, value: &mut Value) -> Result<(), SchemaError> {
        let new_uri = uri.append(key);
        let fragment = new_uri.pointer_string();
        if self.file(uri.location()).unresolved.contains_key(&fragment) {
            self.make(value, &[], vec![new_uri.clone()])?;
        } else {
            let mut keywords = &mut self.file(uri.location()).unknown_keywords;
            for token in uri.pointer_tokens() {
                if keywords.is_null() {
                    *keywords = Value::Object(Default::default());
                }
                let object = keywords.as_object_mut().ok_or_else(|| SchemaError("unknown keywords hold a value that is not an object".to_string()))?;
                keywords = object.entry(token).or_insert_with(|| Value::Object(Default::default()));
            }
            keywords[key] = value.clone();
        }
        if let Some(object) = value.as_object_mut() {
            for (subkey, subschema) in object.iter_mut() {
                self.insert_unknown_keyword(&new_uri, subkey, subschema)?;
            }
        }
        Ok(())
    }

    fn get_or_create_ref(&mut self, uri: &JsonUri) -> Result<usize, SchemaError> {
        let fragment = uri.fragment();
        let pointer = uri.pointer_string();
        let file = self.file(uri.location());
        if let Some(&existing) = file.schemas.get(&fragment) {
            return Ok(existing);
        }
        if !pointer.is_empty() && let Some(mut subschema) = file.unknown_keywords.pointer(&pointer).cloned() {
            return self.make(&mut subschema, &[], vec![uri.clone()]);
        }
        if let Some(&waiting) = file.unresolved.get(&fragment) {
            return Ok(waiting);
        }
        let reference = self.add(Node::Reference { id: uri.to_string(), target: None });
        self.file(uri.location()).unresolved.insert(fragment, reference);
        Ok(reference)
    }

    fn make(&mut self, schema: &mut Value, keys: &[&str], mut uris: Vec<JsonUri>) -> Result<usize, SchemaError> {
        uris.retain(|uri| uri.identifier().is_empty());
        for key in keys {
            for uri in uris.iter_mut() {
                *uri = uri.append(key);
            }
        }
        let node = match schema {
            Value::Bool(allowed) => self.add(Node::Boolean(*allowed)),
            Value::Object(map) => {
                if let Some(id) = map.remove("$id") {
                    let id = build::as_string(&id)?;
                    let derived = uris.last().ok_or_else(|| SchemaError("no URI for a schema with an $id".to_string()))?.derive(&id)?;
                    if !uris.contains(&JsonUri::parse(&id)?) {
                        uris.push(derived);
                    }
                }
                for definitions in ["$defs", "definitions"] {
                    if let Some(mut container) = map.remove(definitions) {
                        for (name, definition) in build::items_mut(&mut container) {
                            self.make(definition, &[definitions, &name], uris.clone())?;
                        }
                    }
                }
                let node = match map.remove("$ref") {
                    Some(reference) => {
                        let id = uris.last().ok_or_else(|| SchemaError("no URI for a reference".to_string()))?.derive(&build::as_string(&reference)?)?;
                        let node = self.get_or_create_ref(&id)?;
                        map.remove("default");
                        node
                    }
                    None => {
                        let typed = self.typed(map, &uris)?;
                        self.add(Node::Typed(Box::new(typed)))
                    }
                };
                for keyword in ["$schema", "title", "description"] {
                    map.remove(keyword);
                }
                node
            }
            _ => {
                let name = uris.first().map(ToString::to_string).unwrap_or_default();
                return Err(SchemaError(format!("invalid JSON-type for a schema for {name}, expected: boolean or object")));
            }
        };
        for uri in &uris {
            self.insert(uri, node)?;
            if let Some(map) = schema.as_object_mut() {
                for (key, value) in map.iter_mut() {
                    self.insert_unknown_keyword(uri, key, value)?;
                }
            }
        }
        Ok(node)
    }
}

#[cfg(test)]
mod tests;
