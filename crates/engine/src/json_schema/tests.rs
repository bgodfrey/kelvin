use std::path::PathBuf;

use serde_json::json;

use super::*;

fn reference(relative: &str) -> PathBuf {
    crate::test_ref::reference(&format!("kicad/{relative}"))
}

#[test]
fn both_definition_containers_resolve() {
    let schema = json!({
        "$schema": "http://json-schema.org/draft-07/schema#",
        "$defs": { "Modern": { "type": "integer" } },
        "definitions": { "Legacy": { "type": "integer" } }
    });
    let validator = JsonSchemaValidator::new(&schema).expect("the schema loads");
    for fragment in ["#/$defs/Modern", "#/definitions/Legacy"] {
        assert!(validator.validate(&json!(42), fragment).expect("the uri is valid").is_empty(), "{fragment}");
        assert!(!validator.validate(&json!("not an integer"), fragment).expect("the uri is valid").is_empty(), "{fragment}");
    }
}

#[test]
fn the_plugin_schema_reports_what_the_loader_reports() {
    let path = reference("api/schemas/api.v1.schema.json");
    let validator = JsonSchemaValidator::from_file(&path).expect("the schema loads");
    let manifest = json!({
        "identifier": "org.example.plugin",
        "name": "Plugin",
        "description": "A plugin",
        "runtime": { "type": "python" },
        "actions": [{ "identifier": "run", "name": "Run", "description": "Runs", "entrypoint": "run.py", "scopes": ["pcb"], "icons-light": ["a.png"] }]
    });
    assert_eq!(validator.validate(&manifest, "#/definitions/Plugin").expect("the uri is valid"), Errors::new());
    let broken = json!({
        "identifier": "1bad",
        "name": "Plugin",
        "runtime": { "type": "java" },
        "actions": [{ "identifier": "run", "name": "Run", "description": "Runs", "entrypoint": "run.py", "scopes": ["moon"], "icons-dark": ["a.jpg"] }]
    });
    let errors = validator.validate(&broken, "#/definitions/Plugin").expect("the uri is valid");
    let found: Vec<(&str, &str)> = errors.iter().map(|entry| (entry.pointer.as_str(), entry.message.as_str())).collect();
    assert_eq!(
        found,
        [
            ("", "required property 'description' not found in object"),
            ("/actions/0/icons-dark/0", "instance does not match regex pattern: ^.*\\.png$"),
            ("/actions/0/scopes/0", "instance not found in required enum"),
            ("/identifier", "instance does not match regex pattern: ^[a-zA-Z][-_a-zA-Z0-9.]{0,98}[a-zA-Z0-9]$"),
            ("/runtime/type", "instance not found in required enum"),
        ]
    );
}

#[test]
fn keywords_report_in_the_order_of_the_validator() {
    let schema = json!({
        "type": "object",
        "properties": {
            "count": { "type": "integer", "minimum": 2, "maximum": 5, "multipleOf": 2 },
            "ratio": { "type": "number", "exclusiveMaximum": 1.5 },
            "tags": { "type": "array", "uniqueItems": true, "minItems": 2, "items": { "type": "string", "minLength": 2, "maxLength": 3 } },
            "mode": { "enum": ["a", "b"] },
            "kind": { "oneOf": [{ "type": "string" }, { "type": "integer" }] }
        },
        "required": ["count"],
        "additionalProperties": false,
        "dependencies": { "ratio": ["count"] }
    });
    let validator = JsonSchemaValidator::new(&schema).expect("the schema loads");
    let instance = json!({ "count": 7, "ratio": 2.5, "tags": ["x", "x"], "mode": "c", "kind": true, "extra": 1 });
    let errors = validator.validate(&instance, "#").expect("the uri is valid");
    let found: Vec<(&str, &str)> = errors.iter().map(|entry| (entry.pointer.as_str(), entry.message.as_str())).collect();
    assert_eq!(
        found,
        [
            ("/count", "instance is not a multiple of 2.0instance exceeds maximum of 5"),
            ("", "validation failed for additional property 'extra': instance invalid as per false-schema"),
            ("/kind", "no subschema has succeeded, but one of them is required to validate. Type: oneOf, number of failed subschemas: 2"),
            ("/kind", "[combination: oneOf / case#0] unexpected instance type"),
            ("/kind", "[combination: oneOf / case#1] unexpected instance type"),
            ("/mode", "instance not found in required enum"),
            ("/ratio", "instance exceeds or equals maximum of 1.5"),
            ("/tags", "items have to be unique for this array"),
            ("/tags/0", "instance is too short as per minLength:2"),
            ("/tags/1", "instance is too short as per minLength:2"),
        ]
    );
}

#[test]
fn an_unresolved_reference_fails_the_schema() {
    let error = JsonSchemaValidator::new(&json!({ "$ref": "#/definitions/Gone" })).err().expect("the schema is refused");
    assert_eq!(error.0, "after all files have been parsed, '<root>' has still the following undefined references: [/definitions/Gone]");
}
