// Port of KiCad 10.0.8 pcbnew/pcb_target.cpp, with parsePCB_TARGET from pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr_parser.cpp and format( const PCB_TARGET* ) of pcb_io_kicad_sexpr.cpp.

use crate::geom::V2;
use crate::kiid::Kiid;

use super::layer::{PcbLayerId, EDGE_CUTS};
use super::lexer::{Result, Tok};
use super::out::{iu, xy, Out};
use super::parser::Parser;
use super::units::mm_to_iu;

#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub is_x: bool,
    pub pos: V2,
    pub size: i32,
    pub width: i32,
    pub layer: PcbLayerId,
    pub locked: bool,
    pub uuid: Kiid,
}

impl Parser<'_> {
    pub fn parse_target(&mut self) -> Result<Target> {
        let mut target =
            Target { is_x: false, pos: V2::default(), size: mm_to_iu(5.0), width: mm_to_iu(0.2), layer: EDGE_CUTS, locked: false, uuid: Kiid::random() };
        while self.next()? != Tok::Right {
            if self.lx.cur_tok() == Tok::Left {
                self.next()?;
            }
            match self.lx.text() {
                "x" => target.is_x = true,
                "plus" => target.is_x = false,
                "at" => {
                    target.pos = V2 { x: self.parse_board_units("target x position")?, y: self.parse_board_units("target y position")? };
                    self.need_right()?;
                }
                "size" => target.size = self.closing(|p| p.parse_board_units("target size"))?,
                "width" => target.width = self.closing(|p| p.parse_board_units("target thickness"))?,
                "layer" => target.layer = self.closing(Self::parse_board_item_layer)?,
                "tstamp" | "uuid" => target.uuid = self.parse_uuid()?,
                _ => return Err(self.lx.expecting("x, plus, at, size, width, layer, uuid, or tstamp")),
            }
        }
        Ok(target)
    }
}

impl Out<'_> {
    pub fn format_target(&mut self, target: &Target) {
        let shape = if target.is_x { "x" } else { "plus" };
        self.print(&format!("(target {shape} (at {}) (size {})", xy(target.pos), iu(target.size)));
        if target.width != 0 {
            self.print(&format!("(width {})", iu(target.width)));
        }
        self.format_layer(target.layer, false);
        self.format_uuid(&target.uuid);
        self.print(")");
    }
}
