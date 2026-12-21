// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.13.5) pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr_parser.cpp:
// the footprint (transform) block, footprint points and zone outlines in the library frame, and the kicad_footprint_lib header.

use crate::geom::V2;

use super::footprint::Footprint;
use super::lexer::{Result, Tok};
use super::out::{Out, xy};
use super::parser::Parser;
use super::point::Point;
use super::trigo::{EdaAngle, rotate_point};
use super::units::format_angle;
use super::zone::Zone;

impl Parser<'_> {
    pub(super) fn parse_footprint_transform(&mut self, fp: &mut Footprint) -> Result<()> {
        let mut translate = V2::default();
        let mut rotate = EdaAngle(0.0);
        while self.next()? != Tok::Right {
            if self.lx.cur_tok() != Tok::Left {
                return Err(self.lx.expecting("("));
            }
            self.next()?;
            if self.is("translate") {
                translate = V2 { x: self.parse_board_units("translate X")?, y: self.parse_board_units("translate Y")? };
                self.need_right()?;
            } else if self.is("rotate") {
                rotate = EdaAngle(self.parse_double("rotate angle")?);
                self.need_right()?;
            } else if self.is("scale") {
                let valid = |scale: f64| if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
                let (x, y) = (valid(self.parse_double("scale X")?), valid(self.parse_double("scale Y")?));
                if (x, y) != (1.0, 1.0) {
                    return Err(self.lx.error(format!("a footprint scaled by {x} {y} is not supported")));
                }
                self.need_right()?;
            } else {
                return Err(self.lx.expecting("translate, rotate, or scale"));
            }
        }
        fp.set_position(translate);
        fp.set_orientation(rotate);
        Ok(())
    }

    pub(super) fn parse_footprint_lib_header(&mut self) -> Result<Footprint> {
        let mut has_version = false;
        let mut footprint = None;
        while self.next()? != Tok::Right {
            if self.lx.cur_tok() != Tok::Left {
                return Err(self.lx.expecting("("));
            }
            self.next()?;
            if self.is("version") {
                if has_version {
                    return Err(self.lx.unexpected());
                }
                has_version = true;
                self.required_version = self.parse_int("version")?;
                self.too_recent = self.required_version > crate::backplane::FOOTPRINT_LIB_FILE_VERSION;
                self.lx.set_knows_bar(self.required_version >= 20240706);
                self.need_right()?;
            } else if self.is("generator") || self.is("generator_version") {
                self.lx.need_symbol()?;
                self.need_right()?;
            } else if self.is("footprint") {
                self.check_footprint_lib_version(has_version)?;
                if footprint.is_some() {
                    return Err(self.lx.error("a footprint file with more than one footprint is not supported".to_string()));
                }
                footprint = Some(self.parse_footprint_body(Vec::new())?);
            } else {
                self.check_footprint_lib_version(has_version)?;
                return Err(self.lx.expecting("footprint, generator, generator_version, or version"));
            }
        }
        self.check_footprint_lib_version(has_version)?;
        footprint.ok_or_else(|| self.lx.expecting("footprint"))
    }

    fn check_footprint_lib_version(&self, has_version: bool) -> Result<()> {
        if !has_version {
            return Err(self.lx.expecting("version"));
        }
        if self.too_recent {
            return Err(self.lx.error(format!("this file was written by a newer KiCad (format {})", self.required_version)));
        }
        Ok(())
    }
}

pub(super) fn point_in_board_frame(fp: &Footprint, point: Point) -> Point {
    Point { pos: fp.pos + rotate_point(point.pos, fp.orient), ..point }
}

pub(super) fn point_in_footprint_frame(fp: &Footprint, point: &Point) -> Point {
    Point { pos: rotate_point(point.pos - fp.pos, -fp.orient), ..point.clone() }
}

pub(super) fn zone_to_board_frame(fp: &Footprint, zone: &mut Zone) {
    for chain in &mut zone.outline {
        chain.rotate(fp.orient, V2::default());
        chain.translate(fp.pos);
    }
}

pub(super) fn zone_in_footprint_frame(fp: &Footprint, zone: &Zone) -> Zone {
    let mut zone = zone.clone();
    for chain in &mut zone.outline {
        chain.rotate(-fp.orient, fp.pos);
        chain.translate(V2::default() - fp.pos);
    }
    zone
}

impl Out<'_> {
    pub(super) fn format_footprint_transform(&mut self, fp: &Footprint) {
        self.print(&format!("(transform (translate {}) (rotate {}) (scale 1 1))", xy(fp.pos), format_angle(fp.orient.0)));
    }
}
