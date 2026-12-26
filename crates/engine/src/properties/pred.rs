// Port of KiCad 10.0.8, the SetAvailableFunc, SetWriteableFunc, OverrideAvailability and OverrideWriteability predicates of the property registrations, one module per KiCad source file.

use crate::pcb::layer::{B_CU, F_CU, PcbLayerId};
use crate::pcb::padstack::{DrillShape, Padstack, PadShape, PadstackMode, PostMachiningMode};

use super::item::{Cx, ItemRef};

fn backdrill_sides(padstack: &Padstack) -> (bool, bool) {
    let has = |side: PcbLayerId| {
        [&padstack.secondary_drill, &padstack.tertiary_drill].iter().any(|d| d.size.x > 0 && d.start == side)
    };
    (has(F_CU), has(B_CU))
}

pub(crate) fn shape_type(item: &ItemRef) -> Option<i32> {
    match item {
        ItemRef::PcbShape(s) => Some(s.base.shape as i32),
        ItemRef::PcbTextBox(t) => Some(t.shape.shape as i32),
        ItemRef::PcbTableCell(c) => Some(c.textbox.shape.shape as i32),
        ItemRef::SchShape(s) => Some(s.kind as i32),
        ItemRef::SchTextBox(_) => Some(RECTANGLE),
        _ => None,
    }
}

const SEGMENT: i32 = 0;
const RECTANGLE: i32 = 1;
const ARC: i32 = 2;
const CIRCLE: i32 = 3;
const POLY: i32 = 4;
const BEZIER: i32 = 5;
const ELLIPSE: i32 = 6;
const ELLIPSE_ARC: i32 = 7;

pub mod board_item {
    use super::*;

    pub fn is_not_footprint_holder(cx: &Cx, _: &ItemRef) -> bool {
        !(cx.has_board && cx.footprint_holder)
    }
}

pub mod board_connected_item {
    use super::*;

    pub fn supports_teardrops(cx: &Cx, item: &ItemRef) -> bool {
        cx.has_board && !cx.legacy_teardrops && matches!(item, ItemRef::Pad(_) | ItemRef::Via(_))
    }

    pub fn supports_teardrop_prefer_zone_setting(cx: &Cx, item: &ItemRef) -> bool {
        cx.has_board && !cx.legacy_teardrops && matches!(item, ItemRef::Pad(_))
    }
}

pub mod eda_text {
    use super::*;

    pub fn is_field(_: &Cx, item: &ItemRef) -> bool {
        matches!(item, ItemRef::PcbField(_) | ItemRef::SchField(_))
    }
}

pub mod pcb_text {
    use super::*;

    pub fn is_footprint_text(cx: &Cx, item: &ItemRef) -> bool {
        matches!(item, ItemRef::PcbText(_)) && cx.in_footprint
    }
}

pub mod eda_shape {
    use super::*;

    pub fn is_not_polygon_or_circle(_: &Cx, item: &ItemRef) -> bool {
        shape_type(item).is_some_and(|t| t != POLY && t != CIRCLE)
    }

    pub fn is_circle(_: &Cx, item: &ItemRef) -> bool {
        shape_type(item) == Some(CIRCLE)
    }

    pub fn is_ellipse(_: &Cx, item: &ItemRef) -> bool {
        matches!(shape_type(item), Some(ELLIPSE | ELLIPSE_ARC))
    }

    pub fn is_ellipse_arc(_: &Cx, item: &ItemRef) -> bool {
        shape_type(item) == Some(ELLIPSE_ARC)
    }

    pub fn is_rectangle(_: &Cx, item: &ItemRef) -> bool {
        shape_type(item) == Some(RECTANGLE)
    }

    pub fn has_line_ends(_: &Cx, item: &ItemRef) -> bool {
        matches!(item, ItemRef::PcbShape(shape) if shape.base.has_line_endings())
    }

    pub fn eda_shape_angle_avail(_: &Cx, item: &ItemRef) -> bool {
        shape_type(item) == Some(ARC)
    }

    pub fn fill_available(_: &Cx, item: &ItemRef) -> bool {
        if matches!(item, ItemRef::PcbTableCell(_) | ItemRef::PcbTextBox(_)) {
            return false;
        }
        matches!(shape_type(item), Some(POLY | RECTANGLE | CIRCLE | BEZIER | ELLIPSE))
    }
}

pub mod pcb_shape {
    use super::*;

    fn pcb_shape_type(item: &ItemRef) -> Option<i32> {
        matches!(item, ItemRef::PcbShape(_)).then(|| shape_type(item)).flatten()
    }

    pub fn is_polygon(_: &Cx, item: &ItemRef) -> bool {
        pcb_shape_type(item) == Some(POLY)
    }

    pub fn is_not_bezier_or_ellipse_arc(_: &Cx, item: &ItemRef) -> bool {
        pcb_shape_type(item).is_none_or(|t| t != BEZIER && t != ELLIPSE_ARC)
    }

    pub fn is_polygon_or_ellipse(_: &Cx, item: &ItemRef) -> bool {
        matches!(pcb_shape_type(item), Some(POLY | ELLIPSE | ELLIPSE_ARC))
    }

    pub fn is_not_circle_or_ellipse(_: &Cx, item: &ItemRef) -> bool {
        pcb_shape_type(item).is_none_or(|t| !matches!(t, CIRCLE | ELLIPSE | ELLIPSE_ARC))
    }

    pub fn is_circle(_: &Cx, item: &ItemRef) -> bool {
        pcb_shape_type(item) == Some(CIRCLE)
    }

    pub fn is_copper(_: &Cx, item: &ItemRef) -> bool {
        matches!(item, ItemRef::PcbShape(s) if s.layer.is_copper())
    }

    pub fn is_external_cu_layer(_: &Cx, item: &ItemRef) -> bool {
        matches!(item, ItemRef::PcbShape(s) if s.layer == F_CU || s.layer == B_CU)
    }

    pub fn show_number_box_property(cx: &Cx, item: &ItemRef) -> bool {
        pcb_shape_type(item) == Some(RECTANGLE) && cx.pad_edit_mode
    }

    pub fn show_spoke_template_property(cx: &Cx, item: &ItemRef) -> bool {
        pcb_shape_type(item) == Some(SEGMENT) && cx.pad_edit_mode
    }
}

pub mod pad {
    use super::*;

    fn pad<'a>(item: &'a ItemRef) -> Option<&'a crate::pcb::pad::Pad> {
        match item {
            ItemRef::Pad(p) => Some(p),
            _ => None,
        }
    }

    pub fn has_normal_padstack(_: &Cx, item: &ItemRef) -> bool {
        pad(item).is_none_or(|p| p.padstack.mode == PadstackMode::Normal)
    }

    pub fn has_round_radius(_: &Cx, item: &ItemRef) -> bool {
        pad(item).is_some_and(|p| {
            p.padstack.mode == PadstackMode::Normal && matches!(p.shape(F_CU), PadShape::RoundRect | PadShape::ChamferedRect)
        })
    }

    pub fn is_copper_pad(_: &Cx, item: &ItemRef) -> bool {
        use crate::pcb::pad::PadAttrib;
        pad(item).is_some_and(|p| p.attribute != PadAttrib::Npth)
    }

    pub fn pad_can_have_hole(_: &Cx, item: &ItemRef) -> bool {
        use crate::pcb::pad::PadAttrib;
        pad(item).is_some_and(|p| matches!(p.attribute, PadAttrib::Pth | PadAttrib::Npth))
    }

    pub fn pad_size_y_avail(_: &Cx, item: &ItemRef) -> bool {
        match pad(item) {
            Some(p) => p.padstack.mode == PadstackMode::Normal && p.shape(F_CU) != PadShape::Circle,
            None => true,
        }
    }

    pub fn pad_hole_size_y_avail(_: &Cx, item: &ItemRef) -> bool {
        pad(item).is_none_or(|p| p.padstack.drill.shape != DrillShape::Circle)
    }

    fn circle_hole<'a>(item: &'a ItemRef) -> Option<&'a crate::pcb::pad::Pad> {
        pad(item).filter(|p| p.padstack.drill.shape == DrillShape::Circle)
    }

    pub fn pad_top_post_machining_avail(_: &Cx, item: &ItemRef) -> bool {
        circle_hole(item).is_some()
    }

    pub fn pad_bottom_post_machining_avail(_: &Cx, item: &ItemRef) -> bool {
        circle_hole(item).is_some()
    }

    pub fn pad_top_post_machining_size_avail(_: &Cx, item: &ItemRef) -> bool {
        circle_hole(item).is_some_and(|p| p.padstack.front_post_machining.mode.is_some())
    }

    pub fn pad_bottom_post_machining_size_avail(_: &Cx, item: &ItemRef) -> bool {
        circle_hole(item).is_some_and(|p| p.padstack.back_post_machining.mode.is_some())
    }

    pub fn pad_top_counterbore_depth_avail(_: &Cx, item: &ItemRef) -> bool {
        circle_hole(item).is_some_and(|p| p.padstack.front_post_machining.mode == Some(PostMachiningMode::Counterbore))
    }

    pub fn pad_bottom_counterbore_depth_avail(_: &Cx, item: &ItemRef) -> bool {
        circle_hole(item).is_some_and(|p| p.padstack.back_post_machining.mode == Some(PostMachiningMode::Counterbore))
    }

    pub fn pad_top_countersink_angle_avail(_: &Cx, item: &ItemRef) -> bool {
        circle_hole(item).is_some_and(|p| p.padstack.front_post_machining.mode == Some(PostMachiningMode::Countersink))
    }

    pub fn pad_bottom_countersink_angle_avail(_: &Cx, item: &ItemRef) -> bool {
        circle_hole(item).is_some_and(|p| p.padstack.back_post_machining.mode == Some(PostMachiningMode::Countersink))
    }

    pub fn pad_bottom_backdrill_size_avail(_: &Cx, item: &ItemRef) -> bool {
        circle_hole(item).is_some_and(|p| backdrill_sides(&p.padstack).1)
    }

    pub fn pad_bottom_backdrill_must_cut_avail(cx: &Cx, item: &ItemRef) -> bool {
        pad_bottom_backdrill_size_avail(cx, item)
    }

    pub fn pad_top_backdrill_size_avail(_: &Cx, item: &ItemRef) -> bool {
        circle_hole(item).is_some_and(|p| backdrill_sides(&p.padstack).0)
    }

    pub fn pad_top_backdrill_must_cut_avail(cx: &Cx, item: &ItemRef) -> bool {
        pad_top_backdrill_size_avail(cx, item)
    }
}

pub mod pcb_track {
    use super::*;
    use crate::pcb::track::ViaType;

    pub fn is_external_layer_track(_: &Cx, item: &ItemRef) -> bool {
        matches!(item, ItemRef::Track(t) if t.layer == F_CU || t.layer == B_CU)
    }

    fn via<'a>(item: &'a ItemRef) -> Option<&'a crate::pcb::track::Via> {
        match item {
            ItemRef::Via(v) => Some(v),
            _ => None,
        }
    }

    pub fn can_have_backdrill(_: &Cx, item: &ItemRef) -> bool {
        via(item).is_some_and(|v| {
            v.via_type == ViaType::Through || {
                let (top, bottom) = backdrill_sides(&v.padstack);
                top || bottom
            }
        })
    }

    pub fn pcb_via_bottom_backdrill_size_avail(_: &Cx, item: &ItemRef) -> bool {
        via(item).is_some_and(|v| backdrill_sides(&v.padstack).1)
    }

    pub fn pcb_via_bottom_backdrill_must_cut_avail(cx: &Cx, item: &ItemRef) -> bool {
        pcb_via_bottom_backdrill_size_avail(cx, item)
    }

    pub fn pcb_via_top_backdrill_size_avail(_: &Cx, item: &ItemRef) -> bool {
        via(item).is_some_and(|v| backdrill_sides(&v.padstack).0)
    }

    pub fn pcb_via_top_backdrill_must_cut_avail(cx: &Cx, item: &ItemRef) -> bool {
        pcb_via_top_backdrill_size_avail(cx, item)
    }

    pub fn pcb_via_front_post_machining_size_avail(_: &Cx, item: &ItemRef) -> bool {
        via(item).is_some_and(|v| v.padstack.front_post_machining.mode.is_some())
    }

    pub fn pcb_via_front_post_machining_depth_avail(_: &Cx, item: &ItemRef) -> bool {
        via(item).is_some_and(|v| v.padstack.front_post_machining.mode == Some(PostMachiningMode::Counterbore))
    }

    pub fn pcb_via_front_post_machining_angle_avail(_: &Cx, item: &ItemRef) -> bool {
        via(item).is_some_and(|v| v.padstack.front_post_machining.mode == Some(PostMachiningMode::Countersink))
    }

    pub fn pcb_via_back_post_machining_size_avail(_: &Cx, item: &ItemRef) -> bool {
        via(item).is_some_and(|v| v.padstack.back_post_machining.mode.is_some())
    }

    pub fn pcb_via_back_post_machining_depth_avail(_: &Cx, item: &ItemRef) -> bool {
        via(item).is_some_and(|v| v.padstack.back_post_machining.mode == Some(PostMachiningMode::Counterbore))
    }

    pub fn pcb_via_back_post_machining_angle_avail(_: &Cx, item: &ItemRef) -> bool {
        via(item).is_some_and(|v| v.padstack.back_post_machining.mode == Some(PostMachiningMode::Countersink))
    }
}

pub mod zone {
    use super::*;
    use crate::pcb::zone::{IslandRemovalMode, ZoneFillMode};

    fn zone<'a>(item: &'a ItemRef) -> Option<&'a crate::pcb::zone::Zone> {
        match item {
            ItemRef::Zone(z) => Some(z),
            _ => None,
        }
    }

    pub fn is_copper_zone(_: &Cx, item: &ItemRef) -> bool {
        zone(item).is_some_and(|z| !z.is_rule_area && z.first_layer().is_copper())
    }

    pub fn is_rule_area(_: &Cx, item: &ItemRef) -> bool {
        zone(item).is_some_and(|z| z.is_rule_area)
    }

    pub fn is_hatched_fill(_: &Cx, item: &ItemRef) -> bool {
        zone(item).is_some_and(|z| z.fill_mode == ZoneFillMode::HatchPattern)
    }

    pub fn is_area_based_island_removal(_: &Cx, item: &ItemRef) -> bool {
        zone(item).is_some_and(|z| z.island_removal_mode == IslandRemovalMode::Area)
    }
}

pub mod pcb_barcode {
    use super::*;
    use crate::pcb::barcode::BarcodeKind;

    pub fn has_knockout(_: &Cx, item: &ItemRef) -> bool {
        matches!(item, ItemRef::Barcode(b) if b.knockout)
    }

    pub fn is_q_r_code(_: &Cx, item: &ItemRef) -> bool {
        matches!(item, ItemRef::Barcode(b) if matches!(b.kind, BarcodeKind::QrCode | BarcodeKind::MicroQrCode))
    }
}
