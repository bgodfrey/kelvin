use crate::core::pcb_item::move_footprint;
use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::pcb::board::Board;
use crate::pcb::footprint::{Footprint, FP_BOARD_ONLY, FP_DNP, FP_EXCLUDE_FROM_BOM, FP_EXCLUDE_FROM_POS_FILES, FP_SMD, FP_THROUGH_HOLE};
use crate::pcb::footprint_flip::flip_footprint;
use crate::pcb::footprint_rotate::set_footprint_orientation;
use crate::pcb::item::Drawing;
use crate::kiid::Kiid;
use crate::pcb::item_bbox::{drawing_bbox, footprint_bbox, pad_bbox, text_bbox};
use crate::pcb::layer::{B_CU, F_CU};
use crate::pcb::out::{Out, CTL_FOR_BOARD};
use crate::pcb::pad::Pad;
use crate::pcb::text::{FieldId, Text};
use crate::pcb::zone::Zone;

use super::board::{layer_name, layer_names, length, locked, Boards};
use super::identity::{anonymous_drawing, anonymous_footprint, authored, paired, written, Paired, BOARD_UUIDS_SINCE};
use super::pad::{inherited, pad_label, pad_properties, ratio, zone_connection};
use super::{degrees, joined, Change, ItemKind, Motion, Property, Status};

const SLACK: i32 = 3;
const ANGLE_SLACK: f64 = 0.01;

fn near(a: V2, b: V2) -> bool {
    (a.x - b.x).abs() <= SLACK && (a.y - b.y).abs() <= SLACK
}

fn turned(a: f64, b: f64, modulus: f64) -> bool {
    let gap = (a - b).rem_euclid(modulus);
    gap > ANGLE_SLACK && modulus - gap > ANGLE_SLACK
}

fn signed_angle(angle: f64) -> f64 {
    let wrapped = (angle + 180.0).rem_euclid(360.0) - 180.0;
    if wrapped <= -180.0 + ANGLE_SLACK { 180.0 } else { wrapped }
}

fn area_of(board: &Board, footprint: &Footprint) -> Option<Box2I> {
    footprint_bbox(board, footprint, false)
}

fn side_word(footprint: &Footprint) -> &'static str {
    if footprint.layer == B_CU { "back" } else { "front" }
}

fn record(board: &Board, status: Status, footprint: &Footprint) -> Change {
    let reference = footprint.reference();
    let name = if reference.is_empty() { footprint.fpid.item.clone() } else { reference.to_string() };
    let mut change = Change::new(status, ItemKind::Footprint, name);
    change.description = [footprint.value(), footprint.fpid.item.as_str()].iter().filter(|part| !part.is_empty()).copied().collect::<Vec<_>>().join(" \u{b7} ");
    change.layer = layer_name(board, footprint.layer);
    change
}

fn whole(change: &mut Change, board: &Board, footprint: &Footprint, side_after: bool) {
    let area = area_of(board, footprint);
    if side_after {
        change.after = vec![footprint.uuid];
        change.after_area = area;
    } else {
        change.before = vec![footprint.uuid];
        change.before_area = area;
    }
}

fn filed(board: &Board, footprint: &Footprint) -> bool {
    written(board.file_format_version_at_load, BOARD_UUIDS_SINCE, footprint.uuid)
}

fn named(reference: &str) -> bool {
    !reference.is_empty() && !reference.ends_with('?') && !reference.contains('*')
}

pub(super) fn pair_footprints<'a>(boards: &Boards<'a>) -> Paired<&'a Footprint> {
    let key = |footprint: &Footprint| (footprint.reference().to_string(), footprint.fpid.format(), footprint.pos);
    let mut pairs = paired(
        boards.before.footprints.iter().map(|footprint| &**footprint).collect(),
        boards.after.footprints.iter().map(|footprint| &**footprint).collect(),
        |footprint: &Footprint| footprint.uuid,
        key,
        key,
        |was, is| identical(boards, &anonymous_footprint(was), &anonymous_footprint(is)),
    );
    for footprint in std::mem::take(&mut pairs.added) {
        let reference = footprint.reference();
        match pairs.removed.iter().position(|was| named(reference) && was.reference() == reference) {
            Some(at) => {
                let was = pairs.removed.remove(at);
                pairs.both.push((was, footprint));
            }
            None => pairs.added.push(footprint),
        }
    }
    pairs
}

pub(super) fn footprint_changes(boards: &Boards, pairs: Paired<&Footprint>) -> Vec<Change> {
    let ids_kept = pairs.both.iter().any(|(was, is)| was.uuid == is.uuid);
    let mut changes: Vec<Change> = pairs.both.into_iter().filter_map(|(was, is)| compare(boards, was, is, ids_kept)).collect();
    for footprint in pairs.added {
        let mut change = record(boards.after, Status::Added, footprint);
        whole(&mut change, boards.after, footprint, true);
        changes.push(change);
    }
    for footprint in pairs.removed {
        let mut change = record(boards.before, Status::Removed, footprint);
        whole(&mut change, boards.before, footprint, false);
        changes.push(change);
    }
    changes
}

fn identical(boards: &Boards, was: &Footprint, is: &Footprint) -> bool {
    if was.pads.len() != is.pads.len() {
        return false;
    }
    if was.pads.iter().zip(&is.pads).any(|(a, b)| boards.nets.name_in_after(a.net) != boards.after.net_name(b.net)) {
        return false;
    }
    let mut copy = was.clone();
    copy.pads.iter_mut().zip(&is.pads).for_each(|(pad, now)| pad.net = now.net);
    copy.file_format_version_at_load = is.file_format_version_at_load;
    copy.zones.iter_mut().zip(&is.zones).for_each(|(zone, now)| zone.net = now.net);
    copy == *is
}

pub(super) struct Aligned {
    pub footprint: Footprint,
    flipped: bool,
    turn: f64,
    pure_shift: bool,
}

fn align(board: &Board, was: &Footprint, is: &Footprint) -> Aligned {
    let mut footprint = was.clone();
    let flipped = (footprint.layer == F_CU) != (is.layer == F_CU);
    if flipped {
        flip_footprint(board, &mut footprint);
    }
    let turn = signed_angle(is.orient.degrees() - footprint.orient.degrees());
    let rotated = turn.abs() > ANGLE_SLACK;
    if rotated {
        set_footprint_orientation(&mut footprint, is.orient, board.design.max_error);
    }
    let by = is.pos - footprint.pos;
    move_footprint(&mut footprint, by);
    Aligned { footprint, flipped, turn: if rotated { turn } else { 0.0 }, pure_shift: !flipped && !rotated }
}

pub(super) fn compare(boards: &Boards, was: &Footprint, is: &Footprint, ids_kept: bool) -> Option<Change> {
    let same_id = was.uuid == is.uuid;
    if same_id && identical(boards, was, is) || identical(boards, &anonymous_footprint(was), &anonymous_footprint(is)) {
        return None;
    }
    let recreated = !same_id && ids_kept && filed(boards.before, was) && filed(boards.after, is);
    let (was, is) = (&authored(was), &authored(is));
    let aligned = align(boards.after, was, is);
    let mut parts = Parts::default();
    compare_identity(was, is, &mut parts);
    compare_pads(boards, &aligned, was, is, &mut parts);
    compare_fields(boards, &aligned, was, is, &mut parts);
    compare_drawings(boards, &aligned, was, is, &mut parts);
    compare_rest(boards, &aligned, was, is, &mut parts);
    let moved = aligned.flipped || aligned.turn != 0.0 || was.pos != is.pos;
    if recreated {
        parts.add(Property::new("re-created on the board", "", ""));
        parts.whole = true;
    } else if !moved && parts.properties.is_empty() {
        let mut prior = anonymous_footprint(&aligned.footprint);
        for pad in &mut prior.pads {
            pad.net = boards.nets.in_after(pad.net);
        }
        for zone in &mut prior.zones {
            zone.net = boards.nets.in_after(zone.net);
        }
        let before = printed(boards.after, &prior);
        let after = printed(boards.after, &anonymous_footprint(is));
        let key = differing_key(&before, &after)?;
        parts.add(Property::new(format!("footprint data ({key})"), "", ""));
        parts.whole = true;
    }
    let mut change = record(boards.after, if moved { Status::Moved } else { Status::Changed }, is);
    if moved {
        change.motion = Some(Motion { from: was.pos, to: is.pos, turn: aligned.turn, flipped: aligned.flipped });
        if aligned.flipped {
            change.properties.push(Property::new("side", side_word(was), side_word(is)));
        }
    }
    change.properties.append(&mut parts.properties);
    change.before_area = area_of(boards.before, was);
    change.after_area = area_of(boards.after, is);
    if moved || parts.whole {
        change.before = vec![was.uuid];
        change.after = vec![is.uuid];
    } else {
        change.before = parts.before;
        change.after = parts.after;
        if parts.before_area.is_some() || parts.after_area.is_some() {
            change.before_area = parts.before_area;
            change.after_area = parts.after_area;
        }
    }
    Some(change)
}

fn printed(layers: &Board, footprint: &Footprint) -> Vec<String> {
    let mut copy = footprint.clone();
    copy.file_format_version_at_load = 0;
    let mut out = Out::new(CTL_FOR_BOARD, Some(layers.copper_layer_count), &layers.nets);
    out.board = Some(layers);
    out.format_footprint(&copy, None);
    let text = out.w.finish(crate::sexpr::FormatMode::Normal);
    text.lines().map(str::trim).filter(|line| !line.starts_with("(uuid ")).map(str::to_string).collect()
}

fn differing_key(before: &[String], after: &[String]) -> Option<String> {
    let at = (0..before.len().max(after.len())).find(|&at| before.get(at) != after.get(at))?;
    let lines = if at < after.len() { after } else { before };
    let head = lines[..=at].iter().rev().find_map(|line| line.strip_prefix('('))?;
    head.split([' ', ')']).next().map(str::to_string)
}

#[derive(Default)]
struct Parts {
    properties: Vec<Property>,
    before: Vec<Kiid>,
    after: Vec<Kiid>,
    before_area: Option<Box2I>,
    after_area: Option<Box2I>,
    whole: bool,
}

impl Parts {
    fn add(&mut self, property: Property) {
        self.properties.push(property);
    }

    fn whole_part(&mut self, name: &str, before: impl Into<String>, after: impl Into<String>) {
        let (before, after) = (before.into(), after.into());
        if before != after {
            self.add(Property::new(name, before, after));
            self.whole = true;
        }
    }

    fn child(&mut self, before: Option<(Kiid, Option<Box2I>)>, after: Option<(Kiid, Option<Box2I>)>) {
        if let Some((id, area)) = before {
            self.before.push(id);
            self.before_area = joined(self.before_area, area);
        }
        if let Some((id, area)) = after {
            self.after.push(id);
            self.after_area = joined(self.after_area, area);
        }
    }
}

fn compare_identity(was: &Footprint, is: &Footprint, parts: &mut Parts) {
    parts.whole_part("reference", was.reference(), is.reference());
    parts.whole_part("value", was.value(), is.value());
    parts.whole_part("footprint", was.fpid.format(), is.fpid.format());
    if was.locked != is.locked {
        parts.add(locked(is.locked));
        parts.whole = true;
    }
    let flag = |footprint: &Footprint, bit: i32| footprint.attributes & bit != 0;
    for (bit, on, off) in [
        (FP_DNP, "marked do not populate", "populated again"),
        (FP_EXCLUDE_FROM_BOM, "excluded from BOM", "included in BOM"),
        (FP_EXCLUDE_FROM_POS_FILES, "excluded from position files", "included in position files"),
        (FP_BOARD_ONLY, "marked board only", "no longer board only"),
    ] {
        if flag(was, bit) != flag(is, bit) {
            parts.add(Property::new(if flag(is, bit) { on } else { off }, "", ""));
            parts.whole = true;
        }
    }
    let mount = |footprint: &Footprint| {
        if flag(footprint, FP_SMD) {
            "SMD"
        } else if flag(footprint, FP_THROUGH_HOLE) {
            "through hole"
        } else {
            "unspecified"
        }
    };
    parts.whole_part("mounting type", mount(was), mount(is));
    if was.path != is.path || was.sheetfile != is.sheetfile {
        parts.whole_part("schematic link", format!("{}{}", was.sheetfile, was.path), format!("{}{}", is.sheetfile, is.path));
    }
    let models = |footprint: &Footprint| footprint.models.iter().map(|model| model.filename.rsplit(['/', '\\']).next().unwrap_or_default().to_string()).collect::<Vec<_>>().join(", ");
    if was.models != is.models {
        let (a, b) = (models(was), models(is));
        parts.add(if a == b { Property::new("3D model placement", "", "") } else { Property::new("3D model", a, b) });
        parts.whole = true;
    }
    parts.whole_part("clearance", inherited(was.clearance), inherited(is.clearance));
    parts.whole_part("solder mask margin", inherited(was.solder_mask_margin), inherited(is.solder_mask_margin));
    parts.whole_part("solder paste margin", inherited(was.solder_paste_margin), inherited(is.solder_paste_margin));
    parts.whole_part("solder paste ratio", ratio(was.solder_paste_margin_ratio), ratio(is.solder_paste_margin_ratio));
    parts.whole_part("zone connection", zone_connection(was.zone_connection), zone_connection(is.zone_connection));
    parts.whole_part("library description", was.lib_description.clone(), is.lib_description.clone());
    parts.whole_part("keywords", was.keywords.clone(), is.keywords.clone());
    parts.whole_part("footprint filters", was.filters.clone(), is.filters.clone());
    parts.whole_part("sheet name", was.sheetname.clone(), is.sheetname.clone());
    let groups = |footprint: &Footprint| footprint.net_tie_pad_groups.join("; ");
    parts.whole_part("net tie groups", groups(was), groups(is));
    let jumpers = |footprint: &Footprint| footprint.jumper_pad_groups.iter().map(|group| group.iter().cloned().collect::<Vec<_>>().join(", ")).collect::<Vec<_>>().join("; ");
    parts.whole_part("jumper pad groups", jumpers(was), jumpers(is));
    parts.whole_part("component classes", was.component_classes.join(", "), is.component_classes.join(", "));
    for (name, differs) in [
        ("duplicate pad numbers as jumpers", was.duplicate_pad_numbers_are_jumpers != is.duplicate_pad_numbers_are_jumpers),
        ("missing courtyard allowance", was.allow_missing_courtyard != is.allow_missing_courtyard),
        ("solder mask bridge allowance", was.allow_solder_mask_bridges != is.allow_solder_mask_bridges),
        ("autoplace flag", was.placed != is.placed),
        ("units", was.units != is.units),
        ("embedded fonts", was.embedded_fonts != is.embedded_fonts),
        ("embedded files", was.embedded_files != is.embedded_files),
        ("file comments", was.initial_comments != is.initial_comments),
    ] {
        if differs {
            parts.add(Property::new(name, "", ""));
            parts.whole = true;
        }
    }
}

fn net_or_none(name: &str) -> &str {
    if name.is_empty() { "no net" } else { name }
}

fn partner<'a>(old: &[(&'a Pad, &'a Pad)], pad: &Pad) -> Option<usize> {
    let numbered = !pad.number.is_empty();
    old.iter()
        .position(|(a, _)| a.uuid == pad.uuid)
        .or_else(|| old.iter().position(|(a, placed)| a.number == pad.number && near(placed.pos, pad.pos)))
        .or_else(|| old.iter().position(|(a, _)| numbered && a.number == pad.number))
}

fn compare_pads(boards: &Boards, aligned: &Aligned, was: &Footprint, is: &Footprint, parts: &mut Parts) {
    let max_error = boards.after.design.max_error;
    let mut old: Vec<(&Pad, &Pad)> = was.pads.iter().zip(&aligned.footprint.pads).collect();
    let mut added = Vec::new();
    for pad in &is.pads {
        let Some(at) = partner(&old, pad) else {
            added.push(pad);
            continue;
        };
        let (original, placed) = old.remove(at);
        let label = pad_label(pad);
        let mut found = Vec::new();
        let (a, b) = (boards.nets.name_in_after(original.net), boards.after.net_name(pad.net));
        if a != b {
            found.push(Property::new(format!("{label} net"), net_or_none(boards.before.net_name(original.net)), net_or_none(b)));
        }
        if original.number != pad.number {
            found.push(Property::new("pad number", original.number.clone(), pad.number.clone()));
        }
        if !near(placed.pos, pad.pos) {
            found.push(Property::new(format!("{label} moved inside the footprint by"), "", length((pad.pos - placed.pos).euclidean_norm())));
        } else if turned(placed.padstack.orientation.degrees(), pad.padstack.orientation.degrees(), 180.0) {
            found.push(Property::new(format!("{label} rotated inside the footprint"), "", ""));
        }
        found.extend(pad_properties(boards, aligned.flipped, original, placed, pad));
        if !found.is_empty() {
            parts.properties.extend(found);
            parts.child(Some((original.uuid, Some(pad_bbox(original, max_error)))), Some((pad.uuid, Some(pad_bbox(pad, max_error)))));
        }
    }
    for pad in added {
        parts.add(Property::new(format!("{} added", pad_label(pad)), "", ""));
        parts.child(None, Some((pad.uuid, Some(pad_bbox(pad, max_error)))));
    }
    for (pad, _) in old {
        parts.add(Property::new(format!("{} removed", pad_label(pad)), "", ""));
        parts.child(Some((pad.uuid, Some(pad_bbox(pad, max_error)))), None);
    }
}

fn text_differences(boards: &Boards, aligned: &Aligned, original: &Text, placed: &Text, now: &Text) -> Vec<(String, String, String)> {
    let mut found = Vec::new();
    let (a, b) = (&original.base, &now.base);
    if a.visible != b.visible {
        let word = |visible: bool| if visible { "shown" } else { "hidden" };
        found.push(("visibility".to_string(), word(a.visible).to_string(), word(b.visible).to_string()));
    }
    if !a.visible && !b.visible {
        return found;
    }
    if !near(placed.base.pos, b.pos) {
        found.push(("moved by".to_string(), String::new(), length((b.pos - placed.base.pos).euclidean_norm())));
    }
    if turned(placed.base.angle.degrees(), b.angle.degrees(), if b.keep_upright { 180.0 } else { 360.0 }) {
        found.push(("angle".to_string(), degrees(a.angle.degrees()), degrees(b.angle.degrees())));
    }
    if a.size != b.size || a.stroke_width != b.stroke_width {
        let size = |text: &Text| format!("{} / {}", length(text.base.size.y).trim_end_matches(" mm"), length(text.base.stroke_width));
        found.push(("size".to_string(), size(original), size(now)));
    }
    if !aligned.flipped && original.layer != now.layer {
        found.push(("layer".to_string(), layer_name(boards.before, original.layer), layer_name(boards.after, now.layer)));
    }
    if a.font_name != b.font_name || a.bold != b.bold || a.italic != b.italic || original.knockout != now.knockout {
        found.push(("style".to_string(), String::new(), String::new()));
    }
    if aligned.pure_shift && (a.h_align != b.h_align || a.v_align != b.v_align) {
        found.push(("justification".to_string(), String::new(), String::new()));
    }
    found
}

fn compare_fields(boards: &Boards, aligned: &Aligned, was: &Footprint, is: &Footprint, parts: &mut Parts) {
    let mut old: Vec<(usize, String)> = was.fields.iter().enumerate().map(|(at, field)| (at, field.name())).collect();
    for field in &is.fields {
        let name = field.name();
        let area = |board: &Board, footprint: &Footprint, text: &Text| text.base.visible.then(|| text_bbox(board, Some(footprint), text));
        let Some(at) = old.iter().position(|(_, known)| *known == name) else {
            parts.add(Property::new(format!("field {name} added"), "", field.text.base.text.clone()));
            parts.child(None, Some((field.text.uuid, area(boards.after, is, &field.text))));
            parts.whole = true;
            continue;
        };
        let (index, _) = old.remove(at);
        let original = &was.fields[index];
        let placed = &aligned.footprint.fields[index];
        let standard = matches!(field.id, FieldId::Reference | FieldId::Value);
        if !standard && original.text.base.text != field.text.base.text {
            parts.add(Property::new(format!("field {name}"), original.text.base.text.clone(), field.text.base.text.clone()));
            parts.whole = true;
        }
        let found = text_differences(boards, aligned, &original.text, &placed.text, &field.text);
        if !found.is_empty() {
            for (what, before, after) in found {
                parts.add(Property::new(format!("{} text {what}", name.to_lowercase()), before, after));
            }
            parts.child(Some((original.text.uuid, area(boards.before, was, &original.text))), Some((field.text.uuid, area(boards.after, is, &field.text))));
        }
    }
    for (at, name) in old {
        parts.add(Property::new(format!("field {name} removed"), was.fields[at].text.base.text.clone(), ""));
        parts.whole = true;
    }
}

fn same_drawing(aligned: &Aligned, placed: &Drawing, now: &Drawing) -> bool {
    if !aligned.flipped && placed.layer() != now.layer() {
        return false;
    }
    match (placed, now) {
        (Drawing::Shape(a), Drawing::Shape(b)) => {
            let polys = |shape: &crate::pcb::shape::Shape| shape.base.poly.iter().flatten().flat_map(|chain| chain.points.clone()).collect::<Vec<_>>();
            let (x, y) = (polys(a), polys(b));
            let ends = |from: &crate::pcb::shape::Shape, to: &crate::pcb::shape::Shape| near(from.base.start, to.base.start) && near(from.base.end, to.base.end);
            let swapped = aligned.flipped && near(a.base.start, b.base.end) && near(a.base.end, b.base.start);
            a.base.shape == b.base.shape
                && a.base.stroke.width == b.base.stroke.width
                && a.base.fill == b.base.fill
                && (ends(a, b) || swapped || (!aligned.pure_shift && a.base.shape == crate::pcb::shape::ShapeType::Rectangle && Box2I::by_corners(a.base.start, a.base.end) == Box2I::by_corners(b.base.start, b.base.end)))
                && x.len() == y.len()
                && x.iter().zip(&y).all(|(&p, &q)| near(p, q))
        }
        (Drawing::Text(a), Drawing::Text(b)) => a.base.text == b.base.text && a.base.visible == b.base.visible && near(a.base.pos, b.base.pos) && a.base.size == b.base.size,
        _ if aligned.pure_shift => placed == now,
        _ => placed.kicad_type() == now.kicad_type(),
    }
}

fn compare_drawings(boards: &Boards, aligned: &Aligned, was: &Footprint, is: &Footprint, parts: &mut Parts) {
    let pairs = paired(
        was.drawings.iter().zip(&aligned.footprint.drawings).collect(),
        is.drawings.iter().map(|drawing| (drawing, drawing)).collect(),
        |(drawing, _): (&Drawing, &Drawing)| drawing.uuid(),
        |(drawing, _): (&Drawing, &Drawing)| drawing.kicad_type(),
        |(drawing, _): (&Drawing, &Drawing)| drawing.kicad_type(),
        |(_, placed), (now, _)| same_drawing(aligned, &anonymous_drawing(placed), &anonymous_drawing(now)),
    );
    let mut changed = 0usize;
    for ((original, placed), (drawing, _)) in pairs.both {
        if !same_drawing(aligned, &anonymous_drawing(placed), &anonymous_drawing(drawing)) {
            changed += 1;
            parts.child(Some((original.uuid(), drawing_bbox(boards.before, Some(was), original))), Some((drawing.uuid(), drawing_bbox(boards.after, Some(is), drawing))));
        }
    }
    for (drawing, _) in &pairs.added {
        parts.child(None, Some((drawing.uuid(), drawing_bbox(boards.after, Some(is), drawing))));
    }
    for (original, _) in &pairs.removed {
        parts.child(Some((original.uuid(), drawing_bbox(boards.before, Some(was), original))), None);
    }
    let counted = [(changed, "changed"), (pairs.added.len(), "added"), (pairs.removed.len(), "removed")];
    let words: Vec<String> = counted.iter().filter(|(n, _)| *n > 0).map(|(n, word)| format!("{n} {word}")).collect();
    if !words.is_empty() {
        parts.add(Property::new("graphics", "", words.join(", ")));
    }
}

fn compare_rest(boards: &Boards, aligned: &Aligned, was: &Footprint, is: &Footprint, parts: &mut Parts) {
    let outlines = |footprint: &Footprint| footprint.zones.iter().flat_map(|zone| zone.outline.iter().flat_map(|chain| chain.points.clone())).collect::<Vec<_>>();
    let (a, b) = (outlines(&aligned.footprint), outlines(is));
    let reshaped = was.zones.len() != is.zones.len() || a.len() != b.len() || !a.iter().zip(&b).all(|(&p, &q)| near(p, q));
    let settings = |placed: &Zone, now: &Zone| {
        let mut copy = placed.clone();
        copy.uuid = now.uuid;
        copy.net = now.net;
        copy.outline.clone_from(&now.outline);
        copy.fills.clone_from(&now.fills);
        copy.is_filled = now.is_filled;
        copy.layers = now.layers;
        copy == *now
    };
    if reshaped {
        parts.add(Property::new("footprint zones", "", ""));
        parts.whole = true;
    } else if !aligned.footprint.zones.iter().zip(&is.zones).all(|(placed, now)| settings(placed, now)) {
        parts.add(Property::new("footprint zone settings", "", ""));
        parts.whole = true;
    }
    let points = |footprint: &Footprint| footprint.points.iter().map(|point| (point.pos, point.size)).collect::<Vec<_>>();
    let (a, b) = (points(&aligned.footprint), points(is));
    if a.len() != b.len() || !a.iter().all(|&(p, size)| b.iter().any(|&(q, other)| near(p, q) && size == other)) {
        parts.add(Property::new("snap points", "", ""));
        parts.whole = true;
    }
    let groups = |footprint: &Footprint| footprint.groups.iter().map(|group| format!("{} ({})", group.name, group.members.len())).collect::<std::collections::BTreeSet<_>>();
    if groups(was) != groups(is) {
        parts.add(Property::new("groups", "", ""));
        parts.whole = true;
    }
    let sides = |footprint: &Footprint| (footprint.private_layers, footprint.stackup_layers, footprint.stackup_mode);
    if sides(&aligned.footprint) != sides(is) {
        let words = |board: &Board, footprint: &Footprint| layer_names(board, footprint.private_layers);
        let (a, b) = (words(boards.after, &aligned.footprint), words(boards.after, is));
        parts.add(if a == b { Property::new("footprint stackup", "", "") } else { Property::new("private layers", a, b) });
        parts.whole = true;
    }
    if was.variants != is.variants {
        parts.add(Property::new("variants", "", ""));
        parts.whole = true;
    }
}
