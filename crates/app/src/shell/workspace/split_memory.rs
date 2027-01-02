use std::path::Path;

use kelvin_engine::geom::V2;
use kelvin_engine::sch::common::KiidPath;
use serde_json::{Map, Value, json};

use super::split::{self, Split};
use super::{State, View};
use crate::kelvin_json;
use crate::shell::{BOARD, agentbar, dock, tools};
use kelvin_app::canvas::{MAX_POINTS_PER_NM, MIN_POINTS_PER_NM, normalized_degrees};
use crate::shell::model::LayerId;

const LIMIT: usize = 50;

fn project_key(s: &State) -> Option<String> {
    let path = &s.engine.as_ref()?.project.as_ref()?.path;
    let path = path.canonicalize().unwrap_or_else(|_| path.clone());
    path.into_os_string().into_string().ok()
}

fn settings_dir() -> Option<std::path::PathBuf> {
    if crate::dialogs::session_only() { None } else { kelvin_engine::project::user_settings_dir() }
}

pub(crate) fn remember_chat(s: &mut State, width: f32) {
    let (Some(dir), Some(key)) = (settings_dir(), project_key(s)) else { return };
    if let Err(error) = update_entry(&dir, key, |entry| { entry.insert("chat_width".into(), json!(width)); }) {
        eprintln!("kelvin: could not save the chat width: {error}");
    }
}

pub(super) fn save(s: &State) {
    let Some(dir) = settings_dir() else { return };
    let Some(key) = project_key(s) else { return };
    if let Err(error) = write(&dir, key, *s.split) {
        eprintln!("kelvin: could not save the split view to kelvin.json: {error}");
    }
}

fn write(dir: &Path, key: String, pair: Split) -> Result<(), String> {
    update_entry(dir, key, |entry| {
        entry.insert("on".into(), json!(pair.on));
        entry.insert("left".into(), json!(pair.left.name().to_ascii_lowercase()));
        entry.insert("right".into(), json!(pair.right.name().to_ascii_lowercase()));
        entry.insert("share".into(), json!(pair.share));
        entry.insert("linked".into(), json!(pair.linked));
    })
}

fn update_entry(dir: &Path, key: String, change: impl FnOnce(&mut Map<String, Value>)) -> Result<(), String> {
    kelvin_json::update(dir, |settings| {
        let mut order: Vec<String> = settings["split_order"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
        let mut splits = settings["splits"].as_object().cloned().unwrap_or_default();
        order.retain(|path| splits.contains_key(path) && path != &key);
        let mut entry = splits.remove(&key).and_then(|value| value.as_object().cloned()).unwrap_or_default();
        change(&mut entry);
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

fn view_named(name: &str) -> Option<View> {
    match name {
        "board" => Some(View::Board),
        "schematic" => Some(View::Schematic),
        "3d" => Some(View::Board3d),
        _ => None,
    }
}

fn sheet_name(path: &KiidPath) -> String {
    path.0.iter().map(ToString::to_string).collect::<Vec<_>>().join("/")
}

pub(crate) fn save_views(s: &mut State) {
    if s.tour.is_some() || agentbar::tasks::inspecting(s) || !matches!(s.opening, super::Opening::Ready) {
        return;
    }
    let (Some(dir), Some(key)) = (settings_dir(), project_key(s)) else { return };
    tools::view_angle::close(s);
    if let Err(error) = update_entry(&dir, key, |entry| remember_views(s, entry)) {
        eprintln!("kelvin: could not save the view to kelvin.json: {error}");
    }
}

fn remember_views(s: &State, entry: &mut Map<String, Value>) {
    let mut views = entry.remove("views").and_then(|value| value.as_object().cloned()).unwrap_or_default();
    if matches!(s.ui.view, View::Board | View::Schematic | View::Board3d) {
        views.insert("last".into(), json!(s.ui.view.name().to_ascii_lowercase()));
    }
    views.insert("panels".into(), json!(s.ui.panels));
    let mut docks = Map::new();
    for view in [View::Board, View::Schematic] {
        docks.insert(view.name().into(), s.ui.docks[dock::kind_of(view)].to_value());
    }
    if let Some(layout) = s.ui.split_dock {
        docks.insert("split".into(), layout.to_value());
    }
    views.insert("docks".into(), Value::Object(docks));
    for view in [View::Board, View::Schematic] {
        let canvas = &s.canvases[view.canvas()];
        if canvas.viewport()[0] <= 0.0 {
            continue;
        }
        let ([x, y], zoom) = canvas.destination();
        let mut camera = Map::new();
        if !canvas.fitted {
            camera.extend([("x".into(), json!(x)), ("y".into(), json!(y)), ("zoom".into(), json!(zoom))]);
        }
        if view == View::Board {
            if !s.board_drawn() {
                continue;
            }
            camera.insert("layer".into(), json!(s.doc.active_layer.0));
            camera.insert("angle".into(), json!(canvas.rotation_deg));
            camera.insert("flipped".into(), json!(s.appearance.flipped));
        } else {
            let (Some(sheets), Some(schematic)) = (&s.sheets, s.schematic()) else { continue };
            let Some(sheet) = schematic.hierarchy.get(sheets.current) else { continue };
            camera.insert("sheet".into(), json!(sheet_name(&sheet.path)));
        }
        views.insert(view.name().into(), Value::Object(camera));
    }
    entry.insert("views".into(), Value::Object(views));
}

fn restore_docks(s: &mut State, views: &Value) {
    for view in [View::Board, View::Schematic] {
        let kind = dock::kind_of(view);
        if let Some(value) = views["docks"].get(view.name()) {
            s.ui.docks[kind] = dock::Layout::from_value(value, kind);
        }
    }
    if let Some(value) = views["docks"].get("split") {
        s.ui.split_dock = Some(dock::Layout::from_value(value, 0));
    }
    if let Some(panels) = views["panels"].as_bool() {
        s.ui.panels = panels;
    }
}

fn restore_sheet(s: &mut State, name: &str, explicit: bool) -> bool {
    let Some(index) = s.schematic().and_then(|schematic| schematic.hierarchy.iter().position(|sheet| sheet_name(&sheet.path) == name)) else { return false };
    if s.sheets.as_ref().is_some_and(|sheets| sheets.current != index) {
        if explicit {
            return false;
        }
        s.go_to_sheet(index);
        if let Some(sheets) = s.sheets.as_mut() {
            sheets.back.clear();
        }
    }
    s.sheets.as_ref().is_some_and(|sheets| sheets.current == index)
}

fn restore_camera(s: &mut State, view: View, camera: &Value) {
    let (Some(x), Some(y), Some(zoom)) = (camera["x"].as_f64(), camera["y"].as_f64(), camera["zoom"].as_f64()) else { return };
    let Some((lo, hi)) = s.view_extent(view) else { return };
    let near = |at: f64, lo: i32, hi: i32| {
        let span = f64::from(hi) - f64::from(lo);
        at >= f64::from(lo) - span && at <= f64::from(hi) + span
    };
    let index = view.canvas();
    if !(MIN_POINTS_PER_NM..=MAX_POINTS_PER_NM).contains(&zoom) || !near(x, lo.x, hi.x) || !near(y, lo.y, hi.y) || lo == V2::ZERO && hi == V2::ZERO {
        return;
    }
    s.canvases[index].jump_to(([x, y], zoom));
    s.canvases[index].fitted = false;
}

fn restore_board(s: &mut State, camera: &Value) {
    if !s.board_drawn() || !camera.is_object() {
        return;
    }
    if let Some(layer) = camera["layer"].as_u64().and_then(|id| u8::try_from(id).ok()).map(LayerId)
        && layer != s.doc.active_layer && s.doc.layers.iter().any(|known| known.id == layer)
    {
        s.set_active_layer(layer);
        s.redraw_layers();
    }
    if camera["flipped"].as_bool().is_some_and(|side| side != s.appearance.flipped) {
        s.flip_board();
    }
    s.canvases[BOARD].rotation_deg = normalized_degrees(camera["angle"].as_f64().unwrap_or_default());
    s.fit(View::Board, false);
    restore_camera(s, View::Board, camera);
}

fn restore_views(s: &mut State, views: &Value, requested: Option<View>) {
    restore_docks(s, views);
    if requested.is_none()
        && let Some(view) = views["last"].as_str().and_then(view_named)
        && split::available(s, view)
        && (!s.split.on || s.split.holds(view))
    {
        s.set_view(view);
    }
    dock::reflect(s);
    split::settle(s);
    if let Some(sheet) = views["schematic"]["sheet"].as_str()
        && restore_sheet(s, sheet, requested == Some(View::Schematic))
    {
        restore_camera(s, View::Schematic, &views["schematic"]);
    }
    restore_board(s, &views["board"]);
    if split::shows(s, View::Board3d) {
        s.start_3d_build(false);
    }
    s.emphasize();
}

fn read(s: &State, value: &Value) -> Option<Split> {
    let view = |key: &str| view_named(value[key].as_str()?);
    let (left, right) = (view("left")?, view("right")?);
    let share = value["share"].as_f64()? as f32;
    if left == right || !(0.0 < share && share < 1.0) || !split::available(s, left) || !split::available(s, right) {
        return None;
    }
    Some(Split { left, right, on: value["on"].as_bool()?, share, linked: value["linked"].as_bool().unwrap_or(true), ..Split::default() })
}

pub(crate) fn restore(s: &mut State, requested: Option<View>) {
    *s.split = Split::default();
    s.bots.chat_width = None;
    let (Some(dir), Some(key)) = (settings_dir(), project_key(s)) else { return };
    let entry = &kelvin_json::read(&dir)["splits"][&key];
    s.bots.chat_width = entry["chat_width"].as_f64().map(|width| width as f32).filter(|width| width.is_finite());
    if let Some(pair) = read(s, entry).filter(|p| !p.on || requested.is_none() || p.holds(s.ui.view)) {
        *s.split = pair;
        if pair.on {
            if !pair.holds(s.ui.view) {
                s.ui.view = pair.left;
            }
            dock::seed_split_layout(s);
        }
    }
    if entry["views"].is_object() {
        restore_views(s, &entry["views"], requested);
    } else if s.split.on {
        split::settle(s);
    }
}
