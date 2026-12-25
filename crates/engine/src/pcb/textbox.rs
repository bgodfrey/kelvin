// Port of KiCad 10.0.8 pcbnew/pcb_textbox.cpp, with parsePCB_TEXTBOX and parseTextBoxContent from pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr_parser.cpp and format( const PCB_TEXTBOX* ) of pcb_io_kicad_sexpr.cpp.

use crate::geom::V2;
use crate::kiid::Kiid;

use super::layer::{PcbLayerId, F_CU};
use super::lexer::{Lexer, Result, Tok};
use super::out::{fp_xy, iu, quote, Out};
use super::parser::{FpFrame, Parser};
use super::polyline::LineChain;
use super::shape::{poly_set_vertices, EdaShape, LineStyle, ShapeType, Stroke};
use super::text::{EdaText, HAlign};
use super::trigo::EdaAngle;
use super::units::{format_angle, ki_round};

#[derive(Debug, Clone, PartialEq)]
pub struct TextBox {
    pub shape: EdaShape,
    pub text: EdaText,
    pub layer: PcbLayerId,
    pub locked: bool,
    pub knockout: bool,
    pub border_enabled: bool,
    pub margin_left: i32,
    pub margin_top: i32,
    pub margin_right: i32,
    pub margin_bottom: i32,
    pub net: i32,
    pub uuid: Kiid,
}

impl Default for TextBox {
    fn default() -> TextBox {
        let mut textbox = TextBox {
            shape: EdaShape::new(ShapeType::Rectangle),
            text: EdaText { h_align: HAlign::Left, ..EdaText::default() },
            layer: F_CU,
            locked: false,
            knockout: false,
            border_enabled: true,
            margin_left: 0,
            margin_top: 0,
            margin_right: 0,
            margin_bottom: 0,
            net: 0,
            uuid: Kiid::random(),
        };
        textbox.set_margins(textbox.legacy_text_margin());
        textbox
    }
}

impl TextBox {
    pub fn legacy_text_margin(&self) -> i32 {
        ki_round(f64::from(self.shape.stroke.width) / 2.0) + ki_round(f64::from(self.text.size.y) * 0.75)
    }

    pub(super) fn rotate(&mut self, centre: V2, angle: EdaAngle, max_error: i32) {
        self.shape.rotate(centre, angle, max_error);
        self.text.set_text_angle((self.text.angle + angle).normalized());
        if !self.text.angle.is_cardinal() || self.shape.shape == ShapeType::Rectangle {
            return;
        }
        let points: Vec<V2> = poly_set_vertices(&self.shape.poly).collect();
        let (left, right) = (points.iter().map(|p| p.x).min(), points.iter().map(|p| p.x).max());
        let (top, bottom) = (points.iter().map(|p| p.y).min(), points.iter().map(|p| p.y).max());
        let (Some(left), Some(right), Some(top), Some(bottom)) = (left, right, top, bottom) else {
            return;
        };
        let text_angle = self.text.angle.degrees();
        let (first, third) = if text_angle == 90.0 {
            (V2 { x: left, y: bottom }, V2 { x: right, y: top })
        } else if text_angle == 180.0 {
            (V2 { x: right, y: bottom }, V2 { x: left, y: top })
        } else if text_angle == 270.0 {
            (V2 { x: right, y: top }, V2 { x: left, y: bottom })
        } else {
            (V2 { x: left, y: top }, V2 { x: right, y: bottom })
        };
        let (dx, dy) = ((third.x - first.x).abs(), (third.y - first.y).abs());
        self.shape.shape = ShapeType::Rectangle;
        self.shape.start = first;
        self.shape.end = if text_angle == 90.0 {
            V2 { x: first.x + dx, y: first.y - dy }
        } else if text_angle == 180.0 {
            V2 { x: first.x - dx, y: first.y - dy }
        } else if text_angle == 270.0 {
            V2 { x: first.x - dx, y: first.y + dy }
        } else {
            V2 { x: first.x + dx, y: first.y + dy }
        };
    }

    fn set_margins(&mut self, margin: i32) {
        self.margin_left = margin;
        self.margin_top = margin;
        self.margin_right = margin;
        self.margin_bottom = margin;
    }
}

impl Parser<'_> {
    pub fn parse_text_box(&mut self, frame: Option<&FpFrame>) -> Result<TextBox> {
        let mut textbox = TextBox::default();
        self.parse_text_box_content(&mut textbox, None, frame)?;
        Ok(textbox)
    }

    pub(super) fn parse_text_box_content(
        &mut self,
        textbox: &mut TextBox,
        mut span: Option<&mut (i32, i32)>,
        frame: Option<&FpFrame>,
    ) -> Result<()> {
        let expected = if span.is_some() {
            "locked, start, pts, angle, width, margins, layer, effects, span, render_cache, uuid or tstamp"
        } else {
            "locked, start, pts, angle, width, stroke, border, margins, knockout,layer, effects, render_cache, uuid or tstamp"
        };
        let mut stroke = Stroke::new(-1, LineStyle::Solid);
        let mut found_margins = false;
        let mut tok = self.next()?;
        if self.is("locked") {
            textbox.locked = true;
            tok = self.next()?;
        }
        if !Lexer::is_symbol(tok) && tok != Tok::Number {
            return Err(self.lx.expecting("text value"));
        }
        textbox.text.text = self.text();
        while self.next_list()? {
            match self.lx.text() {
                "locked" => textbox.locked = self.parse_maybe_absent_bool(true)?,
                "start" => {
                    textbox.shape.start = self.parse_xy_values()?;
                    self.need_right()?;
                    self.need_keyword("end")?;
                    textbox.shape.end = self.parse_xy_values()?;
                    self.need_right()?;
                }
                "pts" => {
                    textbox.shape.shape = ShapeType::Poly;
                    let mut outline = LineChain::default();
                    outline.set_closed(true);
                    while self.next()? != Tok::Right {
                        self.parse_outline_points(&mut outline)?;
                    }
                    textbox.shape.poly = vec![vec![outline]];
                }
                "angle" => {
                    let angle = self.parse_double("text box angle")?;
                    textbox.text.set_text_angle(EdaAngle(angle));
                    self.need_right()?;
                }
                "stroke" => self.parse_stroke(&mut stroke)?,
                "border" => textbox.border_enabled = self.closing(Self::parse_bool)?,
                "margins" => {
                    textbox.margin_left = self.parse_board_units("left margin")?;
                    textbox.margin_top = self.parse_board_units("top margin")?;
                    textbox.margin_right = self.parse_board_units("right margin")?;
                    textbox.margin_bottom = self.parse_board_units("bottom margin")?;
                    found_margins = true;
                    self.need_right()?;
                }
                "layer" => textbox.layer = self.closing(Self::parse_board_item_layer)?,
                "knockout" => {
                    if span.is_some() {
                        return Err(self.lx.expecting(expected));
                    }
                    textbox.knockout = self.parse_bool()?;
                    self.need_right()?;
                }
                "span" => {
                    let Some(span) = span.as_deref_mut() else {
                        return Err(self.lx.expecting(
                            "locked, start, pts, angle, width, stroke, border, margins, knockout, layer, effects, render_cache, uuid or tstamp",
                        ));
                    };
                    span.0 = self.parse_int("column span")?;
                    span.1 = self.parse_int("row span")?;
                    self.need_right()?;
                }
                "tstamp" | "uuid" => textbox.uuid = self.parse_uuid()?,
                "effects" => self.parse_eda_text(&mut textbox.text)?,
                "render_cache" => self.parse_render_cache(&mut textbox.text)?,
                _ => return Err(self.lx.expecting(expected)),
            }
        }
        textbox.shape.stroke = stroke;
        if self.required_version < 20230825 {
            textbox.border_enabled = stroke.width >= 0;
        }
        if !found_margins {
            textbox.set_margins(textbox.legacy_text_margin());
        }
        if let Some(frame) = frame {
            textbox.rotate(V2::default(), frame.orient, self.max_error());
            textbox.shape.move_by(frame.pos);
        }
        Ok(())
    }
}

impl Out<'_> {
    pub fn format_text_box(&mut self, textbox: &TextBox, frame: Option<&FpFrame>) {
        self.format_text_box_item(textbox, frame, None);
    }

    pub(super) fn format_text_box_item(&mut self, textbox: &TextBox, frame: Option<&FpFrame>, span: Option<(i32, i32)>) {
        let kind = if span.is_some() {
            "table_cell"
        } else if frame.is_some() {
            "fp_text_box"
        } else {
            "gr_text_box"
        };
        self.print(&format!("({kind} {}", quote(&textbox.text.text)));
        if textbox.locked || self.group_locked.contains(&textbox.uuid) {
            self.format_bool("locked", true);
        }
        match textbox.shape.shape {
            ShapeType::Rectangle => {
                self.print(&format!("(start {}) (end {})", fp_xy(textbox.shape.start, frame), fp_xy(textbox.shape.end, frame)))
            }
            ShapeType::Poly => self.format_poly_pts(&textbox.shape.poly[0][0], frame),
            _ => {}
        }
        self.print(&format!(
            "(margins {} {} {} {})",
            iu(textbox.margin_left),
            iu(textbox.margin_top),
            iu(textbox.margin_right),
            iu(textbox.margin_bottom)
        ));
        if let Some((columns, rows)) = span {
            self.print(&format!("(span {columns} {rows})"));
        }
        let mut angle = textbox.text.angle;
        if let Some(frame) = frame {
            angle = (angle - frame.orient).normalize720();
        }
        if angle.0 != 0.0 {
            self.print(&format!("(angle {})", format_angle(angle.0)));
        }
        self.format_layer(textbox.layer, false);
        self.format_uuid(&textbox.uuid);
        textbox.text.format(self);
        if span.is_none() {
            self.format_bool("border", textbox.border_enabled);
            textbox.shape.stroke.format(self);
            self.format_bool("knockout", textbox.knockout);
        }
        if textbox.text.is_outline_font() {
            self.format_render_cache(&textbox.text, textbox.text.angle);
        }
        self.print(")");
    }
}
