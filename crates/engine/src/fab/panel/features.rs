use std::fmt::Write;

use crate::geom::{V2, V2D};
use crate::geom::box2::Box2I;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::kiid::Kiid;

use super::outline::rectangle_set;
use super::{FIDUCIAL_COPPER, FIDUCIAL_MASK, Placement, Plan, Spec, Tab};

const EDGE_WIDTH: &str = "0.1";
const SCORE_LAYER: &str = "Cmts.User";

pub(super) fn material(placements: &[Placement], frame: &[Box2I], tabs: &[Tab]) -> ShapePolySet {
    let mut all = ShapePolySet::new();
    let rects = frame.iter().chain(tabs.iter().map(|tab| &tab.rect)).map(rectangle_set);
    for shape in placements.iter().map(|placement| placement.outline.clone()).chain(rects) {
        all.boolean_add(&shape);
    }
    all
}

fn mm(value: i32) -> String {
    format!("{:.6}", f64::from(value) / 1e6)
}

fn at(point: V2) -> String {
    format!("{} {}", mm(point.x), mm(point.y))
}

fn line(text: &mut String, from: V2, to: V2, width: &str, layer: &str) {
    let _ = writeln!(text, "(gr_line (start {}) (end {}) (stroke (width {width}) (type solid)) (layer \"{layer}\") (uuid \"{}\"))", at(from), at(to), Kiid::random());
}

fn on_arc(chain: &ShapeLineChain, arc: usize, via: V2) -> V2 {
    let shape = chain.arc(arc);
    let centre = shape.center();
    let (dx, dy) = (f64::from(via.x) - f64::from(centre.x), f64::from(via.y) - f64::from(centre.y));
    let scale = shape.radius() / dx.hypot(dy).max(1.0);
    V2D::new((f64::from(centre.x) + dx * scale).round(), (f64::from(centre.y) + dy * scale).round()).to_v2()
}

fn ring(text: &mut String, chain: &ShapeLineChain) {
    let points = chain.cpoints();
    let count = points.len();
    if count < 3 {
        return;
    }
    let arc_of = |segment: usize| chain.is_arc_segment(segment).then(|| chain.arc_index(segment));
    let first = (0..count).find(|&segment| arc_of(segment).is_none() || arc_of(segment) != arc_of((segment + count - 1) % count)).unwrap_or(0);
    let mut done = 0;
    while done < count {
        let segment = (first + done) % count;
        let arc = arc_of(segment);
        let mut length = 1;
        while arc.is_some() && done + length < count && arc_of((segment + length) % count) == arc {
            length += 1;
        }
        let from = points[segment];
        let to = points[(segment + length) % count];
        match arc {
            Some(index) if length > 1 && from != to => {
                let middle = if length % 2 == 0 {
                    points[(segment + length / 2) % count]
                } else {
                    let (a, b) = (points[(segment + length / 2) % count], points[(segment + length / 2 + 1) % count]);
                    V2::new(a.x / 2 + b.x / 2, a.y / 2 + b.y / 2)
                };
                let middle = on_arc(chain, index as usize, middle);
                let _ = writeln!(text, "(gr_arc (start {}) (mid {}) (end {}) (stroke (width {EDGE_WIDTH}) (type solid)) (layer \"Edge.Cuts\") (uuid \"{}\"))", at(from), at(middle), at(to), Kiid::random());
            }
            _ => {
                for step in 0..length {
                    let (a, b) = (points[(segment + step) % count], points[(segment + step + 1) % count]);
                    if a != b {
                        line(text, a, b, EDGE_WIDTH, "Edge.Cuts");
                    }
                }
            }
        }
        done += length;
    }
}

pub(super) fn edges(material: &ShapePolySet) -> String {
    let mut text = String::new();
    for polygon in material.cpolygons() {
        for chain in polygon {
            ring(&mut text, chain);
        }
    }
    text
}

pub(super) fn scores(lines: &[(V2, V2)]) -> String {
    let mut text = String::new();
    for &(from, to) in lines {
        line(&mut text, from, to, "0.2", SCORE_LAYER);
        let angle = if from.x == to.x { 90 } else { 0 };
        let _ = writeln!(text, "(gr_text \"V-CUT\" (at {} {angle}) (layer \"{SCORE_LAYER}\") (uuid \"{}\") (effects (font (size 1 1) (thickness 0.15)) (justify right bottom)))", at(from), Kiid::random());
    }
    text
}

fn footprint(text: &mut String, reference: &str, value: &str, position: V2, side: &str, attributes: &str, pads: &str) {
    let property = |name: &str, content: &str, layer: &str| format!("(property \"{name}\" \"{content}\" (at 0 0 0) (layer \"{side}.{layer}\") (hide yes) (uuid \"{}\") (effects (font (size 1 1) (thickness 0.15))))", Kiid::random());
    let _ = writeln!(text, "(footprint \"\" (layer \"{side}.Cu\") (uuid \"{}\") (at {}) {} {} (attr {attributes} board_only exclude_from_pos_files exclude_from_bom allow_missing_courtyard) {pads})", Kiid::random(), at(position), property("Reference", reference, "SilkS"), property("Value", value, "Fab"));
}

fn hole(offset: V2, drill: i32) -> String {
    format!("(pad \"\" np_thru_hole circle (at {}) (size {size} {size}) (drill {size}) (layers \"*.Cu\" \"*.Mask\") (uuid \"{}\"))", at(offset), Kiid::random(), size = mm(drill))
}

pub(super) fn footprints(plan: &Plan, spec: &Spec) -> String {
    let mut text = String::new();
    let mut number = 0;
    for tab in &plan.tabs {
        let per_end = if tab.other.is_some() { tab.bites.len() / 2 } else { tab.bites.len() };
        for end in tab.bites.chunks(per_end.max(1)) {
            let Some(&origin) = end.first() else { continue };
            number += 1;
            let pads: String = end.iter().map(|&bite| hole(bite - origin, spec.bite_drill)).collect();
            footprint(&mut text, &format!("KB{number}"), "mouse-bite", origin, "F", "", &pads);
        }
    }
    for (index, &place) in plan.tooling.iter().enumerate() {
        footprint(&mut text, &format!("TH{}", index + 1), "tooling-hole", place, "F", "", &hole(V2::ZERO, spec.tooling_drill));
    }
    let sides: &[&str] = if plan.back_fiducials { &["F", "B"] } else { &["F"] };
    let margin = mm((FIDUCIAL_MASK - FIDUCIAL_COPPER) / 2);
    let mut number = 0;
    for side in sides {
        for &place in &plan.fiducials {
            number += 1;
            let pad = format!("(pad \"\" smd circle (at 0 0) (size {size} {size}) (layers \"{side}.Cu\" \"{side}.Mask\") (solder_mask_margin {margin}) (clearance {margin}) (uuid \"{}\"))", Kiid::random(), size = mm(FIDUCIAL_COPPER));
            footprint(&mut text, &format!("FID{number}"), "fiducial", place, side, "smd", &pad);
        }
    }
    text
}
