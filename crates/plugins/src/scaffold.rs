use std::path::{Path, PathBuf};

use crate::error::Failure;
use crate::manifest::{FILE_NAME, Manifest, ParamKind, Runtime, valid_id};
use crate::{operation_types, reference};

const JS_ENTRY: &str = r#"/// <reference path="./params.d.ts" />
const changed = [];
for (const part of kelvin.footprints(params.refs)) {
  // One row per field: {id, name, text, layer, shown, width, height, thickness, x, y}, lengths in nm.
  const { fields } = kelvin.query("board.footprint_field_table", { footprint: part.id });
  const value = fields.find((field) => field.name === "Value");
  if (value?.shown) {
    kelvin.apply("item.set", { id: value.id, property: "Visible", value: false });
    changed.push(part.reference);
  }
}
return { changed: changed.length };
"#;

const PYTHON_ENTRY: &str = r#"def run(kelvin, params):
    parts = kelvin.footprints(params["refs"])
    for part in parts:
        print(part["reference"], kelvin.to_mm(part["x"]), kelvin.to_mm(part["y"]))
    return {"parts": len(parts)}
"#;

const REFS_PARAM: &str = r#"
[[params]]
name = "refs"
kind = "ref"
default = "*"
description = "References such as R1,C*, or @selection"
"#;

fn manifest(id: &str, name: &str, description: &str, runtime: Runtime, params: &str) -> String {
    let (runtime, entry) = match runtime {
        Runtime::Js => ("js", "index.js"),
        Runtime::Python => ("python", "plugin.py"),
    };
    let quoted = |text: &str| toml::Value::String(text.to_owned()).to_string();
    format!(
        r#"id = {id}
name = {name}
version = "0.1.0"
description = {description}
runtime = "{runtime}"
entry = "{entry}"
mounts = ["palette", "panel", "mcp"]
permissions = ["board.read", "board.write"]
{params}"#,
        id = quoted(id),
        name = quoted(name),
        description = quoted(description),
    )
}

pub const PARAMS_FILE: &str = "params.d.ts";

const PARAMS_HEADER: &str = "// Types of `params`, generated from kelvin-plugin.toml.";

pub fn params_types(manifest: &Manifest) -> String {
    let mut fields = String::new();
    for param in &manifest.params {
        let kind = match param.kind {
            ParamKind::LengthMm | ParamKind::Int => "number".to_owned(),
            ParamKind::Bool => "boolean".to_owned(),
            ParamKind::Choice => param.choices.iter().map(|choice| serde_json::Value::from(choice.as_str()).to_string()).collect::<Vec<_>>().join(" | "),
            ParamKind::Ref => "string[]".to_owned(),
            ParamKind::Net | ParamKind::Layer | ParamKind::String | ParamKind::File => "string".to_owned(),
        };
        let unit = match param.kind {
            ParamKind::LengthMm => "In millimetres: convert with mm() for apply and query.",
            ParamKind::Ref => "The references that matched.",
            ParamKind::File => "The full path of the file, or an empty string.",
            _ => "",
        };
        let about: Vec<&str> = param.description.split_whitespace().chain(unit.split_whitespace()).collect();
        if !about.is_empty() {
            fields.push_str(&format!("  /** {} */\n", about.join(" ").replace("*/", "* /")));
        }
        fields.push_str(&format!("  {}: {kind};\n", param.name));
    }
    format!(
        "{PARAMS_HEADER}\n// After a change to [[params]], write it again: kelvin plugin api --params PLUGIN_FOLDER > PLUGIN_FOLDER/{PARAMS_FILE}\n\n/// <reference path=\"./kelvin.d.ts\" />\n\ninterface KelvinParams {{\n{fields}}}\n"
    )
}

pub fn stale_params_types(dir: &Path, manifest: &Manifest) -> Option<PathBuf> {
    let path = dir.join(PARAMS_FILE);
    let held = std::fs::read_to_string(&path).ok()?.replace("\r\n", "\n");
    (held.starts_with(PARAMS_HEADER) && held != params_types(manifest)).then_some(path)
}

pub struct Scaffolded {
    pub dir: PathBuf,
    pub files: Vec<&'static str>,
}

pub fn scaffold(root: &Path, id: &str, name: Option<&str>, description: &str, runtime: Runtime) -> Result<Scaffolded, Failure> {
    let source = match runtime {
        Runtime::Js => JS_ENTRY,
        Runtime::Python => PYTHON_ENTRY,
    };
    write_plugin(root, id, name, description, runtime, REFS_PARAM, source)
}

pub(crate) fn write_plugin(root: &Path, id: &str, name: Option<&str>, description: &str, runtime: Runtime, params: &str, source: &str) -> Result<Scaffolded, Failure> {
    if !valid_id(id) {
        return Err(Failure::new("bad id", id, "an id is lower-case letters, digits, - and _", "such as via-stitch"));
    }
    let dir = root.join(id);
    if dir.join(FILE_NAME).exists() {
        return Err(Failure::new("the plugin exists", dir.display().to_string(), "it already has a manifest", "edit its files, or pick another id"));
    }
    let title = name.map_or_else(
        || {
            let words = id.replace(['-', '_'], " ");
            let mut letters = words.chars();
            letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
        },
        str::to_owned,
    );
    let text = manifest(id, &title, description, runtime, params);
    let parsed = Manifest::parse(&text)?;
    let entry = &parsed.entry;
    let entry_name = match runtime {
        Runtime::Js => "index.js",
        Runtime::Python => "plugin.py",
    };
    let write = |file: &str, text: &str| {
        let path = dir.join(file);
        std::fs::write(&path, text).map_err(|error| Failure::new("cannot write the plugin", path.display().to_string(), error.to_string(), "free space, or pick a folder in a writable place"))
    };
    if let Some(taken) = [entry.as_str(), "kelvin.d.ts", operation_types::FILE_NAME, PARAMS_FILE].iter().map(|file| dir.join(file)).find(|path| path.exists()) {
        return Err(Failure::new("the folder is in use", taken.display().to_string(), "scaffold does not overwrite files", "pick another id, or write kelvin-plugin.toml beside the file"));
    }
    std::fs::create_dir_all(&dir).map_err(|error| Failure::new("cannot make the plugin folder", dir.display().to_string(), error.to_string(), "pick another id in a writable folder"))?;
    write(FILE_NAME, &text)?;
    write(&entry, source)?;
    let mut files = vec![FILE_NAME, entry_name];
    if runtime == Runtime::Js {
        write("kelvin.d.ts", reference::TYPES)?;
        files.push("kelvin.d.ts");
        write(operation_types::FILE_NAME, &operation_types::declarations())?;
        files.push(operation_types::FILE_NAME);
        write(PARAMS_FILE, &params_types(&parsed))?;
        files.push(PARAMS_FILE);
    }
    Ok(Scaffolded { dir, files })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contract_params_types_follow_the_values_the_script_receives_and_scaffold_keeps_a_file_that_is_there() {
        let manifest = Manifest::parse(
            r#"id = "a"
name = "A"
version = "1"
entry = "index.js"
[[params]]
name = "width_mm"
kind = "length_mm"
description = "Track */ width"
[[params]]
name = "side"
kind = "choice"
choices = ["top", "say \"both\""]
[[params]]
name = "refs"
kind = "ref"
"#,
        )
        .unwrap();
        let types = params_types(&manifest);
        for line in ["  /** Track * / width In millimetres: convert with mm() for apply and query. */\n  width_mm: number;\n", "  side: \"top\" | \"say \\\"both\\\"\";\n", "  refs: string[];\n"] {
            assert!(types.contains(line), "{line}: {types}");
        }

        let root = crate::testing::scratch("params-types");
        let dir = root.join("mine");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(PARAMS_FILE), "mine").unwrap();
        assert!(scaffold(&root, "mine", None, "", Runtime::Js).is_err());
        assert_eq!(std::fs::read_to_string(dir.join(PARAMS_FILE)).unwrap(), "mine");
        assert!(!dir.join(FILE_NAME).exists());
        assert_eq!(stale_params_types(&dir, &manifest), None);

        let made = scaffold(&root, "made", None, "", Runtime::Js).unwrap().dir;
        let held = Manifest::parse(&std::fs::read_to_string(made.join(FILE_NAME)).unwrap()).unwrap();
        assert_eq!(stale_params_types(&made, &held), None);
        assert_eq!(stale_params_types(&made, &manifest), Some(made.join(PARAMS_FILE)));
    }
}
