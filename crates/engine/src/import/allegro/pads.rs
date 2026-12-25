// Port of KiCad 10.0.8 pcbnew/pcb_io/allegro/allegro_builder.cpp: buildPadItems.

use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::import::easyeda::common::set_poly_shape;
use crate::import::easyeda::pcb_parser::{smd_mask, unplated_hole_mask};
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::{CopperLayerProps, DrillShape, PadShape, Padstack, PadstackMode, Primitive};
use crate::pcb::shape::{FillType, Shape, ShapeType};

use super::block_types::{pad_type, Padstack as PadstackBlock, PadstackComponent};
use super::builder::Builder;
use super::structs::FmtVer;

const RECT_CHAMFER_ALL: i32 = 15;

const LAYER_SLOT_ANTIPAD: usize = 0;
const LAYER_SLOT_THERMAL_RELIEF: usize = 1;
const LAYER_SLOT_PAD: usize = 2;

const SOLDERMASK_TOP_V16X: usize = 0;
const PASTEMASK_TOP_V16X: usize = 5;
const SOLDERMASK_TOP_V165: usize = 1;
const PASTEMASK_TOP_V165: usize = 6;
const SOLDERMASK_TOP_V17X: usize = 14;
const SOLDERMASK_BOT_V17X: usize = 15;
const PASTEMASK_TOP_V17X: usize = 16;
const PASTEMASK_BOT_V17X: usize = 17;

fn copper_props_equal(a: &CopperLayerProps, b: &CopperLayerProps) -> bool {
    a.shape == b.shape
        && a.zone_connection == b.zone_connection
        && a.thermal_spoke_width == b.thermal_spoke_width
        && a.thermal_spoke_angle == b.thermal_spoke_angle
        && a.thermal_gap == b.thermal_gap
        && a.clearance == b.clearance
        && a.custom_shapes.len() == b.custom_shapes.len()
}

fn custom_poly_primitive(outline: &ShapeLineChain) -> Primitive {
    let mut shape = Shape::new(ShapeType::Poly);
    set_poly_shape(&mut shape.base, &ShapePolySet::from_outline(outline));
    shape.base.fill = FillType::FilledShape;
    shape.base.stroke.width = 0;
    Primitive { shape, proxy: false }
}

impl Builder<'_> {
    fn rect_like_props(&self, component: &PadstackComponent, shape: PadShape, size: V2) -> CopperLayerProps {
        let mut props = CopperLayerProps::default();
        props.shape.shape = shape;
        props.shape.size = size;
        props.shape.offset = self.scale_point(component.x3, component.x4);
        props
    }

    fn corner_ratio(component: &PadstackComponent) -> f64 {
        let min_dim = component.w.abs().min(component.h.abs());
        match component.z1 {
            Some(z1) if z1 > 0 && min_dim > 0 => f64::from(z1) / f64::from(min_dim),
            _ => 0.25,
        }
    }

    fn copper_props_for(&mut self, name: &str, index: usize, component: &PadstackComponent) -> Option<CopperLayerProps> {
        let size_wh = self.scale_size(component.w, component.h);
        let props = match component.kind {
            pad_type::RECTANGLE => self.rect_like_props(component, PadShape::Rectangle, size_wh),
            pad_type::SQUARE => {
                let size = self.scale_size(component.w, component.w);
                self.rect_like_props(component, PadShape::Rectangle, size)
            }
            pad_type::CIRCLE => self.rect_like_props(component, PadShape::Circle, size_wh),
            pad_type::OBLONG_X | pad_type::OBLONG_Y => self.rect_like_props(component, PadShape::Oval, size_wh),
            pad_type::ROUNDED_RECTANGLE => {
                let mut props = self.rect_like_props(component, PadShape::RoundRect, size_wh);
                props.shape.round_rect_radius_ratio = Self::corner_ratio(component);
                props
            }
            pad_type::CHAMFERED_RECTANGLE => {
                let mut props = self.rect_like_props(component, PadShape::ChamferedRect, size_wh);
                props.shape.chamfered_rect_ratio = Self::corner_ratio(component);
                props.shape.chamfered_rect_positions = RECT_CHAMFER_ALL;
                props
            }
            pad_type::OCTAGON => {
                let mut props = self.rect_like_props(component, PadShape::ChamferedRect, size_wh);
                props.shape.chamfered_rect_ratio = 1.0 - 1.0 / 2.0_f64.sqrt();
                props.shape.chamfered_rect_positions = RECT_CHAMFER_ALL;
                props
            }
            pad_type::SHAPE_SYMBOL => {
                let mut props = CopperLayerProps::default();
                if let Some(shape_block) = self.expect_block(component.shape_ptr, 0x28) {
                    let shape_data = super::builder::data_as!(shape_block, Shape);
                    let mut outline = self.build_segment_chain(shape_data.first_segment_ptr);
                    if outline.point_count() >= 3 {
                        outline.set_closed(true);
                        props.shape.shape = PadShape::Custom;
                        props.shape.anchor_shape = PadShape::Circle;
                        props.shape.offset = self.scale_point(component.x3, component.x4);
                        let bbox = outline.bbox(0);
                        let anchor = ((bbox.width().min(bbox.height()) / 4) as i32).max(1);
                        props.shape.size = V2::new(anchor, anchor);
                        props.custom_shapes.push(custom_poly_primitive(&outline));
                    }
                }
                props
            }
            pad_type::PENTAGON => {
                let mut props = CopperLayerProps::default();
                props.shape.shape = PadShape::Custom;
                props.shape.anchor_shape = PadShape::Circle;
                props.shape.offset = self.scale_point(component.x3, component.x4);
                let w = component.w.max(300);
                let h = component.h.max(220);
                let mut outline = ShapeLineChain::new();
                for (x, y) in [(0, -h / 2), (w / 2, -h / 6), (w / 3, h / 2), (-w / 3, h / 2), (-w / 2, -h / 6)] {
                    outline.append(self.scale_point(x, y), false);
                }
                outline.set_closed(true);
                let bbox = outline.bbox(0);
                let anchor = ((bbox.width().min(bbox.height()) / 7) as i32).max(1);
                props.shape.size = V2::new(anchor, anchor);
                props.custom_shapes.push(custom_poly_primitive(&outline));
                props
            }
            other => {
                self.warn(&format!("Padstack {name}: unhandled copper pad shape type {other} on layer {index}"));
                CopperLayerProps::default()
            }
        };
        Some(props)
    }

    pub fn build_pad_items(&mut self, padstack: &PadstackBlock, pad_name: &str, net_code: i32) -> Pad {
        let name = self.db.string(padstack.pad_str);
        let mut copper_layers: Vec<Option<CopperLayerProps>> = vec![None; padstack.layer_count];
        let mut thermal_gap: Option<i32> = None;

        for i in 0..padstack.layer_count {
            let base = padstack.num_fixed_comp_entries + i * padstack.num_comps_per_layer;
            let pad_comp = padstack.components[base + LAYER_SLOT_PAD];
            let anti_pad_comp = padstack.components[base + LAYER_SLOT_ANTIPAD];
            let thermal_comp = padstack.components[base + LAYER_SLOT_THERMAL_RELIEF];

            if pad_comp.kind == pad_type::NULL {
                if anti_pad_comp.kind != pad_type::NULL {
                    self.warn(&format!("Padstack {name}: Copper layer {i} has no pad component, but has antipad"));
                }
                if thermal_comp.kind != pad_type::NULL {
                    self.warn(&format!("Copper layer {i} has no pad component, but has thermal relief"));
                }
                continue;
            }

            let mut props = self.copper_props_for(&name, i, &pad_comp).expect("every component yields properties");

            if anti_pad_comp.kind != pad_type::NULL {
                let clearance_x = self.scale_int((anti_pad_comp.w.wrapping_sub(pad_comp.w)) / 2);
                props.clearance = Some(clearance_x);
            }
            if thermal_comp.kind != pad_type::NULL && thermal_gap.is_none() && anti_pad_comp.kind != pad_type::NULL && pad_comp.w > 0 {
                let gap = self.scale_int((anti_pad_comp.w.wrapping_sub(pad_comp.w)) / 2);
                if gap > 0 {
                    thermal_gap = Some(gap);
                }
            }
            copper_layers[i] = Some(props);
        }

        let mut stack = Padstack::new();
        if !copper_layers.is_empty() {
            stack.layer_set = Pad::pth_mask();
            let last = copper_layers.len() - 1;
            let layers_equal = |from: usize, to: usize| {
                (from + 1..to).all(|i| match (&copper_layers[i - 1], &copper_layers[i]) {
                    (Some(a), Some(b)) => copper_props_equal(a, b),
                    _ => false,
                })
            };
            if copper_layers[0].is_some() && copper_layers[last].is_some() && layers_equal(0, copper_layers.len()) {
                stack.mode = PadstackMode::Normal;
                *stack.copper_layer_mut(F_CU) = copper_layers[0].clone().expect("checked above");
            } else if copper_layers[0].is_some() && copper_layers[last].is_some() && layers_equal(1, copper_layers.len() - 1) {
                stack.mode = PadstackMode::FrontInnerBack;
                *stack.copper_layer_mut(F_CU) = copper_layers[0].clone().expect("checked above");
                *stack.copper_layer_mut(B_CU) = copper_layers[last].clone().expect("checked above");
                if copper_layers.len() > 2 && let Some(inner) = &copper_layers[1] {
                    *stack.copper_layer_mut(IN1_CU) = inner.clone();
                }
            } else {
                stack.mode = PadstackMode::Custom;
                for (i, props) in copper_layers.iter().enumerate() {
                    let Some(props) = props else { continue };
                    let layer = if i == 0 {
                        F_CU
                    } else if i == last {
                        B_CU
                    } else {
                        PcbLayerId(IN1_CU.0 + (i as i32 - 1) * 2)
                    };
                    *stack.copper_layer_mut(layer) = props.clone();
                }
            }
        }

        let (mut drill_w, mut drill_h);
        if padstack.slot_y > 0 {
            drill_w = self.scale_int(padstack.slot_x as i32);
            drill_h = self.scale_int(padstack.slot_y as i32);
        } else {
            drill_w = self.scale_int(padstack.drill_size as i32);
            drill_h = 0;
        }
        if drill_h == 0 {
            drill_h = drill_w;
        }
        if drill_w != drill_h && padstack.layer_count > 0 {
            let first_pad = padstack.components[padstack.num_fixed_comp_entries + LAYER_SLOT_PAD];
            let pad_is_taller = first_pad.h.abs() > first_pad.w.abs();
            let drill_is_taller = drill_h > drill_w;
            if pad_is_taller != drill_is_taller {
                std::mem::swap(&mut drill_w, &mut drill_h);
            }
        }

        let is_smd = drill_w == 0 || padstack.layer_count == 1;
        if is_smd {
            stack.drill.size = V2::new(0, 0);
        } else {
            stack.drill.size = V2::new(drill_w, drill_h);
            stack.drill.shape = if drill_w != drill_h { DrillShape::Oblong } else { DrillShape::Circle };
        }

        let board_layers = self.board.copper_layer_count;
        let mut pad = Pad::new(V2::new(0, 0), board_layers);
        pad.padstack = stack;
        pad.number = pad_name.to_string();
        pad.net = net_code;

        if is_smd {
            pad.set_attribute(PadAttrib::Smd);
            pad.padstack.layer_set = smd_mask();
        } else if padstack.plated {
            pad.set_attribute(PadAttrib::Pth);
            pad.padstack.layer_set = Pad::pth_mask();
        } else {
            pad.set_attribute(PadAttrib::Npth);
            pad.padstack.layer_set = unplated_hole_mask();
        }

        if let Some(gap) = thermal_gap {
            pad.padstack.copper_layer_mut(F_CU).thermal_gap = Some(gap);
        }

        let version = self.db.fmt_ver;
        for i in 0..padstack.num_fixed_comp_entries {
            if padstack.components[i].kind != pad_type::NULL {
                continue;
            }
            let layer_set = &mut pad.padstack.layer_set;
            if version < FmtVer::V165 {
                if i == SOLDERMASK_TOP_V16X {
                    layer_set.reset(F_MASK);
                } else if i == PASTEMASK_TOP_V16X {
                    layer_set.reset(F_PASTE);
                }
            } else if version < FmtVer::V172 {
                if i == SOLDERMASK_TOP_V165 {
                    layer_set.reset(F_MASK);
                } else if i == PASTEMASK_TOP_V165 {
                    layer_set.reset(F_PASTE);
                }
            } else if i == SOLDERMASK_TOP_V17X {
                layer_set.reset(F_MASK);
            } else if i == SOLDERMASK_BOT_V17X {
                layer_set.reset(B_MASK);
            } else if i == PASTEMASK_TOP_V17X {
                layer_set.reset(F_PASTE);
            } else if i == PASTEMASK_BOT_V17X {
                layer_set.reset(B_PASTE);
            }
        }
        pad
    }
}
