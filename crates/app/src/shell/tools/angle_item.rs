// Port of KiCad 10.0.8 common/preview_items/angle_item.cpp (ANGLE_ITEM::drawPreviewShape), which pcbnew/tools/pcb_point_editor.cpp adds for a polygon or a zone outline: the interior angle at the active or hovered corner and at its two neighbours.

use std::collections::{BTreeMap, BTreeSet};

use kelvin_engine::geom::V2;
use rune::{El, LineCap, Shape, canvas, el, text};

use super::screen;
use crate::shell::State;
use crate::theme::{radius, text as ty};

const RADIUS: f32 = 40.0;
const BORDER: f32 = 2.0;
const GLYPH_HEIGHT: f32 = 14.0;
const GLYPH_WIDTH: f32 = 7.5;

fn degrees([vx, vy]: [f32; 2]) -> f32 {
    vy.atan2(vx).to_degrees()
}

fn normalize180(angle: f32) -> f32 {
    let wrapped = (angle + 180.0).rem_euclid(360.0) - 180.0;
    if wrapped == -180.0 { 180.0 } else { wrapped }
}

fn unit(v: [f32; 2], length: f32) -> [f32; 2] {
    let size = v[0].hypot(v[1]);
    if size == 0.0 { [0.0, 0.0] } else { [v[0] / size * length, v[1] / size * length] }
}

struct Corner {
    center: [f32; 2],
    v1: [f32; 2],
    v2: [f32; 2],
    angle: f32,
    start: f32,
    sweep: f32,
}

pub fn overlay(s: &State, points: &[V2], links: &[(usize, usize)], marked: &[usize]) -> Vec<El> {
    let previous = |index: usize| links.iter().find(|link| link.1 == index).map(|link| link.0);
    let next = |index: usize| links.iter().find(|link| link.0 == index).map(|link| link.1);
    let mut chosen: BTreeSet<usize> = BTreeSet::new();
    for &index in marked {
        chosen.insert(index);
        chosen.extend(previous(index));
        chosen.extend(next(index));
    }
    let at = |index: usize| screen(s, points[index]);
    let corners: Vec<Corner> = chosen
        .into_iter()
        .filter_map(|index| {
            let (prev, following) = (previous(index)?, next(index)?);
            let center = at(index);
            let (p, n) = (at(prev), at(following));
            let (v1, v2) = ([p[0] - center[0], p[1] - center[1]], [n[0] - center[0], n[1] - center[1]]);
            let angle = normalize180(degrees(v1) - degrees(v2)).abs();
            let start = degrees(v1);
            Some(Corner { center, v1, v2, angle, start, sweep: normalize180(degrees(v2) - start) })
        })
        .collect();
    let mut count: BTreeMap<i32, usize> = BTreeMap::new();
    for corner in &corners {
        *count.entry((corner.angle * 10.0).round() as i32).or_default() += 1;
    }
    let color = s.theme.c.accent;
    let mut shape = Shape::new();
    let mut labels = Vec::new();
    for corner in &corners {
        let tenths = (corner.angle * 10.0).round() as i32;
        let congruent = count[&tenths] > 1;
        if tenths == 900 {
            for radius in [RADIUS].into_iter().chain(congruent.then_some(RADIUS * 0.6)) {
                let (u1, u2) = (unit(corner.v1, radius), unit(corner.v2, radius));
                let (p1, p2) = ([corner.center[0] + u1[0], corner.center[1] + u1[1]], [corner.center[0] + u2[0], corner.center[1] + u2[1]]);
                let tip = [p1[0] + u2[0], p1[1] + u2[1]];
                shape = shape.line(p1, tip, BORDER * 2.0, LineCap::Butt, color).line(p2, tip, BORDER * 2.0, LineCap::Butt, color);
            }
        } else {
            for radius in [RADIUS].into_iter().chain(congruent.then_some(RADIUS * 0.7)) {
                let arc: Vec<[f32; 2]> = (0..=24)
                    .map(|k| {
                        let a = (corner.start + corner.sweep * k as f32 / 24.0).to_radians();
                        [corner.center[0] + radius * a.cos(), corner.center[1] + radius * a.sin()]
                    })
                    .collect();
                shape = shape.stroke_with(arc, false, BORDER * 2.0, LineCap::Butt, color);
            }
        }
        let middle = (corner.start + corner.sweep / 2.0).to_radians();
        let [direction_x, direction_y] = [middle.cos(), middle.sin()];
        let label = crate::shell::model::angle_text(f64::from(corner.angle));
        let (width, height) = (GLYPH_WIDTH * label.chars().count() as f32, GLYPH_HEIGHT);
        let clearance = (direction_x.abs() * width + direction_y.abs() * height) / 2.0;
        let offset = RADIUS + BORDER + clearance;
        let place = [corner.center[0] + direction_x * offset, corner.center[1] + direction_y * offset];
        labels.push((label, place, width, height));
    }
    let mut out = vec![canvas(shape).key("angle-item").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))];
    let c = &s.theme.c;
    for (k, (label, place, width, height)) in labels.into_iter().enumerate() {
        out.push(
            el().key(format!("angle{k}"))
                .pin(Some((place[0] - width / 2.0 - 4.0).round()), Some((place[1] - height / 2.0 - 4.0).round()), None, None)
                .px(4.0)
                .py(4.0)
                .radius(radius::KEYCAP)
                .fill(c.panel)
                .border(0.5, c.edge)
                .child(text(label).font(ty::LABEL).color(color)),
        );
    }
    out
}
