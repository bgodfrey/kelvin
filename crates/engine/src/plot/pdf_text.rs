// Port of KiCad 10.0.8 common/plotters/PDF_plotter.cpp (the text functions of PDF_PLOTTER).

use std::fmt::Write as _;

use crate::font::layout::Placement;
use crate::font::markup::{self, Node, NodeKind};
use crate::font::outline::{EmbeddingPermission, OutlineFont};
use crate::font::{Angle, Font, Metrics, TextAttributes, TextStyle};
use crate::geom::eda_angle::EdaAngle;
use crate::geom::trigo::rotate_point;
use crate::geom::util::ki_round;
use crate::geom::{V2, V2D};
use crate::settings::color4d::Color4d;

use super::fmt::{f6, general, shortest};
use super::pdf::{PdfPlotter, encode_byte_string, encode_double, encode_string};
use super::pdf_detached::StrokeWord;
use super::pdf_outline_font::PdfOutlineFontRun;
use super::pdf_stroke_font::{PDF_STROKE_FONT_X_OFFSET, PDF_STROKE_FONT_Y_OFFSET};
use super::plotter::{HAlign, Plotter, TextSpec, VAlign};
use super::ps::{TextParameters, compute_text_parameters};

const ITALIC_TILT: f64 = crate::font::attributes::ITALIC_TILT;

struct OverbarInfo {
    start_pos: V2,
    end_pos: V2,
    font_size: V2,
    is_outline: bool,
    v_align: VAlign,
}

fn rotated(mut v: V2, angle: EdaAngle) -> V2 {
    rotate_point(&mut v, angle);
    v
}

fn space_tokens(text: &str) -> Vec<&str> {
    let end = (text.trim_end_matches(' ').len() + 1).min(text.len());
    text[..end].split_inclusive(' ').collect()
}

struct WordContext<'a> {
    orient: EdaAngle,
    mirrored: bool,
    width: i32,
    font: &'a Font,
    v_justify: VAlign,
}

impl PdfPlotter {
    fn cursor_advance_x(font: &Font, text: &str, size: V2, style: TextStyle) -> i32 {
        let placement = Placement { size, angle: Angle::ZERO, mirror: false, origin: V2::ZERO };
        font.get_text_as_glyphs(None, text, &placement, V2::ZERO, style).next.x
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn pdf_text(
        &mut self,
        pos: V2,
        color: &Color4d,
        text: &str,
        orient: EdaAngle,
        size: V2,
        h_justify: HAlign,
        v_justify: VAlign,
        width: i32,
        italic: bool,
        bold: bool,
        font: Option<Font>,
        metrics: &Metrics,
    ) {
        if size.x == 0 || size.y == 0 {
            return;
        }
        let evaluated = crate::text_eval::evaluate_expressions(text);
        let text: &str = &evaluated;
        let font = font.unwrap_or_else(|| crate::font::get_font(&self.base.render_settings.default_font, false, false, &[]));
        if let Font::Outline(outline) = &font
            && !matches!(outline.get_embedding_permission(), EmbeddingPermission::Installable | EmbeddingPermission::Editable)
        {
            self.phantom_outline_text(pos, color, text, orient, size, h_justify, v_justify, width, italic, bold, &font, metrics);
            return;
        }
        self.set_color(color);
        self.set_current_line_width(width, None);
        let t_size = V2::new(size.x.abs(), size.y.abs());
        let mirrored = size.x < 0;
        let mut width = width;
        if width == 0 && bold {
            width = crate::font::text::pen_size_for_bold(t_size.x.min(t_size.y));
        }
        if width < 0 {
            width = -width;
        }
        let start = if font.is_stroke() {
            let attrs = TextAttributes { size: t_size, stroke_width: width, halign: h_justify, valign: v_justify, bold, italic, ..TextAttributes::default() };
            let mut draw_offset = font.get_aligned_draw_position(text, V2::ZERO, &attrs, metrics);
            if mirrored {
                draw_offset.x = -draw_offset.x;
            }
            pos + rotated(draw_offset, orient)
        } else {
            let mut full_box = font.string_boundary_limits(text, t_size, width, bold, italic, metrics);
            if mirrored {
                full_box.x = -full_box.x;
            }
            let box_x = rotated(V2::new(full_box.x, 0), orient);
            let box_y = rotated(V2::new(0, full_box.y), orient);
            let mut start = pos;
            match h_justify {
                HAlign::Center => start -= box_x / 2.0,
                HAlign::Right => start -= box_x,
                HAlign::Left => {}
            }
            match v_justify {
                VAlign::Center => start += box_y / 2.0,
                VAlign::Top => start += box_y,
                VAlign::Bottom => {}
            }
            start
        };
        let tree = markup::parse(text);
        let context = WordContext { orient, mirrored, width, font: &font, v_justify };
        let mut overbars = Vec::new();
        self.render_markup_node(&tree, start, t_size, bold, italic, TextStyle(0), &context, &mut overbars);
        self.draw_overbars(&overbars, orient, metrics);
    }

    fn render_word(&mut self, word: &str, position: V2, size: V2, bold: bool, italic: bool, style: TextStyle, ctx: &WordContext) -> V2 {
        if word.is_empty() {
            return position;
        }
        let mut metrics_style = 0;
        if bold {
            metrics_style |= TextStyle::BOLD;
        }
        if italic {
            metrics_style |= TextStyle::ITALIC;
        }
        let metrics_style = TextStyle(metrics_style);
        let advance = |text: &str| {
            let mut v = V2::new(Self::cursor_advance_x(ctx.font, text, size, metrics_style), 0);
            if ctx.mirrored {
                v.x = -v.x;
            }
            rotated(v, ctx.orient)
        };
        if word == " " {
            return position + advance(" ");
        }
        if word.contains('\t') {
            let mut prefix = String::new();
            let mut segment = String::new();
            for c in word.chars() {
                if c == '\t' {
                    if !segment.is_empty() {
                        self.render_word(&segment, position + advance(&prefix), size, bold, italic, style, ctx);
                        prefix.push_str(&segment);
                        segment.clear();
                    }
                    prefix.push(c);
                } else {
                    segment.push(c);
                }
            }
            if !segment.is_empty() {
                self.render_word(&segment, position + advance(&prefix), size, bold, italic, style, ctx);
            }
            return position + advance(word);
        }
        let mut ink_pos = position;
        if style.subscript() || style.superscript() {
            let offset = V2::new(0, ki_round(f64::from(size.y) * ctx.font.super_sub_baseline_offset(style)));
            ink_pos += rotated(offset, ctx.orient);
        }
        let params = compute_text_parameters(&self.base, ink_pos, word, ctx.orient, size, ctx.mirrored, HAlign::Left, VAlign::Bottom, ctx.width, italic);
        let next_pos = position + advance(word);
        if let Font::Outline(font) = ctx.font {
            if let Some(recording) = &mut self.recording {
                recording.needs_document = true;
                return next_pos;
            }
            let want_italic = italic || style.italic();
            let want_bold = bold || style.bold();
            let runs = self.outline_fonts.encode_string(word, font, want_italic, want_bold);
            if !runs.is_empty() {
                self.write_outline_runs(&runs, font, size, style, want_italic, want_bold, &params, ctx);
            }
            return next_pos;
        }
        let units: Vec<u16> = word.encode_utf16().collect();
        let [ctm_a, ctm_b, ctm_c, ctm_d, ctm_e, ctm_f] = params.ctm;
        let dev_size = self.base.user_to_device_size_v(size);
        let font_size = dev_size.y;
        let (mut adj_c, mut adj_d) = (ctm_c, ctm_d);
        if italic {
            let mut tilt = -ITALIC_TILT;
            if params.widening_factor < 0.0 {
                tilt = -tilt;
            }
            adj_c -= ctm_a * tilt;
            adj_d -= ctm_b * tilt;
        }
        let x_cancel_dev = PDF_STROKE_FONT_X_OFFSET * dev_size.x;
        let y_cancel_dev = PDF_STROKE_FONT_Y_OFFSET * dev_size.y;
        let x_sign = if params.widening_factor < 0.0 { -1.0 } else { 1.0 };
        let adj_ctm_e = ctm_e - y_cancel_dev * adj_c - x_sign * x_cancel_dev * ctm_a;
        let adj_ctm_f = ctm_f - y_cancel_dev * adj_d - x_sign * x_cancel_dev * ctm_b;
        let tz_factor = if params.widening_factor < 0.0 { -100.0 } else { 100.0 };
        let mut s = format!(
            "q {} {} {} {} {} {} cm BT 0 Tr {} Tz ",
            f6(ctm_a),
            f6(ctm_b),
            f6(adj_c),
            f6(adj_d),
            f6(adj_ctm_e),
            f6(adj_ctm_f),
            encode_double(tz_factor)
        );
        let word = StrokeWord { units, width: ctx.width, size, bold, italic, font_size };
        match &mut self.recording {
            Some(recording) => {
                self.base.write(&s);
                recording.words.push((self.base.out.len(), word));
                self.base.write("ET\nQ\n");
            }
            None => {
                self.push_stroke_runs(&word, &mut s);
                s.push_str("ET\nQ\n");
                self.base.write(&s);
            }
        }
        next_pos
    }

    pub(super) fn push_stroke_runs(&mut self, word: &StrokeWord, out: &mut String) {
        for run in self.stroke_fonts.encode_string(&word.units, word.width, word.size.x, word.size.y, word.bold, word.italic) {
            let subset = self.stroke_fonts.subset(run.subset);
            let _ = write!(out, "{} {} Tf {} Tj ", subset.resource_name(), encode_double(word.font_size), encode_byte_string(&run.bytes));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn write_outline_runs(&mut self, runs: &[PdfOutlineFontRun], font: &OutlineFont, size: V2, style: TextStyle, want_italic: bool, want_bold: bool, params: &TextParameters, ctx: &WordContext) {
        let alignment_multiplier = match ctx.v_justify {
            VAlign::Center => 2.0,
            VAlign::Top => 4.0,
            VAlign::Bottom => 1.0,
        };
        let mut line_height = self.base.user_to_device_size_v(size).y;
        if style.subscript() || style.superscript() {
            line_height /= font.super_sub_size_multiplier();
        }
        let baseline_adjustment = line_height * 0.17 * alignment_multiplier;
        let [ctm_a, ctm_b, ctm_c, ctm_d, ctm_e, ctm_f] = params.ctm;
        let angle_rad = ctx.orient.as_radians();
        let adjusted_ctm_e = ctm_e - baseline_adjustment * angle_rad.sin();
        let adjusted_ctm_f = ctm_f + baseline_adjustment * angle_rad.cos();
        let (mut syn_a, mut syn_b, mut syn_c, mut syn_d) = (ctm_a, ctm_b, ctm_c, ctm_d);
        let real_italic_face = font.is_italic() && !font.is_fake_italic();
        let mut applied_tilt = None;
        if want_italic && !real_italic_face {
            let tilt = if params.widening_factor < 0.0 { -ITALIC_TILT } else { ITALIC_TILT };
            syn_c = ctm_c + tilt * syn_a;
            syn_d = ctm_d + tilt * syn_b;
            applied_tilt = Some(tilt);
        }
        if want_bold && !font.is_bold() {
            syn_a *= 1.03;
            syn_b *= 1.03;
        }
        let mut s = String::new();
        if let Some(tilt) = applied_tilt {
            s.push_str(&format!("% syn-italic tilt={} a={} b={} c={} d={}\n", shortest(tilt), shortest(syn_a), shortest(syn_b), shortest(syn_c), shortest(syn_d)));
        }
        s.push_str(&format!(
            "q {} {} {} {} {} {} cm BT 0 Tr {} Tz ",
            f6(syn_a),
            f6(syn_b),
            f6(syn_c),
            f6(syn_d),
            f6(adjusted_ctm_e),
            f6(adjusted_ctm_f),
            encode_double(params.widening_factor * 100.0)
        ));
        for run in runs {
            s.push_str(&format!("{} {} Tf <", self.outline_fonts.subset(run.subset).resource_name(), encode_double(params.height_factor)));
            for cid in &run.cids {
                s.push_str(&format!("{cid:04X}"));
            }
            s.push_str("> Tj ");
        }
        s.push_str("ET\nQ\n");
        self.base.write(&s);
    }

    #[allow(clippy::too_many_arguments)]
    fn phantom_outline_text(&mut self, pos: V2, color: &Color4d, text: &str, orient: EdaAngle, size: V2, h_justify: HAlign, v_justify: VAlign, width: i32, italic: bool, bold: bool, font: &Font, metrics: &Metrics) {
        let font_name = match (italic, bold) {
            (true, true) => "/KicadFontBI",
            (true, false) => "/KicadFontI",
            (false, true) => "/KicadFontB",
            (false, false) => "/KicadFont",
        };
        let t_size = V2::new(size.x.abs(), size.y.abs());
        let mirrored = size.x < 0;
        self.set_color(color);
        self.set_current_line_width(width, None);
        let mut full_box = font.string_boundary_limits(text, t_size, width, bold, italic, metrics);
        if mirrored {
            full_box.x = -full_box.x;
        }
        let box_x = rotated(V2::new(full_box.x, 0), orient);
        let box_y = rotated(V2::new(0, full_box.y), orient);
        let mut word_pos = pos;
        match h_justify {
            HAlign::Center => word_pos -= box_x / 2.0,
            HAlign::Right => word_pos -= box_x,
            HAlign::Left => {}
        }
        match v_justify {
            VAlign::Center => word_pos += box_y / 2.0,
            VAlign::Top => word_pos += box_y,
            VAlign::Bottom => {}
        }
        for word in space_tokens(text) {
            let params = compute_text_parameters(&self.base, word_pos, word, orient, t_size, mirrored, HAlign::Left, VAlign::Bottom, width, italic);
            let mut bbox = V2::new(font.string_boundary_limits(word, t_size, width, bold, italic, metrics).x, 0);
            if mirrored {
                bbox.x = -bbox.x;
            }
            word_pos += rotated(bbox, orient);
            if word.trim().is_empty() {
                continue;
            }
            let [a, b, c, d, e, f] = params.ctm;
            let s = format!(
                "q {} {} {} {} {} {} cm BT {} {} Tf 3 Tr {} Tz {} Tj ET\nQ\n",
                f6(a),
                f6(b),
                f6(c),
                f6(d),
                f6(e),
                f6(f),
                font_name,
                general(params.height_factor, 6),
                general(params.widening_factor * 100.0, 6),
                encode_string(word)
            );
            self.base.write(&s);
        }
        let spec = TextSpec { orient, size, h_justify, v_justify, pen_width: width, italic, bold, multiline: true, font: Some(font.clone()), metrics };
        super::plotter::base_text(self, pos, color, text, &spec, None);
    }

    #[allow(clippy::too_many_arguments)]
    fn render_markup_node(
        &mut self,
        node: &Node,
        position: V2,
        base_size: V2,
        base_bold: bool,
        base_italic: bool,
        text_style: TextStyle,
        ctx: &WordContext,
        overbars: &mut Vec<OverbarInfo>,
    ) -> V2 {
        let mut next_position = position;
        let mut current_style = text_style;
        let mut current_size = base_size;
        let mut draw_overbar = false;
        if !node.is_root() {
            if matches!(node.kind, NodeKind::Subscript | NodeKind::Superscript) {
                current_style = current_style.with(if node.kind == NodeKind::Subscript { TextStyle::SUBSCRIPT } else { TextStyle::SUPERSCRIPT });
                let scale = ctx.font.super_sub_size_multiplier();
                current_size = V2::new(ki_round(f64::from(base_size.x) * scale), ki_round(f64::from(base_size.y) * scale));
            }
            if node.kind == NodeKind::Overbar {
                draw_overbar = true;
            }
            if node.has_content() {
                for word in space_tokens(node.text()) {
                    next_position = self.render_word(
                        word,
                        next_position,
                        current_size,
                        base_bold || current_style.bold(),
                        base_italic || current_style.italic(),
                        current_style,
                        ctx,
                    );
                }
            }
        }
        for child in &node.children {
            let start_pos = next_position;
            next_position = self.render_markup_node(child, next_position, current_size, base_bold, base_italic, current_style, ctx, overbars);
            if draw_overbar {
                overbars.push(OverbarInfo { start_pos, end_pos: next_position, font_size: current_size, is_outline: ctx.font.is_outline(), v_align: ctx.v_justify });
            }
        }
        next_position
    }

    fn draw_overbars(&mut self, overbars: &[OverbarInfo], orient: EdaAngle, metrics: &Metrics) {
        for overbar in overbars {
            let mut dir = V2D { x: f64::from(overbar.end_pos.x - overbar.start_pos.x), y: f64::from(overbar.end_pos.y - overbar.start_pos.y) };
            let mut len = dir.x.hypot(dir.y);
            if len <= 1e-6 {
                let ang = orient.as_radians();
                dir = V2D { x: ang.cos(), y: ang.sin() };
                len = 1.0;
            }
            dir.x /= len;
            dir.y /= len;
            let nrm = V2D { x: -dir.y, y: dir.x };
            let mut bar_offset = metrics.overbar_vertical_position(f64::from(overbar.font_size.y));
            bar_offset += f64::from(overbar.font_size.y) * if overbar.is_outline { 0.16 } else { 0.32 };
            let align_mult = match overbar.v_align {
                VAlign::Center if overbar.is_outline => 2.0,
                VAlign::Top if overbar.is_outline => 4.0,
                _ => 1.0,
            };
            if align_mult > 1.0 {
                bar_offset += (align_mult - 1.0) * (0.17 * f64::from(overbar.font_size.y));
            }
            let bar_trim = f64::from(overbar.font_size.x) * 0.1;
            let off_vec = V2D { x: -bar_offset * nrm.x, y: -bar_offset * nrm.y };
            let mut start = V2D { x: f64::from(overbar.start_pos.x), y: f64::from(overbar.start_pos.y) };
            let mut end = V2D { x: f64::from(overbar.end_pos.x), y: f64::from(overbar.end_pos.y) };
            start.x += dir.x * bar_trim + off_vec.x;
            start.y += dir.y * bar_trim + off_vec.y;
            end.x -= dir.x * bar_trim - off_vec.x;
            end.y -= dir.y * bar_trim - off_vec.y;
            self.move_to(V2::new(ki_round(start.x), ki_round(start.y)));
            self.line_to(V2::new(ki_round(end.x), ki_round(end.y)));
            self.pen_finish();
        }
    }
}
