// Port of KiCad 10.0.8 eeschema/tools/sch_editor_control.cpp (highlightNet, HighlightNet, ClearHighlight).

use kelvin_engine::sch::common::unescape_string;
use serde_json::json;

use super::{SHEET, State, net_navigator};

const HIT_SLOP_POINTS: f64 = 4.0;

pub fn highlight_net_under_pointer(s: &mut State) {
    let Some(point) = s.ui.pointer else { return };
    highlight_net_at(s, point);
}

pub fn highlight_net_at(s: &mut State, point: [f32; 2]) {
    let Some(name) = connection_name_at(s, point) else { return };
    set_connection(s, name);
}

pub fn hover_net_at(s: &mut State, point: [f32; 2]) {
    let Some(name) = connection_name_at(s, point) else { return };
    if s.sheets.as_ref().is_some_and(|sheets| sheets.highlighted != name) {
        set_connection(s, name);
    }
}

fn connection_name_at(s: &State, [point_x, point_y]: [f32; 2]) -> Option<String> {
    let canvas = &s.canvases[SHEET];
    let world = canvas.world_at([f64::from(point_x), f64::from(point_y)]);
    let at = world.map(|v| v.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i64);
    let slop = (HIT_SLOP_POINTS / canvas.points_per_nm).round() as i64;
    let (engine, sheets) = (s.engine.as_ref()?, s.sheets.as_ref()?);
    let reply = engine.query("schematic.connection_at", &json!({ "sheet": sheets.current, "at": at, "slop": slop })).ok()?;
    Some(reply["net"].as_str().unwrap_or_default().to_owned())
}

pub fn clear(s: &mut State) {
    set_connection(s, String::new());
}

pub fn set_connection(s: &mut State, name: String) {
    let (Some(engine), Some(sheets)) = (s.engine.as_ref(), s.sheets.as_mut()) else { return };
    let Some(schematic) = engine.design().schematic.as_ref() else { return };
    if name.is_empty() || name != sheets.highlighted {
        sheets.bus_members = false;
    } else {
        sheets.bus_members = !sheets.bus_members;
    }
    sheets.highlight(schematic, name);
    s.rebuild_sheet();
    let unescaped = unescape_string(name_of(s));
    let code = s.doc.nets.iter().find(|net| net.code > 0 && (net.name == name_of(s) || net.name == unescaped)).map(|net| net.code);
    if code != s.net && (code.is_none() || s.ui.pcbnew.base.params.cross_probing_auto_highlight) {
        s.set_net(code);
    }
    net_navigator::refresh(s);
}

fn name_of(s: &State) -> &str {
    s.sheets.as_ref().map_or("", |sheets| sheets.highlighted.as_str())
}

fn seed_bus(s: &mut State) -> bool {
    let Some(document) = super::palette::form::sheet_of(s).0 else {
        eprintln!("kelvin: scene set-up sheet-net-highlight-members: no current sheet document");
        return false;
    };
    let mm = |v: i64| v * 1_000_000;
    s.run_command("bus.add", json!({ "document": document, "points": [[mm(60), mm(60)], [mm(110), mm(60)]] }));
    s.run_command("label.add", json!({ "document": document, "text": "D[0..3]", "at": [mm(60), mm(60)] }));
    for (i, x) in [70_i64, 85, 100].into_iter().enumerate() {
        s.run_command("bus_entry.add", json!({ "document": document, "at": [mm(x), mm(60)], "direction": "up_right" }));
        s.run_command("wire.add", json!({ "document": document, "points": [[mm(x), mm(60)], [mm(x), mm(45)]] }));
        s.run_command("label.add", json!({ "document": document, "text": format!("D{i}"), "at": [mm(x), mm(45)] }));
    }
    true
}

fn zoom_to_highlighted(s: &mut State) {
    let (name, current) = match s.sheets.as_ref() {
        Some(sheets) => (&sheets.highlighted, sheets.current),
        None => return,
    };
    let reply = s.engine.as_ref().and_then(|engine| engine.query("schematic.net_navigator", &json!({ "filter": "DATA" })).ok());
    let Some(reply) = reply else { return };
    let mut points: Vec<kelvin_engine::geom::V2> = Vec::new();
    if let Some(nets) = reply["nets"].as_array() {
        for net in nets {
            if net["net"].as_str() != Some(name.as_str()) {
                continue;
            }
            if let Some(sheets) = net["sheets"].as_array() {
                for sheet in sheets {
                    if sheet["sheet"].as_u64() != Some(current as u64) {
                        continue;
                    }
                    if let Some(items) = sheet["items"].as_array() {
                        for item in items {
                            if let (Some(x), Some(y)) = (item["at"][0].as_i64(), item["at"][1].as_i64()) {
                                points.push(kelvin_engine::geom::V2::new(x as i32, y as i32));
                            }
                        }
                    }
                }
            }
        }
    }
    if points.is_empty() {
        return;
    }
    let lo = kelvin_engine::geom::V2::new(points.iter().map(|p| p.x).min().unwrap_or_default() - 150_000, points.iter().map(|p| p.y).min().unwrap_or_default() - 150_000);
    let hi = kelvin_engine::geom::V2::new(points.iter().map(|p| p.x).max().unwrap_or_default() + 150_000, points.iter().map(|p| p.y).max().unwrap_or_default() + 150_000);
    s.probe_to(lo, hi, false);
}

pub fn scene(s: &mut State, twice: bool) {
    s.set_view(super::View::Schematic);
    let scene_name = if twice { "sheet-net-highlight-members" } else { "sheet-net-highlight" };
    if twice {
        if !seed_bus(s) {
            return;
        }
        set_connection(s, "/D[0..3]".to_string());
        set_connection(s, "/D[0..3]".to_string());
        s.probe_to(kelvin_engine::geom::V2::new(550_000, 350_000), kelvin_engine::geom::V2::new(1_150_000, 750_000), false);
        return;
    }
    let name = s.engine.as_ref().and_then(|engine| engine.query("schematic.net_navigator", &json!({ "filter": "DATA" })).ok()).and_then(|reply| reply["nets"][0]["net"].as_str().map(str::to_owned));
    let Some(name) = name else {
        eprintln!("kelvin: scene set-up {scene_name}: the schematic has no DATA net to highlight");
        return;
    };
    set_connection(s, name);
    zoom_to_highlighted(s);
}
