use std::path::PathBuf;

use serde_json::json;

use super::*;

fn reference(relative: &str) -> PathBuf {
    crate::test_ref::reference(&format!("kicad/{relative}"))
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
