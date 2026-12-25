// Port of KiCad 10.0.8 common/drawing_sheet/ds_data_model_io.cpp.

use super::base64;
use super::format_double::format_double;
use super::{
    CornerAnchor, DrawingSheet, DsBitmap, DsItem, DsItemKind, DsPolygons, DsText, GENERATOR_VERSION, HAlign, PageOption, PointCoord,
    SEXPR_WORKSHEET_FILE_VERSION, VAlign,
};
use crate::sexpr::{FormatMode, Writer};

const MIME_BASE64_LENGTH: usize = 76;

impl DrawingSheet {
    pub fn write(&self) -> String {
        let mut out = Writer::new();
        out.open("kicad_wks");
        out.open("version").sym(&SEXPR_WORKSHEET_FILE_VERSION.to_string()).close();
        out.open("generator").string("pl_editor").close();
        out.open("generator_version").string(GENERATOR_VERSION).close();

        out.open("setup");
        out.open("textsize").sym(&format_double(self.default_text_size.x)).sym(&format_double(self.default_text_size.y)).close();
        out.open("linewidth").sym(&format_double(self.default_line_width)).close();
        out.open("textlinewidth").sym(&format_double(self.default_text_thickness)).close();
        out.open("left_margin").sym(&format_double(self.left_margin)).close();
        out.open("right_margin").sym(&format_double(self.right_margin)).close();
        out.open("top_margin").sym(&format_double(self.top_margin)).close();
        out.open("bottom_margin").sym(&format_double(self.bottom_margin)).close();
        out.close();

        for item in &self.items {
            self.write_item(&mut out, item);
        }
        out.close();
        out.finish(FormatMode::Normal)
    }

    fn write_item(&self, out: &mut Writer, item: &DsItem) {
        match &item.kind {
            DsItemKind::Text(text) => write_text(out, item, text),
            DsItemKind::Segment => self.write_line(out, item, "line"),
            DsItemKind::Rect => self.write_line(out, item, "rect"),
            DsItemKind::Polygons(polygons) => write_polygons(out, item, polygons),
            DsItemKind::Bitmap(bitmap) => write_bitmap(out, item, bitmap),
        }
    }

    fn write_line(&self, out: &mut Writer, item: &DsItem, keyword: &str) {
        out.open(keyword);
        out.open("name").string(&item.name).close();
        write_coordinate(out, "start", &item.pos);
        write_coordinate(out, "end", &item.end);
        write_options(out, item);
        if item.line_width != 0.0 && item.line_width != self.default_line_width {
            out.open("linewidth").sym(&format_double(item.line_width)).close();
        }
        write_repeat_parameters(out, item);
        write_comment(out, item);
        out.close();
    }
}

fn write_coordinate(out: &mut Writer, token: &str, coordinate: &PointCoord) {
    out.open(token).sym(&format_double(coordinate.pos.x)).sym(&format_double(coordinate.pos.y));
    match coordinate.anchor {
        CornerAnchor::RbCorner => {}
        CornerAnchor::LtCorner => {
            out.sym("ltcorner");
        }
        CornerAnchor::LbCorner => {
            out.sym("lbcorner");
        }
        CornerAnchor::RtCorner => {
            out.sym("rtcorner");
        }
    }
    out.close();
}

fn write_options(out: &mut Writer, item: &DsItem) {
    match item.page_option {
        PageOption::FirstPageOnly => out.open("option").sym("page1only").close(),
        PageOption::SubsequentPages => out.open("option").sym("notonpage1").close(),
        PageOption::AllPages => out,
    };
}

fn write_repeat_parameters(out: &mut Writer, item: &DsItem) {
    if item.repeat_count <= 1 {
        return;
    }
    out.open("repeat").sym(&item.repeat_count.to_string()).close();
    if item.increment.x != 0.0 {
        out.open("incrx").sym(&format_double(item.increment.x)).close();
    }
    if item.increment.y != 0.0 {
        out.open("incry").sym(&format_double(item.increment.y)).close();
    }
    if item.increment_label != 1 && matches!(item.kind, DsItemKind::Text(_)) {
        out.open("incrlabel").sym(&item.increment_label.to_string()).close();
    }
}

fn write_comment(out: &mut Writer, item: &DsItem) {
    if !item.info.is_empty() {
        out.open("comment").string(&item.info).close();
    }
}

fn write_text(out: &mut Writer, item: &DsItem, text: &DsText) {
    out.open("tbtext").string(&text.text_base);
    out.open("name").string(&item.name).close();
    write_coordinate(out, "pos", &item.pos);
    write_options(out, item);
    if text.orient != 0.0 {
        out.open("rotate").sym(&format_double(text.orient)).close();
    }

    let write_size = text.size.x != 0.0 || text.size.y != 0.0;
    let write_thickness = item.line_width != 0.0;
    let write_face = !text.font_face.is_empty();
    if write_thickness || write_size || text.bold || text.italic || write_face || text.color.is_some() {
        out.open("font");
        if write_face {
            out.open("face").string(&text.font_face).close();
        }
        if write_thickness {
            out.open("linewidth").sym(&format_double(item.line_width)).close();
        }
        if write_size {
            out.open("size").sym(&format_double(text.size.x)).sym(&format_double(text.size.y)).close();
        }
        if text.bold {
            out.sym("bold");
        }
        if text.italic {
            out.sym("italic");
        }
        if let Some(color) = text.color {
            out.open("color").sym(&color.r.to_string()).sym(&color.g.to_string()).sym(&color.b.to_string()).sym(&format_double(color.a)).close();
        }
        out.close();
    }

    if text.h_justify != HAlign::Left || text.v_justify != VAlign::Center {
        out.open("justify");
        match text.h_justify {
            HAlign::Center => out.sym("center"),
            HAlign::Right => out.sym("right"),
            HAlign::Left => out,
        };
        match text.v_justify {
            VAlign::Top => out.sym("top"),
            VAlign::Bottom => out.sym("bottom"),
            VAlign::Center => out,
        };
        out.close();
    }

    if text.bounding_box_size.x != 0.0 {
        out.open("maxlen").sym(&format_double(text.bounding_box_size.x)).close();
    }
    if text.bounding_box_size.y != 0.0 {
        out.open("maxheight").sym(&format_double(text.bounding_box_size.y)).close();
    }
    write_repeat_parameters(out, item);
    write_comment(out, item);
    out.close();
}

fn write_polygons(out: &mut Writer, item: &DsItem, polygons: &DsPolygons) {
    out.open("polygon");
    out.open("name").string(&item.name).close();
    write_coordinate(out, "pos", &item.pos);
    write_options(out, item);
    write_repeat_parameters(out, item);
    if polygons.orient != 0.0 {
        out.open("rotate").sym(&format_double(polygons.orient)).close();
    }
    if item.line_width != 0.0 {
        out.open("linewidth").sym(&format_double(item.line_width)).close();
    }
    write_comment(out, item);
    for contour in &polygons.contours {
        out.open("pts");
        for corner in contour {
            out.open("xy").sym(&format_double(corner.x)).sym(&format_double(corner.y)).close();
        }
        out.close();
    }
    out.close();
}

fn write_bitmap(out: &mut Writer, item: &DsItem, bitmap: &DsBitmap) {
    if bitmap.image.is_empty() {
        return;
    }
    out.open("bitmap");
    out.open("name").string(&item.name).close();
    write_coordinate(out, "pos", &item.pos);
    write_options(out, item);
    out.open("scale").sym(&format_double(bitmap.scale)).close();
    write_repeat_parameters(out, item);
    write_comment(out, item);
    out.open("data");
    let encoded = base64::encode(&bitmap.image);
    for chunk in encoded.as_bytes().chunks(MIME_BASE64_LENGTH) {
        out.string(std::str::from_utf8(chunk).expect("base64 is ASCII"));
    }
    out.close();
    out.close();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_percent_symbols_become_variables() {
        let text = "(kicad_wks (version 20210606) (tbtext \"%D %C1 100%%\" (name \"\") (pos 1 2)))";
        let sheet = DrawingSheet::parse(text).unwrap();
        let DsItemKind::Text(text) = &sheet.items[0].kind else { panic!("a text item") };
        assert_eq!(text.text_base, "${ISSUE_DATE} ${COMMENT2} 100%");
    }
}
