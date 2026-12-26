// Port of KiCad 10.0.8 pcbnew/pcb_reference_image.cpp and common/reference_image.cpp, with parsePCB_REFERENCE_IMAGE from pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr_parser.cpp and format( const PCB_REFERENCE_IMAGE* ) of pcb_io_kicad_sexpr.cpp.

use crate::geom::V2;
use crate::kiid::Kiid;

use super::layer::{PcbLayerId, F_CU};
use super::lexer::{Lexer, Result, Tok};
use super::out::{iu, Out};
use super::parser::Parser;
use super::units::format_g;

const MIME_BASE64_LENGTH: usize = 76;

#[derive(Debug, Clone, PartialEq)]
pub struct ReferenceImage {
    pub pos: V2,
    pub layer: PcbLayerId,
    pub scale: f64,
    pub locked: bool,
    pub data: String,
    pub uuid: Kiid,
    pub transform_origin_offset: V2,
    pub rotation: f64,
    pub opacity: f64,
    pub exact_ppi: bool,
}

impl ReferenceImage {
    pub fn ppi(&self, header: &crate::drawing_sheet::PngHeader) -> u32 {
        if self.exact_ppi { header.exact_ppi } else { header.ppi }
    }
}

pub fn bounding_size(width: f64, height: f64, degrees: f64) -> (f64, f64) {
    match degrees.rem_euclid(180.0) {
        0.0 => (width, height),
        90.0 => (height, width),
        turn => {
            let (sin, cos) = turn.to_radians().sin_cos();
            (width * cos.abs() + height * sin.abs(), width * sin.abs() + height * cos.abs())
        }
    }
}

impl Parser<'_> {
    pub fn parse_reference_image(&mut self) -> Result<ReferenceImage> {
        let mut image =
            ReferenceImage { pos: V2::default(), layer: F_CU, scale: 1.0, locked: false, data: String::new(), uuid: Kiid::random(), transform_origin_offset: V2::default(), rotation: 0.0, opacity: 1.0, exact_ppi: false };
        while self.next_list()? {
            match self.lx.text() {
                "at" => image.pos = self.closing(Self::parse_xy_values)?,
                "layer" => image.layer = self.closing(Self::parse_board_item_layer)?,
                "scale" => {
                    let scale = self.parse_double("image scale factor")?;
                    if scale > 0.0 && scale.is_finite() {
                        image.scale *= scale / image.scale;
                    }
                    if !image.scale.is_normal() {
                        image.scale = 1.0;
                    }
                    self.need_right()?;
                }
                "rotate" => {
                    image.rotation = self.parse_double("image rotation")?.rem_euclid(360.0);
                    self.need_right()?;
                }
                "opacity" => {
                    image.opacity = self.parse_double("image opacity")?.clamp(0.0, 1.0);
                    self.need_right()?;
                }
                "data" => {
                    let mut data = String::new();
                    let mut tok = self.next()?;
                    while tok != Tok::Right {
                        if !Lexer::is_symbol(tok) {
                            return Err(self.lx.expecting("base64 image data"));
                        }
                        data.push_str(self.lx.text());
                        tok = self.next()?;
                    }
                    if data.is_empty() || !data.bytes().all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b)) {
                        return Err(self.lx.error("Failed to read image data.".to_string()));
                    }
                    image.data = data;
                }
                "locked" => image.locked = self.closing(Self::parse_bool)?,
                "uuid" => image.uuid = self.parse_uuid()?,
                _ => return Err(self.lx.expecting("at, layer, rotate, opacity, scale, data, locked or uuid")),
            }
        }
        if let Some(data) = crate::sch::items::base64_decode(&image.data) {
            image.scale = crate::backplane::migrated_image_scale(self.required_version, image.scale, &data);
        }
        Ok(image)
    }
}

impl Out<'_> {
    pub fn format_reference_image(&mut self, image: &ReferenceImage) {
        if image.data.is_empty() {
            return;
        }
        self.print(&format!("(image (at {} {})", iu(image.pos.x), iu(image.pos.y)));
        self.format_layer(image.layer, false);
        if image.rotation != 0.0 {
            self.print(&format!("(rotate {})", format_g(image.rotation, 10)));
        }
        if image.scale != 1.0 {
            self.print(&format!("(scale {})", format_g(image.scale, 6)));
        }
        if image.opacity < 1.0 {
            self.print(&format!("(opacity {})", format_g(image.opacity, 6)));
        }
        if image.locked || self.group_locked.contains(&image.uuid) {
            self.format_bool("locked", true);
        }
        self.print("(data");
        for line in image.data.as_bytes().chunks(MIME_BASE64_LENGTH) {
            self.print(&format!("\n\"{}\"", std::str::from_utf8(line).expect("base64 data is ASCII")));
        }
        self.print(")");
        self.format_uuid(&image.uuid);
        self.print(")");
    }
}
