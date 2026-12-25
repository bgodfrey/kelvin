// Port of KiCad 10.0.8 eeschema/sch_text.cpp, eeschema/sch_textbox.cpp and eeschema/sch_tablecell.cpp.

use std::cmp::Ordering;

use crate::geom::V2;
use crate::kiid::Kiid;

use super::common::{EdaText, Fill, HAlign, LineStyle, Stroke, VAlign};
use super::format::ki_round;

#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    pub text: EdaText,
    pub excluded_from_sim: bool,
    pub private: bool,
    pub unit: i32,
    pub body_style: i32,
    pub uuid: Kiid,
}

impl Text {
    pub fn new(uuid: Kiid) -> Text {
        Text { text: EdaText::new(""), excluded_from_sim: false, private: false, unit: 0, body_style: 0, uuid }
    }

    pub fn less(&self, other: &Text) -> bool {
        if self.text.pos.x != other.text.pos.x {
            return self.text.pos.x < other.text.pos.x;
        }
        if self.text.pos.y != other.text.pos.y {
            return self.text.pos.y < other.text.pos.y;
        }
        if self.excluded_from_sim != other.excluded_from_sim {
            return true;
        }
        self.text.text < other.text.text
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextBoxLayer {
    Device,
    Notes,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextBox {
    pub text: EdaText,
    pub start: V2,
    pub end: V2,
    pub stroke: Stroke,
    pub fill: Fill,
    pub margins: [i32; 4],
    pub excluded_from_sim: bool,
    pub private: bool,
    pub unit: i32,
    pub body_style: i32,
    pub uuid: Kiid,
    pub layer: TextBoxLayer,
    pub span: Option<(i32, i32)>,
}

impl TextBox {
    pub fn new(layer: TextBoxLayer, uuid: Kiid) -> TextBox {
        let mut text = EdaText::new("");
        text.h_align = HAlign::Left;
        text.v_align = VAlign::Top;
        let mut text_box = TextBox {
            text,
            start: V2::ZERO,
            end: V2::ZERO,
            stroke: Stroke::new(0, LineStyle::Default),
            fill: Fill::default(),
            margins: [0; 4],
            excluded_from_sim: false,
            private: false,
            unit: 0,
            body_style: 0,
            uuid,
            layer,
            span: None,
        };
        text_box.margins = [text_box.legacy_text_margin(); 4];
        text_box
    }

    pub fn new_cell(uuid: Kiid) -> TextBox {
        let mut cell = TextBox::new(TextBoxLayer::Notes, uuid);
        cell.span = Some((1, 1));
        cell
    }

    pub fn legacy_text_margin(&self) -> i32 {
        match self.layer {
            TextBoxLayer::Device => ki_round(f64::from(self.text.size.y) * 0.8),
            TextBoxLayer::Notes => ki_round(f64::from(self.stroke.width) / 2.0) + ki_round(f64::from(self.text.size.y) * 0.75),
        }
    }

    pub fn less(&self, other: &TextBox) -> bool {
        let keys = |b: &TextBox| [b.start.x, b.start.y, b.margins[0], b.margins[1], b.margins[2], b.margins[3]];
        match keys(self).cmp(&keys(other)) {
            Ordering::Less => return true,
            Ordering::Greater => return false,
            Ordering::Equal => {}
        }
        if self.excluded_from_sim != other.excluded_from_sim {
            return true;
        }
        self.text.text < other.text.text
    }
}
