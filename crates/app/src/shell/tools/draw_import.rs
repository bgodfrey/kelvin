// Port of KiCad 10.0.8 pcbnew/tools/drawing_tool.cpp (PlaceImportedGraphics: the dialog, then the imported items that
// follow the cursor until a click places them). The preview is what the command commits: `Engine::import_graphics_preview`.

use kelvin_engine::core::Call;
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::shape::{FillType, ShapeType};
use kelvin_render::pcb::paint::text_polylines;
use rune::{El, Shape, canvas};
use serde_json::{Value, json};

use super::draw::{Draw, Kind, halo_stroke};
use super::draw_marks;
use super::{Active, editor, screen};
use crate::shell::State;

const LOGO: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="30mm" height="18mm" viewBox="0 0 30 18">
  <rect x="0.5" y="0.5" width="29" height="17" fill="none" stroke="#000000" stroke-width="0.3"/>
  <path d="M5 3 L7.2 8.6 L13 8.9 L8.4 12.6 L10 18 L5 14.9 L0 18 L1.6 12.6 L-3 8.9 L2.8 8.6 Z" transform="translate(5 -1) scale(0.9)" fill="#c0392b" stroke="none"/>
  <path d="M16 15 C 18 3, 24 3, 27 15" fill="none" stroke="#2c3e50" stroke-width="0.4"/>
  <circle cx="22" cy="12" r="2" fill="none" stroke="#2c3e50" stroke-width="0.3"/>
</svg>
"##;

const OUTLINE: &str = "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n\
0\nLWPOLYLINE\n8\n0\n90\n4\n70\n1\n10\n0\n20\n0\n10\n24\n20\n0\n10\n24\n20\n14\n10\n0\n20\n14\n\
0\nCIRCLE\n8\n0\n10\n12\n20\n7\n40\n3\n\
0\nTEXT\n8\n0\n10\n2\n20\n2\n40\n2\n1\nKELVIN\n\
0\nENDSEC\n0\nEOF\n";

pub fn open_dialog(s: &mut State) -> bool {
    crate::shell::palette::open_form(s, "board.import_graphics");
    true
}

pub fn begin(s: &mut State, args: Value) {
    let Some(engine) = s.engine.as_ref() else { return };
    let Ok(imported) = engine.import_graphics_preview(&args) else { return };
    let mut d = Draw::new(Kind::ImportGraphics);
    d.import = Some((args, imported));
    super::end_active(s);
    s.tools.active = Some(Active::Draw(d));
}

pub fn start(s: &mut State, args: Value) {
    if args.get("origin").is_none() {
        begin(s, args);
        return;
    }
    let Some(imported) = s.engine.as_ref().and_then(|engine| engine.import_graphics_preview(&args).ok()) else { return };
    commit(s, args, &imported.items);
}

pub fn place(s: &mut State) {
    let Some(Active::Draw(d)) = &s.tools.active else { return };
    let (Some((args, imported)), end) = (d.import.as_ref(), d.end) else { return };
    let mut args = args.clone();
    let imported = imported.items.clone();
    args["at"] = json!([end.x, end.y]);
    s.tools.active = None;
    commit(s, args, &imported);
}

fn commit(s: &mut State, args: Value, items: &[Drawing]) {
    let grouped = args["group"].as_bool().unwrap_or(false);
    match s.engine_apply(Call { command: Kind::ImportGraphics.command().into(), args }) {
        Ok(Some((description, _))) => s.say(crate::shell::feedback::Kind::HiddenEdit { undo: true }, description, summary(items, grouped)),
        Ok(None) => {}
        Err(error) => s.say(crate::shell::feedback::Kind::Refusal { near: None }, "Not done", error),
    }
    let added = std::mem::take(&mut s.last_added).into_iter().collect();
    s.set_selection(added);
}

fn summary(items: &[Drawing], grouped: bool) -> String {
    let noun = if items.iter().all(|item| matches!(item, Drawing::Shape(_))) { "shape" } else { "item" };
    let plural = if items.len() == 1 { "" } else { "s" };
    format!("{} {noun}{plural} imported{}.", items.len(), if grouped && items.len() > 1 { " as one group" } else { "" })
}

pub fn overlay(s: &State, d: &Draw, mut out: Vec<El>) -> Vec<El> {
    if d.cursor.is_none() {
        return out;
    }
    let Some((args, imported)) = d.import.as_ref() else { return out };
    let Some(max_error) = s.engine.as_ref().map(|engine| engine.design().pcb().design.max_error) else { return out };
    let delta = d.end - imported.anchor;
    let layer = args["layer"].as_str().and_then(|name| s.shown_layers().iter().find(|row| row.name == name));
    let ink_layer = layer.map_or(s.active_layer(), |row| row.id);
    let c = &s.theme.c;
    let scale = super::canvas(s).points_per_nm as f32;
    let to_screen = |p: V2| screen(s, editor(s).mirror(s, p + delta));
    let halo = rune::Color { a: 0.7, ..c.ground };
    let ink = rune::Color { a: 0.85, ..s.layer_color(ink_layer) };
    let body = rune::Color { a: draw_marks::PREVIEW_FILL, ..s.layer_color(ink_layer) };
    let mut shape = Shape::new();
    for item in &imported.items {
        match item {
            Drawing::Shape(item) => {
                let base = &item.base;
                let width = draw_marks::stroke(base.stroke.width as f32, scale);
                let (points, closed) = match base.shape {
                    ShapeType::Poly => (base.poly.iter().flatten().flat_map(|chain| chain.points.iter().copied()).collect::<Vec<_>>(), true),
                    ShapeType::Bezier => (base.bezier_points(max_error), false),
                    ShapeType::Ellipse => (base.ellipse_points(max_error), true),
                    ShapeType::EllipseArc => (base.ellipse_points(max_error), false),
                    _ => (vec![base.start, base.end], false),
                };
                let points: Vec<[f32; 2]> = points.into_iter().map(to_screen).collect();
                if closed && base.fill != FillType::NoFill {
                    shape = shape.fill(points.clone(), body);
                }
                shape = halo_stroke(shape, points, closed, width, ink, halo);
            }
            Drawing::Text(item) => {
                let (strokes, thickness) = text_polylines(item);
                let width = draw_marks::stroke(thickness as f32, scale);
                for stroke in strokes {
                    shape = halo_stroke(shape, stroke.into_iter().map(to_screen).collect(), false, width, ink, halo);
                }
            }
            _ => {}
        }
    }
    out.push(canvas(shape).key("draw").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));
    out
}

pub fn scene(s: &mut State, state: &str) {
    let Some(dir) = s.engine.as_ref().map(|engine| &engine.design().dir) else { return };
    for (name, body) in [("logo.svg", LOGO), ("outline.dxf", OUTLINE)] {
        let _ = std::fs::write(dir.join(name), body);
    }
    if matches!(state, "form" | "dxf" | "error" | "browse" | "position") {
        open_dialog(s);
        let file = match state {
            "dxf" => "outline.dxf",
            "error" => "missing.svg",
            _ => "logo.svg",
        };
        s.fill_form(|form| {
            form.fill("file", file);
            form.fill("recent", "logo.svg\noutline.dxf");
            if state == "position" {
                form.choose("placement", "position");
            }
            if state == "browse"
                && let Some(draft) = form.import.as_mut()
            {
                draft.browse = Some(draft.dir.clone());
            }
        });
        return;
    }
    let Some(layer) = s.shown_layer(s.active_layer()).map(|row| row.name.clone()) else { return };
    begin(s, json!({ "layer": layer, "file": "logo.svg", "scale": 1.0, "group": true, "fix_discontinuities": true, "tolerance": 1_000_000 }));
    let [centre_x, centre_y] = s.canvases[crate::shell::BOARD].center;
    let at = V2::new((centre_x + 4.0e6) as i32, (centre_y - 3.0e6) as i32);
    if let Some(Active::Draw(d)) = &mut s.tools.active {
        d.cursor = Some((at, None));
        d.end = at;
    }
    if state == "started" {
        s.probe_to(
            V2::new((centre_x - 35.0e6) as i32, (centre_y - 25.0e6) as i32),
            V2::new((centre_x + 45.0e6) as i32, (centre_y + 35.0e6) as i32),
            false,
        );
    }
    if state == "commit" {
        place(s);
    }
}
