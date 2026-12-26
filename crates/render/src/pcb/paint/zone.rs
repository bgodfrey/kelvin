// Port of KiCad 10.0.8 pcbnew/pcb_painter.cpp (draw ZONE), pcbnew/zone.cpp (ViewGetLayers, ViewGetLOD, HatchBorder), and
// common/eda_shape.cpp (UpdateHatching, without the knockouts of other items).

use kelvin_engine::geom::convert_basic_shapes_to_polygon::transform_circle_to_polygon;
use kelvin_engine::geom::shape::ErrorLoc;
use kelvin_engine::geom::shape_line_chain::ShapeLineChain;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::layer::{PcbLayerId, B_CU, F_CU};
use kelvin_engine::pcb::polyline::LineChain;
use kelvin_engine::pcb::shape::{EdaShape, FillType, ShapeType};
use kelvin_engine::pcb::zone::{HatchStyle, TeardropType, Zone};
use kelvin_engine::settings::layer_ids::*;

use super::geometry::len;
use super::shape::{poly_outlines, rounded_rect_outline};
use super::{deps, Painter, ZoneDisplayMode, LOD_HIDE, LOD_SHOW};
use crate::pcb::color::ItemClass;
use crate::pcb::layers::*;

fn chains_to_poly_set(chains: &[LineChain]) -> ShapePolySet {
    let mut set = ShapePolySet::new();
    for chain in chains {
        set.add_outline(&ShapeLineChain::from_points(&chain.points, true));
    }
    set
}

fn zone_outline(zone: &Zone) -> ShapePolySet {
    let mut set = ShapePolySet::new();
    for chain in &zone.outline {
        let lc = ShapeLineChain::from_points(&chain.points, true);
        if set.outline_count() == 0 {
            set.add_outline(&lc);
        } else {
            set.add_hole(&lc, 0);
        }
    }
    set
}

pub fn zone_hatch_lines(zone: &Zone, outline: &ShapePolySet) -> Vec<(V2, V2)> {
    if zone.hatch_style == HatchStyle::NoHatch || zone.hatch_pitch == 0 || outline.outline_count() == 0 {
        return Vec::new();
    }
    let (mut len, mut spacing) = (zone.hatch_pitch, zone.hatch_pitch);
    if zone.hatch_style == HatchStyle::DiagonalFull {
        spacing = zone.hatch_pitch * 2;
        len = -1;
    }
    let layer = zone.layers.first().0;
    let slopes: &[f64] = if zone.teardrop_type != TeardropType::None {
        &[0.7, -0.7]
    } else if layer & 1 != 0 {
        &[1.0]
    } else {
        &[-1.0]
    };
    outline.generate_hatch_lines(slopes, spacing, len).into_iter().map(|s| (s.a, s.b)).collect()
}

pub fn shape_hatch_lines(shape: &EdaShape, max_error: i32) -> Vec<(V2, V2)> {
    let slopes: &[f64] = match shape.fill {
        FillType::CrossHatch => &[1.0, -1.0],
        FillType::Hatch => &[-1.0],
        FillType::ReverseHatch => &[1.0],
        _ => return Vec::new(),
    };
    let mut spacing = shape.stroke.width * 10;
    if spacing == 0 {
        return Vec::new();
    }
    let mut buffer = ShapePolySet::new();
    match shape.shape {
        ShapeType::Arc | ShapeType::Segment | ShapeType::Bezier | ShapeType::EllipseArc => return Vec::new(),
        ShapeType::Ellipse => {
            buffer.add_outline(&ShapeLineChain::from_points(&shape.ellipse_points(max_error), true));
        }
        ShapeType::Rectangle => {
            let pts = rounded_rect_outline(shape, max_error);
            buffer.add_outline(&ShapeLineChain::from_points(&pts, true));
        }
        ShapeType::Circle => {
            let r = len(shape.end - shape.start).round() as i32;
            transform_circle_to_polygon(&mut buffer, shape.start, r, max_error, ErrorLoc::Inside);
        }
        ShapeType::Poly => {
            for (outline, holes) in poly_outlines(shape) {
                let o = buffer.add_outline(&ShapeLineChain::from_points(&outline, true));
                for h in holes {
                    buffer.add_hole(&ShapeLineChain::from_points(&h, true), o);
                }
            }
        }
    }
    let b = buffer.bbox(0);
    let major = b.width().max(b.height()) as i32;
    if major / spacing > 100 {
        spacing = major / 100;
    }
    buffer.generate_hatch_lines(slopes, spacing, -1).into_iter().map(|s| (s.a, s.b)).collect()
}

impl Painter<'_> {
    pub fn paint_zone(&mut self, zone: &Zone, fp: Option<&Footprint>) {
        self.class = if zone.teardrop_type != TeardropType::None { ItemClass::Teardrop } else { ItemClass::Zone };
        self.deps |= deps::ELEMENTS;
        let lod = self.zone_lod(zone, fp);
        if lod == LOD_HIDE {
            return;
        }
        let outline = zone_outline(zone);
        let hatch = zone_hatch_lines(zone, &outline);
        for layer in zone.layers.seq() {
            for view_layer in [layer.0, zone_layer_for(layer.0)] {
                if self.private_layer_hides(fp, zone.layers, view_layer) {
                    continue;
                }
                self.draw_zone(zone, view_layer, &outline, &hatch);
            }
        }
    }

    fn zone_lod(&self, zone: &Zone, fp: Option<&Footprint>) -> f64 {
        if !self.is_layer_visible(LAYER_ZONES) {
            return LOD_HIDE;
        }
        if let Some(fp) = fp {
            let ls = zone.layers;
            let mut on_front = ls.seq().any(|l| l == F_CU || is_front_layer(l.0));
            let mut on_back = ls.seq().any(|l| l == B_CU || is_back_layer(l.0));
            if !on_front && !on_back {
                on_front = fp.layer == F_CU;
                on_back = fp.layer == B_CU;
            }
            let fr = !self.is_layer_visible(LAYER_FOOTPRINTS_FR);
            let bk = !self.is_layer_visible(LAYER_FOOTPRINTS_BK);
            if (on_front && !on_back && fr) || (on_back && !on_front && bk) || (on_front && on_back && fr && bk) {
                return LOD_HIDE;
            }
        }
        LOD_SHOW
    }

    fn draw_zone(&mut self, zone: &Zone, view_layer: i32, outline: &ShapePolySet, hatch: &[(V2, V2)]) {
        let fill_layer = is_zone_fill_layer(view_layer);
        let layer = PcbLayerId(if fill_layer { view_layer - LAYER_ZONE_START } else { view_layer });
        if !zone.layers.contains(layer) {
            return;
        }
        let mut mode = self.st.display.zone_display;
        if zone.teardrop_type != TeardropType::None {
            mode = ZoneDisplayMode::ShowFilled;
        }
        let outline_only = zone.is_rule_area || mode == ZoneDisplayMode::ShowZoneOutline;
        let outline_drawn = if outline_only { fill_layer } else { !fill_layer };
        if outline_drawn && !self.st.display.printing && outline.outline_count() > 0 {
            self.on(view_layer, layer.0, LOD_SHOW);
            self.gal.paint.opaque = true;
            self.set_fill(false, true);
            self.gal.line_width = super::gal::OUTLINE_WIDTH;
            for i in 0..outline.outline_count() {
                self.gal.draw_polyline(outline.coutline(i).cpoints(), true);
                for h in 0..outline.hole_count(i) {
                    self.gal.draw_polyline(outline.chole(i, h).cpoints(), true);
                }
            }
            for &(a, b) in hatch {
                self.gal.draw_line(a, b);
            }
        }
        if fill_layer && mode != ZoneDisplayMode::ShowZoneOutline {
            let Some(fill) = zone.fills.get(&layer) else { return };
            if fill.outlines.is_empty() {
                return;
            }
            self.on(view_layer, view_layer, LOD_SHOW);
            self.gal.line_width = 0.0;
            if mode == ZoneDisplayMode::ShowFilled {
                self.set_fill(true, false);
                for chain in &fill.outlines {
                    if chain.points.len() > 2 {
                        self.gal.emit(crate::scene::Shape::Polygon { outline: chain.points.clone(), holes: Vec::new() });
                    }
                }
            } else {
                self.set_fill(false, true);
                let mut set = chains_to_poly_set(&fill.outlines);
                self.gal.draw_poly_set(&set);
                if mode == ZoneDisplayMode::ShowTriangulation {
                    set.cache_triangulation(true, true);
                    for j in 0..set.triangulated_poly_count() {
                        let polygon = set.triangulated_polygon(j as i32);
                        for i in 0..polygon.get_triangle_count() {
                            let (a, b, c) = polygon.get_triangle(i);
                            self.gal.draw_line(a, b);
                            self.gal.draw_line(b, c);
                            self.gal.draw_line(c, a);
                        }
                    }
                }
            }
        }
    }
}
