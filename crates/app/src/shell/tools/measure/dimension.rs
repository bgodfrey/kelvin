use rune::{Cursor, El, LineCap, Shape, canvas, row, text};

use super::super::{editor, screen};
use super::{Measure, dimension_strings, units};
use crate::shell::{State, feedback, frame, model};
use crate::theme::{motion, radius, space, step, text as ty};

const OFFSET: f32 = 28.0;
const LABEL_CLEARANCE: f32 = 56.0;
const TICK: f32 = 6.0;

pub(super) fn shown(s: &State, m: &Measure) -> bool {
    m.visible && !m.origin_set && !m.is_offset() && m.origin != m.end && !m.pair.as_ref().is_some_and(|pair| pair.current(s))
}

struct Dimension {
    ends: [[f32; 2]; 2],
    normal: [f32; 2],
    label: [f32; 2],
}

impl Dimension {
    fn new(s: &State, m: &Measure) -> Dimension {
        let [a, b] = [m.origin, m.end].map(|p| screen(s, p));
        let [dx, dy] = [b[0] - a[0], b[1] - a[1]];
        let length = dx.hypot(dy).max(f32::EPSILON);
        let [w, h] = super::super::canvas(s).viewport().map(|side| side as f32);
        let middle = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
        let mut normal = [-dy / length, dx / length];
        let [nx, ny] = normal.map(f32::abs);
        let half_height = space::FIELD_H / 2.0;
        let along = LABEL_CLEARANCE * ny + half_height * nx;
        let across = LABEL_CLEARANCE * nx + half_height * ny;
        let offset = if length / 2.0 < along + space::FIELD_H / 2.0 { OFFSET + across + TICK } else { OFFSET };
        let fits = |sign: f32| {
            let x = middle[0] + normal[0] * offset * sign;
            let y = middle[1] + normal[1] * offset * sign;
            x >= LABEL_CLEARANCE && x <= w - LABEL_CLEARANCE && y >= 16.0 && y <= h - frame::ABOVE_PALETTE - 16.0
        };
        if !fits(1.0) && fits(-1.0) {
            normal = normal.map(|d| -d);
        }
        let label = [middle[0] + normal[0] * offset, middle[1] + normal[1] * offset];
        Dimension { ends: [a, b], normal, label }
    }

    fn at(&self, [x, y]: [f32; 2], distance: f32) -> [f32; 2] {
        [x + self.normal[0] * distance, y + self.normal[1] * distance]
    }
}

pub(super) fn line(s: &State, m: &Measure) -> El {
    let d = Dimension::new(s, m);
    let [a, b] = d.ends.map(|p| d.at(p, OFFSET));
    let c = &s.theme.c;
    let mut shape = Shape::new();
    for (width, color) in [(3.0, c.ground.alpha(0.84)), (1.25, c.ink)] {
        shape = shape.line(a, b, width, LineCap::Butt, color);
        for end in d.ends {
            shape = shape.line(d.at(end, 4.0), d.at(end, OFFSET + TICK), width, LineCap::Butt, color);
        }
    }
    canvas(shape).key("ruler").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
}

pub(super) fn label(s: &State, m: &Measure) -> Option<El> {
    let [x, y] = Dimension::new(s, m).label;
    let [w, h] = super::super::canvas(s).viewport().map(|side| side as f32);
    let floor = h - frame::ABOVE_PALETTE;
    if x < 0.0 || x > w || y < 0.0 || y > h || w < 80.0 || floor < space::FIELD_H { return None; }
    let [start, end] = [m.origin, m.end].map(|p| editor(s).mirror(s, p));
    let dx = f64::from(end.x) - f64::from(start.x);
    let dy = f64::from(end.y) - f64::from(start.y);
    let unit = s.doc.cursor.units;
    let mut value = model::field_length(dx.hypot(dy).round() as i64, unit);
    if let model::Units::Mm = unit {
        match value.split_once('.').map(|(_, decimal)| decimal.len()) {
            None => value.push_str(".00"),
            Some(1) => value.push('0'),
            _ => {}
        }
    }
    let distance = format!("{value} {}", unit.short_name());
    let [dx, dy, _, angle] = dimension_strings(start, end, units(s));
    let [ox, oy] = frame::canvas_origin(s, editor(s).canvas());
    let c = &s.theme.c;
    let room = (distance.chars().count() as f32 * 8.0 + 24.0).min(w);
    let left = (x - room / 2.0).clamp(0.0, w - room);
    let top = (y - space::FIELD_H / 2.0).clamp(0.0, floor - space::FIELD_H);
    let label = row().key("measure-readout").role("button").focusable(true)
        .label(format!("Copy {distance}, {dx}, {dy}, {angle}"))
        .help(format!("Copy distance · {dx} · {dy} · {angle}"))
        .cursor(Cursor::Pointer).motion(motion::FAST)
        .h(space::FIELD_H).px(step::S2).items_center().radius(radius::TIP)
        .fill(c.ink).hover(c.ink_muted).press(c.accent)
        .child(text(&distance).font(ty::BODY_STRONG.features("'tnum' 1")).color(c.ground))
        .on_press_tx(move |s: &mut State, tx| {
            tx.copy(&distance);
            s.say(feedback::Kind::Info, "Distance copied", distance.clone());
        });
    Some(row().pin(Some(ox + left), Some(oy + top), None, None).w(room).justify_center().child(label))
}
