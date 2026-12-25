use kelvin_engine::sch::items::LineLayer;
use kelvin_engine::sch::screen::SchItem;
use kelvin_engine::sch::wires::connections;

use super::*;

const RING: f32 = 4.0;
const DOT_RADIUS: f32 = 4.5;

fn crossing(a: (V2, V2), b: (V2, V2)) -> Option<V2> {
    let side = |p: V2, q: V2, r: V2| (i128::from(q.x) - i128::from(p.x)) * (i128::from(r.y) - i128::from(p.y)) - (i128::from(q.y) - i128::from(p.y)) * (i128::from(r.x) - i128::from(p.x));
    let (d1, d2, d3, d4) = (side(a.0, a.1, b.0), side(a.0, a.1, b.1), side(b.0, b.1, a.0), side(b.0, b.1, a.1));
    if d1 == 0 || d2 == 0 || d3 == 0 || d4 == 0 || (d1 > 0) == (d2 > 0) || (d3 > 0) == (d4 > 0) {
        return None;
    }
    let t = d3 as f64 / (d3 - d4) as f64;
    Some(V2::new((f64::from(a.0.x) + t * (f64::from(a.1.x) - f64::from(a.0.x))).round() as i32, (f64::from(a.0.y) + t * (f64::from(a.1.y) - f64::from(a.0.y))).round() as i32))
}

fn crossings(s: &State, d: &Draw) -> Vec<V2> {
    let Some((layer, _)) = d.kind.chain().filter(|(layer, _)| *layer != "notes") else { return Vec::new() };
    let wanted = if layer == "bus" { LineLayer::Bus } else { LineLayer::Wire };
    let Some(design) = s.engine.as_ref().map(|engine| engine.design()) else { return Vec::new() };
    let Some(doc) = sheet_of(s).0.and_then(|document| design.document(&document).ok()) else { return Vec::new() };
    let screen = design.screen(doc);
    let drawn: Vec<(V2, V2)> = d.segments.iter().copied().filter(|(a, b)| a != b).collect();
    let mut found: Vec<V2> = screen
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Line(line) if line.layer == wanted => Some((line.start, line.end)),
            _ => None,
        })
        .flat_map(|existing| drawn.iter().filter_map(move |&segment| crossing(segment, existing)))
        .collect();
    if found.is_empty() {
        return found;
    }
    let joined = connections(&screen.items, &screen.lib_symbols);
    found.retain(|point| !joined.contains(point));
    found
}

pub(super) fn cues(s: &State, d: &Draw, cursor: V2) -> Vec<El> {
    let c = &s.theme.c;
    let mut shape = Shape::new();
    let mut any = false;
    for point in crossings(s, d) {
        let [at_x, at_y] = screen(s, point);
        let ring: Vec<[f32; 2]> = (0..16)
            .map(|k| {
                let t = std::f32::consts::TAU * k as f32 / 16.0;
                [at_x + RING * t.cos(), at_y + RING * t.sin()]
            })
            .collect();
        shape = shape.stroke_with(ring.clone(), true, 3.0, LineCap::Round, c.ground).stroke_with(ring, true, 1.0, LineCap::Round, c.ink_muted);
        any = true;
    }
    let mut out = Vec::new();
    if let Some((layer, _)) = d.kind.chain().filter(|(layer, _)| *layer != "notes")
        && d.drawing()
        && terminal(s, layer, cursor)
    {
        let [at_x, at_y] = screen(s, cursor);
        let dot: Vec<[f32; 2]> = (0..24)
            .map(|k| {
                let t = std::f32::consts::TAU * k as f32 / 24.0;
                [at_x + DOT_RADIUS * t.cos(), at_y + DOT_RADIUS * t.sin()]
            })
            .collect();
        shape = shape.fill(dot.clone(), c.accent).stroke_with(dot, true, 1.5, LineCap::Round, c.ground);
        any = true;
        let [width, height] = super::super::canvas(s).viewport();
        let floor = height as f32 - crate::shell::frame::ABOVE_PALETTE;
        let below = at_y + 18.0;
        let y = if below + PILL_H <= floor { below } else { (at_y - 18.0 - PILL_H).max(crate::theme::space::EDGE) };
        let x = (at_x + 12.0).min((width as f32 - 80.0).max(8.0));
        out.push(draw_marks::value_pill(s, "Connects".to_owned(), [x, y]));
    }
    if any {
        out.insert(0, canvas(shape).key("draw-connection-cues").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));
    }
    out
}

pub(super) fn placement(s: &State, draw: &Draw, [px, py]: [f32; 2], out: &mut Vec<El>) {
    let c = &s.theme.c;
    if draw.kind == Kind::Import
        && let Some(&(lo, hi)) = draw.staged_bounds.as_ref()
    {
        let corners = [lo, V2::new(hi.x, lo.y), hi, V2::new(lo.x, hi.y)].map(|q| screen(s, q)).to_vec();
        let shape = draw_marks::dashed(Shape::new(), &corners, true, draw_marks::PREVIEW_OUTLINE, c.accent);
        out.push(canvas(shape).key("import-staged-bounds").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));
        let nm = super::super::editor(s).nm_per_iu();
        let wide = super::super::measure::dimension_label("", f64::from((hi.x - lo.x).abs()) * nm, super::super::measure::units(s), true);
        let tall = super::super::measure::dimension_label("", f64::from((hi.y - lo.y).abs()) * nm, super::super::measure::units(s), true);
        let [top_x, top_y] = screen(s, lo);
        out.push(draw_marks::value_pill(s, format!("{wide} \u{d7} {tall}"), [top_x, (top_y - 24.0).max(crate::theme::space::EDGE)]));
    }
    if draw.placing.is_some() || draw.staged.is_some() {
        let [width, height] = super::super::canvas(s).viewport();
        let x = (px + 16.0).min((width as f32 - 160.0).max(8.0));
        let floor = height as f32 - crate::shell::frame::ABOVE_PALETTE;
        let below = py + 18.0;
        let y = if below + PILL_H <= floor { below } else { (py - 18.0 - PILL_H).max(crate::theme::space::EDGE) };
        out.push(draw_marks::value_pill(s, draw.hint(), [x, y]));
    }
}
