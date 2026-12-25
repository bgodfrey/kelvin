use super::*;

pub(super) fn preview(s: &State, d: &Draw, cursor: V2) -> Shape {
    let per_unit = super::super::canvas(s).points_per_nm;
    let color = match d.kind {
        Kind::Bus => s.theme.c.bus.alpha(0.95),
        Kind::Wire => s.theme.c.wire.alpha(0.95),
        _ => s.theme.c.accent.alpha(0.8),
    };
    let width = if d.kind == Kind::Bus { BUS_WIDTH } else { WIRE_WIDTH };
    let width = draw_marks::stroke(width as f32, per_unit as f32).max(if d.kind == Kind::Bus { 3.0 } else { 0.0 });
    let mut shape = Shape::new();
    for &(a, b) in d.segments.iter().filter(|(a, b)| a != b) {
        shape = shape.line(screen(s, a), screen(s, b), width, LineCap::Round, color);
    }
    if let (Some(unfold), Some(&(start, _))) = (&d.unfold, d.segments.first()) {
        shape = shape.line(screen(s, unfold.origin), screen(s, start), width, LineCap::Round, color);
    }
    let p = screen(s, cursor);
    match d.kind {
        Kind::Junction => {
            let radius = (JUNCTION_DIAMETER / 2.0 * per_unit).max(5.0) as f32;
            let ring: Vec<[f32; 2]> = (0..32)
                .map(|k| {
                    let t = std::f32::consts::TAU * k as f32 / 32.0;
                    [p[0] + radius * t.cos(), p[1] + radius * t.sin()]
                })
                .collect();
            shape = shape.fill(ring, color);
            shape = draw_marks::markers(shape, &[p], color, s.theme.c.ground);
        }
        Kind::NoConnect => {
            let half = (NO_CONNECT_SIZE / 2.0 * per_unit).max(7.0) as f32;
            shape = shape.line([p[0] - half, p[1] - half], [p[0] + half, p[1] + half], width, LineCap::Round, color);
            shape = shape.line([p[0] - half, p[1] + half], [p[0] + half, p[1] - half], width, LineCap::Round, color);
            shape = draw_marks::markers(shape, &[p], color, s.theme.c.ground);
        }
        Kind::SheetPin => {
            if let Some(hit) = sheet_edge(s, cursor) {
                let [qx, qy] = screen(s, hit.at);
                let arm = 6.0;
                shape = shape.fill(vec![[qx - arm, qy], [qx, qy - arm], [qx + arm, qy], [qx, qy + arm]], color);
            }
        }
        Kind::BusEntry => {
            let (dx, dy) = [(1, 1), (1, -1), (-1, -1), (-1, 1)][d.entry];
            let end = screen(s, V2::new(cursor.x + dx * BUS_ENTRY, cursor.y + dy * BUS_ENTRY));
            shape = shape.line(p, end, width, LineCap::Round, color);
        }
        Kind::Bezier => {
            let mut controls: Vec<V2> = d.corners.clone();
            controls.push(cursor);
            shape = shape.stroke_with(controls.iter().map(|&q| screen(s, q)).collect::<Vec<_>>(), false, 1.0, LineCap::Round, s.theme.c.ink_muted);
            if let [a, b, c, e] = controls.as_slice() {
                let at = |t: f64| {
                    let u = 1.0 - t;
                    let mix = |f: fn(&V2) -> i32| u.powi(3) * f64::from(f(a)) + 3.0 * u * u * t * f64::from(f(b)) + 3.0 * u * t * t * f64::from(f(c)) + t.powi(3) * f64::from(f(e));
                    screen(s, V2::new(mix(|q| q.x).round() as i32, mix(|q| q.y).round() as i32))
                };
                shape = shape.stroke_with((0..=48).map(|k| at(f64::from(k) / 48.0)).collect::<Vec<_>>(), false, width, LineCap::Round, color);
            }
        }
        Kind::RuleArea => {
            let mut outline: Vec<V2> = d.corners.clone();
            outline.push(cursor);
            shape = shape.stroke_with(outline.iter().map(|&q| screen(s, q)).collect::<Vec<_>>(), outline.len() > 2, width, LineCap::Round, color);
        }
        Kind::Rectangle | Kind::Sheet | Kind::TextBox => {
            if let [first] = d.corners.as_slice() {
                let corners = [*first, V2::new(cursor.x, first.y), cursor, V2::new(first.x, cursor.y)];
                shape = shape.stroke_with(corners.iter().map(|&q| screen(s, q)).collect::<Vec<_>>(), true, width, LineCap::Round, color);
                shape = draw_marks::markers(shape, &[screen(s, *first), screen(s, cursor)], color, s.theme.c.ground);
            }
        }
        Kind::Table => {
            if let [first] = d.corners.as_slice() {
                let corners = [*first, V2::new(cursor.x, first.y), cursor, V2::new(first.x, cursor.y)];
                shape = shape.stroke_with(corners.iter().map(|&q| screen(s, q)).collect::<Vec<_>>(), true, width, LineCap::Round, color);
                for third in [1, 2] {
                    let x = first.x + (cursor.x - first.x) * third / 3;
                    let y = first.y + (cursor.y - first.y) * third / 3;
                    shape = shape.line(screen(s, V2::new(x, first.y)), screen(s, V2::new(x, cursor.y)), width, LineCap::Round, color);
                    if third == 1 {
                        shape = shape.line(screen(s, V2::new(first.x, y)), screen(s, V2::new(cursor.x, y)), width, LineCap::Round, color);
                    }
                }
            }
        }
        Kind::Circle => {
            if let [centre] = d.corners.as_slice() {
                let radius = f64::from(centre.x - cursor.x).hypot(f64::from(centre.y - cursor.y));
                let ring: Vec<[f32; 2]> = (0..=48)
                    .map(|k| {
                        let t = std::f64::consts::TAU * f64::from(k) / 48.0;
                        screen(s, V2::new((f64::from(centre.x) + radius * t.cos()).round() as i32, (f64::from(centre.y) + radius * t.sin()).round() as i32))
                    })
                    .collect();
                shape = shape.stroke_with(ring, false, width, LineCap::Round, color);
            }
        }
        Kind::Arc => match d.corners.as_slice() {
            [start, mid] => {
                let points = super::super::symbol_draw::arc(*start, *mid, cursor).into_iter().map(|[qx, qy]| screen(s, V2::new(qx.round() as i32, qy.round() as i32)));
                shape = shape.stroke_with(points.collect::<Vec<_>>(), false, width, LineCap::Round, color);
            }
            [start] => shape = shape.line(screen(s, *start), p, width, LineCap::Round, color),
            _ => {}
        },
        _ => {}
    }
    shape
}
