// Port of KiCad 10.0.8 common/drawing_sheet/ds_data_model.cpp and ds_data_item.cpp (the data side).

pub(crate) mod base64;
mod default;
mod format_double;
mod reader;
mod writer;

pub use default::{DEFAULT_DRAWING_SHEET, EMPTY_DRAWING_SHEET};
pub use format_double::format_double;
pub use reader::DrawingSheetError;

pub const SEXPR_WORKSHEET_FILE_VERSION: i64 = 20231118;
pub const GENERATOR_VERSION: &str = "10.0";
pub const DS_MAX_REPEAT_COUNT: i32 = 100;
pub const TB_DEFAULT_TEXTSIZE: f64 = 1.5;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Xy {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CornerAnchor {
    #[default]
    RbCorner,
    LtCorner,
    LbCorner,
    RtCorner,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PointCoord {
    pub pos: Xy,
    pub anchor: CornerAnchor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PageOption {
    #[default]
    AllPages,
    FirstPageOnly,
    SubsequentPages,
}

pub use crate::font::{HAlign, VAlign};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DsText {
    pub text_base: String,
    pub orient: f64,
    pub bold: bool,
    pub italic: bool,
    pub font_face: String,
    pub color: Option<Color>,
    pub size: Xy,
    pub h_justify: HAlign,
    pub v_justify: VAlign,
    pub bounding_box_size: Xy,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct DsPolygons {
    pub orient: f64,
    pub contours: Vec<Vec<Xy>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DsBitmap {
    pub scale: f64,
    pub image: Vec<u8>,
    pub from_pngdata: bool,
}

impl DsBitmap {
    pub fn header(&self) -> Option<crate::drawing_sheet::PngHeader> {
        let header = crate::drawing_sheet::PngHeader::read(&self.image)?;
        Some(if self.from_pngdata { crate::drawing_sheet::PngHeader { ppi: 300, ..header } } else { header })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum DsItemKind {
    Segment,
    Rect,
    Text(DsText),
    Polygons(DsPolygons),
    Bitmap(DsBitmap),
}

#[derive(Debug, Clone, PartialEq)]
pub struct DsItem {
    pub name: String,
    pub info: String,
    pub page_option: PageOption,
    pub pos: PointCoord,
    pub end: PointCoord,
    pub line_width: f64,
    pub repeat_count: i32,
    pub increment: Xy,
    pub increment_label: i32,
    pub kind: DsItemKind,
}

impl DsItem {
    pub fn new(kind: DsItemKind) -> DsItem {
        DsItem {
            name: String::new(),
            info: String::new(),
            page_option: PageOption::AllPages,
            pos: PointCoord::default(),
            end: PointCoord::default(),
            line_width: 0.0,
            repeat_count: 1,
            increment: Xy::default(),
            increment_label: 1,
            kind,
        }
    }
}

impl DsText {
    pub fn new(text_base: String) -> DsText {
        DsText {
            text_base,
            orient: 0.0,
            bold: false,
            italic: false,
            font_face: String::new(),
            color: None,
            size: Xy::default(),
            h_justify: HAlign::Left,
            v_justify: VAlign::Center,
            bounding_box_size: Xy::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DrawingSheet {
    pub file_format_version_at_load: i64,
    pub default_line_width: f64,
    pub default_text_size: Xy,
    pub default_text_thickness: f64,
    pub left_margin: f64,
    pub right_margin: f64,
    pub top_margin: f64,
    pub bottom_margin: f64,
    pub items: Vec<DsItem>,
}

impl Default for DrawingSheet {
    fn default() -> DrawingSheet {
        DrawingSheet {
            file_format_version_at_load: 0,
            default_line_width: 0.0,
            default_text_size: Xy { x: TB_DEFAULT_TEXTSIZE, y: TB_DEFAULT_TEXTSIZE },
            default_text_thickness: 0.0,
            left_margin: 10.0,
            right_margin: 10.0,
            top_margin: 10.0,
            bottom_margin: 10.0,
            items: Vec::new(),
        }
    }
}

impl DrawingSheet {
    pub fn default_sheet() -> DrawingSheet {
        DrawingSheet::parse(DEFAULT_DRAWING_SHEET).expect("the built-in drawing sheet is valid")
    }

    pub fn empty_sheet() -> DrawingSheet {
        DrawingSheet::parse(EMPTY_DRAWING_SHEET).expect("the built-in empty drawing sheet is valid")
    }
}
