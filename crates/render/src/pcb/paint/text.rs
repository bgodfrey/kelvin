// Port of KiCad 10.0.8 pcbnew/pcb_painter.cpp (draw PCB_TEXT, PCB_FIELD, PCB_TEXTBOX, PCB_TABLE, strokeText), pcbnew/pcb_text.cpp
// (GetShownText, TransformTextToPolySet, buildBoundingHull, ViewGetLOD), pcbnew/pcb_field.cpp (ViewGetLOD), pcbnew/pcb_textbox.cpp
// (GetDrawPos, GetShownText), common/eda_shape.cpp (GetCornersInSequence), pcbnew/pcb_table.cpp (DrawBorders), and the
// FOOTPRINT and BOARD text variable resolvers.

use kelvin_engine::font::attributes::{Metrics, TextAttributes};
use kelvin_engine::font::fontconfig::{FindResult, find_font};
use kelvin_engine::font::geometry::Angle;
use kelvin_engine::font::strings::resolve_text_vars;
use kelvin_engine::font::{get_font, Glyph};
use kelvin_engine::geom::convert_basic_shapes_to_polygon::transform_oval_to_polygon;
use kelvin_engine::geom::eda_angle::EdaAngle as GeomAngle;
use kelvin_engine::geom::shape::ErrorLoc;
use kelvin_engine::geom::shape_line_chain::ShapeLineChain;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::layer::{LayerType, PcbLayerId};
use kelvin_engine::pcb::shape::{EdaShape, LineStyle, ShapeType, Stroke};
use kelvin_engine::pcb::table::Table;
use kelvin_engine::pcb::text::{EdaText, Field, FieldId, HAlign, Text, VAlign};
use kelvin_engine::pcb::textbox::TextBox;
use kelvin_engine::pcb::trigo::EdaAngle;
use kelvin_engine::settings::layer_ids::*;

use super::geometry::*;
use super::shape::{dashed_outline, line_thickness, stroke_pattern, stroke_segment};
use super::{deps, Painter, LOD_HIDE, LOD_SHOW};
use crate::pcb::color::ItemClass;
use crate::pcb::layers::*;

pub fn text_attributes(t: &EdaText, angle: EdaAngle) -> TextAttributes {
    TextAttributes {
        font_name: t.font_name.clone(),
        halign: t.h_align,
        valign: t.v_align,
        angle: Angle::from_degrees(angle.0),
        line_spacing: t.line_spacing,
        stroke_width: t.stroke_width,
        italic: t.italic,
        bold: t.bold,
        underlined: false,
        mirrored: t.mirrored,
        multiline: t.multiline,
        size: t.size,
        keep_upright: t.keep_upright,
    }
}

fn layer_name(board: &kelvin_engine::pcb::board::Board, layer: PcbLayerId) -> String {
    let canonical = layer.name();
    board
        .layers
        .iter()
        .find(|d| d.name == canonical && !d.user_name.is_empty())
        .map_or(canonical, |d| d.user_name.clone())
}

pub fn corners_in_sequence(shape: &EdaShape, angle: EdaAngle) -> Vec<V2> {
    let a = angle.0.rem_euclid(360.0);
    let pts: Vec<V2> = match shape.shape {
        ShapeType::Poly => shape.poly.iter().filter_map(|p| p.first()).flat_map(|c| c.points.iter().copied()).collect(),
        _ => vec![shape.start, shape.end],
    };
    let (x0, x1) = (pts.iter().map(|p| p.x).min().unwrap_or(0), pts.iter().map(|p| p.x).max().unwrap_or(0));
    let (y0, y1) = (pts.iter().map(|p| p.y).min().unwrap_or(0), pts.iter().map(|p| p.y).max().unwrap_or(0));
    let cardinal = |d: f64| (a - d).abs() < 1e-9;
    if cardinal(0.0) {
        return vec![V2::new(x0, y0), V2::new(x1, y0), V2::new(x1, y1), V2::new(x0, y1)];
    } else if cardinal(90.0) {
        return vec![V2::new(x0, y1), V2::new(x0, y0), V2::new(x1, y0), V2::new(x1, y1)];
    } else if cardinal(180.0) {
        return vec![V2::new(x1, y1), V2::new(x0, y1), V2::new(x0, y0), V2::new(x1, y0)];
    } else if cardinal(270.0) {
        return vec![V2::new(x1, y0), V2::new(x1, y1), V2::new(x0, y1), V2::new(x0, y0)];
    }
    let mut corners = pts;
    while corners.len() < 4 {
        let last = *corners.last().unwrap_or(&V2::ZERO);
        corners.push(last + V2::new(10, 10));
    }
    let pick = |f: &dyn Fn(&V2, &V2) -> bool| corners.iter().copied().fold(corners[0], |m, c| if f(&c, &m) { c } else { m });
    let min_x = pick(&|c, m| c.x < m.x);
    let max_x = pick(&|c, m| c.x > m.x);
    let min_y = pick(&|c, m| c.y < m.y);
    let max_y = pick(&|c, m| c.y > m.y);
    if a < 90.0 {
        vec![min_x, min_y, max_x, max_y]
    } else if a < 180.0 {
        vec![max_y, min_x, min_y, max_x]
    } else if a < 270.0 {
        vec![max_x, max_y, min_x, min_y]
    } else {
        vec![min_y, max_x, max_y, min_x]
    }
}

pub fn textbox_draw_pos(tb: &TextBox, flipped: bool) -> V2 {
    let angle = tb.text.angle;
    let c = corners_in_sequence(&tb.shape, angle);
    let mid = |a: V2, b: V2| V2::new((a.x + b.x) / 2, (a.y + b.y) / 2);
    let mut h = tb.text.h_align;
    if tb.text.mirrored != flipped {
        h = match h {
            HAlign::Left => HAlign::Right,
            HAlign::Right => HAlign::Left,
            HAlign::Center => HAlign::Center,
        };
    }
    let v = tb.text.v_align;
    let center = V2::new((c[0].x + c[1].x + c[2].x + c[3].x) / 4, (c[0].y + c[1].y + c[2].y + c[3].y) / 4);
    let anchor = match (h, v) {
        (HAlign::Left, VAlign::Top) => c[0],
        (HAlign::Center, VAlign::Top) => mid(c[0], c[1]),
        (HAlign::Right, VAlign::Top) => c[1],
        (HAlign::Left, VAlign::Center) => mid(c[0], c[3]),
        (HAlign::Center, VAlign::Center) => center,
        (HAlign::Right, VAlign::Center) => mid(c[1], c[2]),
        (HAlign::Left, VAlign::Bottom) => c[3],
        (HAlign::Center, VAlign::Bottom) => mid(c[3], c[2]),
        (HAlign::Right, VAlign::Bottom) => c[2],
    };
    let mut offset = V2::ZERO;
    match h {
        HAlign::Left => offset.x = tb.margin_left,
        HAlign::Right => offset.x = -tb.margin_right,
        HAlign::Center => {}
    }
    match v {
        VAlign::Top => offset.y = tb.margin_top,
        VAlign::Bottom => offset.y = -tb.margin_bottom,
        VAlign::Center => {}
    }
    anchor + rot(offset, angle)
}

pub fn textbox_polylines(tb: &TextBox) -> (Vec<Vec<V2>>, i32) {
    let t = &tb.text;
    let c = corners_in_sequence(&tb.shape, t.angle);
    let mut col = len(c[1] - c[0]) as i32;
    if (t.angle.0.rem_euclid(180.0)).abs() < 1e-9 {
        col -= tb.margin_left + tb.margin_right;
    } else {
        col -= tb.margin_top + tb.margin_bottom;
    }
    let font = get_font(&t.font_name, t.bold, t.italic, &[]);
    let shown = font.linebreak_text(&t.text, col, t.size, t.stroke_width, t.bold, t.italic);
    let mut attrs = text_attributes(t, t.angle);
    attrs.stroke_width = line_thickness(t.effective_pen_width());
    let glyphs = font.draw(&shown, textbox_draw_pos(tb, false), V2::ZERO, &attrs, &Metrics::DEFAULT);
    let mut lines = Vec::new();
    for glyph in &glyphs {
        match glyph {
            Glyph::Stroke(g) => lines.extend(g.strokes.iter().map(|stroke| stroke.iter().map(|p| super::gal::v(p.x, p.y)).collect::<Vec<_>>())),
            Glyph::Outline(g) => {
                for polygon in &g.polygons {
                    lines.push(polygon.outline.clone());
                    lines.extend(polygon.holes.iter().cloned());
                }
            }
        }
    }
    (lines, attrs.stroke_width)
}

pub fn text_polylines(t: &Text) -> (Vec<Vec<V2>>, i32) {
    let base = &t.base;
    let mut attrs = text_attributes(base, base.angle);
    attrs.stroke_width = line_thickness(base.effective_pen_width());
    let font = get_font(&base.font_name, base.bold, base.italic, &[]);
    let mut lines = Vec::new();
    for glyph in font.draw(&base.text, base.pos, V2::ZERO, &attrs, &Metrics::DEFAULT) {
        match glyph {
            Glyph::Stroke(g) => lines.extend(g.strokes.iter().map(|stroke| stroke.iter().map(|p| super::gal::v(p.x, p.y)).collect::<Vec<_>>())),
            Glyph::Outline(g) => {
                for polygon in &g.polygons {
                    lines.push(polygon.outline.clone());
                    lines.extend(polygon.holes.iter().cloned());
                }
            }
        }
    }
    (lines, attrs.stroke_width)
}

fn is_side_specific(board: &kelvin_engine::pcb::board::Board, layer: PcbLayerId) -> bool {
    if layer.is_copper() || is_front_layer(layer.0) || is_back_layer(layer.0) {
        return true;
    }
    let name = layer.name();
    board.layers.iter().any(|d| d.name == name && matches!(d.layer_type, LayerType::Front | LayerType::Back))
}

impl Painter<'_> {
    pub fn shown_text(&self, text: &str, layer: PcbLayerId, fp: Option<&Footprint>) -> String {
        if !text.contains("${") && !text.contains("@{") {
            return text.to_owned();
        }
        let board = self.st.board;
        let resolver = |token: &mut String| -> bool {
            if token == "LAYER" {
                *token = layer_name(board, layer);
                return true;
            }
            if let Some(fp) = fp {
                if self.footprint_text_var(fp, token) {
                    return true;
                }
            }
            self.board_text_var(token)
        };
        let mut depth = 0;
        let text = resolve_text_vars(text, Some(&resolver), &mut depth);
        text.replace("<<<ESC_DOLLAR:", "${").replace("<<<ESC_AT:", "@{")
    }

    fn footprint_text_var(&self, fp: &Footprint, token: &mut String) -> bool {
        let field = |id: FieldId| fp.fields.iter().find(|f| f.id == id);
        let shown = |f: Option<&Field>| f.map(|f| self.shown_text(&f.text.base.text, f.text.layer, Some(fp))).unwrap_or_default();
        match token.as_str() {
            "REFERENCE" => *token = shown(field(FieldId::Reference)),
            "VALUE" => *token = shown(field(FieldId::Value)),
            "LAYER" => *token = layer_name(self.st.board, fp.layer),
            "FOOTPRINT_LIBRARY" => *token = fp.fpid.library.clone(),
            "FOOTPRINT_NAME" => *token = fp.fpid.item.clone(),
            t if ["SHORT_NET_NAME(", "NET_NAME(", "NET_CLASS(", "PIN_NAME("].iter().any(|p| t.starts_with(p)) => {
                let number = t.split_once('(').map_or("", |(_, r)| r);
                let number = number.rsplit_once(')').map_or(number, |(l, _)| l);
                let Some(pad) = fp.pads.iter().find(|p| p.number == number) else { return self.board_text_var(token) };
                let name = self.net_name(pad.net);
                *token = if t.starts_with("SHORT_NET_NAME") {
                    kelvin_engine::font::strings::unescape_string(name.rsplit('/').next().unwrap_or(""))
                } else if t.starts_with("NET_NAME") {
                    kelvin_engine::font::strings::unescape_string(&name)
                } else if t.starts_with("NET_CLASS") {
                    "Default".into()
                } else {
                    pad.pin_function.clone()
                };
            }
            t => {
                if let Some(f) = fp.fields.iter().find(|f| f.name().eq_ignore_ascii_case(t)) {
                    *token = self.shown_text(&f.text.base.text, f.text.layer, Some(fp));
                    return true;
                }
                return self.board_text_var(token);
            }
        }
        true
    }

    fn board_text_var(&self, token: &mut String) -> bool {
        let board = self.st.board;
        if let Some((reference, remainder)) = token.clone().split_once(':') {
            if let Some(fp) = board.footprints.iter().find(|fp| {
                fp.uuid.to_string() == reference
                    || fp.fields.iter().any(|f| f.id == FieldId::Reference && f.text.base.text.eq_ignore_ascii_case(reference))
            }) {
                let mut r = remainder.to_owned();
                *token = if self.footprint_text_var(fp, &mut r) { r } else { format!("<Unresolved: {reference}:{remainder}>") };
            } else {
                *token = format!("<Unknown reference: {reference}>");
            }
            return true;
        }
        let tb = &board.title_block;
        let value = match token.as_str() {
            "ISSUE_DATE" => Some(tb.date.clone()),
            "REVISION" => Some(tb.revision.clone()),
            "TITLE" => Some(tb.title.clone()),
            "COMPANY" => Some(tb.company.clone()),
            t => match t.strip_prefix("COMMENT").map(str::as_bytes) {
                Some([d @ b'1'..=b'9']) => Some(tb.comments[usize::from(d - b'1')].clone()),
                _ => None,
            },
        };
        if let Some(v) = value {
            let original = token.clone();
            *token = v;
            return *token != format!("${{{original}}}");
        }
        if let Some(v) = board.properties.get(token.as_str()).or_else(|| board.project.as_ref().and_then(|project| project.vars.text_vars.get(token.as_str()))) {
            *token = v.clone();
            return true;
        }
        false
    }

    pub fn stroke_text(&mut self, text: &str, pos: V2, attrs: &TextAttributes) {
        self.stroke_text_fudged(text, pos, attrs, !self.st.display.plotting);
    }

    pub fn stroke_text_fudged(&mut self, text: &str, pos: V2, attrs: &TextAttributes, fudged: bool) {
        let font = get_font(&attrs.font_name, attrs.bold, attrs.italic, &[]);
        let mut pos = pos;
        if fudged {
            let fudge = rot(V2::new(ki_round(0.16 * f64::from(attrs.stroke_width)), 0), EdaAngle(attrs.angle.degrees));
            match (attrs.halign, attrs.mirrored) {
                (HAlign::Left, false) | (HAlign::Right, true) => pos = pos - fudge,
                (HAlign::Right, false) | (HAlign::Left, true) => pos = pos + fudge,
                _ => {}
            }
        }
        let glyphs = font.draw(text, pos, V2::ZERO, attrs, &Metrics::DEFAULT);
        self.draw_glyphs(&glyphs, f64::from(attrs.stroke_width));
    }

    pub fn draw_glyphs(&mut self, glyphs: &[Glyph], width: f64) {
        let keep = (self.gal.fill, self.gal.stroke);
        for glyph in glyphs {
            match glyph {
                Glyph::Stroke(g) => {
                    self.set_fill(true, false);
                    for stroke in &g.strokes {
                        let pts: Vec<V2> = stroke.iter().map(|p| super::gal::v(p.x, p.y)).collect();
                        if pts.len() == 1 {
                            self.gal.draw_segment(pts[0], pts[0], width);
                        }
                        self.gal.draw_segment_chain(&pts, false, width);
                    }
                }
                Glyph::Outline(g) => {
                    self.set_fill(true, false);
                    for p in &g.polygons {
                        self.gal.emit(crate::scene::Shape::Polygon { outline: p.outline.clone(), holes: p.holes.clone() });
                    }
                }
            }
        }
        (self.gal.fill, self.gal.stroke) = keep;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn bitmap_text(&mut self, text: &str, pos: V2, angle_deg: f64, size: f64, pen: f64, bold: bool, halo: Option<i32>) {
        let s = size.round() as i32;
        if s <= 0 || text.is_empty() {
            return;
        }
        let attrs = TextAttributes {
            font_name: String::new(),
            halign: HAlign::Center,
            valign: VAlign::Center,
            angle: Angle::from_degrees(angle_deg),
            line_spacing: 1.0,
            stroke_width: pen.round() as i32,
            italic: false,
            bold,
            underlined: false,
            mirrored: self.st.flipped,
            multiline: false,
            size: V2::new(s, s),
            keep_upright: false,
        };
        let glyphs = get_font("", bold, false, &[]).draw(text, pos, V2::ZERO, &attrs, &Metrics::DEFAULT);
        let halo = halo.filter(|_| !self.st.display.plotting && !self.st.display.printing);
        if halo.is_some() {
            self.deps |= deps::ZOOM;
        }
        let keyline = halo.is_some_and(is_netname_layer);
        let extra = if keyline { (6.0 * self.st.world_per_pixel).min(pen.max(1.0) * 1.5) } else { (4.0 * self.st.world_per_pixel).min(pen.max(1.0)) };
        if let Some(under) = halo.filter(|_| extra > 0.0) {
            let keep = self.gal.paint;
            self.gal.paint.layer = under;
            if keyline {
                self.gal.paint.class = ItemClass::PadKeyline;
                self.gal.paint.opaque = true;
            }
            self.draw_glyphs(&glyphs, pen.max(1.0) + extra);
            self.gal.paint = keep;
        }
        self.draw_glyphs(&glyphs, pen.max(1.0));
    }

    fn text_lod(&self, text: &Text, fp: Option<&Footprint>, layer: i32, field: Option<FieldId>) -> f64 {
        let unforced = self.unforced_text_lod(text, fp, layer, field);
        if field.is_some() && fp.is_some_and(|fp| self.st.display.force_show_fields_when_fp_selected && self.st.selected_footprints.contains(&fp.uuid)) {
            return LOD_SHOW;
        }
        unforced
    }

    pub fn selection_changes_field(&self, text: &Text, fp: &Footprint, field: FieldId) -> bool {
        self.st.display.force_show_fields_when_fp_selected
            && text.base.visible
            && self.text_view_layers(text, Some(fp)).into_iter().any(|layer| self.unforced_text_lod(text, Some(fp), layer, Some(field)) == LOD_HIDE)
    }

    fn text_view_layers(&self, text: &Text, fp: Option<&Footprint>) -> Vec<i32> {
        let mut layers = vec![text.layer.0];
        if text.locked || fp.is_some_and(|f| f.locked) {
            layers.push(LAYER_LOCKED_ITEM_SHADOW);
        }
        layers.retain(|&view_layer| !self.private_layer_hides(fp, kelvin_engine::pcb::layer::Lset::of(&[text.layer]), view_layer));
        layers
    }

    fn unforced_text_lod(&self, text: &Text, fp: Option<&Footprint>, layer: i32, field: Option<FieldId>) -> f64 {
        if field == Some(FieldId::Value) && !self.is_layer_visible(LAYER_FP_VALUES) {
            return LOD_HIDE;
        }
        if field == Some(FieldId::Reference) && !self.is_layer_visible(LAYER_FP_REFERENCES) {
            return LOD_HIDE;
        }
        if !self.is_layer_visible(text.layer.0) {
            return LOD_HIDE;
        }
        if layer == LAYER_LOCKED_ITEM_SHADOW && self.high_contrast() && text.layer.0 != self.st.active_layer {
            return LOD_HIDE;
        }
        if let Some(fp) = fp {
            if text.base.text == "${VALUE}" && !self.is_layer_visible(LAYER_FP_VALUES) {
                return LOD_HIDE;
            }
            if text.base.text == "${REFERENCE}" && !self.is_layer_visible(LAYER_FP_REFERENCES) {
                return LOD_HIDE;
            }
            return self.footprint_side_lod(text.layer.0, fp);
        }
        LOD_SHOW
    }

    pub fn paint_text(&mut self, text: &Text, fp: Option<&Footprint>, field: Option<FieldId>) {
        if field.is_some() && !text.base.visible {
            return;
        }
        self.class = if self.st.display.plotting || self.st.display.printing {
            ItemClass::Other
        } else if matches!(field, Some(FieldId::Reference | FieldId::Value)) {
            ItemClass::Field
        } else {
            ItemClass::Text
        };
        self.deps |= deps::VISIBILITY | deps::ACTIVE_LAYER;
        if field.is_some() {
            self.deps |= deps::SELECTION;
        }
        for view_layer in self.text_view_layers(text, fp) {
            let lod = self.text_lod(text, fp, view_layer, field);
            if lod == LOD_HIDE {
                continue;
            }
            self.on(view_layer, view_layer, lod);
            self.fade_text(text.base.size.y);
            self.draw_text(text, fp, view_layer);
        }
    }

    fn text_rotation(text: &Text, fp: Option<&Footprint>) -> EdaAngle {
        let mut rotation = text.base.angle;
        if fp.is_some() && text.base.keep_upright {
            while rotation.0 > 90.0 {
                rotation = EdaAngle(rotation.0 - 180.0);
            }
            while rotation.0 <= -90.0 {
                rotation = EdaAngle(rotation.0 + 180.0);
            }
        }
        rotation
    }

    fn text_poly_set(&self, text: &Text, fp: Option<&Footprint>, shown: &str) -> ShapePolySet {
        let base = &text.base;
        let mut attrs = text_attributes(base, Self::text_rotation(text, fp));
        let pen = base.effective_pen_width();
        attrs.stroke_width = pen;
        let mut shape = ShapePolySet::new();
        match self.cached_glyphs(base, shown) {
            Some(polys) => {
                for p in polys {
                    shape.append_set(&p);
                }
            }
            None => {
                let font = get_font(&attrs.font_name, attrs.bold, attrs.italic, &[]);
                for glyph in font.draw(shown, base.pos, V2::ZERO, &attrs, &Metrics::DEFAULT) {
                    match glyph {
                        Glyph::Stroke(g) => {
                            for stroke in &g.strokes {
                                for &[from, to] in stroke.array_windows() {
                                    let (a, b) = (super::gal::v(from.x, from.y), super::gal::v(to.x, to.y));
                                    transform_oval_to_polygon(&mut shape, a, b, pen, self.max_error, ErrorLoc::Inside, 0);
                                }
                            }
                        }
                        Glyph::Outline(g) => {
                            for p in &g.polygons {
                                let mut set = ShapePolySet::from_outline(&ShapeLineChain::from_points(&p.outline, true));
                                for h in &p.holes {
                                    set.add_hole(&ShapeLineChain::from_points(h, true), 0);
                                }
                                shape.append_set(&set);
                            }
                        }
                    }
                }
            }
        }
        shape.simplify();
        shape
    }

    fn cached_glyphs(&self, base: &EdaText, shown: &str) -> Option<Vec<ShapePolySet>> {
        let cache = base.render_cache.as_ref()?;
        if !base.is_outline_font() || cache.text != shown {
            return None;
        }
        if !self.st.board.embedded_fonts && find_font(&base.font_name, base.bold, base.italic, &[]).is_none_or(|found| found.result != FindResult::Ok) {
            return None;
        }
        Some(
            cache
                .glyphs
                .iter()
                .map(|poly| {
                    let mut set = ShapePolySet::new();
                    for p in poly {
                        let Some(outline) = p.first() else { continue };
                        let o = set.add_outline(&ShapeLineChain::from_points(&outline.points, true));
                        for h in &p[1..] {
                            set.add_hole(&ShapeLineChain::from_points(&h.points, true), o);
                        }
                    }
                    set
                })
                .collect(),
        )
    }

    fn bounding_hull(text: &Text, fp: Option<&Footprint>, rendered: &ShapePolySet, clearance: i32) -> Vec<V2> {
        let angle = Self::text_rotation(text, fp);
        let pos = text.base.pos;
        let mut poly = rendered.clone();
        poly.rotate(GeomAngle::degrees(-angle.0), pos);
        let b = poly.bbox(clearance);
        let corners = [V2::new(b.left(), b.top()), V2::new(b.right(), b.top()), V2::new(b.right(), b.bottom()), V2::new(b.left(), b.bottom())];
        corners.iter().map(|&c| kelvin_engine::pcb::trigo::rotate_point_about(c, pos, angle)).collect()
    }

    fn draw_text(&mut self, text: &Text, fp: Option<&Footprint>, layer: i32) {
        let shown = self.shown_text(&text.base.text, text.layer, fp);
        if shown.is_empty() {
            return;
        }
        if layer == LAYER_LOCKED_ITEM_SHADOW {
            self.set_fill(true, true);
            self.gal.line_width = f64::from(self.locked_shadow_margin);
            let poly = self.text_poly_set(text, fp, &shown);
            let hull = Self::bounding_hull(text, fp, &poly, 0);
            self.gal.draw_polygon_points(&hull);
            return;
        }
        let base = &text.base;
        let mut attrs = text_attributes(base, Self::text_rotation(text, fp));
        if text.knockout {
            let poly = self.text_poly_set(text, fp, &shown);
            let margin = ki_round(f64::from(base.effective_pen_width()) / 2.0).max(ki_round(f64::from(base.size.y) / 9.0));
            let hull = Self::bounding_hull(text, fp, &poly, margin);
            let mut fin = ShapePolySet::from_outline(&ShapeLineChain::from_points(&hull, true));
            fin.boolean_subtract(&poly);
            fin.fracture(false);
            self.set_fill(true, false);
            self.gal.draw_poly_set(&fin);
            return;
        }
        attrs.stroke_width = if self.st.display.text_fill { line_thickness(base.effective_pen_width()) } else { 1 };
        if self.st.flipped && !is_side_specific(self.st.board, text.layer) {
            let width = kelvin_engine::font::text::TextItem { shown_text: shown.clone(), draw_pos: base.pos, attributes: attrs.clone() }
                .text_box(-1, &Metrics::DEFAULT)
                .width as i32;
            let mut w = V2::new(width, 0);
            match base.h_align {
                HAlign::Right => w.x = -w.x,
                HAlign::Center => w.x = 0,
                HAlign::Left => {}
            }
            let w = rot(w, Self::text_rotation(text, fp));
            let pos = if attrs.mirrored { base.pos - w } else { base.pos + w };
            attrs.mirrored = !attrs.mirrored;
            self.stroke_text(&shown, pos, &attrs);
            return;
        }
        if let Some(polys) = self.cached_glyphs(base, &shown) {
            self.set_fill(true, false);
            for p in &polys {
                self.gal.draw_poly_set(p);
            }
            return;
        }
        self.stroke_text(&shown, base.pos, &attrs);
    }

    pub fn paint_textbox(&mut self, tb: &TextBox, fp: Option<&Footprint>, in_table: bool) {
        self.class = ItemClass::Other;
        self.deps |= deps::VISIBILITY | deps::ACTIVE_LAYER;
        let mut layers = vec![tb.layer.0];
        if !in_table && (tb.locked || fp.is_some_and(|f| f.locked)) {
            layers.push(LAYER_LOCKED_ITEM_SHADOW);
        }
        for view_layer in layers {
            if self.private_layer_hides(fp, kelvin_engine::pcb::layer::Lset::of(&[tb.layer]), view_layer) {
                continue;
            }
            if view_layer == LAYER_LOCKED_ITEM_SHADOW
                && (!self.is_layer_visible(tb.layer.0) || (self.high_contrast() && tb.layer.0 != self.st.active_layer))
            {
                continue;
            }
            let lod = fp.map_or(LOD_SHOW, |fp| self.footprint_side_lod(tb.layer.0, fp));
            if lod == LOD_HIDE {
                continue;
            }
            self.on(view_layer, view_layer, lod);
            self.draw_textbox(tb, fp, view_layer, in_table);
        }
    }

    fn textbox_corners(tb: &TextBox) -> Vec<V2> {
        match tb.shape.shape {
            ShapeType::Poly => tb.shape.poly.iter().filter_map(|p| p.first()).flat_map(|c| c.points.iter().copied()).collect(),
            _ => super::shape::rect_corners(&tb.shape).to_vec(),
        }
    }

    pub fn draw_textbox(&mut self, tb: &TextBox, fp: Option<&Footprint>, layer: i32, in_table: bool) {
        let thickness = line_thickness(tb.shape.stroke.width);
        let style = tb.shape.stroke.style;
        if layer == LAYER_LOCKED_ITEM_SHADOW {
            self.set_fill(true, true);
            self.gal.line_width = f64::from((thickness * 3).max(mm(0.2)));
            let pts = Self::textbox_corners(tb);
            self.gal.draw_polygon_points(&pts);
        }
        self.set_fill(true, false);
        if !in_table && tb.border_enabled {
            if matches!(style, LineStyle::Default | LineStyle::Solid) {
                if thickness > 0 {
                    let pts = Self::textbox_corners(tb);
                    for i in 0..pts.len() {
                        self.gal.draw_segment(pts[i], pts[(i + 1) % pts.len()], f64::from(thickness));
                    }
                }
            } else {
                for (a, b) in dashed_outline(&tb.shape, style, thickness, self.max_error) {
                    self.gal.draw_segment(a, b, f64::from(thickness));
                }
            }
        }
        if layer == LAYER_LOCKED_ITEM_SHADOW {
            return;
        }
        let shown = self.textbox_shown_text(tb, fp);
        let t = &tb.text;
        let mut attrs = text_attributes(t, t.angle);
        attrs.stroke_width = line_thickness(t.effective_pen_width());
        if tb.knockout {
            let glyph_text = Text { base: EdaText { text: shown.clone(), pos: textbox_draw_pos(tb, false), ..t.clone() }, layer: tb.layer, knockout: false, locked: false, uuid: tb.uuid };
            let text_poly = self.text_poly_set(&glyph_text, None, &shown);
            let outline: Vec<V2> = Self::textbox_corners(tb);
            let mut fin = ShapePolySet::from_outline(&ShapeLineChain::from_points(&outline, true));
            fin.boolean_subtract(&text_poly);
            fin.fracture(false);
            self.set_fill(true, false);
            self.gal.draw_poly_set(&fin);
            return;
        }
        if shown.is_empty() {
            return;
        }
        if self.st.flipped && !is_side_specific(self.st.board, tb.layer) {
            attrs.mirrored = !attrs.mirrored;
            let pos = textbox_draw_pos(tb, true);
            self.stroke_text_fudged(&shown, pos, &attrs, true);
            return;
        }
        if let Some(polys) = self.cached_glyphs(t, &shown) {
            self.set_fill(true, false);
            for p in &polys {
                self.gal.draw_poly_set(p);
            }
            return;
        }
        let pos = textbox_draw_pos(tb, false);
        self.stroke_text_fudged(&shown, pos, &attrs, true);
    }

    fn textbox_shown_text(&self, tb: &TextBox, fp: Option<&Footprint>) -> String {
        let t = &tb.text;
        let text = self.shown_text(&t.text, tb.layer, fp);
        let c = corners_in_sequence(&tb.shape, t.angle);
        let mut col = len(c[1] - c[0]) as i32;
        if (t.angle.0.rem_euclid(180.0)).abs() < 1e-9 {
            col -= tb.margin_left + tb.margin_right;
        } else {
            col -= tb.margin_top + tb.margin_bottom;
        }
        get_font(&t.font_name, t.bold, t.italic, &[]).linebreak_text(&text, col, t.size, t.stroke_width, t.bold, t.italic)
    }

    pub fn paint_table(&mut self, table: &Table, fp: Option<&Footprint>) {
        if table.cells.is_empty() {
            return;
        }
        self.class = ItemClass::Other;
        self.deps |= deps::VISIBILITY | deps::ACTIVE_LAYER;
        let mut layers = vec![table.layer.0];
        if table.locked || fp.is_some_and(|f| f.locked) {
            layers.push(LAYER_LOCKED_ITEM_SHADOW);
        }
        for view_layer in layers {
            if view_layer == LAYER_LOCKED_ITEM_SHADOW && !self.is_layer_visible(table.layer.0) {
                continue;
            }
            self.on(view_layer, view_layer, LOD_SHOW);
            for cell in &table.cells {
                if cell.col_span > 0 || cell.row_span > 0 {
                    if cell.col_span == 0 || cell.row_span == 0 {
                        continue;
                    }
                    self.draw_textbox(&cell.textbox, fp, view_layer, true);
                }
            }
            for (a, b, stroke) in table_borders(table) {
                let w = line_thickness(stroke.width);
                self.set_fill(false, true);
                self.gal.line_width = f64::from(w);
                if matches!(stroke.style, LineStyle::Default | LineStyle::Solid) {
                    self.gal.draw_line(a, b);
                } else {
                    let mut segs = Vec::new();
                    stroke_segment(a, b, &stroke_pattern(stroke.style, w), &mut segs);
                    for (p, q) in segs {
                        if p == q {
                            self.gal.draw_line(p + V2::new(1, 1), q);
                        } else {
                            self.gal.draw_line(p, q);
                        }
                    }
                }
            }
        }
    }
}

pub fn table_borders(table: &Table) -> Vec<(V2, V2, Stroke)> {
    let cols = table.col_count.max(1) as usize;
    let rows = table.cells.len() / cols;
    let cell = |r: usize, c: usize| &table.cells[r * cols + c];
    let angle = cell(0, 0).textbox.text.angle;
    let corners = |r: usize, c: usize| corners_in_sequence(&cell(r, c).textbox.shape, angle);
    let mut out = Vec::new();
    if rows == 0 {
        return out;
    }
    for col in 0..cols - 1 {
        for row in 0..rows {
            let stroke = if row == 0 && table.stroke_header_separator {
                table.border_stroke
            } else if table.stroke_columns {
                table.separators_stroke
            } else {
                continue;
            };
            let c = cell(row, col);
            if c.col_span == 0 || col + c.col_span as usize == cols {
                continue;
            }
            let k = corners(row, col);
            out.push((k[1], k[2], stroke));
        }
    }
    for row in 0..rows - 1 {
        let stroke = if row == 0 && table.stroke_header_separator {
            table.border_stroke
        } else if table.stroke_rows {
            table.separators_stroke
        } else {
            continue;
        };
        for col in 0..cols {
            let c = cell(row, col);
            if c.row_span == 0 || row + c.row_span as usize == rows {
                continue;
            }
            let k = corners(row, col);
            out.push((k[2], k[3], stroke));
        }
    }
    if table.stroke_external && table.border_stroke.width >= 0 {
        let (tl, tr, bl, br) = (corners(0, 0), corners(0, cols - 1), corners(rows - 1, 0), corners(rows - 1, cols - 1));
        let s = table.border_stroke;
        out.push((tl[0], tr[1], s));
        out.push((tr[1], br[2], s));
        out.push((br[2], bl[3], s));
        out.push((bl[3], tl[0], s));
    }
    out
}
