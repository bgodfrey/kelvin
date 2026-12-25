// Port of KiCad 10.0.8 pcbnew/plot_brditems_plotter.cpp (PlotFootprintTextItems, PlotText) and pcbnew/pcb_text.cpp
// (TransformTextToPolySet, buildBoundingHull).

use crate::font::layout::split_lines;
use crate::font::{get_font, Font, Glyph, Metrics, TextAttributes, TextItem};
use crate::geom::convert_basic_shapes_to_polygon::transform_oval_to_polygon;
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::shape::ErrorLoc;
use crate::geom::box2::Box2I;
use crate::geom::shape_arc::ShapeArc as GeomArc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::pcb::item_polygons::geom_angle;
use crate::pcb::layer::*;
use crate::pcb::polyline::LineChain;
use crate::pcb::shape::PolySet;
use crate::pcb::text::{EdaText, Field, FieldId, Text};
use crate::pcb::text_polygons::{attributes, draw_rotation};
use crate::pcb::text_vars::{field_shown_text, shown_text};
use crate::pcb::textbox::TextBox;
use crate::pcb::trigo::{rotate_point_about, EdaAngle};
use crate::pcb::units::ki_round;
use crate::pcb::item::Drawing;
use crate::plot::gerber_metadata::{GbrApertureAttrib, GbrMetadata};
use crate::plot::FillT;

use super::brditems::{metadata, BrdItemsPlotter};
use super::brditems_textbox::textbox_text_to_poly_set;

const ARC_LOW_DEF: i32 = 25_400;

pub fn poly_set(poly: &PolySet) -> ShapePolySet {
    let mut out = ShapePolySet::new();
    for polygon in poly {
        let Some(outline) = polygon.first() else { continue };
        out.add_outline(&parsed_chain(outline));
        let index = out.outline_count() - 1;
        for hole in &polygon[1..] {
            out.add_hole(&parsed_chain(hole), index);
        }
    }
    out
}

fn parsed_chain(chain: &LineChain) -> ShapeLineChain {
    let arcs = chain.arcs.iter().map(|arc| GeomArc::new(arc.start, arc.mid, arc.end, 0)).collect();
    let mut bbox = Box2I::default();
    bbox.compute(&chain.points);
    ShapeLineChain::from_parts(chain.points.clone(), chain.shapes.clone(), arcs, chain.closed, 0, bbox)
}

fn closed_chain(points: &[V2]) -> ShapeLineChain {
    ShapeLineChain::from_points(points, true)
}

fn glyph_poly_set(glyph: &crate::font::OutlineGlyph) -> ShapePolySet {
    let mut out = ShapePolySet::new();
    for polygon in &glyph.polygons {
        out.add_outline(&closed_chain(&polygon.outline));
        let index = out.outline_count() - 1;
        for hole in &polygon.holes {
            out.add_hole(&closed_chain(hole), index);
        }
    }
    out
}

pub fn draw_font(text: &EdaText) -> Font {
    get_font(&text.font_name, text.bold, text.italic, &[])
}

enum DrawnGlyph {
    Outline(ShapePolySet),
    Stroke(Vec<(V2, V2)>),
}

fn outline_glyphs(text: &EdaText, font: &Font, shown: &str, rotation: EdaAngle) -> Vec<DrawnGlyph> {
    if let Some(cache) = text.render_cache.as_ref().filter(|cache| !cache.glyphs.is_empty() && cache.text == shown && cache.angle == rotation) {
        return cache.glyphs.iter().map(|glyph| DrawnGlyph::Outline(poly_set(glyph))).collect();
    }
    font.get_lines_as_glyphs(shown, text.pos, &attributes(text, rotation), &Metrics::DEFAULT)
        .iter()
        .map(|glyph| match glyph {
            Glyph::Outline(outline) => DrawnGlyph::Outline(glyph_poly_set(outline)),
            Glyph::Stroke(_) => DrawnGlyph::Stroke(glyph.stroke_segments().map(|s| (s.start, s.end)).collect()),
        })
        .collect()
}

pub fn rendered_text_shape(eda: &EdaText, shown: &str, rotation: EdaAngle, max_error: i32, error_loc: ErrorLoc) -> ShapePolySet {
    let font = draw_font(eda);
    let pen_width = eda.effective_pen_width();
    let mut text_shape = ShapePolySet::new();
    if font.is_outline() {
        for glyph in outline_glyphs(eda, &font, shown, rotation) {
            match glyph {
                DrawnGlyph::Outline(mut poly) => {
                    poly.cache_triangulation(false, false);
                    for ii in 0..poly.triangulated_poly_count() {
                        let polygon = poly.triangulated_polygon(ii as i32);
                        for jj in 0..polygon.get_triangle_count() {
                            let (a, b, c) = polygon.get_triangle(jj);
                            text_shape.new_outline();
                            for point in [a, b, c] {
                                text_shape.append(point, -1, -1);
                            }
                        }
                    }
                }
                DrawnGlyph::Stroke(segments) => {
                    for (a, b) in segments {
                        transform_oval_to_polygon(&mut text_shape, a, b, pen_width, max_error, error_loc, 0);
                    }
                }
            }
        }
    } else {
        for glyph in font.draw(shown, eda.pos, V2::ZERO, &attributes(eda, rotation), &Metrics::DEFAULT) {
            for segment in glyph.stroke_segments() {
                transform_oval_to_polygon(&mut text_shape, segment.start, segment.end, pen_width, max_error, error_loc, 0);
            }
        }
    }
    text_shape
}

pub fn text_to_poly_set(text: &Text, shown: &str, rotation: EdaAngle, clearance: i32, max_error: i32, error_loc: ErrorLoc) -> ShapePolySet {
    let eda = &text.base;
    let pen_width = eda.effective_pen_width();
    let mut text_shape = rendered_text_shape(eda, shown, rotation, max_error, error_loc);
    text_shape.simplify();
    if text.knockout {
        let margin = ki_round(f64::from(pen_width) / 2.0).max(ki_round(f64::from(eda.size.y) / 9.0));
        let mut final_poly = bounding_hull(&text_shape, margin + clearance, rotation, eda.pos);
        final_poly.boolean_subtract(&text_shape);
        return final_poly;
    }
    if clearance > 0 || error_loc == ErrorLoc::Outside {
        let clearance = if error_loc == ErrorLoc::Outside { clearance + max_error } else { clearance };
        text_shape.inflate(clearance, CornerStrategy::RoundAllCorners, max_error, false);
    }
    text_shape
}

fn bounding_hull(text_shape: &ShapePolySet, clearance: i32, rotation: EdaAngle, draw_pos: V2) -> ShapePolySet {
    let mut poly = text_shape.clone();
    poly.rotate(geom_angle(-rotation), draw_pos);
    let rect = poly.bbox(clearance);
    let origin = rect.origin();
    let corners = [origin, V2::new(rect.right(), origin.y), V2::new(rect.right(), rect.bottom()), V2::new(origin.x, rect.bottom())];
    let corners: Vec<V2> = corners.iter().map(|&c| rotate_point_about(c, draw_pos, rotation)).collect();
    let mut out = ShapePolySet::new();
    out.add_outline(&closed_chain(&corners));
    out
}

impl BrdItemsPlotter<'_> {
    pub fn plot_footprint_text_items(&mut self, footprint: usize) {
        if !self.opts.plot_fp_text {
            return;
        }
        let fp = &self.board.footprints[footprint];
        let dnp = fp.dnp_for_variant(self.variant);
        let field = |id: FieldId| fp.fields.iter().find(|f| f.id == id).expect("a mandatory field");
        let reference_field = field(FieldId::Reference);
        let reference = &reference_field.text;
        let ref_layer = reference.layer;
        if self.opts.plot_reference
            && self.layer_mask.contains(ref_layer)
            && reference.base.visible
            && !(dnp && self.hide_dnp_items(ref_layer))
        {
            self.mark_footprint_plotted(footprint);
            self.plot_field_text(reference_field, footprint, ref_layer, reference.knockout, dnp && self.crossout_dnp_items(ref_layer));
        }
        let value_field = field(FieldId::Value);
        let value = &value_field.text;
        let value_layer = value.layer;
        if self.opts.plot_value && self.layer_mask.contains(value_layer) && value.base.visible && !(dnp && self.hide_dnp_items(value_layer)) {
            self.mark_footprint_plotted(footprint);
            self.plot_field_text(value_field, footprint, value_layer, value.knockout, false);
        }
        let fields = fp.fields.iter().filter(|f| f.id != FieldId::Reference && f.id != FieldId::Value && f.text.base.visible).map(|f| (&f.text, Some(f)));
        let graphics = fp.drawings.iter().filter_map(|d| match d {
            Drawing::Text(text) => Some((&**text, None)),
            Drawing::Dimension(dim) => Some((&dim.text, None)),
            _ => None,
        });
        let texts: Vec<(&Text, Option<&Field>)> = fields.chain(graphics).collect();
        for (text, field) in texts {
            let text_layer = text.layer;
            let mut strikeout = false;
            if text_layer == EDGE_CUTS || text_layer.0 >= PCB_LAYER_ID_COUNT {
                continue;
            }
            if dnp && self.hide_dnp_items(text_layer) {
                continue;
            }
            if !self.layer_mask.contains(text_layer) || fp.private_layers.contains(text_layer) {
                continue;
            }
            if text.base.text == "${REFERENCE}" {
                if !self.opts.plot_reference {
                    continue;
                }
                strikeout = dnp && self.crossout_dnp_items(text_layer);
            }
            if text.base.text == "${VALUE}" && !self.opts.plot_value {
                continue;
            }
            self.mark_footprint_plotted(footprint);
            match field {
                Some(field) => self.plot_field_text(field, footprint, text_layer, text.knockout, strikeout),
                None => self.plot_text(text, Some(footprint), text_layer, text.knockout, strikeout),
            }
        }
    }

    fn plot_field_text(&mut self, field: &Field, footprint: usize, layer: PcbLayerId, is_knockout: bool, strikeout: bool) {
        let board = self.board;
        let shown = field_shown_text(board, &board.footprints[footprint], field, 0);
        let rotation = draw_rotation(&field.text.base, true);
        self.plot_shown_text(&field.text, None, &shown, rotation, layer, is_knockout, strikeout);
    }

    pub fn plot_text(&mut self, text: &Text, footprint: Option<usize>, layer: PcbLayerId, is_knockout: bool, strikeout: bool) {
        let board = self.board;
        let shown = shown_text(board, footprint.map(|i| &*board.footprints[i]), text, 0);
        let rotation = draw_rotation(&text.base, footprint.is_some());
        self.plot_shown_text(text, None, &shown, rotation, layer, is_knockout, strikeout);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn plot_shown_text(
        &mut self,
        text: &Text,
        knockout_box: Option<&TextBox>,
        shown: &str,
        rotation: EdaAngle,
        layer: PcbLayerId,
        is_knockout: bool,
        strikeout: bool,
    ) {
        let board = self.board;
        let max_error = board.design.max_error;
        let eda = &text.base;
        let font = draw_font(eda);
        let shown = shown.to_string();
        if shown.is_empty() && knockout_box.is_none() || !self.layer_mask.contains(layer) {
            return;
        }
        let mut gbr_metadata = GbrMetadata::default();
        if layer.is_copper() {
            gbr_metadata.set_aperture_attrib(GbrApertureAttrib::NonConductor);
        }
        let color = self.get_color(layer.0);
        self.out.p().set_color(&color);
        let pos = eda.pos;
        let mut attrs: TextAttributes = attributes(eda, rotation);
        attrs.stroke_width = eda.effective_pen_width();
        attrs.multiline = false;
        self.out.p().set_current_line_width(attrs.stroke_width, None);
        let format = self.format;
        let md = metadata(format, &gbr_metadata);
        if is_knockout {
            let mut final_poly = match knockout_box {
                Some(textbox) => textbox_text_to_poly_set(board, textbox, &shown, max_error),
                None => text_to_poly_set(text, &shown, rotation, 0, max_error, ErrorLoc::Inside),
            };
            final_poly.fracture(true);
            for ii in 0..final_poly.outline_count() {
                self.out.p().plot_poly_chain(final_poly.coutline(ii), FillT::FilledShape, 0, md);
            }
        } else if font.is_outline() && !board.embedded_fonts {
            for glyph in outline_glyphs(eda, &font, &shown, rotation) {
                match glyph {
                    DrawnGlyph::Stroke(segments) => {
                        for (a, b) in segments {
                            self.out.p().thick_segment(a, b, attrs.stroke_width, md);
                        }
                    }
                    DrawnGlyph::Outline(mut poly) => {
                        if poly.has_holes() {
                            poly.fracture(true);
                        }
                        for ii in 0..poly.outline_count() {
                            self.out.p().plot_poly_chain(poly.coutline(ii), FillT::FilledShape, 0, md);
                        }
                    }
                }
            }
        } else if eda.multiline {
            let lines = split_lines(&shown);
            let item = TextItem { shown_text: shown.clone(), draw_pos: pos, attributes: attributes(eda, rotation) };
            let positions = item.line_positions(lines.len() as i32, &Metrics::DEFAULT);
            for (line, position) in lines.iter().zip(positions) {
                self.out.p().plot_text(position, &color, line, &attrs, Some(font.clone()), &Metrics::DEFAULT, md);
            }
            if strikeout && lines.len() == 1 {
                self.strikeout_text(text, &shown, rotation, attrs.stroke_width, md);
            }
        } else {
            self.out.p().plot_text(pos, &color, &shown, &attrs, Some(font), &Metrics::DEFAULT, md);
            if strikeout {
                self.strikeout_text(text, &shown, rotation, attrs.stroke_width, md);
            }
        }
    }

    fn strikeout_text(&mut self, text: &Text, shown: &str, rotation: EdaAngle, stroke_width: i32, md: crate::plot::PlotData) {
        let draw_pos = text.base.pos;
        let mut text_poly = text_to_poly_set(text, shown, rotation, 0, ARC_LOW_DEF, ErrorLoc::Inside);
        text_poly.rotate(geom_angle(-rotation), draw_pos);
        let rect = text_poly.bbox(0);
        let middle = (rect.top() + rect.bottom()) / 2;
        let start = rotate_point_about(V2::new(rect.left() - stroke_width, middle), draw_pos, rotation);
        let end = rotate_point_about(V2::new(rect.right() + stroke_width, middle), draw_pos, rotation);
        self.out.p().thick_segment(start, end, stroke_width, md);
    }
}
