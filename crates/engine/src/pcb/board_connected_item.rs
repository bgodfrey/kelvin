// Port of KiCad 10.0.8 pcbnew/board_connected_item.cpp (GetNetCode, SetNetCode), pcbnew/netinfo_list.cpp (FindNet, the orphaned net) and pcbnew/zone.cpp (HitTestFilledArea), for the items that connectivity holds.

use crate::geom::shape::ShapeRef;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::kiid::Kiid;

use super::board::Board;
use super::shape_geom::geom_chain;
use super::item::{Drawing, PCB_ARC_T, PCB_PAD_T, PCB_SHAPE_T, PCB_TRACE_T, PCB_VIA_T, PCB_ZONE_T};
use super::layer::{Lset, PcbLayerId};
use super::pad::Pad;
use super::shape::Shape;
use super::polyline::LineChain;
use super::track::{BoardTrack, Track, Via};
use super::zone::Zone;

pub const ORPHANED: i32 = -1;
pub const UNCONNECTED: i32 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ItemRef {
    Pad { footprint: u32, pad: u32 },
    Track(u32),
    Zone(u32),
    Shape(u32),
}

#[derive(Debug, Clone, Copy)]
pub enum Item<'a> {
    Pad(&'a Pad),
    Track(&'a Track),
    Via(&'a Via),
    Zone(&'a Zone),
    Shape(&'a Shape),
}

impl Board {
    pub fn net_count(&self) -> usize {
        self.nets.len()
    }

    pub fn find_net_by_name(&self, name: &str) -> Option<i32> {
        self.nets.iter().position(|n| n == name).map(|i| i as i32)
    }

    pub fn item(&self, item: ItemRef) -> Item<'_> {
        match item {
            ItemRef::Pad { footprint, pad } => Item::Pad(&self.footprints[footprint as usize].pads[pad as usize]),
            ItemRef::Track(i) => match &self.tracks[i as usize] {
                BoardTrack::Track(track) => Item::Track(track),
                BoardTrack::Via(via) => Item::Via(via),
            },
            ItemRef::Zone(i) => Item::Zone(&self.zones[i as usize]),
            ItemRef::Shape(i) => match &self.drawings[i as usize] {
                Drawing::Shape(shape) => Item::Shape(shape),
                _ => panic!("an item reference to a drawing names a shape"),
            },
        }
    }

    pub fn item_net(&self, item: ItemRef) -> i32 {
        match self.item(item) {
            Item::Pad(pad) => pad.net,
            Item::Track(track) => track.net,
            Item::Via(via) => via.net,
            Item::Zone(zone) => zone.net,
            Item::Shape(shape) => shape.net,
        }
    }

    pub fn set_item_net(&mut self, item: ItemRef, code: i32) {
        let on_copper = self.item_is_on_copper(item);
        let code = if on_copper { code } else { UNCONNECTED };
        let code = if code < 0 {
            UNCONNECTED
        } else if (code as usize) < self.nets.len() {
            code
        } else {
            ORPHANED
        };
        match item {
            ItemRef::Pad { footprint, pad } => self.footprints[footprint as usize].pads[pad as usize].net = code,
            ItemRef::Track(i) => match &mut self.tracks[i as usize] {
                BoardTrack::Track(track) => track.net = code,
                BoardTrack::Via(via) => via.net = code,
            },
            ItemRef::Zone(i) => self.zones[i as usize].net = code,
            ItemRef::Shape(i) => {
                if let Drawing::Shape(shape) = &mut self.drawings[i as usize] {
                    shape.net = code;
                }
            }
        }
    }

    pub fn item_is_on_copper(&self, item: ItemRef) -> bool {
        match self.item(item) {
            Item::Pad(pad) => pad.is_on_copper_layer(),
            Item::Track(track) => track.layer.is_copper(),
            Item::Via(_) => true,
            Item::Zone(zone) => zone.layers.and(Lset::all_cu()).any(),
            Item::Shape(shape) => shape.layer.is_copper(),
        }
    }

    pub fn item_type(&self, item: ItemRef) -> i32 {
        match self.item(item) {
            Item::Pad(_) => PCB_PAD_T,
            Item::Track(track) if track.mid.is_some() => PCB_ARC_T,
            Item::Track(_) => PCB_TRACE_T,
            Item::Via(_) => PCB_VIA_T,
            Item::Zone(_) => PCB_ZONE_T,
            Item::Shape(_) => PCB_SHAPE_T,
        }
    }

    pub fn item_layer_set(&self, item: ItemRef) -> Lset {
        match self.item(item) {
            Item::Pad(pad) => pad.padstack.layer_set,
            Item::Track(track) => track.layer_set(),
            Item::Via(via) => via.board_layer_set(self),
            Item::Zone(zone) => zone.layers,
            Item::Shape(shape) => shape.layer_set(),
        }
    }

    pub fn item_is_on_layer(&self, item: ItemRef, layer: PcbLayerId) -> bool {
        match self.item(item) {
            Item::Pad(pad) => pad.is_on_layer(layer),
            Item::Track(track) => track.is_on_layer(layer),
            Item::Via(via) => via.is_on_layer(layer, self),
            Item::Zone(zone) => zone.layers.contains(layer),
            Item::Shape(shape) => {
                layer == shape.layer
                    || (shape.has_solder_mask
                        && ((layer == super::layer::F_MASK && shape.layer == super::layer::F_CU)
                            || (layer == super::layer::B_MASK && shape.layer == super::layer::B_CU)))
            }
        }
    }

    pub fn item_uuid(&self, item: ItemRef) -> Kiid {
        match self.item(item) {
            Item::Pad(pad) => pad.uuid,
            Item::Track(track) => track.uuid,
            Item::Via(via) => via.uuid,
            Item::Zone(zone) => zone.uuid,
            Item::Shape(shape) => shape.uuid,
        }
    }

    pub fn item_position(&self, item: ItemRef) -> V2 {
        match self.item(item) {
            Item::Pad(pad) => pad.pos,
            Item::Track(track) => match track.mid {
                Some(mid) => crate::geom::trigo::calc_arc_center(track.start, mid, track.end),
                None => track.start,
            },
            Item::Via(via) => via.pos,
            Item::Zone(zone) => zone.outline.first().and_then(|c| c.points.first()).copied().unwrap_or_default(),
            Item::Shape(shape) => match shape.base.shape {
                super::shape::ShapeType::Arc | super::shape::ShapeType::EllipseArc => shape.base.arc_center,
                super::shape::ShapeType::Poly => {
                    shape.base.poly.first().and_then(|p| p.first()).and_then(|c| c.points.first()).copied().unwrap_or_default()
                }
                _ => shape.base.start,
            },
        }
    }

    pub fn item_footprint(&self, item: ItemRef) -> Option<usize> {
        match item {
            ItemRef::Pad { footprint, .. } => Some(footprint as usize),
            _ => None,
        }
    }

    pub fn item_hit_test(&self, item: ItemRef, position: V2, accuracy: i32) -> bool {
        match self.item(item) {
            Item::Pad(pad) => pad.hit_test(position, accuracy, self.design.max_error),
            Item::Track(track) => track.hit_test(position, accuracy),
            Item::Via(via) => via.hit_test(position, accuracy),
            Item::Shape(shape) => {
                ShapeRef::Compound(&shape.effective_shape(self.design.max_error)).collide_point(position, accuracy, None, None)
            }
            Item::Zone(_) => panic!("a zone hit test names its layer"),
        }
    }
}

impl Zone {
    pub fn fill_poly_set(&self, layer: PcbLayerId) -> ShapePolySet {
        fill_outlines_poly_set(self.fills.get(&layer).map_or(&[][..], |f| &f.outlines[..]))
    }

    pub fn hit_test_filled_area(&self, layer: PcbLayerId, position: V2, accuracy: i32) -> bool {
        self.fills.contains_key(&layer) && self.fill_poly_set(layer).contains(position, -1, accuracy, false)
    }
}

pub fn fill_outlines_poly_set(outlines: &[LineChain]) -> ShapePolySet {
    let mut poly = ShapePolySet::new();
    for outline in outlines {
        let mut chain = geom_chain(outline);
        chain.set_closed(true);
        poly.add_outline(&chain);
    }
    poly
}
