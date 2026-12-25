// Port of KiCad 10.0.8 pcbnew/pcb_io/eagle/pcb_io_eagle.cpp: makeFootprint, the package* functions, and transferPad.

use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::pcb::footprint::{Footprint, LibId};
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::{PadShape, ZONE_CONNECTION_FULL};
use crate::pcb::polyline::{arc_to_segment_count, LineChain};
use crate::pcb::shape::{FillType, LineStyle, Shape, ShapeType, Stroke, ARC_HIGH_DEF};
use crate::pcb::text::{FieldId, Text};
use crate::pcb::trigo::{rotate_point, EdaAngle, ANGLE_0};
use crate::pcb::units::{ki_round, mm_to_iu};
use crate::pcb::zone::{HatchStyle, Zone};

use super::super::common::string_utils::unescape_html;
use super::parser::layer::{BRESTRICT, TRESTRICT, VRESTRICT};
use super::parser::*;
use super::pcb_io_eagle::*;
use super::pcb_io_eagle_elements::*;
use super::xml::XmlNode;

const RECT_CHAMFER_ALL: i32 = 15;

impl PcbIoEagle {
    pub(super) fn make_footprint(&mut self, package: &XmlNode, pkg_name: &str) -> Result<Footprint> {
        let mut footprint = Footprint::new();
        footprint.fpid = LibId::parse(pkg_name);
        field_mut(&mut footprint, FieldId::Value).text.layer = self.kicad_layer(27);
        for item in &package.children {
            match item.name.as_str() {
                "description" => footprint.lib_description = convert_description(&unescape_html(&item.node_content())),
                "wire" => self.package_wire(&mut footprint, item)?,
                "pad" => self.package_pad(&mut footprint, item)?,
                "text" => self.package_text(&mut footprint, item)?,
                "rectangle" => self.package_rectangle(&mut footprint, item)?,
                "polygon" => self.package_polygon(&mut footprint, item)?,
                "circle" => self.package_circle(&mut footprint, item)?,
                "hole" => self.package_hole(&mut footprint, item, false)?,
                "smd" => self.package_smd(&mut footprint, item)?,
                _ => {}
            }
        }
        Ok(footprint)
    }

    fn package_wire(&mut self, footprint: &mut Footprint, tree: &XmlNode) -> Result<()> {
        let w = Ewire::parse(tree)?;
        let layer = self.kicad_layer(w.layer);
        let start = Self::point(w.x1, w.y1);
        let end = Self::point(w.x2, w.y2);
        let mut width = w.width.to_pcb_units();
        if layer == UNDEFINED_LAYER {
            self.log_unmapped("wire", w.layer);
            return Ok(());
        }
        if width <= 0 {
            width = if self.library_cache { library_line_width(layer) } else { line_thickness(layer) };
        }
        let mut shape = match w.curve {
            None => {
                let mut shape = Shape::new(ShapeType::Segment);
                shape.base.start = start;
                shape.base.end = end;
                shape
            }
            Some(curve) => {
                let mut shape = Shape::new(ShapeType::Arc);
                shape.base.arc_center = convert_arc_center(start, end, curve).map_err(EagleError::Io)?;
                shape.base.start = start;
                shape.base.set_arc_angle_and_end(-EdaAngle(curve), true);
                shape
            }
        };
        shape.set_layer(layer);
        shape.base.stroke = Stroke::new(width, LineStyle::Solid);
        place_in_footprint(&mut shape, footprint);
        footprint.drawings.push(Drawing::Shape(shape));
        Ok(())
    }

    fn package_pad(&mut self, footprint: &mut Footprint, tree: &XmlNode) -> Result<()> {
        let mut e = Epad::parse(tree)?;
        let rules = &self.rules;
        let mut shape = PAD_UNDEF;
        let eagle_drillz = e.drill.map_or(0, Ecoord::to_pcb_units);
        let mut pad = Pad::new(footprint.pos, self.pad_copper_layers());
        self.transfer_pad(&e.common, &mut pad, footprint);
        if e.first == Some(true) && rules.ps_first != PAD_UNDEF {
            shape = rules.ps_first;
        } else if footprint.layer == F_CU && rules.ps_top != PAD_UNDEF {
            shape = rules.ps_top;
        } else if footprint.layer == B_CU && rules.ps_bottom != PAD_UNDEF {
            shape = rules.ps_bottom;
        }
        pad.padstack.drill.size = V2 { x: eagle_drillz, y: eagle_drillz };
        pad.padstack.layer_set = Lset::all_cu();
        self.min_hole = self.min_hole.min(eagle_drillz);
        if e.common.stop != Some(false) {
            pad.padstack.layer_set.set(B_MASK).set(F_MASK);
        }
        if shape == PAD_ROUND || shape == PAD_SQUARE || shape == PAD_OCTAGON {
            e.shape = Some(shape);
        }
        let props = &mut pad.padstack.copper_layer_mut(F_CU).shape;
        match e.shape {
            Some(PAD_ROUND) => props.shape = PadShape::Circle,
            Some(PAD_OCTAGON) => {
                props.shape = PadShape::ChamferedRect;
                props.chamfered_rect_positions = RECT_CHAMFER_ALL;
                props.chamfered_rect_ratio = 1.0 - std::f64::consts::FRAC_1_SQRT_2;
            }
            Some(PAD_LONG | PAD_OFFSET) => props.shape = PadShape::Oval,
            Some(PAD_SQUARE) => props.shape = PadShape::Rectangle,
            _ => {}
        }
        match e.diameter {
            Some(diameter) if diameter.value > 0 => {
                let diameter = diameter.to_pcb_units();
                pad.padstack.set_size(V2 { x: diameter, y: diameter }, F_CU);
            }
            _ => {
                let drillz = f64::from(pad.padstack.drill.size.x);
                let annulus = eagle_clamp(rules.rl_min_pad_top, drillz * rules.rv_pad_top, rules.rl_max_pad_top);
                let diameter = ki_round(drillz + 2.0 * annulus);
                pad.padstack.set_size(V2 { x: diameter, y: diameter }, F_CU);
            }
        }
        if pad.shape(F_CU) == PadShape::Oval {
            let mut size = pad.size(F_CU);
            size.x = (size.x * (100 + rules.ps_elongation_long)) / 100;
            pad.padstack.set_size(size, F_CU);
            if e.shape == Some(PAD_OFFSET) {
                let offset = ki_round(f64::from(size.x - size.y) / 2.0);
                pad.padstack.copper_layer_mut(F_CU).shape.offset = V2 { x: offset, y: 0 };
            }
        }
        if let Some(rot) = e.common.rot {
            pad.set_orientation(EdaAngle(rot.degrees));
        }
        pad.padstack.set_thermal_spoke_angle(ANGLE_0, F_CU);
        let size = pad.size(F_CU);
        let drill = pad.padstack.drill.size;
        if size.x > 0 && size.y > 0 && drill.x > 0 && drill.y > 0 {
            footprint.pads.push(pad);
        } else {
            let file = self.file_name.clone();
            self.log.error(&format!("Invalid zero-sized pad ignored in\nfile: {file}"));
        }
        Ok(())
    }

    fn package_text(&mut self, footprint: &mut Footprint, tree: &XmlNode) -> Result<()> {
        let t = Etext::parse(tree)?;
        let layer = self.kicad_layer(t.layer);
        if layer == UNDEFINED_LAYER {
            self.log_unmapped("text", t.layer);
            return Ok(());
        }
        let upper = t.text.to_uppercase();
        let item = if upper == ">NAME" && footprint.reference().is_empty() {
            let text = &mut field_mut(footprint, FieldId::Reference).text;
            text.base.text = "REF**".to_string();
            text
        } else if upper == ">VALUE" && footprint.value().is_empty() {
            let name = footprint.fpid.item.clone();
            let text = &mut field_mut(footprint, FieldId::Value).text;
            text.base.text = name;
            text
        } else {
            let mut text = Text::new_in_footprint(footprint.pos, footprint.layer);
            text.base.text = interpret_text(&t.text);
            footprint.drawings.push(Drawing::Text(Box::new(text)));
            let Some(Drawing::Text(text)) = footprint.drawings.last_mut() else { unreachable!() };
            text
        };
        item.base.pos = Self::point(t.x, t.y);
        item.layer = layer;
        let ratio = t.ratio.unwrap_or(8.0);
        let thickness = ki_round(f64::from(t.size.to_pcb_units()) * ratio / 100.0);
        item.base.stroke_width = thickness;
        item.base.set_text_size(Self::kicad_fontsize(t.size, thickness));
        let align = t.align.unwrap_or(BOTTOM_LEFT);
        let rot = t.rot.unwrap_or_default();
        item.base.keep_upright = !rot.spin;
        if rot.mirror {
            item.base.mirrored = true;
        }
        let (v, h) = kicad_alignment_from_eagle(align);
        item.base.h_align = h;
        item.base.v_align = v;
        item.base.set_text_angle(EdaAngle(rot.degrees));
        Ok(())
    }

    fn package_rectangle(&mut self, footprint: &mut Footprint, tree: &XmlNode) -> Result<()> {
        let r = Erect::parse(tree)?;
        if r.layer == TRESTRICT || r.layer == BRESTRICT || r.layer == VRESTRICT {
            let mut zone = Zone::new();
            self.set_keepout_settings_to_zone(&mut zone, r.layer);
            append_rect_corners(&mut zone, &r);
            if let Some(rot) = r.rot {
                rotate_zone(&mut zone, rect_center(&r), EdaAngle(rot.degrees));
            }
            set_border_display_style(&mut zone, HatchStyle::DiagonalEdge);
            footprint.zones.push(zone);
            return Ok(());
        }
        let layer = self.kicad_layer(r.layer);
        if layer == UNDEFINED_LAYER {
            self.log_unmapped("rectangle", r.layer);
            return Ok(());
        }
        let mut shape = filled_poly(layer);
        let p = Self::point;
        shape.base.poly = vec![vec![closed_chain(&[p(r.x1, r.y1), p(r.x2, r.y1), p(r.x2, r.y2), p(r.x1, r.y2)])]];
        if let Some(rot) = r.rot {
            let centre = shape.base.bounding_box(ARC_HIGH_DEF).centre();
            shape.base.rotate(centre, EdaAngle(rot.degrees), ARC_HIGH_DEF);
        }
        place_in_footprint(&mut shape, footprint);
        footprint.drawings.push(Drawing::Shape(shape));
        Ok(())
    }

    fn package_polygon(&mut self, footprint: &mut Footprint, tree: &XmlNode) -> Result<()> {
        let p = Epolygon::parse(tree)?;
        let mut pts = Vec::new();
        let mut vertices = p.vertices.clone();
        vertices.push(vertices[0].clone());
        for i in 0..vertices.len() - 1 {
            let v1 = &vertices[i];
            let start = Self::point(v1.x, v1.y);
            pts.push(start);
            if let Some(curve) = v1.curve {
                let v2 = &vertices[i + 1];
                let end = Self::point(v2.x, v2.y);
                let center = convert_arc_center(start, end, curve).map_err(EagleError::Io)?;
                let angle = curve.to_radians();
                let end_angle = f64::from(end.y - center.y).atan2(f64::from(end.x - center.x));
                let mut radius = (f64::from(center.x - start.x).powi(2) + f64::from(center.y - start.y).powi(2)).sqrt();
                if ki_round(radius) == 0 {
                    radius = 1.0;
                }
                let seg_count = arc_to_segment_count(ki_round(radius), ARC_HIGH_DEF, EdaAngle(curve));
                let delta = angle / f64::from(seg_count);
                let mut a = end_angle + angle;
                while (a - end_angle).abs() > delta.abs() {
                    pts.push(V2 { x: ki_round(radius * a.cos()), y: ki_round(radius * a.sin()) } + center);
                    a -= delta;
                }
            }
        }
        let layer = self.kicad_layer(p.layer);
        if (p.pour == POUR_CUTOUT && layer != UNDEFINED_LAYER) || p.layer == TRESTRICT || p.layer == BRESTRICT || p.layer == VRESTRICT {
            let mut zone = Zone::new();
            self.set_keepout_settings_to_zone(&mut zone, p.layer);
            add_zone_polygon(&mut zone, &ShapeLineChain::from_points(&pts, true));
            set_border_display_style(&mut zone, HatchStyle::DiagonalEdge);
            footprint.zones.push(zone);
            return Ok(());
        }
        if layer == UNDEFINED_LAYER {
            self.log_unmapped("polygon", p.layer);
            return Ok(());
        }
        let mut shape = filled_poly(layer);
        let mut poly = ShapePolySet::new();
        poly.new_outline();
        for pt in &pts {
            poly.append_xy(pt.x, pt.y, -1, -1, false);
        }
        poly.inflate(p.width.to_pcb_units() / 2, CornerStrategy::AllowAcuteCorners, ARC_HIGH_DEF, false);
        shape.base.poly = poly.cpolygons().iter().map(|polygon| polygon.iter().map(pcb_chain).collect()).collect();
        place_in_footprint(&mut shape, footprint);
        footprint.drawings.push(Drawing::Shape(shape));
        Ok(())
    }

    fn package_circle(&mut self, footprint: &mut Footprint, tree: &XmlNode) -> Result<()> {
        let e = Ecircle::parse(tree)?;
        let mut width = e.width.to_pcb_units();
        let mut radius = e.radius.to_pcb_units();
        if e.layer == TRESTRICT || e.layer == BRESTRICT || e.layer == VRESTRICT {
            let mut zone = Zone::new();
            self.set_keepout_settings_to_zone(&mut zone, e.layer);
            append_circle_zone(&mut zone, Self::point(e.x, e.y), radius, width);
            set_border_display_style(&mut zone, HatchStyle::DiagonalEdge);
            footprint.zones.push(zone);
            return Ok(());
        }
        let layer = self.kicad_layer(e.layer);
        if layer == UNDEFINED_LAYER {
            self.log_unmapped("circle", e.layer);
            return Ok(());
        }
        let mut shape = Shape::new(ShapeType::Circle);
        if width <= 0 {
            width = radius;
            radius /= 2;
            shape.base.fill = FillType::FilledShape;
        }
        shape.base.stroke = Stroke::new(width, LineStyle::Solid);
        shape.set_layer(layer);
        shape.base.start = Self::point(e.x, e.y);
        shape.base.end = V2 { x: Self::kicad_x(e.x) + radius, y: Self::kicad_y(e.y) };
        place_in_footprint(&mut shape, footprint);
        footprint.drawings.push(Drawing::Shape(shape));
        Ok(())
    }

    pub(super) fn package_hole(&mut self, footprint: &mut Footprint, tree: &XmlNode, center: bool) -> Result<()> {
        let e = Ehole::parse(tree)?;
        if e.drill.value == 0 {
            return Ok(());
        }
        let mut pad = Pad::new(footprint.pos, self.pad_copper_layers());
        pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Circle;
        pad.set_attribute(PadAttrib::Npth);
        let padpos = Self::point(e.x, e.y);
        if center {
            crate::core::pcb_item::move_footprint(footprint, padpos - footprint.pos);
            pad.pos = padpos;
        } else {
            pad.pos = padpos + footprint.pos;
        }
        let size = V2 { x: e.drill.to_pcb_units(), y: e.drill.to_pcb_units() };
        pad.padstack.drill.size = size;
        pad.padstack.set_size(size, F_CU);
        pad.padstack.layer_set = Pad::pth_mask();
        footprint.pads.push(pad);
        Ok(())
    }

    fn package_smd(&mut self, footprint: &mut Footprint, tree: &XmlNode) -> Result<()> {
        let e = Esmd::parse(tree)?;
        let rules = &self.rules;
        let layer = self.kicad_layer(e.layer);
        if !layer.is_copper() || e.dx.value == 0 || e.dy.value == 0 {
            return Ok(());
        }
        let mut pad = Pad::new(footprint.pos, self.pad_copper_layers());
        self.transfer_pad(&e.common, &mut pad, footprint);
        pad.padstack.copper_layer_mut(F_CU).shape.shape = PadShape::Rectangle;
        pad.set_attribute(PadAttrib::Smd);
        let pad_size = V2 { x: e.dx.to_pcb_units(), y: e.dy.to_pcb_units() };
        pad.padstack.set_size(pad_size, F_CU);
        if layer == F_CU {
            pad.padstack.layer_set = Lset::of(&[F_CU, F_PASTE, F_MASK]);
        } else if layer == B_CU {
            pad.padstack.layer_set = Lset::of(&[B_CU, B_PASTE, B_MASK]);
        }
        let min_pad_size = pad_size.x.min(pad_size.y);
        let round_radius = eagle_clamp(rules.sr_min_roundness * 2, (f64::from(min_pad_size) * rules.sr_roundness) as i32, rules.sr_max_roundness * 2);
        if e.roundness.is_some() || round_radius > 0 {
            let mut round_ratio = f64::from(round_radius) / f64::from(min_pad_size) / 2.0;
            if let Some(roundness) = e.roundness {
                round_ratio = (f64::from(roundness) / 200.0).max(round_ratio);
            }
            let props = &mut pad.padstack.copper_layer_mut(F_CU).shape;
            props.shape = PadShape::RoundRect;
            props.round_rect_radius_ratio = round_ratio.clamp(0.0, 0.5);
        }
        if let Some(rot) = e.common.rot {
            pad.set_orientation(EdaAngle(rot.degrees));
        }
        pad.padstack.set_thermal_spoke_angle(ANGLE_0, F_CU);
        let cream = eagle_clamp(rules.ml_min_cream_frame, (rules.mv_cream_frame * f64::from(min_pad_size)) as i32, rules.ml_max_cream_frame);
        pad.padstack.solder_paste_margin = Some(-cream);
        if e.common.stop == Some(false) {
            if layer == F_CU {
                pad.padstack.layer_set.reset(F_MASK);
            } else if layer == B_CU {
                pad.padstack.layer_set.reset(B_MASK);
            }
        }
        if e.cream == Some(false) {
            if layer == F_CU {
                pad.padstack.layer_set.reset(F_PASTE);
            } else if layer == B_CU {
                pad.padstack.layer_set.reset(B_PASTE);
            }
        }
        footprint.pads.push(pad);
        Ok(())
    }

    fn pad_copper_layers(&self) -> i32 {
        if self.library_cache { MAX_CU_LAYERS } else { self.board.copper_layer_count }
    }

    fn transfer_pad(&self, eagle_pad: &EpadCommon, pad: &mut Pad, footprint: &Footprint) {
        let rules = &self.rules;
        pad.number = eagle_pad.name.clone();
        let pad_pos = Self::point(eagle_pad.x, eagle_pad.y);
        let size = pad.size(F_CU);
        pad.padstack.solder_mask_margin =
            Some(eagle_clamp(rules.ml_min_stop_frame, (rules.mv_stop_frame * f64::from(size.x.min(size.y))) as i32, rules.ml_max_stop_frame));
        if eagle_pad.thermals == Some(false) {
            pad.padstack.copper_layer_mut(F_CU).zone_connection = Some(ZONE_CONNECTION_FULL);
        }
        pad.pos = rotate_point(pad_pos, footprint.orient) + footprint.pos;
    }
}

fn library_line_width(layer: PcbLayerId) -> i32 {
    match layer {
        EDGE_CUTS => mm_to_iu(0.05),
        F_SILKS | B_SILKS => mm_to_iu(0.1),
        F_CRTYD | B_CRTYD => mm_to_iu(0.05),
        _ => mm_to_iu(0.1),
    }
}

fn filled_poly(layer: PcbLayerId) -> Shape {
    let mut shape = Shape::new(ShapeType::Poly);
    shape.set_layer(layer);
    shape.base.stroke = Stroke::new(0, LineStyle::Default);
    shape.base.fill = FillType::FilledShape;
    shape
}

fn closed_chain(points: &[V2]) -> LineChain {
    let mut chain = LineChain::default();
    for p in points {
        chain.append(*p);
    }
    chain.set_closed(true);
    chain
}

fn place_in_footprint(shape: &mut Shape, footprint: &Footprint) {
    shape.base.rotate(V2::default(), footprint.orient, ARC_HIGH_DEF);
    shape.base.move_by(footprint.pos);
}
