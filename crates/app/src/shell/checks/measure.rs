use rune::{El, row, text};

use super::Checker;
use crate::shell::{BOARD, State, View};
use crate::theme::{radius, space, step, text as ty};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bound {
    Minimum,
    Maximum,
}

impl Bound {
    pub fn word(self) -> &'static str {
        match self {
            Bound::Minimum => "minimum",
            Bound::Maximum => "maximum",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Measure {
    pub actual: String,
    pub limit: String,
    pub bound: Bound,
}

pub fn measure_of(message: &str) -> Option<Measure> {
    let (head, tail) = message.rsplit_once("; actual ")?;
    let actual = tail.split(')').next()?.split(" on ").next()?.trim();
    if !actual.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '.') {
        return None;
    }
    let words: Vec<&str> = head.split_whitespace().collect();
    let limit = match words.as_slice() {
        [.., value, unit] if value.parse::<f64>().is_ok() => format!("{value} {unit}"),
        [.., value] if value.parse::<f64>().is_ok() => (*value).to_owned(),
        _ => return None,
    };
    let bound = if words.iter().any(|word| matches!(*word, "max" | "maximum")) { Bound::Maximum } else { Bound::Minimum };
    Some(Measure { actual: actual.to_owned(), limit, bound })
}

pub fn measurement_tag(s: &State) -> Option<El> {
    if s.ui.view != View::Board || s.checks.shown != Checker::Design {
        return None;
    }
    let index = s.checks.index_of(Checker::Design, s.ui.selected_violation?)?;
    let marker = s.checks.drc.as_ref()?.markers.markers.get(index).filter(|marker| marker.drawn())?;
    let (start, end) = marker.path.filter(|(start, end)| start != end)?;
    let measure = measure_of(&marker.node.text)?;
    let canvas = &s.canvases[BOARD];
    let (centre, scale) = canvas.destination();
    let viewport = canvas.viewport();
    if viewport[0] <= 0.0 || viewport[1] <= 0.0 {
        return None;
    }
    let mirror = if canvas.scene.mirror { -1.0 } else { 1.0 };
    let screen = |point: kelvin_engine::geom::V2| {
        let point = crate::shell::tools::board::mirror(s, point);
        [viewport[0] / 2.0 + mirror * (f64::from(point.x) - centre[0]) * scale, viewport[1] / 2.0 + (f64::from(point.y) - centre[1]) * scale]
    };
    let (a, b) = (screen(start), screen(end));
    let middle = [((a[0] + b[0]) / 2.0) as f32, ((a[1] + b[1]) / 2.0) as f32];
    let bottom = viewport[1] as f32 - crate::shell::frame::ABOVE_PALETTE;
    let right = viewport[0] as f32;
    if middle[0] < 0.0 || middle[0] > right || middle[1] < 0.0 || middle[1] > bottom || right < TAG_ROOM || bottom < space::FIELD_H {
        return None;
    }
    let left = (middle[0] - TAG_ROOM / 2.0).clamp(0.0, right - TAG_ROOM);
    let above = middle[1] - TAG_LIFT - space::FIELD_H;
    let top = if above >= 0.0 { above } else { (middle[1] + TAG_LIFT).min(bottom - space::FIELD_H) };
    let c = &s.theme.c;
    let label = format!("{} of {} {}", measure.actual, measure.limit, measure.bound.word());
    let pill = row()
        .h(space::FIELD_H)
        .px(step::S2)
        .items_center()
        .radius(radius::TIP)
        .fill(c.ink)
        .child(text(label.clone()).font(ty::FIGURE).color(c.ground));
    Some(
        row().key("checks-measurement")
            .pin(Some(left), Some(top), None, None)
            .w(TAG_ROOM)
            .justify_center()
            .label(label)
            .child(pill),
    )
}

const TAG_ROOM: f32 = 240.0;
const TAG_LIFT: f32 = 14.0;
