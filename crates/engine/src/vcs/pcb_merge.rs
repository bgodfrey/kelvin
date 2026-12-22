// Port of KiCad 10.0.8 pcbnew/git/kigit_pcb_merge.cpp, with the `operator==` of the board items that it compares
// (pcbnew/pcb_track.cpp, pcb_shape.cpp, pcb_text.cpp, pcb_textbox.cpp, pcb_tablecell.cpp, pcb_table.cpp, pcb_target.cpp,
// pcb_reference_image.cpp, pcb_dimension.cpp, pcb_barcode.cpp, pcb_field.cpp, pcb_group.cpp, pcb_point.cpp, pad.cpp,
// footprint.cpp, zone.cpp, common/eda_shape.cpp, common/eda_text.cpp, common/font/text_attributes.cpp).
//
// KiCad compares the sets of items by UUID and classifies the items that changed. KiCad's code leaves the items to
// the caller: it only fills three sets, and nothing in KiCad 10.0.8 merges the boards.

use std::collections::BTreeSet;

use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::dimension::{Dimension, DimensionKind};
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::pad::Pad;
use crate::pcb::shape::{poly_set_total_vertices, Shape, EdaShape};
use crate::pcb::table::{Table, TableCell};
use crate::pcb::text::{EdaText, Field, Text};
use crate::pcb::textbox::TextBox;
use crate::pcb::track::BoardTrack;
use crate::pcb::zone::Zone;

use super::{Repo, VcsError};

#[derive(Clone, Copy)]
enum Item<'a> {
    Track(&'a BoardTrack),
    Zone(&'a Zone),
    Generator(&'a crate::pcb::generator::Generator),
    Footprint(&'a Footprint),
    Drawing(&'a Drawing),
    Group(&'a crate::pcb::group::Group),
    Point(&'a crate::pcb::point::Point),
}

impl Item<'_> {
    fn uuid(&self) -> Kiid {
        match self {
            Item::Track(track) => track.uuid(),
            Item::Zone(zone) => zone.uuid,
            Item::Generator(generator) => generator.uuid,
            Item::Footprint(footprint) => footprint.uuid,
            Item::Drawing(drawing) => drawing.uuid(),
            Item::Group(group) => group.uuid,
            Item::Point(point) => point.uuid,
        }
    }
}

fn item_set(board: &Board) -> Vec<Item<'_>> {
    let mut items: Vec<Item> = Vec::new();
    items.extend(board.tracks.iter().map(Item::Track));
    items.extend(board.zones.iter().map(|zone| Item::Zone(zone)));
    items.extend(board.generators.iter().map(Item::Generator));
    items.extend(board.footprints.iter().map(|footprint| Item::Footprint(footprint)));
    items.extend(board.drawings.iter().map(Item::Drawing));
    items.extend(board.groups.iter().map(Item::Group));
    items.extend(board.points.iter().map(Item::Point));
    items.sort_by_key(Item::uuid);
    items
}

fn text_equal(a: &EdaText, b: &EdaText) -> bool {
    a.font_name == b.font_name
        && a.size == b.size
        && a.stroke_width == b.stroke_width
        && a.angle == b.angle
        && a.line_spacing == b.line_spacing
        && a.h_align == b.h_align
        && a.v_align == b.v_align
        && a.italic == b.italic
        && a.bold == b.bold
        && a.color == b.color
        && a.mirrored == b.mirrored
        && a.multiline == b.multiline
        && a.keep_upright == b.keep_upright
        && a.pos == b.pos
        && a.text == b.text
}

fn eda_shape_equal(a: &EdaShape, b: &EdaShape) -> bool {
    a.shape == b.shape
        && a.fill == b.fill
        && a.stroke.width == b.stroke.width
        && a.stroke.style == b.stroke.style
        && a.fill_color == b.fill_color
        && a.start == b.start
        && a.end == b.end
        && a.arc_center == b.arc_center
        && a.bezier_c1 == b.bezier_c1
        && a.bezier_c2 == b.bezier_c2
        && poly_set_total_vertices(&a.poly) <= poly_set_total_vertices(&b.poly)
        && a.poly.iter().flatten().flat_map(|chain| &chain.points).zip(b.poly.iter().flatten().flat_map(|chain| &chain.points)).all(|(x, y)| x == y)
}

fn shape_equal(a: &Shape, b: &Shape) -> bool {
    a.layer == b.layer
        && a.locked == b.locked
        && a.net == b.net
        && a.has_solder_mask == b.has_solder_mask
        && a.local_solder_mask_margin == b.local_solder_mask_margin
        && eda_shape_equal(&a.base, &b.base)
}

fn track_equal(a: &BoardTrack, b: &BoardTrack) -> bool {
    match (a, b) {
        (BoardTrack::Track(x), BoardTrack::Track(y)) => {
            x.mid.is_some() == y.mid.is_some()
                && x.start == y.start
                && x.end == y.end
                && x.mid == y.mid
                && x.layer == y.layer
                && x.width == y.width
                && x.has_solder_mask == y.has_solder_mask
                && x.local_solder_mask_margin == y.local_solder_mask_margin
        }
        (BoardTrack::Via(x), BoardTrack::Via(y)) => {
            x.pos == y.pos
                && a.layer() == b.layer()
                && x.padstack == y.padstack
                && x.via_type == y.via_type
                && x.zone_layer_overrides == y.zone_layer_overrides
        }
        _ => false,
    }
}

fn textbox_equal(a: &TextBox, b: &TextBox) -> bool {
    a.border_enabled == b.border_enabled && text_equal(&a.text, &b.text)
}

fn cell_equal(a: &TableCell, b: &TableCell) -> bool {
    a.col_span == b.col_span && a.row_span == b.row_span && textbox_equal(&a.textbox, &b.textbox)
}

fn table_equal(a: &Table, b: &Table) -> bool {
    a.cells.len() == b.cells.len()
        && a.stroke_external == b.stroke_external
        && a.stroke_header_separator == b.stroke_header_separator
        && a.border_stroke == b.border_stroke
        && a.stroke_rows == b.stroke_rows
        && a.stroke_columns == b.stroke_columns
        && a.separators_stroke == b.separators_stroke
        && a.col_widths == b.col_widths
        && a.row_heights == b.row_heights
        && a.cells.iter().zip(&b.cells).all(|(x, y)| cell_equal(x, y))
}

fn measured_value(dimension: &Dimension) -> i32 {
    match dimension.kind {
        DimensionKind::Aligned { .. } | DimensionKind::Radial { .. } => (dimension.end - dimension.start).euclidean_norm(),
        DimensionKind::Orthogonal { vertical, .. } => {
            if vertical { (dimension.end.y - dimension.start.y).abs() } else { (dimension.end.x - dimension.start.x).abs() }
        }
        DimensionKind::Leader { .. } | DimensionKind::Center => 0,
    }
}

fn dimension_equal(a: &Dimension, b: &Dimension) -> bool {
    a.kicad_type() == b.kicad_type()
        && a.text_position == b.text_position
        && a.keep_text_aligned == b.keep_text_aligned
        && a.units == b.units
        && a.auto_units == b.auto_units
        && a.units_format == b.units_format
        && a.precision == b.precision
        && a.suppress_zeroes == b.suppress_zeroes
        && a.line_thickness == b.line_thickness
        && a.arrow_length == b.arrow_length
        && a.extension_offset == b.extension_offset
        && measured_value(a) == measured_value(b)
        && text_equal(&a.text.base, &b.text.base)
}

fn text_item_equal(a: &Text, b: &Text) -> bool {
    text_equal(&a.base, &b.base)
}

fn drawing_equal(a: &Drawing, b: &Drawing) -> bool {
    match (a, b) {
        (Drawing::Shape(x), Drawing::Shape(y)) => shape_equal(x, y),
        (Drawing::Text(x), Drawing::Text(y)) => text_item_equal(x, y),
        (Drawing::Dimension(x), Drawing::Dimension(y)) => dimension_equal(x, y),
        (Drawing::Target(x), Drawing::Target(y)) => x.is_x == y.is_x && x.size == y.size && x.width == y.width && x.layer == y.layer && x.pos == y.pos,
        (Drawing::TextBox(x), Drawing::TextBox(y)) => textbox_equal(x, y),
        (Drawing::ReferenceImage(x), Drawing::ReferenceImage(y)) => {
            x.layer == y.layer && x.pos == y.pos && x.transform_origin_offset == y.transform_origin_offset && x.scale == y.scale && x.data == y.data
        }
        (Drawing::Table(x), Drawing::Table(y)) => table_equal(x, y),
        (Drawing::Barcode(x), Drawing::Barcode(y)) => {
            x.text == y.text && x.width == y.width && x.height == y.height && x.text_size == y.text_size && x.pos == y.pos && x.kind == y.kind
        }
        _ => false,
    }
}

fn pad_equal(a: &Pad, b: &Pad) -> bool {
    a.padstack == b.padstack && a.pos == b.pos && a.attribute == b.attribute
}

fn field_equal(a: &Field, b: &Field) -> bool {
    a.is_mandatory() == b.is_mandatory()
        && if a.is_mandatory() { a.id == b.id } else { a.ordinal == b.ordinal }
        && a.name == b.name
        && text_equal(&a.text.base, &b.text.base)
}

fn fields_by_ordinal(footprint: &Footprint) -> Vec<&Field> {
    let mut fields: Vec<&Field> = footprint.fields.iter().collect();
    fields.sort_by_key(|field| field.ordinal);
    fields
}

fn footprint_equal(a: &Footprint, b: &Footprint) -> bool {
    if a.pads.len() != b.pads.len() || !a.pads.iter().zip(&b.pads).all(|(x, y)| pad_equal(x, y)) {
        return false;
    }
    if a.drawings.len() != b.drawings.len() || !a.drawings.iter().zip(&b.drawings).all(|(x, y)| drawing_equal(x, y)) {
        return false;
    }
    if a.zones.len() != b.zones.len() || !a.zones.iter().zip(&b.zones).all(|(x, y)| zone_equal(x, y)) {
        return false;
    }
    if a.points.len() != b.points.len() {
        return false;
    }
    let (fields, other_fields) = (fields_by_ordinal(a), fields_by_ordinal(b));
    fields.len() == other_fields.len() && fields.iter().zip(&other_fields).all(|(x, y)| field_equal(x, y))
}

fn zone_equal(a: &Zone, b: &Zone) -> bool {
    if a.is_rule_area != b.is_rule_area {
        return false;
    }
    let settings_equal = if a.is_rule_area {
        a.do_not_allow_zone_fills == b.do_not_allow_zone_fills
            && a.do_not_allow_tracks == b.do_not_allow_tracks
            && a.do_not_allow_vias == b.do_not_allow_vias
            && a.do_not_allow_footprints == b.do_not_allow_footprints
            && a.do_not_allow_pads == b.do_not_allow_pads
            && a.placement_enabled == b.placement_enabled
            && a.placement_source_type == b.placement_source_type
            && a.placement_source == b.placement_source
    } else {
        a.priority == b.priority
            && a.min_thickness == b.min_thickness
            && a.corner_smoothing == b.corner_smoothing
            && a.corner_radius == b.corner_radius
            && a.teardrop_type == b.teardrop_type
    };
    let corners = |zone: &Zone| zone.outline.iter().flat_map(|chain| chain.points.clone()).collect::<Vec<_>>();
    settings_equal && corners(a) == corners(b)
}

fn group_equal(a: &[Kiid], b: &[Kiid]) -> bool {
    let sorted = |members: &[Kiid]| {
        let mut members = members.to_vec();
        members.sort();
        members
    };
    a.len() == b.len() && sorted(a) == sorted(b)
}

fn items_equal(a: Item, b: Item) -> bool {
    match (a, b) {
        (Item::Track(x), Item::Track(y)) => track_equal(x, y),
        (Item::Zone(x), Item::Zone(y)) => zone_equal(x, y),
        (Item::Generator(x), Item::Generator(y)) => group_equal(&x.members, &y.members),
        (Item::Footprint(x), Item::Footprint(y)) => footprint_equal(x, y),
        (Item::Drawing(x), Item::Drawing(y)) => drawing_equal(x, y),
        (Item::Group(x), Item::Group(y)) => group_equal(&x.members, &y.members),
        (Item::Point(x), Item::Point(y)) => x.pos == y.pos && x.size == y.size,
        _ => false,
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PcbDifferences {
    pub added: Vec<Kiid>,
    pub removed: Vec<Kiid>,
    pub changed: Vec<Kiid>,
}

fn find_set_differences(ancestor: &[Item], other: &[Item]) -> PcbDifferences {
    let mut differences = PcbDifferences::default();
    let (mut first, mut second) = (0, 0);
    while first < ancestor.len() && second < other.len() {
        let (item1, item2) = (ancestor[first], other[second]);
        if item1.uuid() < item2.uuid() {
            differences.removed.push(item1.uuid());
            first += 1;
        } else if item1.uuid() > item2.uuid() {
            differences.added.push(item2.uuid());
            second += 1;
        } else {
            if !items_equal(item1, item2) {
                differences.changed.push(item1.uuid());
            }
            first += 1;
            second += 1;
        }
    }
    differences
}

pub fn compare_boards(ancestor: &Board, other: &Board) -> PcbDifferences {
    find_set_differences(&item_set(ancestor), &item_set(other))
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PcbMerge {
    pub we_modified_they_deleted: BTreeSet<Kiid>,
    pub they_modified_we_deleted: BTreeSet<Kiid>,
    pub both_modified: BTreeSet<Kiid>,
}

pub fn merge_boards(ancestor: &Board, ours: &Board, theirs: &Board) -> PcbMerge {
    let with_ours = compare_boards(ancestor, ours);
    let with_theirs = compare_boards(ancestor, theirs);
    let common = |a: &[Kiid], b: &[Kiid]| a.iter().filter(|uuid| b.contains(uuid)).copied().collect::<BTreeSet<Kiid>>();
    PcbMerge {
        we_modified_they_deleted: common(&with_ours.changed, &with_theirs.removed),
        they_modified_we_deleted: common(&with_theirs.changed, &with_ours.removed),
        both_modified: common(&with_ours.changed, &with_theirs.changed),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PcbMergeError {
    NotFound(String),
    Parse(String),
}

impl std::fmt::Display for PcbMergeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PcbMergeError::NotFound(message) => write!(f, "Could not find {message}"),
            PcbMergeError::Parse(message) => write!(f, "Could not parse board: {message}"),
        }
    }
}

impl std::error::Error for PcbMergeError {}

pub fn merge_pcb_text(ancestor: &str, ours: &str, theirs: &str) -> Result<PcbMerge, PcbMergeError> {
    let parse = |text: &str| crate::pcb::parse_board(text).map_err(|error| PcbMergeError::Parse(error.to_string()));
    Ok(merge_boards(&parse(ancestor)?, &parse(ours)?, &parse(theirs)?))
}

impl Repo {
    pub fn pcb_merge(&self, path: &str) -> Result<PcbMerge, PcbMergeError> {
        let listing = self.git().run(&["ls-files", "--unmerged", "-z", "--", path]).map_err(|error: VcsError| PcbMergeError::NotFound(error.to_string()))?;
        let mut blobs: [Option<String>; 3] = [None, None, None];
        for entry in listing.split('\0').filter(|entry| !entry.is_empty()) {
            let Some((meta, _)) = entry.split_once('\t') else { continue };
            let mut fields = meta.split(' ');
            let (_, oid, stage) = (fields.next(), fields.next(), fields.next().and_then(|stage| stage.parse::<usize>().ok()));
            if let (Some(oid), Some(stage @ 1..=3)) = (oid, stage) {
                blobs[stage - 1] = Some(oid.to_string());
            }
        }
        let read = |index: usize, name: &str| {
            let oid = blobs[index].as_ref().ok_or_else(|| PcbMergeError::NotFound(format!("{name} blob of {path}")))?;
            self.git().run(&["cat-file", "blob", oid]).map_err(|error| PcbMergeError::NotFound(format!("{name} blob: {error}")))
        };
        merge_pcb_text(&read(0, "ancestor")?, &read(1, "ours")?, &read(2, "theirs")?)
    }
}
