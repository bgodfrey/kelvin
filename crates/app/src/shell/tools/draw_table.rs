// Port of KiCad 10.0.8 pcbnew/tools/drawing_tool.cpp (DrawTable: the first corner and the cell grid that follows the
// cursor). The preview is the table that the engine commits: `Engine::table_preview` runs the builder of the command.

use kelvin_render::pcb::paint::{table_borders, textbox_polylines};
use rune::{El, LineCap, Shape, canvas};
use serde_json::{Value, json};

use super::draw::{Draw, halo_stroke, layer};
use super::draw_marks;
use super::measure::{dimension_label, units};
use super::{editor, screen};
use crate::shell::State;

pub fn args(grid: i64, d: &Draw) -> Option<Value> {
    let &start = d.points.first()?;
    Some(json!({ "start": [start.x, start.y], "end": [d.end.x, d.end.y], "grid": [grid, grid] }))
}

fn page_size(s: &State) -> Option<(i64, i64)> {
    let board = s.board()?;
    Some(((board.page.width_mils * 25_400.0).round() as i64, (board.page.height_mils * 25_400.0).round() as i64))
}

fn table_span(table: &kelvin_engine::pcb::table::Table) -> (kelvin_engine::geom::V2, kelvin_engine::geom::V2) {
    let mut lo = kelvin_engine::geom::V2::new(i32::MAX, i32::MAX);
    let mut hi = kelvin_engine::geom::V2::new(i32::MIN, i32::MIN);
    let mut extend = |p: kelvin_engine::geom::V2| {
        lo.x = lo.x.min(p.x);
        lo.y = lo.y.min(p.y);
        hi.x = hi.x.max(p.x);
        hi.y = hi.y.max(p.y);
    };
    for (a, b, _) in table_borders(table) {
        extend(a);
        extend(b);
    }
    for cell in &table.cells {
        extend(cell.textbox.shape.start);
        extend(cell.textbox.shape.end);
    }
    (lo, hi)
}

fn fit_first(s: &State, want: kelvin_engine::geom::V2, table: &kelvin_engine::pcb::table::Table) -> kelvin_engine::geom::V2 {
    let Some(first) = table.cells.first().map(|cell| cell.textbox.shape.start) else { return want };
    let Some((page_w, page_h)) = page_size(s) else { return want };
    let (lo, hi) = table_span(table);
    let axis = |want_axis: i32, first_axis: i32, lo_axis: i32, hi_axis: i32, page: i64| -> i32 {
        let rel = i64::from(lo_axis - first_axis);
        let span = i64::from(hi_axis) - i64::from(lo_axis);
        let desired_min = i64::from(want_axis) + rel;
        let clamped_min = if page - span <= 0 { 0 } else { desired_min.clamp(0, page - span) };
        (clamped_min - rel) as i32
    };
    kelvin_engine::geom::V2::new(axis(want.x, first.x, lo.x, hi.x, page_w), axis(want.y, first.y, lo.y, hi.y, page_h))
}

pub fn fitted_at(s: &State, kind: super::draw::Kind, want: kelvin_engine::geom::V2) -> kelvin_engine::geom::V2 {
    let Some(engine) = s.engine.as_ref() else { return want };
    let Some(row) = s.doc.layer(s.doc.active_layer) else { return want };
    let name = if s.ui.view == crate::shell::View::Footprint { kelvin_engine::pcb::layer::PcbLayerId(i32::from(row.id.0)).name() } else { row.name.clone() };
    let args = json!({ "layer": name, "at": [0, 0] });
    let Ok(table) = engine.board_table_preview(kind.command(), &args) else { return want };
    fit_first(s, want, &table)
}

pub fn board_overlay(s: &State, d: &Draw, mut out: Vec<El>) -> Vec<El> {
    if d.cursor.is_none() {
        return out;
    }
    let Some((name, _)) = layer(s, d) else { return out };
    let Some(engine) = s.engine.as_ref() else { return out };
    let mut cache = d.table.borrow_mut();
    if cache.as_ref().is_none_or(|(cached, _)| *cached != name) {
        let args = json!({ "layer": name, "at": [0, 0] });
        *cache = engine.board_table_preview(d.kind().command(), &args).ok().map(|table| (name, table));
    }
    let Some((_, table)) = cache.as_ref() else { return out };
    let Some(first) = table.cells.first().map(|cell| cell.textbox.shape.start) else { return out };
    let shift = fit_first(s, d.end, table) - first;
    let scale = super::canvas(s).points_per_nm as f32;
    let to_screen = |p: kelvin_engine::geom::V2| screen(s, editor(s).mirror(s, p + shift));
    let ink = rune::Color { a: 0.9, ..s.layer_color(s.doc.active_layer) };
    let mut shape = Shape::new();
    for (a, b, stroke) in table_borders(table) {
        shape = shape.line(to_screen(a), to_screen(b), draw_marks::stroke(stroke.width as f32, scale), LineCap::Butt, ink);
    }
    for cell in &table.cells {
        let (lines, pen) = textbox_polylines(&cell.textbox);
        let pen = draw_marks::stroke(pen as f32, scale);
        for line in lines {
            shape = shape.stroke_with(line.into_iter().map(to_screen).collect::<Vec<_>>(), false, pen, LineCap::Round, ink);
        }
    }
    out.push(canvas(shape).key("draw").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));
    out
}

pub fn overlay(s: &State, d: &Draw, mut out: Vec<El>) -> Vec<El> {
    let Some((name, width)) = layer(s, d) else { return out };
    let Some(mut args) = args(s.grid(), d) else { return out };
    args["layer"] = json!(name);
    let Some(engine) = s.engine.as_ref() else { return out };
    let Ok(table) = engine.table_preview(&args) else { return out };
    let c = &s.theme.c;
    let scale = super::canvas(s).points_per_nm as f32;
    let to_screen = |p: kelvin_engine::geom::V2| screen(s, editor(s).mirror(s, p));
    let halo = rune::Color { a: 0.7, ..c.ground };
    let ink = rune::Color { a: 0.8, ..s.layer_color(s.doc.active_layer) };
    let stroke = draw_marks::stroke(width as f32, scale);
    let mut shape = Shape::new();
    for cell in &table.cells {
        let (start, end) = (cell.textbox.shape.start, cell.textbox.shape.end);
        let corners = [start, kelvin_engine::geom::V2::new(end.x, start.y), end, kelvin_engine::geom::V2::new(start.x, end.y)].map(to_screen).to_vec();
        shape = shape.fill(corners.clone(), rune::Color { a: draw_marks::PREVIEW_FILL * 0.5, ..ink });
        shape = halo_stroke(shape, corners, true, stroke, ink, halo);
    }
    out.push(canvas(shape).key("draw").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));
    if let Some(first) = d.points.first() {
        let wide = dimension_label("", f64::from((d.end.x - first.x).abs()), units(s), true);
        let tall = dimension_label("", f64::from((d.end.y - first.y).abs()), units(s), true);
        let [at_x, at_y] = to_screen(d.end);
        out.push(draw_marks::value_pill(s, format!("{wide} \u{d7} {tall} \u{b7} {name}"), [at_x + 10.0, at_y + 10.0]));
    }
    out
}
