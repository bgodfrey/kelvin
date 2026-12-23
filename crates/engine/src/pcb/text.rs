// Port of KiCad 10.0.8 common/eda_text.cpp, include/font/text_attributes.h, pcbnew/pcb_text.cpp, pcbnew/pcb_field.cpp and the text parts of pcbnew/pcb_io/kicad_sexpr.

use std::cmp::Ordering;

use crate::geom::V2;
use crate::kiid::Kiid;

use super::layer::*;
use super::lexer::{Lexer, Result, Tok};
use super::out::{iu, quote, Out};
use super::parser::{FpFrame, Parser};
use super::board::Board;
use super::footprint::Footprint;
use super::polyline::LineChain;
use super::render_cache::render_cache_polygons;
use super::shape::PolySet;
use super::text_vars::shown_text;
use super::trigo::{rotate_point, rotate_point_about, EdaAngle, ANGLE_0};
use super::units::{format_angle, format_double2str, ki_round, mils_to_iu, mm_to_iu};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum HAlign {
    Left = -1,
    Center = 0,
    Right = 1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum VAlign {
    Top = -1,
    Center = 0,
    Bottom = 1,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RenderCache {
    pub text: String,
    pub angle: EdaAngle,
    pub glyphs: Vec<PolySet>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EdaText {
    pub text: String,
    pub pos: V2,
    pub font_name: String,
    pub size: V2,
    pub stroke_width: i32,
    pub angle: EdaAngle,
    pub line_spacing: f64,
    pub h_align: HAlign,
    pub v_align: VAlign,
    pub italic: bool,
    pub bold: bool,
    pub widened: bool,
    pub mirrored: bool,
    pub multiline: bool,
    pub keep_upright: bool,
    pub visible: bool,
    pub color: crate::sch::common::Color,
    pub hyperlink: String,
    pub render_cache: Option<RenderCache>,
}

impl Default for EdaText {
    fn default() -> EdaText {
        let size = mils_to_iu(50.0);
        EdaText {
            text: String::new(),
            pos: V2::default(),
            font_name: String::new(),
            size: V2 { x: size, y: size },
            stroke_width: 0,
            angle: ANGLE_0,
            line_spacing: 1.0,
            h_align: HAlign::Center,
            v_align: VAlign::Center,
            italic: false,
            bold: false,
            widened: false,
            mirrored: false,
            multiline: true,
            keep_upright: false,
            visible: true,
            color: crate::sch::common::Color::UNSPECIFIED,
            hyperlink: String::new(),
            render_cache: None,
        }
    }
}

pub fn clamp_text_size(size: i32) -> i32 {
    size.clamp(mm_to_iu(0.001), mm_to_iu(250.0))
}

fn ordering_to_int(ordering: Ordering) -> i32 {
    match ordering {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    }
}

impl EdaText {
    pub fn set_text_size(&mut self, size: V2) {
        self.size = V2 { x: clamp_text_size(size.x), y: clamp_text_size(size.y) };
    }

    pub fn set_text_angle(&mut self, angle: EdaAngle) {
        self.angle = angle;
        self.render_cache = None;
    }

    pub fn effective_pen_width(&self) -> i32 {
        let mut pen = self.stroke_width;
        if pen <= 1 {
            pen = if self.bold { ki_round(self.size.x as f64 / 5.0) } else { ki_round(self.size.x as f64 / 8.0) };
        } else {
            pen = crate::backplane::bold_pen_width(pen, self.bold, !self.is_outline_font());
        }
        let size = self.size.x.abs().min(self.size.y.abs());
        pen.min(ki_round(size as f64 * 0.25))
    }

    pub fn is_outline_font(&self) -> bool {
        !self.font_name.is_empty() && self.font_name != "KiCad Font"
    }

    pub fn compare(&self, other: &EdaText) -> i32 {
        if self.font_name != other.font_name {
            return ordering_to_int(self.font_name.cmp(&other.font_name));
        }
        macro_rules! test {
            ($a:expr, $b:expr) => {
                if $a != $b {
                    return ($a as i32).wrapping_sub($b as i32);
                }
            };
        }
        test!(self.size.x, other.size.x);
        test!(self.size.y, other.size.y);
        test!(self.stroke_width, other.stroke_width);
        if self.angle.0 != other.angle.0 {
            return if self.angle.0 < other.angle.0 { -1 } else { 1 };
        }
        if self.line_spacing != other.line_spacing {
            return if self.line_spacing < other.line_spacing { -1 } else { 1 };
        }
        test!(self.h_align as i32, other.h_align as i32);
        test!(self.v_align as i32, other.v_align as i32);
        test!(self.italic as i32, other.italic as i32);
        test!(self.bold as i32, other.bold as i32);
        test!(self.mirrored as i32, other.mirrored as i32);
        test!(self.multiline as i32, other.multiline as i32);
        test!(self.keep_upright as i32, other.keep_upright as i32);
        test!(self.pos.x, other.pos.x);
        test!(self.pos.y, other.pos.y);
        ordering_to_int(self.text.cmp(&other.text))
    }

    pub fn format(&self, out: &mut Out) {
        out.print("(effects");
        out.print("(font");
        if !self.font_name.is_empty() {
            out.print(&format!("(face {})", quote(&self.font_name)));
        }
        out.print(&format!("(size {} {})", iu(self.size.y), iu(self.size.x)));
        if self.line_spacing != 1.0 {
            out.print(&format!("(line_spacing {})", format_double2str(self.line_spacing)));
        }
        if self.stroke_width != 0 {
            out.print(&format!("(thickness {})", iu(self.stroke_width)));
        }
        if self.bold {
            out.format_bool("bold", true);
        }
        if self.italic {
            out.format_bool("italic", true);
        }
        out.print(")");
        if self.mirrored || self.h_align != HAlign::Center || self.v_align != VAlign::Center {
            out.print("(justify");
            if self.h_align != HAlign::Center {
                out.print(if self.h_align == HAlign::Left { " left" } else { " right" });
            }
            if self.v_align != VAlign::Center {
                out.print(if self.v_align == VAlign::Top { " top" } else { " bottom" });
            }
            if self.mirrored {
                out.print(" mirror");
            }
            out.print(")");
        }
        out.print(")");
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    pub base: EdaText,
    pub layer: PcbLayerId,
    pub knockout: bool,
    pub locked: bool,
    pub uuid: Kiid,
}

impl Text {
    pub fn new_on_board() -> Text {
        Text { base: EdaText::default(), layer: F_CU, knockout: false, locked: false, uuid: Kiid::random() }
    }

    pub fn new_in_footprint(fp_pos: V2, fp_layer: PcbLayerId) -> Text {
        let mut text = Text::new_on_board();
        text.base.keep_upright = true;
        text.base.pos = fp_pos;
        text.layer = if fp_layer.is_back() { B_SILKS } else { F_SILKS };
        text
    }

    pub fn rotate(&mut self, centre: V2, angle: EdaAngle) {
        self.base.pos = rotate_point_about(self.base.pos, centre, angle);
        self.base.set_text_angle((self.base.angle + angle).normalized());
    }

    pub fn draw_rotation(&self, frame: Option<&FpFrame>) -> EdaAngle {
        super::text_polygons::draw_rotation(&self.base, frame.is_some())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldId {
    User = 0,
    Reference = 1,
    Value = 2,
    Footprint = 3,
    Datasheet = 4,
    Description = 5,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub text: Text,
    pub id: FieldId,
    pub ordinal: i32,
    pub name: String,
}

impl Field {
    pub fn is_mandatory(&self) -> bool {
        self.id != FieldId::User
    }

    pub fn name(&self) -> String {
        match self.id {
            FieldId::Reference => "Reference".into(),
            FieldId::Value => "Value".into(),
            FieldId::Footprint => "Footprint".into(),
            FieldId::Datasheet => "Datasheet".into(),
            FieldId::Description => "Description".into(),
            FieldId::User if self.name.is_empty() => format!("Field{}", self.ordinal),
            FieldId::User => self.name.clone(),
        }
    }
}

pub enum FpText {
    Hidden(Field, Kiid),
    Text(Text),
    Field(Field),
}

impl Parser<'_> {
    pub fn parse_eda_text(&mut self, text: &mut EdaText) -> Result<()> {
        text.h_align = HAlign::Center;
        text.v_align = VAlign::Center;
        text.mirrored = false;
        if self.required_version < 20210606 {
            text.text = super::overbar::convert_to_new_overbar_notation(&text.text);
        }
        let mut found_text_size = false;
        while self.next()? != Tok::Right {
            if self.lx.cur_tok() == Tok::Left {
                self.next()?;
            }
            if self.is("font") {
                while self.next()? != Tok::Right {
                    if self.lx.cur_tok() == Tok::Left {
                        continue;
                    }
                    if self.is("face") {
                        self.lx.need_symbol()?;
                        text.font_name = self.text();
                        self.need_right()?;
                    } else if self.is("size") {
                        let y = self.parse_board_units("text height")?;
                        let x = self.parse_board_units("text width")?;
                        text.set_text_size(V2 { x, y });
                        self.need_right()?;
                        found_text_size = true;
                    } else if self.is("line_spacing") {
                        text.line_spacing = self.parse_double("line spacing")?;
                        self.need_right()?;
                    } else if self.is("thickness") {
                        text.stroke_width = self.parse_board_units("text thickness")?;
                        self.need_right()?;
                    } else if self.is("bold") {
                        text.bold = self.parse_maybe_absent_bool(true)?;
                        text.widened = std::mem::take(&mut self.widened);
                    } else if self.is("italic") {
                        text.italic = self.parse_maybe_absent_bool(true)?;
                    } else {
                        return Err(self.lx.expecting("face, size, line_spacing, thickness, bold, or italic"));
                    }
                }
            } else if self.is("justify") {
                while self.next()? != Tok::Right {
                    if self.lx.cur_tok() == Tok::Left {
                        continue;
                    }
                    match self.lx.text() {
                        "left" => text.h_align = HAlign::Left,
                        "right" => text.h_align = HAlign::Right,
                        "top" => text.v_align = VAlign::Top,
                        "bottom" => text.v_align = VAlign::Bottom,
                        "mirror" => text.mirrored = true,
                        _ => return Err(self.lx.expecting("left, right, top, bottom, or mirror")),
                    }
                }
            } else if self.is("hide") {
                text.visible = !self.parse_maybe_absent_bool(true)?;
            } else {
                return Err(self.lx.expecting("font, justify, or hide"));
            }
        }
        if !found_text_size {
            let size = (1.524 * super::units::IU_PER_MM) as i32;
            text.set_text_size(V2 { x: size, y: size });
        }
        text.stroke_width = crate::backplane::migrated_text_thickness(self.required_version, text.stroke_width, text.bold, !text.is_outline_font());
        Ok(())
    }

    pub fn parse_render_cache(&mut self, text: &mut EdaText) -> Result<()> {
        self.lx.need_symbol_or_number()?;
        let cache_text = self.text();
        let angle = EdaAngle(self.parse_double("render cache angle")?);
        let mut glyphs = Vec::new();
        while self.next()? != Tok::Right {
            if self.lx.cur_tok() != Tok::Left {
                return Err(self.lx.expecting("("));
            }
            self.next()?;
            if !self.is("polygon") {
                return Err(self.lx.expecting("polygon"));
            }
            let mut polygon = Vec::new();
            while self.next()? != Tok::Right {
                if self.lx.cur_tok() != Tok::Left {
                    return Err(self.lx.expecting("("));
                }
                self.next()?;
                if !self.is("pts") {
                    return Err(self.lx.expecting("pts"));
                }
                let mut chain = LineChain::default();
                while self.next()? != Tok::Right {
                    self.parse_outline_points(&mut chain)?;
                }
                chain.set_closed(true);
                polygon.push(chain);
            }
            glyphs.push(vec![polygon]);
        }
        text.render_cache = Some(RenderCache { text: cache_text, angle, glyphs });
        Ok(())
    }

    pub fn parse_pcb_text_effects(&mut self, text: &mut Text, frame: Option<&FpFrame>, is_dimension: bool) -> Result<bool> {
        let mut has_angle = false;
        let mut has_pos = false;
        let mut saw_effects = false;
        if frame.is_some() {
            text.base.keep_upright = true;
        }
        while self.next()? != Tok::Right {
            if self.lx.cur_tok() == Tok::Left {
                self.next()?;
            }
            let token = self.keyword();
            match token.as_str() {
                "at" => {
                    has_pos = true;
                    text.base.pos = self.parse_xy_values()?;
                    self.next()?;
                    if self.lx.cur_tok() == Tok::Number {
                        text.base.set_text_angle(EdaAngle(self.lx.parse_double_cur()?));
                        has_angle = true;
                        self.next()?;
                    }
                    if frame.is_some() && self.is("unlocked") {
                        text.base.keep_upright = false;
                        self.next()?;
                    }
                    if self.lx.cur_tok() != Tok::Right {
                        return Err(self.lx.expecting(")"));
                    }
                }
                "layer" => {
                    text.layer = self.parse_board_item_layer()?;
                    self.next()?;
                    if self.is("knockout") {
                        text.knockout = true;
                        self.next()?;
                    }
                    if self.lx.cur_tok() != Tok::Right {
                        return Err(self.lx.expecting(")"));
                    }
                }
                "tstamp" | "uuid" => text.uuid = self.parse_uuid()?,
                "hide" => {
                    let hide = self.parse_maybe_absent_bool(true)?;
                    if frame.is_none() {
                        return Err(self.lx.expecting("layer, effects, locked, render_cache, uuid or tstamp"));
                    }
                    text.base.visible = !hide;
                }
                "locked" => {
                    text.locked = self.parse_bool()?;
                    self.need_right()?;
                }
                "unlocked" => {
                    if frame.is_none() {
                        return Err(self.lx.expecting("layer, effects, locked, render_cache or tstamp"));
                    }
                    text.base.keep_upright = !self.parse_bool()?;
                    self.need_right()?;
                }
                "effects" => {
                    saw_effects = true;
                    self.parse_eda_text(&mut text.base)?;
                }
                "render_cache" => self.parse_render_cache(&mut text.base)?,
                _ => return Err(self.lx.expecting("layer, hide, effects, locked, render_cache or tstamp")),
            }
        }
        if !has_angle {
            text.base.set_text_angle(ANGLE_0);
        }
        if let Some(frame) = frame.filter(|_| !is_dimension) {
            text.base.set_text_angle(text.base.angle - frame.orient);
            text.rotate(V2::default(), frame.orient);
            if has_pos {
                text.base.pos = text.base.pos + frame.pos;
            }
        }
        text.base.render_cache = None;
        Ok(saw_effects)
    }

    pub fn parse_board_text(&mut self) -> Result<Text> {
        let mut text = Text::new_on_board();
        self.parse_text_value_and_effects(&mut text, None)?;
        text.base.visible = true;
        Ok(text)
    }

    pub fn parse_footprint_text(&mut self, frame: &FpFrame, fp_layer: PcbLayerId, field_count: usize) -> Result<FpText> {
        self.next()?;
        let field_id = if self.is("reference") {
            Some(FieldId::Reference)
        } else if self.is("value") {
            Some(FieldId::Value)
        } else if self.is("user") {
            None
        } else {
            return Err(self.lx.error(format!("Cannot handle footprint text type {}", self.lx.text())));
        };
        let mut text = Text::new_in_footprint(frame.pos, fp_layer);
        let default_uuid = text.uuid;
        self.parse_text_value_and_effects(&mut text, Some(frame))?;
        Ok(match field_id {
            Some(id) => FpText::Field(Field { text, id, ordinal: 0, name: String::new() }),
            None if !text.base.visible && crate::backplane::compatible() => {
                FpText::Field(Field { text, id: FieldId::User, ordinal: 0, name: format!("Field{field_count}") })
            }
            None if !text.base.visible => {
                let source = if text.uuid == default_uuid { Kiid::NIL } else { text.uuid };
                let text = Text { uuid: Kiid::random(), ..text };
                FpText::Hidden(Field { text, id: FieldId::User, ordinal: 0, name: format!("Field{field_count}") }, source)
            }
            None => FpText::Text(text),
        })
    }

    fn parse_text_value_and_effects(&mut self, text: &mut Text, frame: Option<&FpFrame>) -> Result<()> {
        let mut tok = self.next()?;
        if self.is("locked") {
            text.locked = true;
            tok = self.next()?;
        }
        if !Lexer::is_symbol(tok) && tok != Tok::Number {
            return Err(self.lx.expecting("text value"));
        }
        text.base.text = self.text().replace("%V", "${VALUE}").replace("%R", "${REFERENCE}");
        self.need_left()?;
        self.parse_pcb_text_effects(text, frame, false).map(|_| ())
    }
}

impl Out<'_> {
    pub fn format_text(&mut self, text: &Text, frame: Option<&FpFrame>, footprint: Option<&Footprint>, field: bool) {
        let mut pos = text.base.pos;
        let prefix = if let Some(frame) = frame {
            pos = rotate_point(pos - frame.pos, -frame.orient);
            "fp"
        } else {
            "gr"
        };
        if !field {
            let kind = if frame.is_some() { "user" } else { "" };
            self.print(&format!("({prefix}_text {kind} {}", quote(&text.base.text)));
            if text.locked || self.group_locked.contains(&text.uuid) {
                self.format_bool("locked", true);
            }
        }
        self.print(&format!("(at {} {})", super::out::xy(pos), format_angle(text.base.angle.0)));
        if frame.is_some() && !text.base.keep_upright {
            self.format_bool("unlocked", true);
        }
        self.format_layer(text.layer, text.knockout);
        if field && !text.base.visible {
            self.format_bool("hide", true);
        }
        self.format_uuid(&text.uuid);
        text.base.format(self);
        if text.base.is_outline_font() {
            let shown = match self.board {
                Some(board) => shown_text(board, footprint, text, 0),
                None => shown_text(&Board::default(), footprint, text, 0),
            };
            self.format_generated_render_cache(&text.base, &shown, text.draw_rotation(frame));
        }
        if !field {
            self.print(")");
        }
    }

    pub fn format_generated_render_cache(&mut self, text: &EdaText, shown: &str, draw_rotation: EdaAngle) {
        self.print(&format!("(render_cache {} {}", quote(shown), format_angle(draw_rotation.0)));
        for polygon in render_cache_polygons(text, shown, draw_rotation) {
            self.print("(polygon");
            self.format_poly_pts(&polygon, None);
            self.print(")");
        }
        self.print(")");
    }

    pub fn format_render_cache(&mut self, text: &EdaText, draw_rotation: EdaAngle) {
        let Some(cache) = &text.render_cache else { return };
        self.print(&format!("(render_cache {} {}", quote(&cache.text), format_angle(draw_rotation.0)));
        for glyph in &cache.glyphs {
            for polygon in glyph {
                if let Some(outline) = polygon.first() {
                    self.print("(polygon");
                    self.format_poly_pts(outline, None);
                    self.print(")");
                }
            }
        }
        self.print(")");
    }
}
