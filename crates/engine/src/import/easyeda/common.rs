// Port of KiCad 10.0.8 the helpers the EasyEDA importers call: UnescapeHTML of common/string_utils.cpp,
// FOOTPRINT::IsOnLayer and FOOTPRINT::GetLayerBoundingBox of pcbnew/footprint.cpp, PCB_TEXT::GetBoundingBox of
// pcbnew/pcb_text.cpp and EDA_SHAPE::SetPolyShape of include/eda_shape.h.

pub use crate::import::common::string_utils::unescape_html;

use crate::font::{Metrics, TextItem};
use crate::geom::box2::Box2I;
use crate::geom::eda_angle::EdaAngle as GeomAngle;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::vector2d::V2L;
use crate::pcb::board::Board;
use crate::pcb::connectivity::items::zone_bbox;
use crate::pcb::footprint::Footprint;
use crate::pcb::item::Drawing;
use crate::pcb::layer::{Lset, PcbLayerId};
use crate::pcb::shape::{EdaShape, PolySet};
use crate::pcb::text::Text;
use crate::pcb::text_polygons::{attributes, knockout_text_margin};
use crate::pcb::text_vars::shown_text;
use crate::pcb::trigo::ANGLE_0;

pub use crate::import::common::chain::line_chain;

pub fn poly_set(set: &ShapePolySet) -> PolySet {
    set.cpolygons().iter().map(|polygon| polygon.iter().map(line_chain).collect()).collect()
}

pub fn set_poly_shape(shape: &mut EdaShape, set: &ShapePolySet) {
    let mut set = set.clone();
    if set.has_holes() {
        set.fracture(true);
    }
    shape.poly = poly_set(&set);
}

pub fn footprint_is_on_layer(footprint: &Footprint, layer: PcbLayerId) -> bool {
    footprint.pads.iter().any(|pad| pad.padstack.layer_set.contains(layer))
        || footprint.zones.iter().any(|zone| zone.layers.contains(layer))
        || footprint.fields.iter().any(|field| field.text.layer == layer)
        || footprint.drawings.iter().any(|drawing| drawing.layer_set().contains(layer))
}

pub fn footprint_text_bbox(board: &Board, footprint: &Footprint, text: &Text) -> Box2I {
    let base = &text.base;
    let angle = text.draw_rotation(Some(&footprint.frame()));
    let item = TextItem { shown_text: shown_text(board, Some(footprint), text, 0), draw_pos: base.pos, attributes: attributes(base, angle) };
    let font_box = item.text_box(-1, &Metrics::DEFAULT);
    let mut rect = Box2I::new(font_box.pos, V2L::new(font_box.width, font_box.height));
    if text.knockout {
        rect.inflate_by(knockout_text_margin(base.size, base.effective_pen_width()));
    }
    if angle != ANGLE_0 {
        rect = rect.bounding_box_rotated(base.pos, GeomAngle::degrees(angle.degrees()));
    }
    rect
}

pub fn footprint_layer_bbox(board: &Board, footprint: &Footprint, layers: Lset, max_error: i32) -> Box2I {
    let mut bbox = Box2I::default();
    for drawing in &footprint.drawings {
        if footprint.private_layers.contains(drawing.layer()) {
            continue;
        }
        if !layers.and(drawing.layer_set()).any() {
            continue;
        }
        match drawing {
            Drawing::Shape(shape) => {
                bbox.merge(&shape.base.bounding_box(max_error));
            }
            Drawing::Text(text) => {
                bbox.merge(&footprint_text_bbox(board, footprint, text));
            }
            _ => {}
        }
    }
    for pad in &footprint.pads {
        if !layers.and(pad.padstack.layer_set).any() {
            continue;
        }
        bbox.merge(&pad.build_effective_shapes(max_error).bbox);
    }
    for zone in &footprint.zones {
        if !layers.and(zone.layers).any() {
            continue;
        }
        bbox.merge(&zone_bbox(zone));
    }
    bbox
}
