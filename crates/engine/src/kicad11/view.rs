use std::collections::{HashMap, HashSet};
use std::ops::Range;

use crate::geom::V2;
use crate::geom::eda_angle::EdaAngle;
use crate::geom::trigo::rotate_point;
use crate::pcb::units::format_internal_units;
use crate::sexpr::{self, FormatMode, List, Node, ParseError, ParseErrorKind};

use super::scaled::{self, Scale};
use super::untouched::Untouched;
use super::{header_version, SEXPR_BOARD_FILE_VERSION_11, SEXPR_SCHEMATIC_FILE_VERSION_11, SEXPR_SYMBOL_LIB_FILE_VERSION_11, ViewError};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Kind {
    Board,
    Footprint,
    Schematic,
    SymbolLib,
}

impl Kind {
    pub(super) fn versions(self) -> (i32, i32) {
        match self {
            Kind::Board | Kind::Footprint => (crate::pcb::board::SEXPR_BOARD_FILE_VERSION, SEXPR_BOARD_FILE_VERSION_11),
            Kind::Schematic => (crate::sch::SEXPR_SCHEMATIC_FILE_VERSION, SEXPR_SCHEMATIC_FILE_VERSION_11),
            Kind::SymbolLib => (crate::sch::SEXPR_SYMBOL_LIB_FILE_VERSION, SEXPR_SYMBOL_LIB_FILE_VERSION_11),
        }
    }

    fn has_footprint_transforms(self) -> bool {
        matches!(self, Kind::Board | Kind::Footprint)
    }
}

pub(super) fn is_hidden(kind: Kind, parent: &str, child: &List) -> bool {
    let name = child.name();
    if name == "custom_property" || matches!(name, "start_shape" | "end_shape") && !draws_line_endings(kind, parent) {
        return true;
    }
    match kind {
        Kind::Board | Kind::Footprint => match name {
            "constraint" => matches!(parent, "kicad_pcb" | "footprint"),
            "drill_chart" | "drill_map" | "stackup_table" | "grid_item" | "net_chains" => parent == "kicad_pcb",
            "link" => parent == "placement",
            "gr_ellipse" | "gr_ellipse_arc" => parent == "primitives",
            "drill_symbol_profile" => parent == "setup",
            "height" => parent == "footprint",
            "sim_electrical_type" => parent == "pad",
            "spec_frequency" | "dielectric_model" => parent == "layer",
            "generated" => child.child("type").and_then(|list| list.atom(0)).is_some_and(|atom| atom.raw != "tuning_pattern"),
            _ => false,
        },
        Kind::Schematic | Kind::SymbolLib => match name {
            "locked" => true,
            "net_chain" => parent == "kicad_sch",
            "pin_maps" | "associated_footprints" => parent == "symbol",
            "passthrough" => parent == "symbol",
            "symbol_override" => parent == "variant",
            "instances" => parent == "rule_area",
            "number_display" | "stack_icon_on_name" => parent == "pin",
            _ => false,
        },
    }
}

fn draws_line_endings(kind: Kind, parent: &str) -> bool {
    match kind {
        Kind::Board | Kind::Footprint => matches!(parent, "gr_line" | "gr_arc" | "gr_curve" | "gr_poly" | "gr_ellipse_arc" | "fp_line" | "fp_arc" | "fp_curve" | "fp_poly" | "fp_ellipse_arc"),
        Kind::Schematic | Kind::SymbolLib => matches!(parent, "polyline" | "arc" | "bezier" | "ellipse_arc"),
    }
}

pub(super) fn tree(source: &str) -> Result<List<'_>, ParseError> {
    let partial = sexpr::parse_partial(source)?;
    match partial.error {
        Some(error) if error.kind != ParseErrorKind::TrailingContent => Err(error),
        _ => Ok(partial.root),
    }
}

pub(super) fn known_chain(chain: &List) -> bool {
    chain.name() == "net_chain" && chain.child("name").and_then(|name| name.atom(0)).is_some() && chain.children().all(|field| match field.name() {
        "name" | "terminal_pad" => field.atom(0).is_some(),
        "members" => field.children().all(|member| member.name() == "net" && member.atom(0).is_some()),
        _ => false,
    })
}

pub(super) fn net_chains(root: &List) -> std::collections::BTreeMap<String, String> {
    let mut by_net = std::collections::BTreeMap::new();
    for chain in root.child("net_chains").into_iter().flat_map(|list| list.children()).filter(|entry| entry.name() == "net_chain") {
        let Some(name) = chain.child("name").and_then(|name| name.atom(0)).map(|atom| atom.text()) else { continue };
        let Some(members) = chain.child("members") else { continue };
        for net in members.children().filter(|item| item.name() == "net").filter_map(|item| item.atom(0)) {
            by_net.insert(net.text().into_owned(), name.to_string());
        }
    }
    by_net
}

pub(super) fn apply(source: &str, mut edits: Vec<(Range<usize>, String)>) -> String {
    edits.sort_by_key(|(span, _)| span.start);
    let mut out = String::with_capacity(source.len());
    let mut done = 0;
    for (span, text) in edits {
        out.push_str(&source[done..span.start]);
        out.push_str(&text);
        done = span.end;
    }
    out.push_str(&source[done..]);
    out
}

pub(super) fn footprints<'a, 's>(root: &'a List<'s>) -> Vec<&'a List<'s>> {
    if root.name() == "footprint" {
        return vec![root];
    }
    root.children().filter(|child| child.name() == "footprint").collect()
}

fn atom_text<'s>(list: &List<'s>, child: &str, index: usize) -> Option<&'s str> {
    list.child(child)?.atom(index).map(|atom| atom.raw)
}

const FIRST_FP_AFFINE_TRANSFORM: i32 = 20260616;

#[derive(Clone, Copy)]
struct Placement {
    at: V2,
    degrees: f64,
}

impl Placement {
    fn of(position: &List, angle: Option<&str>) -> Placement {
        Placement { at: coordinates(position).unwrap_or_default(), degrees: angle.and_then(|angle| angle.parse().ok()).unwrap_or(0.0) }
    }

    fn to_board(self, mut point: V2) -> V2 {
        rotate_point(&mut point, EdaAngle::degrees(self.degrees));
        point + self.at
    }

    fn to_footprint(self, point: V2) -> V2 {
        let mut point = point - self.at;
        rotate_point(&mut point, EdaAngle::degrees(-self.degrees));
        point
    }
}

pub(super) fn coordinates(list: &List) -> Option<V2> {
    let value = |index: usize| list.atom(index).and_then(|atom| atom.f64()).map(|mm| (mm * 1e6).round() as i32);
    Some(V2::new(value(0)?, value(1)?))
}

// Forced by KiCad: since format 20260616 a footprint's zone outlines and points are stored relative to the footprint; KiCad 10 stores them in board coordinates.
fn framed_points<'a, 's>(footprint: &'a List<'s>) -> Vec<&'a List<'s>> {
    fn outline<'a, 's>(list: &'a List<'s>, found: &mut Vec<&'a List<'s>>) {
        for child in list.children() {
            if matches!(child.name(), "xy" | "start" | "mid" | "end") {
                found.push(child);
            } else {
                outline(child, found);
            }
        }
    }
    let mut found = Vec::new();
    for child in footprint.children() {
        match child.name() {
            "zone" => child.children().filter(|list| list.name() == "polygon").for_each(|polygon| outline(polygon, &mut found)),
            "point" => found.extend(child.child("at")),
            _ => {}
        }
    }
    found
}

fn move_point(list: &List, text: [String; 2], edits: &mut Vec<(Range<usize>, String)>) {
    for (index, value) in text.into_iter().enumerate() {
        if let Some(atom) = list.atom(index) {
            edits.push((atom.span(), value));
        }
    }
}

fn formatted(point: V2) -> [String; 2] {
    [format_internal_units(point.x), format_internal_units(point.y)]
}

pub(super) fn scaled_footprints(root: &List) -> Vec<String> {
    footprints(root).into_iter().filter(|footprint| Scale::of(footprint).is_some()).filter_map(|footprint| Some(footprint.child("uuid")?.atom(0)?.text().into_owned())).collect()
}

pub(super) fn rename(source: &str, kind: Kind) -> Result<String, ViewError> {
    if !kind.has_footprint_transforms() {
        return Ok(source.to_owned());
    }
    let root = tree(source)?;
    let mut edits = Vec::new();
    for footprint in footprints(&root) {
        let Some(transform) = footprint.child("transform") else { continue };
        let scale = Scale::of(footprint);
        let x = atom_text(transform, "translate", 0).unwrap_or("0");
        let y = atom_text(transform, "translate", 1).unwrap_or("0");
        let angle = atom_text(transform, "rotate", 0).filter(|angle| *angle != "0").map(|angle| format!(" {angle}"));
        edits.push((transform.span.clone(), format!("(at {x} {y}{})", angle.unwrap_or_default())));
        if let Some(scale) = scale {
            let degrees = atom_text(transform, "rotate", 0).and_then(|angle| angle.parse().ok()).unwrap_or(0.0);
            for child in footprint.children().filter(|child| !matches!(child.name(), "zone" | "point")) {
                scaled::scale_child(child, scale, degrees, &mut edits)?;
            }
        }
        if let Some(position) = transform.child("translate") {
            let placement = Placement::of(position, atom_text(transform, "rotate", 0));
            for point in framed_points(footprint) {
                if let Some(local) = coordinates(point) {
                    let local = scale.map_or(local, |scale| scale.point(local));
                    move_point(point, formatted(placement.to_board(local)), &mut edits);
                }
            }
        }
    }
    Ok(apply(source, edits))
}

pub(super) fn hide(renamed: &str, kind: Kind, ten: i32) -> Result<String, ViewError> {
    let root = tree(renamed)?;
    let mut edits = Vec::new();
    collect_hidden(kind, &root, &mut edits);
    if let Some(version) = root.child("version").and_then(|list| list.atom(0)) {
        edits.push((version.span(), ten.to_string()));
    }
    Ok(apply(renamed, edits))
}

fn collect_hidden(kind: Kind, list: &List, edits: &mut Vec<(Range<usize>, String)>) {
    for node in &list.items {
        match node {
            Node::List(child) if is_hidden(kind, list.name(), child) => edits.push((child.span.clone(), String::new())),
            Node::List(child) => collect_hidden(kind, child, edits),
            Node::Atom(atom) if list.name() == "attr" && atom.raw == "exclude_from_sim" && kind.has_footprint_transforms() => {
                edits.push((atom.span(), String::new()));
            }
            Node::Atom(atom) if list.name() == "pad" && atom.raw == "non_component" => edits.push((atom.span(), "connect".to_owned())),
            Node::Atom(_) => {}
        }
    }
}

pub(super) fn restore(merged: &str, original: &str, kind: Kind, mode: FormatMode) -> Result<String, ViewError> {
    if !kind.has_footprint_transforms() {
        return Ok(merged.to_owned());
    }
    let before = tree(original)?;
    let transformed = footprints(&before).iter().any(|footprint| footprint.child("transform").is_some());
    let relative = header_version(original).is_some_and(|version| version >= FIRST_FP_AFFINE_TRANSFORM);
    if !transformed && !(relative && kind == Kind::Board) {
        return Ok(merged.to_owned());
    }
    let renamed_before: HashSet<&str> = footprints(&before)
        .iter()
        .filter(|footprint| footprint.child("transform").is_none())
        .filter_map(|footprint| atom_text(footprint, "uuid", 0))
        .collect();
    let stored: HashMap<&str, Vec<(V2, [&str; 2])>> = footprints(&before)
        .iter()
        .filter_map(|footprint| {
            let points = framed_points(footprint).into_iter().filter_map(|point| Some((coordinates(point)?, [point.atom(0)?.raw, point.atom(1)?.raw]))).collect();
            Some((atom_text(footprint, "uuid", 0)?, points))
        })
        .collect();
    let scaled = Untouched::of(original, &before, kind)?;
    let root = sexpr::parse(merged)?;
    let mut edits = Vec::new();
    for footprint in footprints(&root) {
        let uuid = atom_text(footprint, "uuid", 0);
        if uuid.is_some_and(|uuid| renamed_before.contains(uuid)) {
            continue;
        }
        let Some(at) = footprint.child("at") else { continue };
        let arg = |index: usize| at.atom(index).map_or("0", |atom| atom.raw);
        let degrees = arg(2).parse().unwrap_or(0.0);
        let own = uuid.and_then(|uuid| scaled.footprints.get(uuid)).and_then(|own| Some((own, own.unscaled(merged, footprint, degrees)?)));
        let [sx, sy] = own.as_ref().map_or(["1", "1"], |(own, _)| own.raw);
        edits.push((at.span.clone(), format!("(transform (translate {} {}) (rotate {}) (scale {sx} {sy}))", arg(0), arg(1), arg(2))));
        let own = own.map(|(own, unscaled)| {
            edits.extend(unscaled);
            own
        });
        let placement = Placement::of(at, Some(arg(2)));
        let kept = uuid.and_then(|uuid| stored.get(uuid));
        for point in framed_points(footprint) {
            let Some(board) = coordinates(point) else { continue };
            let local = placement.to_footprint(board);
            let local = own.map_or(local, |own| own.scale.inverted().point(local));
            let near = |&&(was, _): &&(V2, [&str; 2])| (was.x - local.x).abs() <= 2 && (was.y - local.y).abs() <= 2;
            let text = kept.and_then(|kept| kept.iter().find(near)).map_or_else(|| formatted(local), |(_, raw)| raw.map(str::to_owned));
            move_point(point, text, &mut edits);
        }
    }
    Ok(sexpr::prettify(&apply(merged, edits), mode))
}
