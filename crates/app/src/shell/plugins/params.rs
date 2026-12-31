use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;

use kelvin_plugins::{Failure, Image, Outcome, Param, ParamKind, Permission, Plugin, Runtime, SELECTION, Trust};
use rune::{Pixels, TextEdit};
use serde_json::{Map, Value};

use super::super::State;
use super::Native;
use super::ghost::result_lines;

const SUGGESTIONS: usize = 6;

#[derive(Default)]
pub struct Said {
    pub(super) details_open: bool,
    pub failure: Option<Failure>,
    pub summary: Vec<String>,
    pub lines: Vec<String>,
    pub cancelled: bool,
    pub files: Vec<PathBuf>,
    pub picture: Option<Pixels>,
    pub(in crate::shell) export: Option<crate::shell::order::Export>,
}

impl Said {
    pub fn failed(failure: Failure) -> Said {
        eprintln!("kelvin: {failure}");
        Said { failure: Some(failure), ..Said::default() }
    }

    pub fn cancelled() -> Said {
        Said { cancelled: true, ..Said::default() }
    }

    pub fn of(ran: &Outcome) -> Said {
        if let Err(failure) = &ran.result {
            return Said::failed(failure.clone());
        }
        let files = ran.outputs.files.iter().map(|written| written.path.clone()).collect();
        let picture = ran.outputs.picture.as_deref().and_then(|png| Image::decode(png).ok()).map(|image| {
            let pixels = Pixels::new();
            pixels.set(image.size.0, image.size.1, image.rgba);
            pixels
        });
        let report = kelvin_plugins::outcome(ran);
        let summary: Vec<String> = report["result"]["summary"].as_array().into_iter().flatten().filter_map(|line| line.as_str()).map(str::to_owned).collect();
        let lines = if summary.is_empty() { result_lines(&report) } else { Vec::new() };
        Said { summary, lines, files, picture, ..Said::default() }
    }
}

pub struct Field {
    pub param: Param,
    pub text: TextEdit,
    pub on: bool,
}

impl Field {
    fn new(param: &Param) -> Field {
        let default = param.default.as_ref().filter(|value| param.zero.is_empty() || value.as_f64() != Some(0.0));
        let text = match default {
            Some(Value::String(text)) if text == SELECTION => String::new(),
            Some(Value::String(text)) => text.clone(),
            Some(Value::Number(number)) => match number.as_f64() {
                Some(figure) if figure.fract() == 0.0 => format!("{figure}"),
                _ => number.to_string(),
            },
            _ if param.kind == ParamKind::Choice => param.choices.first().cloned().unwrap_or_default(),
            _ => String::new(),
        };
        Field { param: param.clone(), text: TextEdit::new(text), on: default.and_then(Value::as_bool).unwrap_or(false) }
    }
}

impl Panel {
    pub(super) fn shows(&self, field: &Field) -> bool {
        field.param.when.iter().all(|(name, values)| {
            self.fields.iter().find(|other| &other.param.name == name).is_some_and(|other| match other.param.kind {
                ParamKind::Bool => values.contains(&other.on.to_string()),
                _ => values.contains(&other.text.text),
            })
        })
    }
}

pub struct Consent {
    pub asks: Vec<&'static str>,
    pub python: bool,
    pub changed: bool,
}

impl Consent {
    pub(super) fn of(plugin: &Plugin) -> Option<Consent> {
        let changed = match kelvin_plugins::trust_state(plugin) {
            Trust::Untrusted => false,
            Trust::Changed => true,
            Trust::NotNeeded | Trust::Trusted => return None,
        };
        let asks = plugin.manifest.permissions.iter().map(|&permission| words(permission)).collect();
        Some(Consent { asks, python: plugin.manifest.runtime == Runtime::Python, changed })
    }
}

fn words(permission: Permission) -> &'static str {
    match permission {
        Permission::BoardRead => "read the board",
        Permission::BoardWrite => "change the board",
        Permission::SchematicRead => "read the schematic",
        Permission::SchematicWrite => "change the schematic",
        Permission::ProjectWrite => "change the project settings",
        Permission::FilesRead => "read files on this computer",
        Permission::FilesWrite => "write files in the project folder",
        Permission::Network => "use the network",
        Permission::ProgramsOpen => "start other programs",
    }
}

pub(super) fn abilities(plugin: &Plugin) -> String {
    if plugin.manifest.runtime == Runtime::Python {
        return "Not sandboxed: it can do anything you can.".to_string();
    }
    let permissions = &plugin.manifest.permissions;
    let document = |read, write, name: &str| match (permissions.contains(&write), permissions.contains(&read)) {
        (true, _) => Some(format!("read and change the {name}")),
        (false, true) => Some(format!("read the {name}")),
        (false, false) => None,
    };
    let documents = [document(Permission::BoardRead, Permission::BoardWrite, "board"), document(Permission::SchematicRead, Permission::SchematicWrite, "schematic")];
    let others = [Permission::ProjectWrite, Permission::FilesRead, Permission::FilesWrite, Permission::Network, Permission::ProgramsOpen]
        .into_iter()
        .filter(|permission| permissions.contains(permission))
        .map(|permission| words(permission).to_string());
    let can: Vec<String> = documents.into_iter().flatten().chain(others).collect();
    match can.split_last() {
        None => "Asks for no permissions.".to_string(),
        Some((only, [])) => format!("Can {only}."),
        Some((last, rest)) if rest.len() == 1 && !rest[0].contains(" and ") && !last.contains(" and ") => format!("Can {} and {last}.", rest[0]),
        Some((last, rest)) => format!("Can {}, and {last}.", rest.join(", ")),
    }
}

pub struct Panel {
    pub id: String,
    pub fields: Vec<Field>,
    pub consent: Option<Consent>,
    pub(super) started: bool,
    pub said: Option<Said>,
    pub listing: Option<usize>,
    pub pick: usize,
    pub(super) looking: super::preview::Looking,
}

impl Panel {
    pub(in crate::shell) fn of(native: &Native, id: &str, old: Option<&Panel>) -> Panel {
        let broken = native.broken.iter().find(|broken| broken.id == id).map(|broken| Said::failed(broken.failure.clone()));
        let params = native.plugin(id).map(|plugin| plugin.manifest.params.as_slice()).unwrap_or_default();
        let consent = native.plugin(id).and_then(Consent::of);
        let started = old.is_some_and(|panel| panel.started);
        let fields = params
            .iter()
            .map(|param| {
                let mut field = Field::new(param);
                if let Some(kept) = old.and_then(|panel| panel.fields.iter().find(|kept| kept.param.name == param.name && kept.param.kind == param.kind && kept.param.default == param.default)) {
                    field.text = TextEdit::new(&kept.text.text);
                    field.on = kept.on;
                }
                field
            })
            .collect();
        Panel { id: id.to_string(), fields, consent, started, said: broken, listing: None, pick: 0, looking: Default::default() }
    }

    pub(super) fn fingerprint(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        for field in &self.fields {
            field.text.text.hash(&mut hasher);
            field.on.hash(&mut hasher);
        }
        hasher.finish()
    }

    pub(super) fn remembered_house(&mut self, house: &str) {
        if let Some(field) = self.fields.iter_mut().find(|field| field.param.name == "house") {
            field.text = TextEdit::new(house);
        }
    }

    pub fn values(&self) -> Map<String, Value> {
        self.fields
            .iter()
            .filter(|field| self.shows(field))
            .filter_map(|field| {
                let value = match field.param.kind {
                    ParamKind::Bool => Value::Bool(field.on),
                    _ if field.text.text.trim().is_empty() => return None,
                    _ => Value::String(field.text.text.trim().to_string()),
                };
                Some((field.param.name.clone(), value))
            })
            .collect()
    }
}

impl State {
    pub(super) fn plugin_values(&self, panel: &Panel) -> Map<String, Value> {
        let mut values = panel.values();
        for field in panel.fields.iter().filter(|field| field.param.kind == ParamKind::Net) {
            let Some(typed) = values.get(&field.param.name).and_then(Value::as_str) else { continue };
            if self.doc.nets.iter().any(|net| net.name == typed) {
                continue;
            }
            if let Some(net) = self.doc.nets.iter().find(|net| super::super::net_name::display_net(&net.name) == typed) {
                values.insert(field.param.name.clone(), Value::String(net.name.clone()));
            }
        }
        values
    }

    pub(super) fn plugin_suggestions(&self, at: usize) -> Vec<String> {
        let Some(field) = self.native.panel.as_ref().and_then(|panel| panel.fields.get(at)) else { return Vec::new() };
        let names: Box<dyn Iterator<Item = String> + '_> = match field.param.kind {
            ParamKind::Net => Box::new(self.doc.nets.iter().map(|net| super::super::net_name::display_net(&net.name))),
            ParamKind::Layer => Box::new(self.doc.layers.iter().map(|layer| layer.name.clone())),
            _ => return Vec::new(),
        };
        let typed = field.text.text.to_lowercase();
        let mut found: Vec<String> = names.filter(|name| !name.is_empty() && name.to_lowercase().contains(&typed)).collect();
        if found.iter().any(|name| name.to_lowercase() == typed) {
            found = Vec::new();
        }
        found.sort_by_key(|name| (!name.to_lowercase().starts_with(&typed), name.len()));
        found.truncate(SUGGESTIONS);
        found
    }
}
