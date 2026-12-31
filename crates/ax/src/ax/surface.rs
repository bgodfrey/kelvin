use serde_json::{Map, Value, json};

pub struct ToolDef {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: fn() -> Value,
}

pub const SCRIPTED: [&str; 2] = ["find", "query"];

pub const TOOLS: [ToolDef; 10] = [
    ToolDef {
        name: "summary",
        description: "Open design: board, layers, counts, unrouted, DRC and ERC totals, sheets. `of` details a part (U1), pad (U1.3), net or symbol. Lengths in mm; run `next` hints as written.",
        schema: summary_schema,
    },
    ToolDef {
        name: "find",
        description: "Lists the parts, symbols, power symbols, pads, holes (pad and via drills), nets, tracks, vias, zones, shapes (also called graphics), pins, wires, labels, sheets or fields that match every filter given, nearest first with `near`. `ref` on nets, tracks and vias means those on the part's pads. With `near` and no `kind`, lists every kind around the target. Tracks, vias, zones and shapes carry an `id`; other kinds show it when `fields` asks.",
        schema: find_schema,
    },
    ToolDef {
        name: "check",
        description: "DRC on the board, a `box`, `near` a target, or `parts`; ERC with `erc`; review with `review`. Violations by rule: place, items, fix. Scoped checks skip board-wide rules.",
        schema: check_schema,
    },
    ToolDef {
        name: "render",
        description: "PNG, or look:\"text\" or \"grid\" (free space map) as text. Crop with focus (part, pad, net, symbol), box or violation. Also: finding, sheet, side, layers, of, changes, save (.png path; overwrite, show, save_size).",
        schema: render_schema,
    },
    ToolDef {
        name: "edit",
        description: "Runs commands. Undo covers design edits only. Files stay on disk. Use execute units. preview:true writes nothing.",
        schema: edit_schema,
    },
    ToolDef { name: "query", description: "Runs a read-only engine query by name, such as one `search` lists with `via: query`. Ids and lengths in `args` follow `edit`.", schema: query_schema },
    ToolDef {
        name: "search",
        description: "Find by task, name or guide:design. Separate requests with ;. An exact name gives its call and arguments; prose:true adds what each argument means.",
        schema: search_schema,
    },
    ToolDef {
        name: "open",
        description: "Opens a design. Only discard:true abandons unsaved edits.",
        schema: open_schema,
    },
    ToolDef { name: "save", description: "Writes changed documents like KiCad; a changed sheet writes all sheets.", schema: save_schema },
    ToolDef { name: "undo", description: "Undo the last change; `redo: true` redoes it.", schema: undo_schema },
];

fn mm_box() -> Value {
    json!({ "type": "array", "items": { "type": "number" }, "description": "[x1,y1,x2,y2] mm" })
}

fn place() -> Value {
    json!({ "type": ["string", "array"], "items": { "type": "number" }, "description": "Name or [x,y] mm." })
}

pub fn object(properties: Value, required: &[&str]) -> Value {
    let mut schema = json!({ "type": "object", "properties": properties });
    if !required.is_empty() {
        schema["required"] = json!(required);
    }
    schema
}

fn summary_schema() -> Value {
    object(json!({ "of": { "type": "string", "description": "Part, pad, net, symbol, or `id:<uuid>`." } }), &[])
}

fn find_schema() -> Value {
    object(
        json!({
            "kind": { "enum": ["part", "symbol", "power", "pad", "hole", "net", "track", "via", "zone", "shape", "graphic", "pin", "label", "sheet", "field", "text", "wire", "junction", "sheet_pin", "group"] },
            "ref": { "type": "string", "description": "Ref glob." },
            "value": { "type": "string", "description": "Value glob." },
            "net": { "type": "string", "description": "Net glob." },
            "name": { "type": "string", "description": "Name glob." },
            "text": { "type": "string", "description": "Text glob." },
            "field": { "type": "string", "description": "Field name glob." },
            "layer": { "type": "string", "description": "Layer." },
            "near": place(),
            "radius": { "type": "number", "description": "Around near (mm)." },
            "box": mm_box(),
            "fields": { "type": "array", "items": { "type": "string" }, "description": "Columns." },
            "limit": { "type": "integer", "description": "Default 50." },
            "from": { "type": "integer", "minimum": 0 },
        }),
        &[],
    )
}

fn check_schema() -> Value {
    object(
        json!({
            "erc": { "type": "boolean" },
            "review": { "type": "boolean" },
            "checks": { "type": "array", "items": { "type": "string" }, "description": "Review: power, decoupling, crystal, pairs, thermal, fab." },
            "pin": { "type": "boolean" },
            "box": mm_box(),
            "near": place(),
            "radius": { "type": "number", "description": "mm around `near`. Default 5." },
            "parts": { "type": "array", "items": { "type": "string" }, "description": "Parts, pads or ids; keeps their violations." },
            "per_rule": { "type": "integer", "description": "Default 3." },
            "from": { "type": "integer" },
        }),
        &[],
    )
}

fn marks_schema() -> Value {
    json!({
        "type": "array",
        "items": {
            "required": ["label"],
            "oneOf": [{ "required": ["at"] }, { "required": ["from", "to"] }, { "required": ["box"] }],
            "properties": { "box": { "minItems": 4, "maxItems": 4 } },
        },
        "description": "mm, color?",
    })
}

fn render_schema() -> Value {
    object(
        json!({
            "view": { "enum": ["board", "schematic", "3d", "case", "assembly", "footprint", "symbol"] },
            "hide": {"type":"array","items":{"type":"string"}},
            "mark": {"type":"array","items":{"type":"string"}},
            "focus": { "type": "string" },
            "violation": { "type": "integer" },
            "box": mm_box(),
            "annotate": { "type": "array", "items": { "enum": ["refs", "nets", "drc", "ratsnest", "pads"] } },
            "size": { "type": "integer" },
            "marks": marks_schema(),
            "look": { "enum": ["text", "grid"] },
        }),
        &[],
    )
}

fn edit_schema() -> Value {
    object(
        json!({
            "calls": {
                "type": "array",
                "items": object(json!({ "command": { "type": "string" }, "args": { "type": "object" } }), &["command"]),
            },
            "preview": { "type": "boolean" },
        }),
        &["calls"],
    )
}

fn query_schema() -> Value {
    object(json!({ "name": { "type": "string" }, "args": { "type": "object" }, "from": { "type": "integer" }, "limit": { "type": "integer", "description": "Items per list. Default 50." } }), &["name"])
}

fn search_schema() -> Value {
    object(json!({ "query": { "type": "string" }, "detail": { "type": "boolean" }, "prose": { "type": "boolean" }, "limit": { "type": "integer" }, "from": { "type": "integer" } }), &["query"])
}

fn open_schema() -> Value {
    object(json!({ "path": { "type": "string" }, "discard": { "type": "boolean" } }), &["path"])
}

fn save_schema() -> Value {
    object(json!({}), &[])
}

fn undo_schema() -> Value {
    object(json!({ "redo": { "type": "boolean" } }), &[])
}

const ATTACHED_DO_ARGS: [&str; 22] = ["code", "dsl", "look", "plan", "setup", "plugin", "undo", "checkpoint", "preview", "verify", "save", "accept", "key", "limit", "wait", "job", "from", "why", "expected_rules", "select", "snapshot", "if_revision"];
const STANDALONE_DO_ARGS: [&str; 5] = ["deliver", "replace_missing", "drop_copper", "stop", "discard"];
const ATTACHED_OPEN_ARGS: [&str; 4] = ["focus", "check", "erc", "format"];
const APP_HOLDS: &str = "this server is attached to the app, which holds the design";

fn property<'a>(schema: &'a mut Value, name: &str) -> Option<&'a mut Map<String, Value>> {
    schema.get_mut("properties")?.get_mut(name)?.as_object_mut()
}

fn keyword(schema: &mut Value, name: &str, key: &str, value: Value) {
    if let Some(held) = property(schema, name) {
        held.insert(key.to_owned(), value);
    }
}

pub fn constrain_do(schema: &mut Value) {
    let creates = property(schema, "create").is_some();
    if let Some(properties) = schema.get_mut("properties").and_then(Value::as_object_mut) {
        properties.remove("discard");
        if !creates {
            properties.remove("stop");
            properties.remove("drop_copper");
        }
    }
    keyword(schema, "undo", "pattern", json!("^(undo|redo|all|to:.+)$"));
}

pub fn constrain_render(schema: &mut Value) {
    if let Some(properties) = schema.get_mut("properties").and_then(Value::as_object_mut) {
        properties.insert("to".to_owned(), json!({ "enum": ["window"], "description": "Show in the user's window; marks [] clears" }));
    }
}

pub fn constrain_open(schema: &mut Value) {
    keyword(schema, "check", "description", json!("Add violations"));
    keyword(schema, "discard", "description", json!("Drop unsaved edits"));
}

fn asks(value: &Value) -> bool {
    !matches!(value, Value::Null | Value::Bool(false))
}

pub fn attached_do_args(args: &Value) -> Result<(), String> {
    let Some(given) = args.as_object() else { return Ok(()) };
    let unknown: Vec<&str> = given
        .iter()
        .filter(|(name, value)| !ATTACHED_DO_ARGS.contains(&name.as_str()) && (asks(value) || !STANDALONE_DO_ARGS.contains(&name.as_str())))
        .map(|(name, _)| name.as_str())
        .collect();
    if unknown.is_empty() {
        return Ok(());
    }
    let takes = ATTACHED_DO_ARGS.join(", ");
    if unknown.contains(&"path") {
        return Err(format!("do has no argument path: {APP_HOLDS}; {takes} are all it takes"));
    }
    Err(format!("do has no argument {}; it takes {takes}", unknown.join(", ")))
}

pub fn attached_open_args(args: &Value) -> Result<(), String> {
    let Some(given) = args.as_object() else { return Ok(()) };
    let unknown: Vec<&str> = given.iter().filter(|(name, value)| !ATTACHED_OPEN_ARGS.contains(&name.as_str()) && asks(value)).map(|(name, _)| name.as_str()).collect();
    if unknown.is_empty() {
        return Ok(());
    }
    Err(format!("open has no argument {}: {APP_HOLDS}; ask the person to open the other project. {} are all it takes", unknown.join(", "), ATTACHED_OPEN_ARGS.join(", ")))
}

#[cfg(test)]
mod tests {
    

    use regex::Regex;

    use super::*;
    use crate::do_tool::validate_create;

    fn local_shape() -> Value {
        let names = ATTACHED_DO_ARGS.iter().chain(&STANDALONE_DO_ARGS).chain(&["path", "create", "recover"]).filter(|name| !["drop_copper", "replace_missing"].contains(name));
        let properties: Map<String, Value> = names.map(|name| ((*name).to_owned(), json!({}))).collect();
        json!({ "properties": properties })
    }

    #[test]
    fn contract_the_do_patterns_admit_exactly_the_words_do_reads() {
        let mut schema = local_shape();
        constrain_do(&mut schema);
        let pattern = |name: &str| Regex::new(schema["properties"][name]["pattern"].as_str().unwrap()).unwrap();
        for word in ["undo", "redo", "all", "to:v1", "back", "to:", "Undo", "undone", "redo all", ""] {
            let reads = !validate_create(&json!({ "undo": word })).unwrap_err().contains("undo takes");
            assert_eq!(pattern("undo").is_match(word), reads, "{word:?}");
        }
    }

    #[test]
    fn contract_an_attached_open_refuses_a_path_it_would_ignore() {
        for args in [json!({ "path": "other.kicad_pro" }), json!({ "discard": true }), json!({ "focus": "U1", "path": "" })] {
            let refused = attached_open_args(&args).unwrap_err();
            assert!(refused.contains(APP_HOLDS) && refused.contains("open the other project"), "{refused}");
        }
        assert!(attached_open_args(&json!({ "path": "x" })).unwrap_err().contains("argument path"));
        for args in [json!({}), json!({ "focus": "U1", "check": true, "erc": true }), json!({ "path": null, "discard": false })] {
            assert_eq!(attached_open_args(&args), Ok(()), "{args}");
        }
    }
}
