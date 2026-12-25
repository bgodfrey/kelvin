// Port of KiCad 10.0.8 pcbnew/tools/drawing_tool.cpp (PlaceVia and PlacePoint: the item that follows the cursor).

use rune::{El, LineCap, Shape, canvas, el, text};

use super::draw::{Draw, Kind, circle, halo_stroke};
use super::{editor, screen};
use crate::shell::State;
use crate::theme::{radius, text as ty};

pub(super) const PREVIEW_OUTLINE: f32 = 2.0;
pub(super) const PREVIEW_FILL: f32 = 0.5;

pub(super) fn stroke(model_nm: f32, scale: f32) -> f32 {
    (model_nm * scale).max(PREVIEW_OUTLINE)
}

pub(super) fn preview_and_cross(s: &State, preview: Shape, [x, y]: [f32; 2]) -> Vec<El> {
    const ARM: f32 = 9.0;
    let ink = s.theme.c.accent;
    let cross = Shape::new().line([x - ARM, y], [x + ARM, y], 1.0, LineCap::Butt, ink).line([x, y - ARM], [x, y + ARM], 1.0, LineCap::Butt, ink);
    let over_the_canvas = |shape: Shape, key: &'static str| canvas(shape).key(key).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
    vec![over_the_canvas(preview, "draw-preview"), over_the_canvas(cross, "draw-cursor")]
}

pub fn dashed(shape: Shape, points: &[[f32; 2]], closed: bool, width: f32, color: rune::Color) -> Shape {
    const DASH: f32 = 8.0;
    let segments: Vec<([f32; 2], [f32; 2])> = if closed && points.len() > 2 {
        points.array_windows().map(|&[a, b]| (a, b)).chain(std::iter::once((points[points.len() - 1], points[0]))).collect()
    } else {
        points.array_windows().map(|&[a, b]| (a, b)).collect()
    };
    let (mut on, mut left) = (true, DASH);
    let mut shape = shape;
    for (a, b) in segments {
        let length = (b[0] - a[0]).hypot(b[1] - a[1]);
        if length == 0.0 {
            continue;
        }
        let [unit_x, unit_y] = [(b[0] - a[0]) / length, (b[1] - a[1]) / length];
        let at = |along: f32| [a[0] + unit_x * along, a[1] + unit_y * along];
        let mut done = 0.0;
        while done < length {
            let step = left.min(length - done);
            if on {
                shape = shape.line(at(done), at(done + step), width, LineCap::Butt, color);
            }
            done += step;
            left -= step;
            if left <= 0.0 {
                on = !on;
                left = DASH;
            }
        }
    }
    shape
}

pub(super) fn markers(shape: Shape, points: &[[f32; 2]], ink: rune::Color, halo: rune::Color) -> Shape {
    const HALF: f32 = 3.0;
    let mut shape = shape;
    for &[point_x, point_y] in points {
        let square = vec![
            [point_x - HALF, point_y - HALF],
            [point_x + HALF, point_y - HALF],
            [point_x + HALF, point_y + HALF],
            [point_x - HALF, point_y + HALF],
        ];
        shape = shape.fill(square.clone(), ink).stroke_with(square, true, 3.0, LineCap::Round, halo);
    }
    shape
}

pub(super) fn value_pill(s: &State, words: String, [at_x, at_y]: [f32; 2]) -> El {
    let c = &s.theme.c;
    el().key(format!("preview-value-{words}"))
        .pin(Some(at_x.round()), Some(at_y.round()), None, None)
        .px(4.0)
        .radius(radius::KEYCAP)
        .fill(c.panel)
        .border(0.5, c.edge)
        .transition(crate::theme::motion::at_once())
        .child(text(words).font(ty::MICRO).color(c.ink))
}

impl Draw {
    pub(in crate::shell) fn dims_board(&self) -> bool {
        (self.kind == Kind::Via && self.cursor.is_some()) || (self.is_dimension() && self.started())
    }
}

pub fn point(s: &State, d: &Draw, mut out: Vec<El>) -> Vec<El> {
    if d.cursor.is_none() {
        return out;
    }
    let c = &s.theme.c;
    let scale = super::canvas(s).points_per_nm as f32;
    let [centre_x, centre_y] = screen(s, editor(s).mirror(s, d.end));
    let arm = (1_000_000.0 / 2.0 * scale).max(5.0);
    let ink = rune::Color { a: 0.9, ..s.layer_color(s.doc.active_layer) };
    let halo = rune::Color { a: 0.7, ..c.ground };
    let mut shape = Shape::new();
    shape = halo_stroke(shape, vec![[centre_x - arm, centre_y], [centre_x + arm, centre_y]], false, 1.5, ink, halo);
    shape = halo_stroke(shape, vec![[centre_x, centre_y - arm], [centre_x, centre_y + arm]], false, 1.5, ink, halo);
    out.push(canvas(shape).key("draw").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));
    out
}

const START_RING: f32 = 7.0;
const START_DOT: f32 = 2.5;

pub fn start_mark(s: &State, at: [f32; 2]) -> El {
    let c = &s.theme.c;
    let halo = rune::Color { a: 0.7, ..c.ground };
    let shape = Shape::new().fill(circle(at, START_DOT), c.accent);
    let shape = halo_stroke(shape, circle(at, START_RING), true, 1.5, c.accent, halo);
    canvas(shape).key("start-mark").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
}

pub(super) fn via_target(s: &State) -> Option<[f32; 2]> {
    let Some(super::Active::Draw(d)) = &s.tools.active else { return None };
    (d.kind == Kind::Via && d.cursor.is_some()).then(|| screen(s, editor(s).mirror(s, d.end)))
}

pub fn via(s: &State, d: &Draw, mut out: Vec<El>) -> Vec<El> {
    if d.cursor.is_none() {
        return out;
    }
    let c = &s.theme.c;
    let scale = super::canvas(s).points_per_nm as f32;
    let (diameter, drill) = d.via_size;
    let centre = screen(s, editor(s).mirror(s, d.end));
    let outer = (diameter as f32 / 2.0 * scale).max(4.0);
    let inner = (drill as f32 / 2.0 * scale).clamp(1.5, outer - 1.5);
    let shape = Shape::new()
        .fill(circle(centre, outer + 1.5), c.ground)
        .fill(circle(centre, outer), c.accent)
        .fill(circle(centre, inner), c.ground);
    out.push(canvas(shape).key("draw").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)));
    out
}
