// Port of KiCad 10.0.8 pcbnew/footprint.cpp (FOOTPRINT::GetBoundingBox) with the GetBoundingBox of pcbnew/pcb_text.cpp,
// pcbnew/pcb_dimension.cpp, pcbnew/pcb_point.cpp, pcbnew/pcb_table.cpp and pcbnew/pcb_target.cpp, BOARD::ComputeBoundingBox, and
// BOARD::IsLayerVisible and BOARD::IsElementVisible.

use crate::font::{Metrics, TextItem};
use crate::geom::box2::Box2I;
use crate::geom::util::ki_round;
use crate::geom::vector2d::V2L;
use crate::geom::V2;
use crate::project::local_settings::{visible_user_layers, LocalSettings};
use crate::sch::bounding_box::png_size;
use crate::sch::items::{base64_decode, png_ppi};
use crate::settings::layer_ids::{LAYER_ANCHOR, LAYER_AUX_ITEMS, LAYER_CONFLICTS_SHADOW, LAYER_CURSOR, LAYER_DRAW_BITMAPS, LAYER_DRAWINGSHEET, LAYER_DRC_ERROR, LAYER_DRC_SHAPES, LAYER_DRC_WARNING, LAYER_FILLED_SHAPES, LAYER_FOOTPRINTS_BK, LAYER_FOOTPRINTS_FR, LAYER_FP_REFERENCES, LAYER_FP_TEXT, LAYER_FP_VALUES, LAYER_GP_OVERLAY, LAYER_GRID, LAYER_GRID_AXES, LAYER_LOCKED_ITEM_SHADOW, LAYER_NON_PLATEDHOLES, LAYER_PAD_HOLEWALLS, LAYER_PAD_PLATEDHOLES, LAYER_PADS, LAYER_PCB_BACKGROUND, LAYER_POINTS, LAYER_RATSNEST, LAYER_SELECT_OVERLAY, LAYER_TRACKS, LAYER_VIA_BLIND, LAYER_VIA_BURIED, LAYER_VIA_HOLES, LAYER_VIA_HOLEWALLS, LAYER_VIA_MICROVIA, LAYER_VIA_THROUGH, LAYER_VIAS, LAYER_ZONES};
use crate::settings::layer_settings_utils::VISIBILITY_LAYERS;

use super::board::Board;
use super::board_bbox::zone_bbox;
use super::dimension_geom::dimension_bbox;
use super::footprint::Footprint;
use super::image::ReferenceImage;
use super::item::Drawing;
use super::item_bbox::{table_bbox, target_bbox};
use super::item_polygons::geom_angle;
use super::layer::*;
use super::text::{FieldId, Text};
use super::text_polygons::{attributes, draw_rotation};
use super::text_vars::shown_text;
use super::track::BoardTrack;
use super::units::mm_to_iu;

pub const DEFAULT_VISIBLE_ITEMS: [i32; 36] = [
    LAYER_VIAS,
    LAYER_VIA_MICROVIA,
    LAYER_VIA_BLIND,
    LAYER_VIA_BURIED,
    LAYER_VIA_THROUGH,
    LAYER_ANCHOR,
    LAYER_RATSNEST,
    LAYER_GRID,
    LAYER_GRID_AXES,
    LAYER_FOOTPRINTS_FR,
    LAYER_FOOTPRINTS_BK,
    LAYER_FP_TEXT,
    LAYER_FP_VALUES,
    LAYER_FP_REFERENCES,
    LAYER_TRACKS,
    LAYER_PAD_PLATEDHOLES,
    LAYER_NON_PLATEDHOLES,
    LAYER_PAD_HOLEWALLS,
    LAYER_VIA_HOLES,
    LAYER_VIA_HOLEWALLS,
    LAYER_DRC_ERROR,
    LAYER_DRC_WARNING,
    LAYER_DRC_SHAPES,
    LAYER_DRAWINGSHEET,
    LAYER_GP_OVERLAY,
    LAYER_SELECT_OVERLAY,
    LAYER_PCB_BACKGROUND,
    LAYER_CURSOR,
    LAYER_AUX_ITEMS,
    LAYER_DRAW_BITMAPS,
    LAYER_PADS,
    LAYER_ZONES,
    LAYER_FILLED_SHAPES,
    LAYER_LOCKED_ITEM_SHADOW,
    LAYER_CONFLICTS_SHADOW,
    LAYER_POINTS,
];

#[derive(Debug, Clone)]
pub struct BoardVisibility {
    pub visible_layers: Lset,
    pub fp_values: bool,
    pub fp_references: bool,
    pub fp_text: bool,
    pub visible_items: Vec<i32>,
}

impl Default for BoardVisibility {
    fn default() -> BoardVisibility {
        BoardVisibility { visible_layers: Lset(u128::MAX >> (128 - PCB_LAYER_ID_COUNT)), fp_values: true, fp_references: true, fp_text: true, visible_items: DEFAULT_VISIBLE_ITEMS.to_vec() }
    }
}

impl BoardVisibility {
    pub fn from_local_settings(settings: &LocalSettings) -> BoardVisibility {
        let mut visibility = BoardVisibility::default();
        if let Some(bits) = settings.get("board.visible_layers").and_then(|v| v.as_str()).and_then(|hex| parse_hex_bits(hex, PCB_LAYER_ID_COUNT as u32)) {
            visibility.visible_layers = Lset(bits);
        }
        let Some(value) = settings.get("board.visible_items") else {
            return visibility;
        };
        let names: Vec<String> = value.as_array().into_iter().flatten().filter_map(|entry| entry.as_str().map(str::to_string)).collect();
        let user = visible_user_layers(&names);
        visibility.fp_values = user.contains(&LAYER_FP_VALUES);
        visibility.fp_references = user.contains(&LAYER_FP_REFERENCES);
        visibility.fp_text = user.contains(&LAYER_FP_TEXT);
        visibility.visible_items.retain(|item| !VISIBILITY_LAYERS.iter().any(|(_, layer)| layer == item));
        visibility.visible_items.extend(user);
        visibility
    }

    pub fn is_element_visible(&self, layer: i32) -> bool {
        self.visible_items.contains(&layer)
    }

    fn is_layer_visible(&self, board: &Board, layer: PcbLayerId) -> bool {
        board.enabled_layers.contains(layer) && self.visible_layers.contains(layer)
    }
}

pub fn pcb_text_bbox(board: &Board, footprint: Option<&Footprint>, text: &Text) -> Box2I {
    let base = &text.base;
    let angle = draw_rotation(base, footprint.is_some());
    let item = TextItem { shown_text: shown_text(board, footprint, text, 0), draw_pos: base.pos, attributes: attributes(base, base.angle) };
    let font_box = item.text_box(-1, &Metrics::DEFAULT);
    let mut rect = font_box.geom();
    if text.knockout {
        let pen_width = base.effective_pen_width();
        rect.inflate_by((f64::from(pen_width) / 2.0).round().max((f64::from(base.size.y) / 9.0).round()) as i32);
    }
    if angle.degrees() != 0.0 {
        rect = rect.bounding_box_rotated(base.pos, geom_angle(angle));
    }
    rect
}

pub fn footprint_bbox(board: &Board, visibility: &BoardVisibility, footprint: &Footprint, include_text: bool) -> Box2I {
    let max_error = board.design.max_error;
    let mut texts: Vec<&Text> = Vec::new();
    let mut bbox = Box2I::new(footprint.pos, V2L::new(0, 0));
    bbox.inflate_by(mm_to_iu(0.25));
    let footprint_side = footprint.side();
    for item in &footprint.drawings {
        if footprint.private_layers.contains(item.layer()) {
            continue;
        }
        if let Drawing::ReferenceImage(_) = item {
            continue;
        }
        if let Drawing::Text(text) = item {
            texts.push(text);
            continue;
        }
        if !include_text && footprint_side != UNDEFINED_LAYER {
            if let Drawing::Dimension(_) = item {
                continue;
            }
            if [CMTS_USER, DWGS_USER, ECO1_USER, ECO2_USER].contains(&item.layer()) {
                continue;
            }
        }
        let item_box = match item {
            Drawing::Shape(shape) => shape.base.bounding_box(max_error),
            Drawing::Dimension(dim) => dimension_bbox(board, Some(footprint), dim),
            Drawing::TextBox(textbox) => textbox.shape.bounding_box(max_error),
            Drawing::Table(table) => table_bbox(table, max_error),
            Drawing::Barcode(barcode) => barcode.bounding_box(board, Some(footprint)),
            Drawing::Target(target) => target_bbox(target),
            Drawing::Text(_) | Drawing::ReferenceImage(_) => unreachable!("footprint texts and images are skipped above"),
        };
        bbox.merge(&item_box);
    }
    let fields: Vec<&Text> = footprint.fields.iter().filter(|f| f.id != FieldId::Reference && f.id != FieldId::Value).map(|f| &f.text).collect();
    for pad in &footprint.pads {
        bbox.merge(&pad.build_effective_shapes(max_error).bbox);
    }
    for zone in &footprint.zones {
        bbox.merge(&zone_bbox(zone));
    }
    for point in &footprint.points {
        bbox.merge(&Box2I::by_center(point.pos, V2L::new(i64::from(point.size), i64::from(point.size))));
    }
    let no_draw_items = footprint.drawings.is_empty() && footprint.pads.is_empty() && footprint.zones.is_empty();
    if include_text || no_draw_items {
        for text in texts.iter() {
            if !footprint.private_layers.contains(text.layer) {
                bbox.merge(&pcb_text_bbox(board, Some(footprint), text));
            }
        }
        for text in fields {
            if !footprint.private_layers.contains(text.layer) && text.base.visible {
                bbox.merge(&pcb_text_bbox(board, Some(footprint), text));
            }
        }
        let field = |id| footprint.fields.iter().find(|f| f.id == id).map(|f| &f.text);
        if let Some(value) = field(FieldId::Value) {
            let layer_visible = visibility.is_layer_visible(board, value.layer) && visibility.fp_values && visibility.fp_text;
            if (value.base.visible && layer_visible) || no_draw_items {
                bbox.merge(&pcb_text_bbox(board, Some(footprint), value));
            }
        }
        if let Some(reference) = field(FieldId::Reference) {
            let layer_visible = visibility.is_layer_visible(board, reference.layer) && visibility.fp_references && visibility.fp_text;
            if (reference.base.visible && layer_visible) || no_draw_items {
                bbox.merge(&pcb_text_bbox(board, Some(footprint), reference));
            }
        }
    }
    bbox
}

pub fn reference_image_bbox(image: &ReferenceImage) -> Box2I {
    let data = base64_decode(&image.data).unwrap_or_default();
    let pixels = png_size(&data).unwrap_or(V2::ZERO);
    let scaling = 25_400_000.0 / f64::from(png_ppi(&data)) * image.scale;
    let size = V2L::new(i64::from(ki_round(f64::from(pixels.x) * scaling)), i64::from(ki_round(f64::from(pixels.y) * scaling)));
    Box2I::by_center(image.pos, size)
}

pub fn compute_bounding_box(board: &Board, visibility: &BoardVisibility, board_edges_only: bool, physical_layers_only: bool) -> Box2I {
    let max_error = board.design.max_error;
    let mut bbox = Box2I::default();
    let mut visible = visibility.visible_layers;
    if physical_layers_only {
        visible = visible.and(Lset::all_cu().or(Lset::of(&[F_SILKS, B_SILKS, F_MASK, B_MASK, F_PASTE, B_PASTE, F_ADHES, B_ADHES])));
    }
    if board_edges_only {
        visible.set(EDGE_CUTS);
    }
    for item in &board.drawings {
        if board_edges_only && (item.layer() != EDGE_CUTS || !matches!(item, Drawing::Shape(_))) {
            continue;
        }
        if !item.layer_set().and(visible).any() {
            continue;
        }
        let item_box = match item {
            Drawing::Shape(shape) => shape.base.bounding_box(max_error),
            Drawing::Text(text) => pcb_text_bbox(board, None, text),
            Drawing::Dimension(dim) => dimension_bbox(board, None, dim),
            Drawing::Target(target) => target_bbox(target),
            Drawing::TextBox(textbox) => textbox.shape.bounding_box(max_error),
            Drawing::Table(table) => table_bbox(table, max_error),
            Drawing::Barcode(barcode) => barcode.bounding_box(board, None),
            Drawing::ReferenceImage(image) => reference_image_bbox(image),
        };
        bbox.merge(&item_box);
    }
    for footprint in &board.footprints {
        if board_edges_only {
            for item in &footprint.drawings {
                if let Drawing::Shape(shape) = item {
                    if shape.layer == EDGE_CUTS {
                        bbox.merge(&shape.base.bounding_box(max_error));
                    }
                }
            }
        } else if visible.contains(footprint.layer) {
            bbox.merge(&footprint_bbox(board, visibility, footprint, true));
        }
    }
    if !board_edges_only {
        for track in &board.tracks {
            let layers = match track {
                BoardTrack::Via(via) => via.board_layer_set(board),
                BoardTrack::Track(track) => track.layer_set(),
            };
            if layers.and(visible).any() {
                bbox.merge(&match track {
                    BoardTrack::Via(via) => via.bounding_box(),
                    BoardTrack::Track(track) => track.bounding_box(board),
                });
            }
        }
        for zone in &board.zones {
            if zone.layers.and(visible).any() {
                bbox.merge(&zone_bbox(zone));
            }
        }
        for point in &board.points {
            bbox.merge(&Box2I::by_center(point.pos, V2L::new(i64::from(point.size), i64::from(point.size))));
        }
    }
    bbox
}
