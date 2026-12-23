use std::collections::BTreeSet;
use std::path::{Component, Path};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::Failure;
use crate::policy::Permission;

pub const FILE_NAME: &str = "kelvin-plugin.toml";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Runtime {
    #[default]
    Js,
    Python,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mount {
    Palette,
    Panel,
    Mcp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamKind {
    Net,
    Layer,
    LengthMm,
    Int,
    Bool,
    Choice,
    String,
    Ref,
    File,
}

impl ParamKind {
    pub fn name(self) -> &'static str {
        match self {
            ParamKind::Net => "net",
            ParamKind::Layer => "layer",
            ParamKind::LengthMm => "length_mm",
            ParamKind::Int => "int",
            ParamKind::Bool => "bool",
            ParamKind::Choice => "choice",
            ParamKind::String => "string",
            ParamKind::Ref => "ref",
            ParamKind::File => "file",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Param {
    pub name: String,
    pub kind: ParamKind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extensions: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub zero: String,
}

impl Param {
    pub fn title(&self) -> String {
        if !self.label.is_empty() {
            return self.label.clone();
        }
        let words = self.name.trim_end_matches("_mm").replace('_', " ");
        let mut letters = words.chars();
        letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
    }

    pub fn coerce(&self, value: &Value) -> Result<Value, Failure> {
        let refuse = |cause: String| Failure::new("bad parameter", self.name.clone(), cause, format!("{} is a {}", self.name, self.kind.name()));
        let text = value.as_str();
        match self.kind {
            ParamKind::LengthMm | ParamKind::Int => {
                let number = value.as_f64().or_else(|| text.and_then(|text| text.trim().parse().ok())).filter(|number: &f64| number.is_finite());
                let number = number.ok_or_else(|| refuse(format!("expected a number, found {value}")))?;
                if let Some(min) = self.min.filter(|&min| number < min) {
                    return Err(refuse(format!("{number} is below the minimum {min}")));
                }
                if let Some(max) = self.max.filter(|&max| number > max) {
                    return Err(refuse(format!("{number} is above the maximum {max}")));
                }
                if self.kind == ParamKind::Int {
                    if number.fract() != 0.0 || number.abs() > 9e15 {
                        return Err(refuse(format!("expected a whole number, found {number}")));
                    }
                    return Ok(json!(number as i64));
                }
                Ok(json!(number))
            }
            ParamKind::Bool => match (value.as_bool(), text) {
                (Some(value), _) => Ok(json!(value)),
                (None, Some("true" | "yes" | "1")) => Ok(json!(true)),
                (None, Some("false" | "no" | "0")) => Ok(json!(false)),
                _ => Err(refuse(format!("expected true or false, found {value}"))),
            },
            ParamKind::Choice => {
                let text = text.ok_or_else(|| refuse(format!("expected a string, found {value}")))?;
                if !self.choices.iter().any(|choice| choice == text) {
                    return Err(refuse(format!("{text:?} is not one of {}", self.choices.join(", "))));
                }
                Ok(json!(text))
            }
            ParamKind::Net | ParamKind::Layer | ParamKind::String | ParamKind::File => text.map(|text| json!(text)).ok_or_else(|| refuse(format!("expected a string, found {value}"))),
            ParamKind::Ref => match value {
                Value::String(_) => Ok(value.clone()),
                Value::Array(list) if list.iter().all(Value::is_string) => Ok(value.clone()),
                _ => Err(refuse(format!("expected references such as \"R1,C*\" or \"@selection\", found {value}"))),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub runtime: Runtime,
    pub entry: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
    #[serde(default = "palette")]
    pub mounts: Vec<Mount>,
    #[serde(default)]
    pub permissions: Vec<Permission>,
    #[serde(default)]
    pub params: Vec<Param>,
}

pub const MANIFEST_REFERENCE: &str = r#"kelvin-plugin.toml: the manifest of a plugin, in TOML. An unknown key is an error.

Top level
  key          type       default      meaning
  id           string     required     lower-case letters, digits, - and _; at most 64
  name         string     required     shown in the palette and the panel
  version      string     required     such as "0.1.0"
  description  string     ""           what the plugin does
  runtime      string     "js"         js or python
  entry        string     required     the script, a file inside the plugin folder
  preview      string     none         JavaScript only: the script of the live preview
  mounts       strings    ["palette"]  where the plugin shows: palette, panel, mcp
  permissions  strings    []           board.read, board.write, schematic.read, schematic.write,
                                       project.write, files.read, files.write, network, programs.open
  params       tables     []           one [[params]] table for each value that the script receives

[[params]]
  key          type       default      meaning
  name         string     required     letters, digits and _; the key in `params`
  kind         string     required     net, layer, length_mm, int, bool, choice, string, ref, file
  label        string     from name    the title of the field in the panel
  description  string     ""           help of the field
  default      by kind    none         used when the caller passes no value; a ref without one takes the selection
  min          number     none         lowest value of a length_mm or int
  max          number     none         highest value of a length_mm or int
  choices      strings    []           the values of a choice; required for that kind, refused for the others
  extensions   strings    []           file name extensions that the file dialog of a file offers
  zero         string     ""           text of the empty field in the panel; when set, a default of 0 shows as empty

A script receives length_mm in millimetres (board commands take nanometres: mm(params.width_mm)),
int as a whole number, bool as true or false, ref as a list of references, and the other kinds as strings.
"#;

fn key_hint(message: &str) -> String {
    let fields = "`kelvin plugin api --manifest` lists every field";
    let near = message.strip_prefix("unknown field ").and_then(|rest| {
        let mut names = rest.split('`').skip(1).step_by(2);
        let wrong = names.next()?;
        let letters: Vec<char> = wrong.to_lowercase().chars().collect();
        names
            .map(|known| (crate::sim::distance(&letters, &known.chars().collect::<Vec<_>>()), known))
            .filter(|&(away, known)| away <= 2 && away < letters.len() || letters.len() >= 3 && known.starts_with(wrong))
            .min()
    });
    match near {
        Some((_, known)) => format!("did you mean `{known}`? {fields}"),
        None => format!("{fields}; `kelvin plugin scaffold` writes a valid manifest to start from"),
    }
}

fn palette() -> Vec<Mount> {
    vec![Mount::Palette]
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.starts_with(|c: char| c.is_ascii_alphanumeric()) && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Manifest, Failure> {
        let bad = |target: &str, cause: String, hint: &str| Failure::new("bad manifest", format!("{FILE_NAME}{target}"), cause, hint.to_string());
        let manifest: Manifest = toml::from_str(text).map_err(|error| bad("", error.to_string().trim_end().to_string(), &key_hint(error.message())))?;
        if !valid_id(&manifest.id) {
            return Err(bad(" id", format!("{:?} is not an id", manifest.id), "use lower-case letters, digits, - and _"));
        }
        if manifest.name.trim().is_empty() || manifest.version.trim().is_empty() {
            return Err(bad("", "name and version must not be empty".to_string(), ""));
        }
        for (key, script) in [(" entry", Some(&manifest.entry)), (" preview", manifest.preview.as_ref())] {
            let Some(script) = script else { continue };
            if script.is_empty() || !Path::new(script).components().all(|part| matches!(part, Component::Normal(_) | Component::CurDir)) {
                return Err(bad(key, format!("{script:?} is not a file inside the plugin folder"), "such as entry = \"index.js\""));
            }
        }
        if manifest.preview.is_some() && manifest.runtime != Runtime::Js {
            return Err(bad(" preview", "only a JavaScript plugin has a preview script".to_string(), ""));
        }
        let mut names = BTreeSet::new();
        for param in &manifest.params {
            let target = format!(" params.{}", param.name);
            let identifier = param.name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && param.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            if !identifier {
                return Err(bad(&target, "a parameter name is letters, digits and _".to_string(), ""));
            }
            if !names.insert(param.name.as_str()) {
                return Err(bad(&target, "two parameters have this name".to_string(), ""));
            }
            if (param.kind == ParamKind::Choice) == param.choices.is_empty() {
                return Err(bad(&target, "choices belong to a parameter of kind choice, and such a parameter needs them".to_string(), ""));
            }
            if let (Some(min), Some(max)) = (param.min, param.max)
                && min > max
            {
                return Err(bad(&target, format!("min {min} is above max {max}"), ""));
            }
            if let Some(default) = &param.default {
                param.coerce(default).map_err(|failure| bad(&target, format!("default: {}", failure.cause), ""))?;
            }
        }
        Ok(manifest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"
id = "via-stitch"
name = "Via Stitching"
version = "0.1.0"
entry = "index.js"
mounts = ["palette", "panel", "mcp"]
permissions = ["board.read", "board.write"]

[[params]]
name = "spacing_mm"
kind = "length_mm"
default = 1.5
min = 0.4
max = 10.0
"#;

    #[test]
    fn a_manifest_parses_and_mistakes_are_named() {
        let manifest = Manifest::parse(GOOD).unwrap();
        assert_eq!((manifest.runtime, manifest.params[0].title()), (Runtime::Js, "Spacing".to_string()));
        assert_eq!(manifest.params[0].coerce(&json!("2.5")).unwrap(), json!(2.5));
        assert!(manifest.params[0].coerce(&json!(20)).unwrap_err().to_string().contains("above the maximum 10"));
        for (change, expected) in [
            (("entry = \"index.js\"", "entry = \"../index.js\""), "not a file inside"),
            (("kind = \"length_mm\"", "kind = \"metres\""), "unknown variant"),
            (("default = 1.5", "default = 15"), "above the maximum"),
            (("id = \"via-stitch\"", "id = \"Via Stitch\""), "not an id"),
            (("version = \"0.1.0\"", "version = \"0.1.0\"\nauthor = \"x\""), "unknown field `author`"),
        ] {
            let text = Manifest::parse(&GOOD.replace(change.0, change.1)).unwrap_err().to_string();
            assert!(text.contains(expected), "{expected}: {text}");
        }
    }

    #[test]
    fn contract_the_manifest_reference_lists_every_key_and_value_that_the_parser_takes() {
        let (top, param) = MANIFEST_REFERENCE.split_once("\n[[params]]\n").unwrap();
        for (change, section, row) in [
            (("id = ", "nope = 1\nid = "), top, true),
            (("name = \"spacing_mm\"", "name = \"spacing_mm\"\nnope = 1"), param, true),
            (("kind = \"length_mm\"", "kind = \"nope\""), param, false),
            (("\"mcp\"]", "\"nope\"]"), top, false),
            (("\"board.write\"]", "\"nope\"]"), top, false),
            (("entry = ", "runtime = \"nope\"\nentry = "), top, false),
        ] {
            let failure = Manifest::parse(&GOOD.replacen(change.0, change.1, 1)).unwrap_err();
            let expected: Vec<&str> = failure.cause.split("expected ").nth(1).unwrap_or_else(|| panic!("{failure}")).split('`').skip(1).step_by(2).collect();
            assert!(expected.len() > 1, "{failure}");
            for name in expected {
                let listed = if row { section.contains(&format!("\n  {name} ")) } else { section.contains(name) };
                assert!(listed, "{name} is not in the reference");
            }
        }
    }
}
