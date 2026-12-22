// Port of KiCad 10.0.8 include/board_item.h and pcbnew/board_item.cpp (Type, GetLayer, GetLayerSet, IsOnLayer,
// GetParentFootprint, GetParentGroup) for every item of a board, with the IsOnLayer and GetLayerSet overrides of
// footprint.cpp, pcb_group.cpp and pcb_generator.cpp.

use crate::kiid::Kiid;
use crate::properties::{Cx, ItemRef};

use super::super::board::Board;
use super::super::footprint::Footprint;
use super::super::item::*;
use super::super::layer::{Lset, PcbLayerId, B_CU, F_CU, UNDEFINED_LAYER};
use super::super::pad::{Pad, PadAttrib};
use super::super::table::Table;
use super::super::track::BoardTrack;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ItemId {
    Track(u32),
    Drawing(u32),
    TableCell { table: u32, cell: u32 },
    Zone(u32),
    Footprint(u32),
    Field { footprint: u32, field: u32 },
    Pad { footprint: u32, pad: u32 },
    FpDrawing { footprint: u32, drawing: u32 },
    FpTableCell { footprint: u32, table: u32, cell: u32 },
    FpZone { footprint: u32, zone: u32 },
    FpPoint { footprint: u32, point: u32 },
    FpGroup { footprint: u32, group: u32 },
    Group(u32),
    Generator(u32),
    Point(u32),
}

const BOARD_AS_PARENT: &str = "00000000-0000-0000-0000-000000000000";

impl ItemId {
    pub fn parent_footprint(self) -> Option<usize> {
        match self {
            ItemId::Field { footprint, .. }
            | ItemId::Pad { footprint, .. }
            | ItemId::FpDrawing { footprint, .. }
            | ItemId::FpTableCell { footprint, .. }
            | ItemId::FpZone { footprint, .. }
            | ItemId::FpPoint { footprint, .. }
            | ItemId::FpGroup { footprint, .. } => Some(footprint as usize),
            _ => None,
        }
    }

    pub fn view(self, board: &Board) -> ItemRef<'_> {
        let fp = |i: u32| &board.footprints[i as usize];
        match self {
            ItemId::Track(i) => match &board.tracks[i as usize] {
                BoardTrack::Track(track) => ItemRef::Track(track),
                BoardTrack::Via(via) => ItemRef::Via(via),
            },
            ItemId::Drawing(i) => drawing_view(&board.drawings[i as usize]),
            ItemId::TableCell { table, cell } => ItemRef::PcbTableCell(&table_of(&board.drawings, table).cells[cell as usize]),
            ItemId::Zone(i) => ItemRef::Zone(&board.zones[i as usize]),
            ItemId::Footprint(i) => ItemRef::Footprint(fp(i)),
            ItemId::Field { footprint, field } => ItemRef::PcbField(&fp(footprint).fields[field as usize]),
            ItemId::Pad { footprint, pad } => ItemRef::Pad(&fp(footprint).pads[pad as usize]),
            ItemId::FpDrawing { footprint, drawing } => drawing_view(&fp(footprint).drawings[drawing as usize]),
            ItemId::FpTableCell { footprint, table, cell } => {
                ItemRef::PcbTableCell(&table_of(&fp(footprint).drawings, table).cells[cell as usize])
            }
            ItemId::FpZone { footprint, zone } => ItemRef::Zone(&fp(footprint).zones[zone as usize]),
            ItemId::FpPoint { footprint, point } => ItemRef::Point(&fp(footprint).points[point as usize]),
            ItemId::FpGroup { footprint, group } => ItemRef::PcbGroup(&fp(footprint).groups[group as usize]),
            ItemId::Group(i) => ItemRef::PcbGroup(&board.groups[i as usize]),
            ItemId::Generator(i) => ItemRef::TuningPattern(&board.generators[i as usize]),
            ItemId::Point(i) => ItemRef::Point(&board.points[i as usize]),
        }
    }

    pub fn property_cx(self, board: &Board) -> Cx<'_> {
        Cx {
            nets: &board.nets,
            legacy: Some(&board.legacy),
            has_board: true,
            legacy_teardrops: board.legacy_teardrops,
            in_footprint: self.parent_footprint().is_some(),
            parent: self.parent_footprint().map_or(BOARD_AS_PARENT, |footprint| board.footprints[footprint].reference()),
            copper_layer_count: board.copper_layer_count,
            enabled_layers: board.enabled_layers,
            ..Cx::default()
        }
    }

    pub fn kicad_type(self, board: &Board) -> i32 {
        match self.view(board) {
            ItemRef::Footprint(_) => PCB_FOOTPRINT_T,
            ItemRef::Pad(_) => PCB_PAD_T,
            ItemRef::PcbShape(_) => PCB_SHAPE_T,
            ItemRef::PcbText(_) => PCB_TEXT_T,
            ItemRef::PcbField(_) => PCB_FIELD_T,
            ItemRef::PcbTextBox(_) => PCB_TEXTBOX_T,
            ItemRef::PcbTableCell(_) => PCB_TABLECELL_T,
            ItemRef::PcbTable(_) => PCB_TABLE_T,
            ItemRef::Track(track) if track.mid.is_some() => PCB_ARC_T,
            ItemRef::Track(_) => PCB_TRACE_T,
            ItemRef::Via(_) => PCB_VIA_T,
            ItemRef::Zone(_) => PCB_ZONE_T,
            ItemRef::Dimension(dimension) => dimension.kicad_type(),
            ItemRef::PcbGroup(_) => PCB_GROUP_T,
            ItemRef::ReferenceImage(_) => PCB_REFERENCE_IMAGE_T,
            ItemRef::Barcode(_) => PCB_BARCODE_T,
            ItemRef::Target(_) => PCB_TARGET_T,
            ItemRef::TuningPattern(_) => PCB_GENERATOR_T,
            ItemRef::Point(_) => PCB_POINT_T,
            _ => unreachable!("a board item is not a schematic item"),
        }
    }

    pub fn layer(self, board: &Board) -> PcbLayerId {
        match self.view(board) {
            ItemRef::Footprint(fp) => fp.layer,
            ItemRef::Pad(pad) => pad_principal_layer(pad),
            ItemRef::PcbShape(shape) => shape.layer,
            ItemRef::PcbText(text) => text.layer,
            ItemRef::PcbField(field) => field.text.layer,
            ItemRef::PcbTextBox(textbox) => textbox.layer,
            ItemRef::PcbTableCell(cell) => cell.textbox.layer,
            ItemRef::PcbTable(table) => table.layer,
            ItemRef::Track(track) => track.layer,
            ItemRef::Via(via) => via.padstack.drill.start,
            ItemRef::Zone(zone) => zone.layers.first(),
            ItemRef::Dimension(dimension) => dimension.text.layer,
            ItemRef::PcbGroup(_) => UNDEFINED_LAYER,
            ItemRef::ReferenceImage(image) => image.layer,
            ItemRef::Barcode(barcode) => barcode.layer,
            ItemRef::Target(target) => target.layer,
            ItemRef::TuningPattern(generator) => generator.layer,
            ItemRef::Point(point) => point.layer,
            _ => unreachable!("a board item is not a schematic item"),
        }
    }

    pub fn layer_set(self, board: &Board) -> Lset {
        match self.view(board) {
            ItemRef::Pad(pad) => pad.padstack.layer_set,
            ItemRef::PcbShape(shape) => shape.layer_set(),
            ItemRef::Track(track) => track.layer_set(),
            ItemRef::Via(via) => via.board_layer_set(board),
            ItemRef::Zone(zone) => zone.layers,
            ItemRef::PcbGroup(group) => members_layer_set(board, &group.members),
            ItemRef::TuningPattern(generator) => {
                members_layer_set(board, &generator.members).or(Lset::of(&[generator.layer]))
            }
            _ => {
                let layer = self.layer(board);
                if layer == UNDEFINED_LAYER { Lset::EMPTY } else { Lset::of(&[layer]) }
            }
        }
    }

    pub fn is_on_layer(self, board: &Board, layer: PcbLayerId) -> bool {
        match self.view(board) {
            ItemRef::Pad(pad) => pad.is_on_layer(layer),
            ItemRef::PcbShape(shape) => {
                layer == shape.layer
                    || (shape.has_solder_mask
                        && ((layer == super::super::layer::F_MASK && shape.layer == F_CU)
                            || (layer == super::super::layer::B_MASK && shape.layer == super::super::layer::B_CU)))
            }
            ItemRef::Track(track) => track.is_on_layer(layer),
            ItemRef::Via(via) => via.is_on_layer(layer, board),
            ItemRef::Zone(zone) => zone.layers.contains(layer),
            ItemRef::Footprint(_) => {
                let ItemId::Footprint(index) = self else { unreachable!() };
                footprint_children(&board.footprints[index as usize], index)
                    .into_iter()
                    .any(|child| child.is_on_layer(board, layer))
            }
            ItemRef::PcbGroup(group) => members_on_layer(board, &group.members, layer),
            ItemRef::TuningPattern(generator) => members_on_layer(board, &generator.members, layer),
            _ => self.layer(board) == layer,
        }
    }

    pub fn uuid(self, board: &Board) -> Kiid {
        match self.view(board) {
            ItemRef::Footprint(fp) => fp.uuid,
            ItemRef::Pad(pad) => pad.uuid,
            ItemRef::PcbShape(shape) => shape.uuid,
            ItemRef::PcbText(text) => text.uuid,
            ItemRef::PcbField(field) => field.text.uuid,
            ItemRef::PcbTextBox(textbox) => textbox.uuid,
            ItemRef::PcbTableCell(cell) => cell.textbox.uuid,
            ItemRef::PcbTable(table) => table.uuid,
            ItemRef::Track(track) => track.uuid,
            ItemRef::Via(via) => via.uuid,
            ItemRef::Zone(zone) => zone.uuid,
            ItemRef::Dimension(dimension) => dimension.text.uuid,
            ItemRef::PcbGroup(group) => group.uuid,
            ItemRef::ReferenceImage(image) => image.uuid,
            ItemRef::Barcode(barcode) => barcode.uuid,
            ItemRef::Target(target) => target.uuid,
            ItemRef::TuningPattern(generator) => generator.uuid,
            ItemRef::Point(point) => point.uuid,
            _ => unreachable!("a board item is not a schematic item"),
        }
    }

    pub fn net(self, board: &Board) -> Option<i32> {
        match self.view(board) {
            ItemRef::Pad(pad) => Some(pad.net),
            ItemRef::PcbShape(shape) => Some(shape.net),
            ItemRef::Track(track) => Some(track.net),
            ItemRef::Via(via) => Some(via.net),
            ItemRef::Zone(zone) => Some(zone.net),
            _ => None,
        }
    }

    pub fn net_name(self, board: &Board) -> String {
        match self.net(board) {
            Some(code) if code >= 0 => board.nets.get(code as usize).cloned().unwrap_or_default(),
            _ => String::new(),
        }
    }

    pub fn is_connected_item(self, board: &Board) -> bool {
        self.net(board).is_some()
    }

    pub fn parent_group(self, board: &Board) -> Option<ItemId> {
        let uuid = self.uuid(board);
        if let Some(footprint) = self.parent_footprint() {
            let groups = &board.footprints[footprint].groups;
            if let Some(group) = groups.iter().position(|g| g.members.contains(&uuid)) {
                return Some(ItemId::FpGroup { footprint: footprint as u32, group: group as u32 });
            }
        }
        if let Some(group) = board.groups.iter().position(|g| g.members.contains(&uuid)) {
            return Some(ItemId::Group(group as u32));
        }
        board.generators.iter().position(|g| g.members.contains(&uuid)).map(|g| ItemId::Generator(g as u32))
    }
}

pub(crate) fn pad_principal_layer(pad: &Pad) -> PcbLayerId {
    let layers = pad.padstack.layer_set;
    match pad.attribute {
        PadAttrib::Smd | PadAttrib::Conn if layers.contains(B_CU) && !layers.contains(F_CU) => B_CU,
        PadAttrib::Smd | PadAttrib::Conn => F_CU,
        _ if !layers.any() => F_CU,
        _ => layers.first(),
    }
}

fn drawing_view(drawing: &Drawing) -> ItemRef<'_> {
    match drawing {
        Drawing::Shape(shape) => ItemRef::PcbShape(shape),
        Drawing::Text(text) => ItemRef::PcbText(text),
        Drawing::Dimension(dimension) => ItemRef::Dimension(dimension),
        Drawing::Target(target) => ItemRef::Target(target),
        Drawing::TextBox(textbox) => ItemRef::PcbTextBox(textbox),
        Drawing::ReferenceImage(image) => ItemRef::ReferenceImage(image),
        Drawing::Table(table) => ItemRef::PcbTable(table),
        Drawing::Barcode(barcode) => ItemRef::Barcode(barcode),
    }
}

fn table_of(drawings: &[Drawing], index: u32) -> &Table {
    match &drawings[index as usize] {
        Drawing::Table(table) => table,
        _ => panic!("a table cell names a table"),
    }
}

pub fn footprint_children(fp: &Footprint, index: u32) -> Vec<ItemId> {
    let mut children = Vec::new();
    children.extend((0..fp.pads.len() as u32).map(|pad| ItemId::Pad { footprint: index, pad }));
    children.extend((0..fp.zones.len() as u32).map(|zone| ItemId::FpZone { footprint: index, zone }));
    children.extend((0..fp.fields.len() as u32).map(|field| ItemId::Field { footprint: index, field }));
    children.extend((0..fp.drawings.len() as u32).map(|drawing| ItemId::FpDrawing { footprint: index, drawing }));
    children
}

pub fn find_by_uuid(board: &Board, uuid: &Kiid) -> Option<ItemId> {
    let mut found = None;
    each_item(board, &mut |item| {
        if found.is_none() && item.uuid(board) == *uuid {
            found = Some(item);
        }
    });
    found
}

fn extend(add: &mut impl FnMut(ItemId), items: impl Iterator<Item = ItemId>) {
    items.for_each(add);
}

pub fn each_footprint_item(board: &Board, index: usize, add: &mut impl FnMut(ItemId)) {
    let (footprint, fp) = (index as u32, &board.footprints[index]);
    add(ItemId::Footprint(footprint));
    extend(&mut *add, (0..fp.fields.len() as u32).map(|field| ItemId::Field { footprint, field }));
    extend(&mut *add, (0..fp.pads.len() as u32).map(|pad| ItemId::Pad { footprint, pad }));
    for (d, drawing) in fp.drawings.iter().enumerate() {
        add(ItemId::FpDrawing { footprint, drawing: d as u32 });
        if let Drawing::Table(table) = drawing {
            extend(&mut *add, (0..table.cells.len() as u32).map(|cell| ItemId::FpTableCell { footprint, table: d as u32, cell }));
        }
    }
    extend(&mut *add, (0..fp.zones.len() as u32).map(|zone| ItemId::FpZone { footprint, zone }));
    extend(&mut *add, (0..fp.points.len() as u32).map(|point| ItemId::FpPoint { footprint, point }));
    extend(&mut *add, (0..fp.groups.len() as u32).map(|group| ItemId::FpGroup { footprint, group }));
}

pub fn each_board_item(board: &Board, add: &mut impl FnMut(ItemId)) {
    each_drawn_item(board, add);
    each_grouping_item(board, add);
}

fn each_drawn_item(board: &Board, add: &mut impl FnMut(ItemId)) {
    (0..board.tracks.len() as u32).map(ItemId::Track).for_each(&mut *add);
    for (i, drawing) in board.drawings.iter().enumerate() {
        add(ItemId::Drawing(i as u32));
        if let Drawing::Table(table) = drawing {
            extend(&mut *add, (0..table.cells.len() as u32).map(|cell| ItemId::TableCell { table: i as u32, cell }));
        }
    }
    extend(&mut *add, (0..board.zones.len() as u32).map(ItemId::Zone));
}

fn each_grouping_item(board: &Board, add: &mut impl FnMut(ItemId)) {
    extend(&mut *add, (0..board.groups.len() as u32).map(ItemId::Group));
    extend(&mut *add, (0..board.generators.len() as u32).map(ItemId::Generator));
    extend(&mut *add, (0..board.points.len() as u32).map(ItemId::Point));
}

pub fn each_item(board: &Board, add: &mut impl FnMut(ItemId)) {
    each_drawn_item(board, add);
    for i in 0..board.footprints.len() {
        each_footprint_item(board, i, add);
    }
    each_grouping_item(board, add);
}

pub fn all_items(board: &Board) -> Vec<ItemId> {
    let mut items = Vec::new();
    each_item(board, &mut |item| items.push(item));
    items
}

fn members_layer_set(board: &Board, members: &[Kiid]) -> Lset {
    members.iter().filter_map(|uuid| find_by_uuid(board, uuid)).fold(Lset::EMPTY, |set, item| set.or(item.layer_set(board)))
}

fn members_on_layer(board: &Board, members: &[Kiid], layer: PcbLayerId) -> bool {
    members.iter().filter_map(|uuid| find_by_uuid(board, uuid)).any(|item| item.is_on_layer(board, layer))
}
