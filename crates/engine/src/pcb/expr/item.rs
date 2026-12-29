// Port of KiCad 10.0.8 include/board_item.h and pcbnew/board_item.cpp (Type, GetLayer, GetLayerSet, IsOnLayer,
// GetParentFootprint, GetParentGroup) for every item of a board, with the IsOnLayer and GetLayerSet overrides of
// footprint.cpp, pcb_group.cpp and pcb_generator.cpp.

use crate::pcb::board::indices;
use crate::kiid::Kiid;
use crate::properties::{Cx, ItemRef};

use super::super::board::Board;
use super::super::footprint::Footprint;
use super::super::item::*;
use super::super::layer::{Lset, PcbLayerId, B_CU, B_MASK, F_CU, F_MASK, UNDEFINED_LAYER};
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
        let fp = |i: u32| board.footprint(i);
        match self {
            ItemId::Track(i) => match board.track(i) {
                BoardTrack::Track(track) => ItemRef::Track(track),
                BoardTrack::Via(via) => ItemRef::Via(via),
            },
            ItemId::Drawing(i) => drawing_view(board.drawing(i)),
            ItemId::TableCell { table, cell } => ItemRef::PcbTableCell(&table_of(&board.drawings, table).cells[cell as usize]),
            ItemId::Zone(i) => ItemRef::Zone(board.zone(i)),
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
        match self {
            ItemId::Track(i) => match board.track(i) {
                BoardTrack::Track(track) if track.mid.is_some() => PCB_ARC_T,
                BoardTrack::Track(_) => PCB_TRACE_T,
                BoardTrack::Via(_) => PCB_VIA_T,
            },
            ItemId::Drawing(i) => board.drawing(i).kicad_type(),
            ItemId::TableCell { .. } | ItemId::FpTableCell { .. } => PCB_TABLECELL_T,
            ItemId::Zone(_) | ItemId::FpZone { .. } => PCB_ZONE_T,
            ItemId::Footprint(_) => PCB_FOOTPRINT_T,
            ItemId::Field { .. } => PCB_FIELD_T,
            ItemId::Pad { .. } => PCB_PAD_T,
            ItemId::FpDrawing { footprint, drawing } => board.footprint(footprint).drawings[drawing as usize].kicad_type(),
            ItemId::FpPoint { .. } | ItemId::Point(_) => PCB_POINT_T,
            ItemId::FpGroup { .. } | ItemId::Group(_) => PCB_GROUP_T,
            ItemId::Generator(_) => PCB_GENERATOR_T,
        }
    }

    pub fn layer(self, board: &Board) -> PcbLayerId {
        match self {
            ItemId::Track(i) => match board.track(i) {
                BoardTrack::Track(track) => track.layer,
                BoardTrack::Via(via) => via.padstack.drill.start,
            },
            ItemId::Drawing(i) => board.drawing(i).layer(),
            ItemId::TableCell { table, cell } => table_of(&board.drawings, table).cells[cell as usize].textbox.layer,
            ItemId::Zone(i) => board.zone(i).layers.first(),
            ItemId::Footprint(i) => board.footprint(i).layer,
            ItemId::Field { footprint, field } => board.footprint(footprint).fields[field as usize].text.layer,
            ItemId::Pad { footprint, pad } => pad_principal_layer(&board.footprint(footprint).pads[pad as usize]),
            ItemId::FpDrawing { footprint, drawing } => board.footprint(footprint).drawings[drawing as usize].layer(),
            ItemId::FpTableCell { footprint, table, cell } => table_of(&board.footprint(footprint).drawings, table).cells[cell as usize].textbox.layer,
            ItemId::FpZone { footprint, zone } => board.footprint(footprint).zones[zone as usize].layers.first(),
            ItemId::FpPoint { footprint, point } => board.footprint(footprint).points[point as usize].layer,
            ItemId::FpGroup { .. } | ItemId::Group(_) => UNDEFINED_LAYER,
            ItemId::Generator(i) => board.generators[i as usize].layer,
            ItemId::Point(i) => board.points[i as usize].layer,
        }
    }

    pub fn layer_set(self, board: &Board) -> Lset {
        match self {
            ItemId::Pad { footprint, pad } => board.footprint(footprint).pads[pad as usize].padstack.layer_set,
            ItemId::Track(i) => match board.track(i) {
                BoardTrack::Track(track) => track.layer_set(),
                BoardTrack::Via(via) => via.board_layer_set(board),
            },
            ItemId::Drawing(i) => match board.drawing(i) {
                Drawing::Shape(shape) => shape.layer_set(),
                drawing => single_layer(drawing.layer()),
            },
            ItemId::FpDrawing { footprint, drawing } => match &board.footprint(footprint).drawings[drawing as usize] {
                Drawing::Shape(shape) => shape.layer_set(),
                drawing => single_layer(drawing.layer()),
            },
            ItemId::Zone(i) => board.zone(i).layers,
            ItemId::FpZone { footprint, zone } => board.footprint(footprint).zones[zone as usize].layers,
            ItemId::Group(i) => members_layer_set(board, &board.groups[i as usize].members),
            ItemId::FpGroup { footprint, group } => members_layer_set(board, &board.footprint(footprint).groups[group as usize].members),
            ItemId::Generator(i) => {
                let generator = &board.generators[i as usize];
                members_layer_set(board, &generator.members).or(Lset::of(&[generator.layer]))
            }
            _ => single_layer(self.layer(board)),
        }
    }

    pub fn is_on_layer(self, board: &Board, layer: PcbLayerId) -> bool {
        match self {
            ItemId::Pad { footprint, pad } => board.footprint(footprint).pads[pad as usize].is_on_layer(layer),
            ItemId::Track(i) => match board.track(i) {
                BoardTrack::Track(track) => track.is_on_layer(layer),
                BoardTrack::Via(via) => via.is_on_layer(layer, board),
            },
            ItemId::Drawing(i) => match board.drawing(i) {
                Drawing::Shape(shape) => shape_on_layer(shape, layer),
                drawing => drawing.layer() == layer,
            },
            ItemId::FpDrawing { footprint, drawing } => match &board.footprint(footprint).drawings[drawing as usize] {
                Drawing::Shape(shape) => shape_on_layer(shape, layer),
                drawing => drawing.layer() == layer,
            },
            ItemId::Zone(i) => board.zone(i).layers.contains(layer),
            ItemId::FpZone { footprint, zone } => board.footprint(footprint).zones[zone as usize].layers.contains(layer),
            ItemId::Footprint(index) => footprint_children(board.footprint(index), index).into_iter().any(|child| child.is_on_layer(board, layer)),
            ItemId::Group(i) => members_on_layer(board, &board.groups[i as usize].members, layer),
            ItemId::FpGroup { footprint, group } => members_on_layer(board, &board.footprint(footprint).groups[group as usize].members, layer),
            ItemId::Generator(i) => members_on_layer(board, &board.generators[i as usize].members, layer),
            _ => self.layer(board) == layer,
        }
    }

    pub fn uuid(self, board: &Board) -> Kiid {
        match self {
            ItemId::Track(i) => match board.track(i) {
                BoardTrack::Track(track) => track.uuid,
                BoardTrack::Via(via) => via.uuid,
            },
            ItemId::Drawing(i) => board.drawing(i).uuid(),
            ItemId::TableCell { table, cell } => table_of(&board.drawings, table).cells[cell as usize].textbox.uuid,
            ItemId::Zone(i) => board.zone(i).uuid,
            ItemId::Footprint(i) => board.footprint(i).uuid,
            ItemId::Field { footprint, field } => board.footprint(footprint).fields[field as usize].text.uuid,
            ItemId::Pad { footprint, pad } => board.footprint(footprint).pads[pad as usize].uuid,
            ItemId::FpDrawing { footprint, drawing } => board.footprint(footprint).drawings[drawing as usize].uuid(),
            ItemId::FpTableCell { footprint, table, cell } => table_of(&board.footprint(footprint).drawings, table).cells[cell as usize].textbox.uuid,
            ItemId::FpZone { footprint, zone } => board.footprint(footprint).zones[zone as usize].uuid,
            ItemId::FpPoint { footprint, point } => board.footprint(footprint).points[point as usize].uuid,
            ItemId::FpGroup { footprint, group } => board.footprint(footprint).groups[group as usize].uuid,
            ItemId::Group(i) => board.groups[i as usize].uuid,
            ItemId::Generator(i) => board.generators[i as usize].uuid,
            ItemId::Point(i) => board.points[i as usize].uuid,
        }
    }

    pub fn net(self, board: &Board) -> Option<i32> {
        match self {
            ItemId::Pad { footprint, pad } => Some(board.footprint(footprint).pads[pad as usize].net),
            ItemId::Drawing(i) => match board.drawing(i) {
                Drawing::Shape(shape) => Some(shape.net),
                _ => None,
            },
            ItemId::FpDrawing { footprint, drawing } => match &board.footprint(footprint).drawings[drawing as usize] {
                Drawing::Shape(shape) => Some(shape.net),
                _ => None,
            },
            ItemId::Track(i) => match board.track(i) {
                BoardTrack::Track(track) => Some(track.net),
                BoardTrack::Via(via) => Some(via.net),
            },
            ItemId::Zone(i) => Some(board.zone(i).net),
            ItemId::FpZone { footprint, zone } => Some(board.footprint(footprint).zones[zone as usize].net),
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

fn single_layer(layer: PcbLayerId) -> Lset {
    if layer == UNDEFINED_LAYER { Lset::EMPTY } else { Lset::of(&[layer]) }
}

fn shape_on_layer(shape: &super::super::shape::Shape, layer: PcbLayerId) -> bool {
    layer == shape.layer || (shape.has_solder_mask && ((layer == F_MASK && shape.layer == F_CU) || (layer == B_MASK && shape.layer == B_CU)))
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
    children.extend(indices(&fp.pads).map(|pad| ItemId::Pad { footprint: index, pad }));
    children.extend(indices(&fp.zones).map(|zone| ItemId::FpZone { footprint: index, zone }));
    children.extend(indices(&fp.fields).map(|field| ItemId::Field { footprint: index, field }));
    children.extend(indices(&fp.drawings).map(|drawing| ItemId::FpDrawing { footprint: index, drawing }));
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
    extend(&mut *add, indices(&fp.fields).map(|field| ItemId::Field { footprint, field }));
    extend(&mut *add, indices(&fp.pads).map(|pad| ItemId::Pad { footprint, pad }));
    for (d, drawing) in (0..).zip(fp.drawings.iter()) {
        add(ItemId::FpDrawing { footprint, drawing: d });
        if let Drawing::Table(table) = drawing {
            extend(&mut *add, indices(&table.cells).map(|cell| ItemId::FpTableCell { footprint, table: d, cell }));
        }
    }
    extend(&mut *add, indices(&fp.zones).map(|zone| ItemId::FpZone { footprint, zone }));
    extend(&mut *add, indices(&fp.points).map(|point| ItemId::FpPoint { footprint, point }));
    extend(&mut *add, indices(&fp.groups).map(|group| ItemId::FpGroup { footprint, group }));
}

pub fn each_board_item(board: &Board, add: &mut impl FnMut(ItemId)) {
    each_drawn_item(board, add);
    each_grouping_item(board, add);
}

fn each_drawn_item(board: &Board, add: &mut impl FnMut(ItemId)) {
    indices(&board.tracks).map(ItemId::Track).for_each(&mut *add);
    for (i, drawing) in (0..).zip(board.drawings.iter()) {
        add(ItemId::Drawing(i));
        if let Drawing::Table(table) = drawing {
            extend(&mut *add, indices(&table.cells).map(|cell| ItemId::TableCell { table: i, cell }));
        }
    }
    extend(&mut *add, indices(&board.zones).map(ItemId::Zone));
}

fn each_grouping_item(board: &Board, add: &mut impl FnMut(ItemId)) {
    extend(&mut *add, indices(&board.groups).map(ItemId::Group));
    extend(&mut *add, indices(&board.generators).map(ItemId::Generator));
    extend(&mut *add, indices(&board.points).map(ItemId::Point));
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
