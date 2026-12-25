// Port of KiCad 10.0.8 the parts that pcbnew/pcb_io/odbpp and pcbnew/pcb_io/ipc2581 share: the order of the items of a
// net (BOARD_ITEM::ptr_cmp), the auxiliary via layers and the joining of glyph strokes.

use std::collections::{BTreeMap, VecDeque};

use crate::font::layout::Font;
use crate::font::{Glyph, Metrics, TextAttributes};
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::item::{PCB_ARC_T, PCB_FIELD_T, PCB_PAD_T, PCB_TRACE_T, PCB_VIA_T, PCB_ZONE_T};
use crate::pcb::layer::{PcbLayerId, UNDEFINED_LAYER};
use crate::pcb::track::BoardTrack;

use super::gendrill_writer_base::{is_covered, is_plugged, is_tented};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LayerItem {
    Track(usize),
    Zone(usize),
    Drawing(usize),
    Field(usize, usize),
    FootprintDrawing(usize, usize),
    Pad(usize, usize),
}

impl LayerItem {
    pub fn order(self, board: &Board) -> (Option<usize>, i32) {
        match self {
            LayerItem::Track(index) => (
                None,
                match &board.tracks[index] {
                    BoardTrack::Via(_) => PCB_VIA_T,
                    BoardTrack::Track(track) if track.mid.is_some() => PCB_ARC_T,
                    BoardTrack::Track(_) => PCB_TRACE_T,
                },
            ),
            LayerItem::Zone(_) => (None, PCB_ZONE_T),
            LayerItem::Drawing(index) => (None, board.drawings[index].kicad_type()),
            LayerItem::Field(fp, _) => (Some(fp), PCB_FIELD_T),
            LayerItem::FootprintDrawing(fp, index) => (Some(fp), board.footprints[fp].drawings[index].kicad_type()),
            LayerItem::Pad(fp, _) => (Some(fp), PCB_PAD_T),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum AuxLayerType {
    Covering,
    Plugging,
    Tenting,
    Filling,
    Capping,
}

pub(super) type AuxLayers = BTreeMap<(AuxLayerType, PcbLayerId, PcbLayerId), Vec<usize>>;

pub(super) fn auxiliary_via_layers(board: &Board) -> AuxLayers {
    let mut layers = AuxLayers::new();
    for (index, track) in board.tracks.iter().enumerate() {
        let BoardTrack::Via(via) = track else { continue };
        let padstack = &via.padstack;
        let (top, bottom) = (via.top_layer(), via.bottom_layer());
        let mut add = |applies: bool, kind: AuxLayerType, first: PcbLayerId, second: PcbLayerId| {
            if applies {
                layers.entry((kind, first, second)).or_default().push(index);
            }
        };
        add(padstack.drill.is_filled.unwrap_or(false), AuxLayerType::Filling, top, bottom);
        add(padstack.drill.is_capped.unwrap_or(false), AuxLayerType::Capping, top, bottom);
        for layer in [top, bottom] {
            add(is_plugged(padstack, layer), AuxLayerType::Plugging, layer, UNDEFINED_LAYER);
            add(is_covered(padstack, layer), AuxLayerType::Covering, layer, UNDEFINED_LAYER);
            add(is_tented(padstack, layer), AuxLayerType::Tenting, layer, UNDEFINED_LAYER);
        }
    }
    layers
}

pub(super) enum TextPart {
    Strokes(VecDeque<V2>),
    Outline(ShapeLineChain),
}

pub(super) fn text_parts(font: &Font, text: &str, pos: V2, attrs: &TextAttributes) -> Vec<TextPart> {
    let mut parts = Vec::new();
    let mut points: VecDeque<V2> = VecDeque::new();
    for glyph in font.draw(text, pos, V2::ZERO, attrs, &Metrics::DEFAULT) {
        match &glyph {
            Glyph::Stroke(_) => {
                for segment in glyph.stroke_segments() {
                    let (p1, p2) = (segment.start, segment.end);
                    if points.is_empty() {
                        points.extend([p1, p2]);
                    } else if Some(&p1) == points.back() {
                        points.push_back(p2);
                    } else if Some(&p2) == points.front() {
                        points.push_front(p1);
                    } else if Some(&p1) == points.front() {
                        points.push_front(p2);
                    } else if Some(&p2) == points.back() {
                        points.push_back(p1);
                    } else {
                        parts.push(TextPart::Strokes(std::mem::replace(&mut points, VecDeque::from([p1, p2]))));
                    }
                }
            }
            Glyph::Outline(outline) => {
                let mut glyph_set = ShapePolySet::new();
                for polygon in &outline.polygons {
                    let mut chains = vec![ShapeLineChain::from_points(&polygon.outline, true)];
                    chains.extend(polygon.holes.iter().map(|hole| ShapeLineChain::from_points(hole, true)));
                    glyph_set.add_polygon(&chains);
                }
                if glyph_set.has_holes() {
                    glyph_set.fracture(true);
                }
                let outlines = (0..glyph_set.outline_count()).map(|index| glyph_set.coutline(index));
                parts.extend(outlines.filter(|chain| chain.point_count() >= 3).map(|chain| TextPart::Outline(chain.clone())));
            }
        }
    }
    if !points.is_empty() {
        parts.push(TextPart::Strokes(points));
    }
    parts
}
