// Port of KiCad 10.0.8 pcbnew/pcb_barcode.cpp, with parsePCB_BARCODE from pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr_parser.cpp and format( const PCB_BARCODE* ) of pcb_io_kicad_sexpr.cpp.

use crate::geom::V2;
use crate::kiid::Kiid;

use super::layer::{PcbLayerId, DWGS_USER};
use super::lexer::{Result, Tok};
use super::out::{iu, quote, xy, Out};
use super::parser::Parser;
use super::text::clamp_text_size;
use super::trigo::{EdaAngle, ANGLE_0};
use super::units::{format_angle, ki_round, mils_to_iu, mm_to_iu};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarcodeKind {
    Code39 = 0,
    Code128 = 1,
    DataMatrix = 2,
    QrCode = 3,
    MicroQrCode = 4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarcodeEcc {
    L = 1,
    M = 2,
    Q = 3,
    H = 4,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Barcode {
    pub pos: V2,
    pub angle: EdaAngle,
    pub layer: PcbLayerId,
    pub width: i32,
    pub height: i32,
    pub text: String,
    pub text_size: i32,
    pub show_text: bool,
    pub kind: BarcodeKind,
    pub error_correction: BarcodeEcc,
    pub knockout: bool,
    pub margin: V2,
    pub locked: bool,
    pub uuid: Kiid,
}

impl Default for Barcode {
    fn default() -> Barcode {
        Barcode {
            pos: V2::default(),
            angle: ANGLE_0,
            layer: DWGS_USER,
            width: mm_to_iu(40.0),
            height: mm_to_iu(40.0),
            text: String::new(),
            text_size: mils_to_iu(50.0),
            show_text: true,
            kind: BarcodeKind::QrCode,
            error_correction: BarcodeEcc::L,
            knockout: false,
            margin: V2::default(),
            locked: false,
            uuid: Kiid::random(),
        }
    }
}

impl Barcode {
    pub fn set_kind(&mut self, kind: BarcodeKind) {
        self.kind = kind;
        if kind == BarcodeKind::MicroQrCode && self.error_correction == BarcodeEcc::H {
            self.error_correction = BarcodeEcc::Q;
        }
    }

    pub fn set_error_correction(&mut self, ecc: BarcodeEcc) {
        self.error_correction = if self.kind == BarcodeKind::MicroQrCode && ecc == BarcodeEcc::H { BarcodeEcc::Q } else { ecc };
    }

    pub fn keep_square(&self) -> bool {
        matches!(self.kind, BarcodeKind::QrCode | BarcodeKind::MicroQrCode | BarcodeKind::DataMatrix)
    }

    pub fn set_barcode_width(&mut self, width: i32) {
        self.width = width;
        if self.keep_square() {
            self.height = width;
        }
    }

    pub fn set_barcode_height(&mut self, height: i32) {
        self.height = height;
        if self.keep_square() {
            self.width = height;
        }
    }

    pub fn set_text_size(&mut self, size: i32) {
        self.text_size = size.max(1);
    }

    pub fn set_margin_x(&mut self, margin: i32) {
        self.margin.x = margin.max(mm_to_iu(1.0));
    }

    pub fn set_margin_y(&mut self, margin: i32) {
        self.margin.y = margin.max(mm_to_iu(1.0));
    }

    pub fn set_orientation(&mut self, degrees: f64) {
        let new_angle = EdaAngle(degrees);
        if new_angle != self.angle {
            self.rotate(self.pos, new_angle - self.angle);
        }
    }

    pub fn compare(&self, other: &Barcode) -> i32 {
        let diffs = [
            self.pos.x.wrapping_sub(other.pos.x),
            self.pos.y.wrapping_sub(other.pos.y),
            self.text.cmp(&other.text) as i32,
            self.width.wrapping_sub(other.width),
            self.height.wrapping_sub(other.height),
            self.text_size.wrapping_sub(other.text_size),
            self.kind as i32 - other.kind as i32,
            ki_round(self.angle.0 * 10.0).wrapping_sub(ki_round(other.angle.0 * 10.0)),
            self.error_correction as i32 - other.error_correction as i32,
        ];
        diffs.into_iter().find(|&diff| diff != 0).unwrap_or(0)
    }
}

impl Parser<'_> {
    pub fn parse_barcode(&mut self) -> Result<Barcode> {
        let mut barcode = Barcode::default();
        while self.next_list()? {
            match self.lx.text() {
                "at" => {
                    barcode.pos = self.parse_xy_values()?;
                    self.next()?;
                    if self.lx.cur_tok() == Tok::Number {
                        let angle = EdaAngle(self.lx.parse_double_cur()?);
                        if angle != barcode.angle {
                            barcode.angle = barcode.angle + (angle - barcode.angle);
                        }
                    }
                    self.need_right()?;
                }
                "layer" => barcode.layer = self.closing(Self::parse_board_item_layer)?,
                "size" => {
                    barcode.width = self.parse_board_units("barcode width")?;
                    barcode.height = self.parse_board_units("barcode height")?;
                    self.need_right()?;
                }
                "text" => {
                    if self.next()? != Tok::String {
                        return Err(self.lx.expecting("quoted string"));
                    }
                    barcode.text = self.text();
                    self.need_right()?;
                }
                "text_height" => barcode.text_size = clamp_text_size(self.closing(|p| p.parse_board_units("barcode text height"))?.max(1)),
                "type" => {
                    self.lx.need_symbol()?;
                    let kind = match self.lx.text() {
                        "code39" => BarcodeKind::Code39,
                        "code128" => BarcodeKind::Code128,
                        "datamatrix" | "data_matrix" => BarcodeKind::DataMatrix,
                        "qr" | "qrcode" => BarcodeKind::QrCode,
                        "microqr" | "micro_qr" => BarcodeKind::MicroQrCode,
                        _ => return Err(self.lx.expecting("barcode type")),
                    };
                    barcode.set_kind(kind);
                    self.need_right()?;
                }
                "ecc_level" => {
                    self.lx.need_symbol()?;
                    let ecc = match self.lx.text() {
                        "L" | "l" => BarcodeEcc::L,
                        "M" | "m" => BarcodeEcc::M,
                        "Q" | "q" => BarcodeEcc::Q,
                        "H" | "h" => BarcodeEcc::H,
                        _ => return Err(self.lx.expecting("ecc level")),
                    };
                    barcode.set_error_correction(ecc);
                    self.need_right()?;
                }
                "locked" => barcode.locked = self.parse_maybe_absent_bool(true)?,
                "tstamp" | "uuid" => barcode.uuid = self.parse_uuid()?,
                "hide" => barcode.show_text = !self.closing(Self::parse_bool)?,
                "knockout" => barcode.knockout = self.closing(Self::parse_bool)?,
                "margins" => {
                    barcode.margin = V2 { x: self.parse_board_units("margin X")?, y: self.parse_board_units("margin Y")? };
                    self.need_right()?;
                }
                _ => {
                    return Err(self.lx.expecting(
                        "at, layer, size, text, text_height, type, ecc_level, locked, hide, knockout, margins or uuid",
                    ))
                }
            }
        }
        barcode.normalize_size();
        Ok(barcode)
    }
}

impl Barcode {
    pub fn normalize_size(&mut self) {
        self.width = (self.width / 2).wrapping_mul(2).max(mm_to_iu(0.01).max(1));
        self.height = (self.height / 2).wrapping_mul(2).max(mm_to_iu(0.01).max(1));
    }
}

impl Out<'_> {
    pub fn format_barcode(&mut self, barcode: &Barcode) {
        self.print("(barcode");
        if barcode.locked || self.group_locked.contains(&barcode.uuid) {
            self.format_bool("locked", true);
        }
        self.print(&format!("(at {} {})", xy(barcode.pos), format_angle(barcode.angle.0)));
        self.format_layer(barcode.layer, false);
        self.print(&format!("(size {} {})", iu(barcode.width), iu(barcode.height)));
        self.print(&format!("(text {})", quote(&barcode.text)));
        self.print(&format!("(text_height {})", iu(barcode.text_size)));
        let kind = match barcode.kind {
            BarcodeKind::Code39 => "code39",
            BarcodeKind::Code128 => "code128",
            BarcodeKind::DataMatrix => "datamatrix",
            BarcodeKind::QrCode => "qr",
            BarcodeKind::MicroQrCode => "microqr",
        };
        self.print(&format!("(type {kind})"));
        if matches!(barcode.kind, BarcodeKind::QrCode | BarcodeKind::MicroQrCode) {
            let ecc = match barcode.error_correction {
                BarcodeEcc::L => "L",
                BarcodeEcc::M => "M",
                BarcodeEcc::Q => "Q",
                BarcodeEcc::H => "H",
            };
            self.print(&format!("(ecc_level {ecc})"));
        }
        self.format_bool("hide", !barcode.show_text);
        self.format_bool("knockout", barcode.knockout);
        if barcode.margin.x != 0 || barcode.margin.y != 0 {
            self.print(&format!("(margins {} {})", iu(barcode.margin.x), iu(barcode.margin.y)));
        }
        self.format_uuid(&barcode.uuid);
        self.print(")");
    }
}
