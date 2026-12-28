// Port of KiCad 10.0.8 pcbnew/pcb_io/altium/altium_pcb.cpp: the Texts6 stream.

use std::collections::BTreeMap;

use crate::io_error::IoError;
use crate::font::{Metrics, TextItem};
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::barcode::{Barcode, BarcodeEcc, BarcodeKind};
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::text::{EdaText, FieldId, HAlign, Text, VAlign};
use crate::pcb::text_polygons::attributes;
use crate::pcb::text_vars::shown_text;
use crate::pcb::textbox::TextBox;
use crate::pcb::trigo::{rotate_point_about, EdaAngle, ANGLE_0};
use crate::pcb::units::mils_to_iu;

use super::binary_parser::AltiumBinaryParser;
use super::parser_pcb::{barcode_type, text_position, text_type};
use super::parser_pcb_records::AText6;
use super::parser_utils::altium_pcb_special_strings_to_kicad_strings;
use super::pcb::AltiumPcb;

const KICAD_FONT_NAME: &str = "KiCad Font";

fn variable_map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|(from, to)| (from.to_string(), to.to_string())).collect()
}

fn board_variable_map() -> BTreeMap<String, String> {
    variable_map(&[("LAYER_NAME", "LAYER"), ("PRINT_DATE", "CURRENT_DATE")])
}

fn footprint_variable_map() -> BTreeMap<String, String> {
    variable_map(&[
        ("DESIGNATOR", "REFERENCE"),
        ("COMMENT", "VALUE"),
        ("VALUE", "ALTIUM_VALUE"),
        ("LAYER_NAME", "LAYER"),
        ("PRINT_DATE", "CURRENT_DATE"),
    ])
}

fn is_outline_font_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with(KICAD_FONT_NAME)
}

fn is_stroke(text: &EdaText) -> bool {
    !is_outline_font_name(&text.font_name)
}

fn margin(elem: &AText6) -> i32 {
    if elem.is_offset_border { elem.text_offset_width } else { elem.margin_border_width }
}

fn justification(elem: &AText6) -> i32 {
    if elem.is_justification_valid { elem.textbox_rect_justification } else { text_position::LEFT_BOTTOM }
}

fn convert_texts6_to_eda_text_settings(elem: &AText6, text: &mut EdaText) {
    let height = elem.height;
    text.set_text_size(V2::new(height, height));
    if elem.fonttype == text_type::TRUETYPE {
        if is_outline_font_name(&elem.fontname) {
            text.font_name = elem.fontname.clone();
            let scale = if elem.fontname.contains("Arial") { 0.63 } else { 0.5 };
            let size = (f64::from(elem.height.cast_unsigned()) * scale) as i32;
            text.set_text_size(V2::new(size, size));
        } else {
            text.font_name.clear();
        }
    }
    text.stroke_width = elem.strokewidth;
    text.bold = elem.is_bold;
    text.italic = elem.is_italic;
    text.mirrored = elem.is_mirrored;
}

fn helper_set_text_alignment_and_pos(elem: &AText6, text: &mut EdaText, shown: &str) {
    let mut kposition = elem.position;
    let margin = margin(elem);
    let mut rect_width = elem.textbox_rect_width.wrapping_sub(margin * 2);
    let rect_height = elem.height;
    if !elem.is_frame {
        let item = TextItem { shown_text: shown.to_string(), draw_pos: text.pos, attributes: attributes(text, text.angle) };
        rect_width = item.text_box(-1, &Metrics::DEFAULT).width as i32;
        if is_stroke(text) {
            rect_width -= 3 * item.effective_pen_width(0);
        }
    }
    if elem.is_mirrored {
        rect_width = -rect_width;
    }
    let (h_align, v_align) = match justification(elem) {
        text_position::LEFT_TOP => {
            kposition.y -= rect_height;
            (HAlign::Left, VAlign::Top)
        }
        text_position::LEFT_CENTER => {
            kposition.y -= rect_height / 2;
            (HAlign::Left, VAlign::Center)
        }
        text_position::LEFT_BOTTOM => (HAlign::Left, VAlign::Bottom),
        text_position::CENTER_TOP => {
            kposition.x += rect_width / 2;
            kposition.y -= rect_height;
            (HAlign::Center, VAlign::Top)
        }
        text_position::CENTER_CENTER => {
            kposition.x += rect_width / 2;
            kposition.y -= rect_height / 2;
            (HAlign::Center, VAlign::Center)
        }
        text_position::CENTER_BOTTOM => {
            kposition.x += rect_width / 2;
            (HAlign::Center, VAlign::Bottom)
        }
        text_position::RIGHT_TOP => {
            kposition.x += rect_width;
            kposition.y -= rect_height;
            (HAlign::Right, VAlign::Top)
        }
        text_position::RIGHT_CENTER => {
            kposition.x += rect_width;
            kposition.y -= rect_height / 2;
            (HAlign::Right, VAlign::Center)
        }
        text_position::RIGHT_BOTTOM => {
            kposition.x += rect_width;
            (HAlign::Right, VAlign::Bottom)
        }
        _ => (HAlign::Left, VAlign::Bottom),
    };
    text.h_align = h_align;
    text.v_align = v_align;
    let y = f64::from(kposition.y);
    let (char_width, char_height) = (f64::from(text.size.x), f64::from(text.size.y));
    kposition.y = if is_stroke(text) {
        match v_align {
            VAlign::Top => (y - char_height * 0.0407) as i32,
            VAlign::Center => (y + char_height * 0.0355) as i32,
            VAlign::Bottom => (y + char_height * 0.1225) as i32,
        }
    } else {
        match v_align {
            VAlign::Top => (y - char_width * 0.016) as i32,
            VAlign::Center => (y + char_width * 0.085) as i32,
            VAlign::Bottom => (y + char_width * 0.17) as i32,
        }
    };
    let rotation = EdaAngle(elem.rotation);
    text.pos = rotate_point_about(kposition, elem.position, rotation);
    text.angle = rotation;
}

fn helper_set_textbox_alignment_and_pos(elem: &AText6, textbox: &mut TextBox, max_error: i32) {
    let margin = margin(elem);
    textbox.border_enabled = false;
    let mut kposition = elem.position;
    if elem.is_mirrored {
        kposition.x = kposition.x.wrapping_sub(elem.textbox_rect_width);
    }
    kposition.y = kposition.y.wrapping_sub(elem.textbox_rect_height);
    textbox.margin_bottom = margin;
    textbox.margin_left = margin;
    textbox.margin_right = margin;
    textbox.margin_top = margin;
    textbox.shape.end = V2::new(elem.textbox_rect_width, elem.textbox_rect_height);
    let rotation = EdaAngle(elem.rotation);
    let kposition = rotate_point_about(kposition, elem.position, rotation);
    let start = textbox.shape.start;
    textbox.shape.move_by(kposition - start);
    textbox.text.h_align = match justification(elem) {
        text_position::CENTER_TOP | text_position::CENTER_CENTER | text_position::CENTER_BOTTOM => HAlign::Center,
        text_position::RIGHT_TOP | text_position::RIGHT_CENTER | text_position::RIGHT_BOTTOM => HAlign::Right,
        _ => HAlign::Left,
    };
    textbox.text.v_align = VAlign::Top;
    let delta = rotation.normalized() - textbox.text.angle;
    let centre = textbox.shape.start;
    textbox.shape.rotate(centre, delta, max_error);
    textbox.text.angle = (textbox.text.angle + delta).normalized();
}

fn barcode(elem: &AText6, layer: PcbLayerId) -> Barcode {
    Barcode {
        pos: elem.position,
        angle: ANGLE_0,
        layer,
        width: elem.textbox_rect_width,
        height: elem.textbox_rect_height,
        text: elem.text.clone(),
        text_size: mils_to_iu(50.0),
        show_text: true,
        kind: match elem.barcode_type {
            barcode_type::CODE128 => BarcodeKind::Code128,
            _ => BarcodeKind::Code39,
        },
        error_correction: BarcodeEcc::L,
        knockout: elem.barcode_inverted,
        margin: elem.barcode_margin,
        locked: false,
        uuid: Kiid::random(),
    }
}

enum FootprintTextTarget {
    Field(usize),
    Text(Text),
    TextBox(TextBox),
}

impl AltiumPcb<'_> {
    pub(super) fn parse_texts6_data(&mut self, reader: &mut AltiumBinaryParser) -> Result<(), IoError> {
        while reader.get_remaining_bytes() >= 4 {
            let elem = AText6::read(reader, &self.unicode_strings)?;
            self.apply_text6(&elem)?;
        }
        reader.expect_fully_parsed("Texts6")
    }

    pub(super) fn apply_text6(&mut self, elem: &AText6) -> Result<(), IoError> {
        if elem.component == super::parser_pcb::ALTIUM_COMPONENT_NONE {
            self.convert_texts6_to_board_item(elem);
        } else {
            let footprint = self.helper_get_footprint(elem.component)?;
            self.convert_texts6_to_footprint_item(footprint, elem);
        }
        Ok(())
    }

    fn convert_texts6_to_board_item(&mut self, elem: &AText6) {
        for layer in self.get_kicad_layers_to_iterate(elem.layer) {
            if elem.fonttype == text_type::BARCODE {
                self.board.drawings.push(Drawing::Barcode(barcode(elem, layer)));
            } else {
                self.convert_texts6_to_board_item_on_layer(elem, layer);
            }
        }
    }

    pub(super) fn convert_texts6_to_footprint_item(&mut self, footprint: usize, elem: &AText6) {
        for layer in self.get_kicad_layers_to_iterate(elem.layer) {
            if elem.fonttype == text_type::BARCODE {
                self.board.footprints[footprint].drawings.push(Drawing::Barcode(barcode(elem, layer)));
            } else {
                self.convert_texts6_to_footprint_item_on_layer(footprint, elem, layer);
            }
        }
    }

    fn convert_texts6_to_board_item_on_layer(&mut self, elem: &AText6, layer: PcbLayerId) {
        let kicad_text = altium_pcb_special_strings_to_kicad_strings(&elem.text, &board_variable_map());
        if elem.is_frame && !elem.is_inverted {
            let mut textbox = TextBox::default();
            textbox.text.text = kicad_text;
            textbox.layer = layer;
            convert_texts6_to_eda_text_settings(elem, &mut textbox.text);
            helper_set_textbox_alignment_and_pos(elem, &mut textbox, self.board.design.max_error);
            textbox.knockout = elem.is_inverted;
            self.board.drawings.push(Drawing::TextBox(Box::new(textbox)));
            return;
        }
        let mut text = Text::new_on_board();
        text.base.text = kicad_text;
        text.layer = layer;
        convert_texts6_to_eda_text_settings(elem, &mut text.base);
        let shown = shown_text(self.board, None, &text, 0);
        helper_set_text_alignment_and_pos(elem, &mut text.base, &shown);
        text.knockout = elem.is_inverted;
        self.board.drawings.push(Drawing::Text(Box::new(text)));
    }

    fn convert_texts6_to_footprint_item_on_layer(&mut self, footprint: usize, elem: &AText6, layer: PcbLayerId) {
        let max_error = self.board.design.max_error;
        let fp = &self.board.footprints[footprint];
        let field = |id: FieldId| fp.fields.iter().position(|field| field.id == id).expect("a footprint has its mandatory fields");
        let mut target = if elem.is_frame && !elem.is_inverted {
            FootprintTextTarget::TextBox(TextBox::default())
        } else if elem.is_designator {
            FootprintTextTarget::Field(field(FieldId::Reference))
        } else if elem.is_comment {
            FootprintTextTarget::Field(field(FieldId::Value))
        } else {
            FootprintTextTarget::Text(Text::new_in_footprint(fp.pos, fp.layer))
        };
        let kicad_text = altium_pcb_special_strings_to_kicad_strings(&elem.text, &footprint_variable_map());
        match &mut target {
            FootprintTextTarget::TextBox(textbox) => {
                textbox.text.text = kicad_text;
                textbox.layer = layer;
                convert_texts6_to_eda_text_settings(elem, &mut textbox.text);
                helper_set_textbox_alignment_and_pos(elem, textbox, max_error);
                textbox.text.keep_upright = false;
                textbox.knockout = elem.is_inverted;
            }
            FootprintTextTarget::Field(index) => {
                let mut text = fp.fields[*index].text.clone();
                self.set_footprint_text(footprint, elem, layer, kicad_text, &mut text);
                self.board.footprints[footprint].fields[*index].text = text;
            }
            FootprintTextTarget::Text(text) => self.set_footprint_text(footprint, elem, layer, kicad_text, text),
        }
        let is_designator_or_comment = elem.is_designator || elem.is_comment;
        match target {
            FootprintTextTarget::TextBox(textbox) if !is_designator_or_comment => {
                self.board.footprints[footprint].drawings.push(Drawing::TextBox(Box::new(textbox)));
            }
            FootprintTextTarget::Text(text) => self.board.footprints[footprint].drawings.push(Drawing::Text(Box::new(text))),
            _ => {}
        }
    }

    fn set_footprint_text(&self, footprint: usize, elem: &AText6, layer: PcbLayerId, kicad_text: String, text: &mut Text) {
        text.base.text = kicad_text;
        text.layer = layer;
        convert_texts6_to_eda_text_settings(elem, &mut text.base);
        let shown = shown_text(self.board, Some(&self.board.footprints[footprint]), text, 0);
        helper_set_text_alignment_and_pos(elem, &mut text.base, &shown);
        text.base.keep_upright = false;
        text.knockout = elem.is_inverted;
    }
}

