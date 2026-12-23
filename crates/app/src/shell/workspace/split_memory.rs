use std::path::Path;

use serde_json::{Value, json};

use super::split::{self, Split};
use super::{State, View};
use crate::kelvin_json;
use crate::shell::dock;

const LIMIT: usize = 50;

fn project_key(s: &State) -> Option<String> {
    let path = &s.engine.as_ref()?.project.as_ref()?.path;
    let path = path.canonicalize().unwrap_or_else(|_| path.clone());
    path.into_os_string().into_string().ok()
}

fn settings_dir() -> Option<std::path::PathBuf> {
    if crate::dialogs::session_only() { None } else { kelvin_engine::project::user_settings_dir() }
}

pub(super) fn save(s: &State) {
    let Some(dir) = settings_dir() else { return };
    let Some(key) = project_key(s) else { return };
    if let Err(error) = write(&dir, key, *s.split) {
        eprintln!("kelvin: could not save the split view to kelvin.json: {error}");
    }
}

fn write(dir: &Path, key: String, pair: Split) -> Result<(), String> {
    kelvin_json::update(dir, |settings| {
        let mut order: Vec<String> = settings["split_order"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
        let mut splits = settings["splits"].as_object().cloned().unwrap_or_default();
        order.retain(|path| splits.contains_key(path) && path != &key);
        let mut entry = splits.remove(&key).and_then(|value| value.as_object().cloned()).unwrap_or_default();
        entry.insert("on".into(), json!(pair.on));
        entry.insert("left".into(), json!(pair.left.name().to_ascii_lowercase()));
        entry.insert("right".into(), json!(pair.right.name().to_ascii_lowercase()));
        entry.insert("share".into(), json!(pair.share));
        entry.insert("linked".into(), json!(pair.linked));
        while splits.len() >= LIMIT {
            let oldest = splits.keys().find(|path| !order.contains(path)).cloned().unwrap_or_else(|| order.remove(0));
            splits.remove(&oldest);
        }
        order.push(key.clone());
        splits.insert(key, Value::Object(entry));
        settings["splits"] = Value::Object(splits);
        settings["split_order"] = json!(order);
    })
}

fn read(s: &State, value: &Value) -> Option<Split> {
    let view = |key: &str| match value[key].as_str()? {
        "board" => Some(View::Board),
        "schematic" => Some(View::Schematic),
        "3d" => Some(View::Board3d),
        _ => None,
    };
    let (left, right) = (view("left")?, view("right")?);
    let share = value["share"].as_f64()? as f32;
    if left == right || !(0.0 < share && share < 1.0) || !split::available(s, left) || !split::available(s, right) {
        return None;
    }
    Some(Split { left, right, on: value["on"].as_bool()?, share, linked: value["linked"].as_bool().unwrap_or(true), ..Split::default() })
}

pub(crate) fn restore(s: &mut State) {
    *s.split = Split::default();
    let Some(dir) = settings_dir() else { return };
    restore_in(s, &dir);
}

fn restore_in(s: &mut State, dir: &Path) {
    let Some(key) = project_key(s) else { return };
    let Some(pair) = read(s, &kelvin_json::read(dir)["splits"][&key]) else { return };
    *s.split = pair;
    if pair.on {
        if !pair.holds(s.ui.view) {
            s.ui.view = pair.left;
        }
        dock::seed_split_layout(s);
        split::settle(s);
    }
}
