// Port of KiCad 10.0.8 the Similarity functions of pcbnew/pad.cpp, pcbnew/padstack.cpp, common/eda_shape.cpp,
// pcbnew/pcb_shape.cpp, common/eda_text.cpp, pcbnew/pcb_text.cpp, pcbnew/pcb_field.cpp, pcbnew/pcb_textbox.cpp,
// pcbnew/zone.cpp, pcbnew/pcb_point.cpp and pcbnew/pcb_group.cpp, with alg::longest_common_subset of
// libs/core/include/core/kicad_algo.h.

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::footprint::Footprint;
use crate::pcb::group::Group;
use crate::pcb::item::Drawing;
use crate::pcb::pad::Pad;
use crate::pcb::padstack::{CopperLayerProps, Padstack};
use crate::pcb::point::Point;
use crate::pcb::shape::{EdaShape, Shape, poly_set_vertices};
use crate::pcb::text::{EdaText, Field, FieldId};
use crate::pcb::textbox::TextBox;
use crate::pcb::zone::Zone;

fn factor(differ: bool) -> f64 {
    if differ { 0.9 } else { 1.0 }
}

fn longest_common_subset<T: PartialEq>(a: &[T], b: &[T]) -> usize {
    let mut table = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    let mut longest = 0;
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            if a[i - 1] == b[j - 1] {
                table[i][j] = table[i - 1][j - 1] + 1;
                longest = longest.max(table[i][j]);
            }
        }
    }
    longest
}

fn steps(points: impl Iterator<Item = V2>) -> Vec<V2> {
    let mut last = V2::default();
    points
        .map(|point| {
            let step = last - point;
            last = point;
            step
        })
        .collect()
}

fn sequence_similarity<T: PartialEq>(a: &[T], b: &[T]) -> f64 {
    let longest = longest_common_subset(a, b);
    0.9f64.powi((a.len() + b.len() - 2 * longest) as i32)
}

fn copper_layer_similarity(a: &CopperLayerProps, b: &CopperLayerProps) -> f64 {
    let mut similarity = 1.0;
    if a.shape != b.shape {
        similarity *= 0.5;
    }
    similarity *= factor(a.zone_connection != b.zone_connection);
    similarity *= factor(a.thermal_spoke_width != b.thermal_spoke_width);
    similarity *= factor(a.thermal_spoke_angle != b.thermal_spoke_angle);
    similarity *= factor(a.thermal_gap != b.thermal_gap);
    similarity *= factor(a.clearance != b.clearance);
    if !(a.custom_shapes.is_empty() && b.custom_shapes.is_empty()) {
        similarity *= 0.5;
    }
    similarity
}

fn padstack_similarity(a: &Padstack, b: &Padstack) -> f64 {
    let front = |p: &Padstack| (p.solder_mask_margin, p.solder_paste_margin, p.solder_paste_margin_ratio, p.front_mask, p.front_covering, p.front_plugging);
    let back = |p: &Padstack| {
        (p.back_solder_mask_margin, p.back_solder_paste_margin, p.back_solder_paste_margin_ratio, p.back_mask, p.back_covering, p.back_plugging)
    };
    let mut similarity = 1.0;
    similarity *= factor(a.mode != b.mode);
    similarity *= factor(a.layer_set != b.layer_set);
    similarity *= factor(a.orientation != b.orientation);
    similarity *= factor(front(a) != front(b));
    similarity *= factor(back(a) != back(b));
    similarity *= factor(a.unconnected_layer_mode != b.unconnected_layer_mode);
    similarity *= factor(a.custom_shape_in_zone_convexhull != b.custom_shape_in_zone_convexhull);
    similarity *= factor(a.drill != b.drill);
    similarity *= factor(a.secondary_drill != b.secondary_drill);
    similarity *= factor(a.tertiary_drill != b.tertiary_drill);
    similarity *= factor(a.front_post_machining != b.front_post_machining);
    similarity *= factor(a.back_post_machining != b.back_post_machining);
    for layer in a.unique_layers() {
        similarity *= copper_layer_similarity(a.copper_layer(layer), b.copper_layer(layer));
    }
    similarity
}

pub(super) fn pad_similarity(a: &Pad, b: &Pad) -> f64 {
    let mut similarity = 1.0;
    similarity *= factor(a.pos != b.pos);
    similarity *= factor(a.attribute != b.attribute);
    similarity * padstack_similarity(&a.padstack, &b.padstack)
}

fn eda_shape_similarity(a: &EdaShape, b: &EdaShape, max_error: i32) -> f64 {
    if a.shape != b.shape {
        return 0.0;
    }
    let mut similarity = 1.0;
    similarity *= factor(a.fill != b.fill);
    similarity *= factor(a.stroke.width != b.stroke.width);
    similarity *= factor(a.stroke.style != b.stroke.style);
    similarity *= factor(a.fill_color != b.fill_color);
    similarity *= factor(a.start != b.start);
    similarity *= factor(a.end != b.end);
    similarity *= factor(a.arc_center != b.arc_center);
    similarity *= factor(a.bezier_c1 != b.bezier_c1);
    similarity *= factor(a.bezier_c2 != b.bezier_c2);
    let bezier = |shape: &EdaShape| {
        if shape.shape == crate::pcb::shape::ShapeType::Bezier { shape.bezier_points(max_error) } else { Vec::new() }
    };
    similarity *= sequence_similarity(&bezier(a), &bezier(b));
    similarity * sequence_similarity(&steps(poly_set_vertices(&a.poly)), &steps(poly_set_vertices(&b.poly)))
}

fn shape_similarity(a: &Shape, b: &Shape, max_error: i32) -> f64 {
    let mut similarity = 1.0;
    similarity *= factor(a.layer != b.layer);
    similarity *= factor(a.locked != b.locked);
    similarity *= factor(a.net != b.net);
    similarity *= factor(a.has_solder_mask != b.has_solder_mask);
    similarity *= factor(a.local_solder_mask_margin != b.local_solder_mask_margin);
    similarity * eda_shape_similarity(&a.base, &b.base, max_error)
}

fn same_attributes(a: &EdaText, b: &EdaText) -> bool {
    a.font_name == b.font_name
        && a.size == b.size
        && a.stroke_width == b.stroke_width
        && a.angle.degrees() == b.angle.degrees()
        && a.line_spacing == b.line_spacing
        && a.h_align == b.h_align
        && a.v_align == b.v_align
        && a.italic == b.italic
        && a.bold == b.bold
        && a.mirrored == b.mirrored
        && a.multiline == b.multiline
        && a.keep_upright == b.keep_upright
}

fn levenshtein(a: &str, b: &str) -> f64 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let (m, n) = (a.len(), b.len());
    if m == 0 || n == 0 {
        return 0.0;
    }
    let mut distance = vec![vec![0usize; n + 1]; m + 1];
    for (i, row) in distance.iter_mut().enumerate() {
        row[0] = i;
    }
    for j in 0..=n {
        distance[0][j] = j;
    }
    for i in 1..=m {
        for j in 1..=n {
            distance[i][j] = if a[i - 1] == b[j - 1] {
                distance[i - 1][j - 1]
            } else {
                distance[i - 1][j].min(distance[i][j - 1]).min(distance[i - 1][j - 1]) + 1
            };
        }
    }
    1.0 - distance[m][n] as f64 / m.max(n) as f64
}

fn eda_text_similarity(a: &EdaText, b: &EdaText) -> f64 {
    factor(!same_attributes(a, b)) * factor(a.pos != b.pos) * levenshtein(&a.text, &b.text)
}

pub(super) fn is_mandatory(field: &Field) -> bool {
    matches!(field.id, FieldId::Reference | FieldId::Value | FieldId::Datasheet | FieldId::Description)
}

pub(super) fn field_similarity(a: &Field, b: &Field) -> f64 {
    if a.text.uuid == b.text.uuid {
        return 1.0;
    }
    if is_mandatory(a) || is_mandatory(b) {
        return if a.id == b.id { 1.0 } else { 0.0 };
    }
    if a.name == b.name {
        return 1.0;
    }
    eda_text_similarity(&a.text.base, &b.text.base)
}

fn textbox_similarity(a: &TextBox, b: &TextBox) -> f64 {
    let mut similarity = 1.0;
    similarity *= factor(a.border_enabled != b.border_enabled);
    similarity *= factor(a.margin_left != b.margin_left);
    similarity *= factor(a.margin_top != b.margin_top);
    similarity *= factor(a.margin_right != b.margin_right);
    similarity *= factor(a.margin_bottom != b.margin_bottom);
    similarity * eda_text_similarity(&a.text, &b.text)
}

pub(super) fn drawing_similarity(a: &Drawing, b: &Drawing, max_error: i32) -> f64 {
    match (a, b) {
        (Drawing::Shape(a), Drawing::Shape(b)) => shape_similarity(a, b, max_error),
        (Drawing::Text(a), Drawing::Text(b)) => eda_text_similarity(&a.base, &b.base),
        (Drawing::TextBox(a), Drawing::TextBox(b)) => textbox_similarity(a, b),
        _ => 0.0,
    }
}

pub(super) fn zone_similarity(a: &Zone, b: &Zone) -> f64 {
    if a.is_rule_area != b.is_rule_area {
        return 0.0;
    }
    let mut similarity = 1.0;
    similarity *= factor(a.layers != b.layers);
    similarity *= factor(a.net != b.net);
    if !a.is_rule_area {
        similarity *= factor(a.priority != b.priority);
        similarity *= factor(a.min_thickness != b.min_thickness);
        similarity *= factor(a.corner_smoothing != b.corner_smoothing);
        similarity *= factor(a.corner_radius != b.corner_radius);
    } else {
        similarity *= factor(a.do_not_allow_zone_fills != b.do_not_allow_zone_fills);
        similarity *= factor(a.do_not_allow_tracks != b.do_not_allow_tracks);
        similarity *= factor(a.do_not_allow_vias != b.do_not_allow_vias);
        similarity *= factor(a.do_not_allow_footprints != b.do_not_allow_footprints);
        similarity *= factor(a.do_not_allow_pads != b.do_not_allow_pads);
    }
    let corners = |zone: &Zone| steps(zone.outline.iter().flat_map(|chain| chain.points.iter().copied()));
    similarity * sequence_similarity(&corners(a), &corners(b))
}

pub(super) fn point_similarity(a: &Point, b: &Point) -> f64 {
    factor(a.pos != b.pos) * factor(a.size != b.size) * factor(a.layer != b.layer)
}

#[derive(Clone, Copy)]
enum Child<'a> {
    Pad(&'a Pad),
    Drawing(&'a Drawing),
    Zone(&'a Zone),
    Point(&'a Point),
    Group(&'a Group),
    Field(&'a Field),
}

fn child<'a>(footprint: &'a Footprint, id: Kiid) -> Option<Child<'a>> {
    footprint
        .pads
        .iter()
        .find(|pad| pad.uuid == id)
        .map(Child::Pad)
        .or_else(|| footprint.drawings.iter().find(|drawing| drawing.uuid() == id).map(Child::Drawing))
        .or_else(|| footprint.zones.iter().find(|zone| zone.uuid == id).map(Child::Zone))
        .or_else(|| footprint.points.iter().find(|point| point.uuid == id).map(Child::Point))
        .or_else(|| footprint.groups.iter().find(|group| group.uuid == id).map(Child::Group))
        .or_else(|| footprint.fields.iter().find(|field| field.text.uuid == id).map(Child::Field))
}

fn child_similarity(a: Child, a_fp: &Footprint, b: Child, b_fp: &Footprint, max_error: i32) -> f64 {
    match (a, b) {
        (Child::Pad(a), Child::Pad(b)) => pad_similarity(a, b),
        (Child::Drawing(a), Child::Drawing(b)) => drawing_similarity(a, b, max_error),
        (Child::Zone(a), Child::Zone(b)) => zone_similarity(a, b),
        (Child::Point(a), Child::Point(b)) => point_similarity(a, b),
        (Child::Group(a), Child::Group(b)) => group_similarity(a, a_fp, b, b_fp, max_error),
        (Child::Field(a), Child::Field(b)) => field_similarity(a, b),
        _ => 0.0,
    }
}

pub(super) fn group_similarity(a: &Group, a_fp: &Footprint, b: &Group, b_fp: &Footprint, max_error: i32) -> f64 {
    let mut similarity = 0.0;
    for item in a.members.iter().filter_map(|&id| child(a_fp, id)) {
        for other in b.members.iter().filter_map(|&id| child(b_fp, id)) {
            similarity += child_similarity(item, a_fp, other, b_fp, max_error);
        }
    }
    similarity / a.members.len() as f64
}

pub(super) fn match_by_similarity(existing: usize, new: usize, score: impl Fn(usize, usize) -> f64) -> Vec<(usize, usize)> {
    let mut candidates: Vec<(usize, usize, f64)> = Vec::new();
    for e in 0..existing {
        for n in 0..new {
            let similarity = score(e, n);
            if similarity <= 0.0 {
                continue;
            }
            candidates.push((e, n, similarity));
        }
    }
    candidates.sort_by(|a, b| b.2.total_cmp(&a.2).then(a.0.cmp(&b.0)).then(a.1.cmp(&b.1)));
    let (mut taken_existing, mut taken_new) = (vec![false; existing], vec![false; new]);
    let mut matches = Vec::new();
    for (e, n, _) in candidates {
        if taken_existing[e] || taken_new[n] {
            continue;
        }
        taken_existing[e] = true;
        taken_new[n] = true;
        matches.push((e, n));
    }
    matches
}
