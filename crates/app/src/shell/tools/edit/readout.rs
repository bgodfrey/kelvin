use super::super::{draw_marks, hint, measure};
use super::*;
use crate::shell::chrome::Cut;
use crate::theme::{motion, radius, space, text as ty};
use rune::{col, text};

pub(super) fn duplicate_reference(s: &State, originals: &[Kiid]) -> String {
    if originals.len() > 1 {
        return format!("{} items", originals.len());
    }
    if s.ui.view == View::Schematic
        && let (Some(sheets), Some(schematic)) = (&s.sheets, s.schematic())
    {
        let path = &schematic.hierarchy[sheets.current].path;
        if let Some(name) = sheets.screen(schematic).items.iter().find_map(|item| match item {
            kelvin_engine::sch::screen::SchItem::Symbol(part) if originals.contains(&part.uuid) => Some(kelvin_engine::sch::annotate::symbol_ref(part, path)),
            _ => None,
        }) {
            return name;
        }
    }
    let found = s.board().and_then(|board| board.footprints.iter().find(|footprint| originals.contains(&footprint.uuid)).map(|footprint| footprint.reference().to_owned()));
    found.filter(|reference| !reference.is_empty()).unwrap_or_else(|| "selection".to_owned())
}

fn corners(s: &State) -> Option<[[f32; 2]; 4]> {
    let (lo, hi) = s.selection_bounds()?;
    Some([lo, V2::new(hi.x, lo.y), hi, V2::new(lo.x, hi.y)].map(|p| screen(s, p)))
}

pub(super) fn outline(s: &State, m: &Move) -> Vec<El> {
    let Some((cursor, _)) = m.cursor.filter(|_| m.placing() && m.shown != V2::ZERO) else { return Vec::new() };
    let c = &s.theme.c;
    let [x, y] = screen(s, cursor);
    let mut shape = Shape::new();
    if let Some(bounds) = corners(s) {
        shape = draw_marks::dashed(shape, &bounds, true, 2.0, c.accent);
    }
    let arm = 9.0;
    shape = shape.line([x - arm, y], [x + arm, y], 2.0, LineCap::Round, c.accent).line([x, y - arm], [x, y + arm], 2.0, LineCap::Round, c.accent);
    vec![canvas(shape).key("carry").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))]
}

fn beside(s: &State, point: [f32; 2], size: [f32; 2], viewport: [f64; 2]) -> [f32; 2] {
    let [w, h] = size;
    let gap = space::ROW_PAD;
    let right = viewport[0] as f32 - w - gap;
    let floor = viewport[1] as f32 - h - crate::shell::frame::ABOVE_PALETTE;
    if let Some(bounds) = corners(s)
        && right > gap
        && floor > gap
    {
        let [x, y] = [point[0].clamp(gap, right), point[1].clamp(gap, floor)];
        let [left, top] = bounds.iter().fold([f32::MAX; 2], |[a, b], &[x, y]| [a.min(x), b.min(y)]);
        let [end, bottom] = bounds.iter().fold([f32::MIN; 2], |[a, b], &[x, y]| [a.max(x), b.max(y)]);
        for [px, py] in [[x, top - h - gap], [x, bottom + gap], [end + gap, y], [left - w - gap, y]] {
            let clear = point[0] < px - 12.0 || point[0] > px + w + 12.0 || point[1] < py - 12.0 || point[1] > py + h + 12.0;
            if clear && px >= gap && px <= right && py >= gap && py <= floor {
                return [px, py];
            }
        }
    }
    hint::place(s, point, size, viewport)
}

pub(super) fn details(s: &State, m: &Move) -> Option<El> {
    let (cursor, _) = m.cursor?;
    let warning = !m.shade_label.is_empty();
    let tracks = (m.leaves_tracks && m.shown != V2::ZERO).then(|| stay_words(s));
    if !warning && tracks.is_none() && (!m.placing() || m.shown == V2::ZERO) {
        return None;
    }
    let (dx, dy) = offset(s, m);
    let length = |value: i64, unit| measure::dimension_label("", value as f64, measure::units(s), unit);
    let position = match &m.placing {
        Some(Placing::Duplicate(_, _, name)) => format!("Copy of {name}  ·  ΔX {}   ΔY {}", length(dx, false), length(dy, true)),
        Some(_) => {
            let at = editor(s).mirror(s, cursor);
            let nm = editor(s).nm_per_iu();
            format!("X {}   Y {}", length((f64::from(at.x) * nm) as i64, false), length((f64::from(at.y) * nm) as i64, true))
        }
        _ => format!("ΔX {}   ΔY {}", length(dx, false), length(dy, true)),
    };
    let viewport = super::super::canvas(s).viewport();
    let mut rows = Vec::new();
    let part = match &m.placing {
        Some(Placing::Footprint(placement)) => placement.choice.as_ref().map(|choice| {
            let reference = placement.call.args["reference"].as_str().unwrap_or_default();
            format!("{reference}  ·  {}", choice.label)
        }),
        _ => None,
    };
    if let Some(words) = part.as_deref() {
        rows.push(words);
    }
    if warning {
        rows.push(m.shade_label.as_str());
    }
    if let Some(words) = tracks.as_deref() {
        rows.push(words);
    }
    let count = rows.iter().map(|row| row.chars().count()).fold(position.chars().count(), usize::max);
    let w = (count as f32 * 7.0 + 18.0).clamp(128.0, 340.0).min((viewport[0] as f32 - 16.0).max(1.0));
    let [x, y] = beside(s, screen(s, cursor), [w, 30.0 + rows.len() as f32 * 18.0], viewport);
    let c = &s.theme.c;
    let spoken = rows.iter().copied().chain([position.as_str()]).collect::<Vec<_>>().join(". ");
    Some(
        col()
            .key("move-readout")
            .role("status")
            .label(spoken)
            .pin(Some(x.round()), Some(y.round()), None, None)
            .w(w)
            .px(space::ROW_PAD)
            .py(crate::theme::step::S1H)
            .radius(radius::ROW)
            .fill(c.panel)
            .border(1.0, if warning { c.warning } else { c.edge })
            .transition(motion::at_once())
            .children(rows.iter().map(|&words| Cut::Head.text(words).font(ty::LABEL_STRONG.features("'tnum' 1")).color(c.ink).max_lines(1)))
            .child(text(position).font(ty::LABEL.features("'tnum' 1")).color(if rows.is_empty() { c.ink } else { c.ink_muted }).max_lines(1)),
    )
}
