// Port of KiCad 10.0.8 pcbnew/pcb_io/kicad_sexpr footprint model parsing and formatting.

use crate::pcb::lexer::Lexer;

use super::{Out, Parser, Result, Tok, format_double2str, quote};

#[derive(Debug, Clone, PartialEq)]
pub struct Model3d {
    pub filename: String,
    pub offset: [f64; 3],
    pub scale: [f64; 3],
    pub rotation: [f64; 3],
    pub opacity: f64,
    pub show: bool,
}

impl Parser<'_> {
    pub(super) fn parse_3d_model(&mut self) -> Result<Model3d> {
        if !Lexer::is_symbol(self.lx.cur_tok()) && self.lx.cur_tok() != Tok::Number {
            return Err(self.lx.expecting("a symbol or number"));
        }
        let mut model = Model3d {
            filename: self.text(),
            offset: [0.0; 3],
            scale: [1.0; 3],
            rotation: [0.0; 3],
            opacity: 1.0,
            show: true,
        };
        let xyz = |p: &mut Parser| -> Result<[f64; 3]> {
            p.need_left()?;
            p.next()?;
            if !p.is("xyz") {
                return Err(p.lx.expecting("xyz"));
            }
            let v = [p.parse_double("x value")?, p.parse_double("y value")?, p.parse_double("z value")?];
            p.need_right()?;
            p.need_right()?;
            Ok(v)
        };
        while self.next()? != Tok::Right {
            if self.lx.cur_tok() == Tok::Left {
                self.next()?;
            }
            let token = self.keyword();
            match token.as_str() {
                "at" => {
                    let v = xyz(self)?;
                    let inch = f64::from(25.4f32);
                    model.offset = [v[0] * inch, v[1] * inch, v[2] * inch];
                }
                "hide" => model.show = !self.parse_maybe_absent_bool(true)?,
                "opacity" => model.opacity = self.closing(|p| p.parse_double("opacity value"))?,
                "offset" => model.offset = xyz(self)?,
                "scale" => model.scale = xyz(self)?,
                "rotate" => model.rotation = xyz(self)?,
                _ => return Err(self.lx.expecting("at, hide, opacity, offset, scale, or rotate")),
            }
        }
        Ok(model)
    }
}

impl Out<'_> {
    pub(super) fn format_3d_model(&mut self, model: &Model3d) {
        if model.filename.is_empty() {
            return;
        }
        self.print(&format!("(model {}", quote(&model.filename)));
        if !model.show {
            self.format_bool("hide", true);
        }
        if model.opacity != 1.0 {
            self.print(&format!("(opacity {:.4})", model.opacity));
        }
        let triple = |v: &[f64; 3]| format!("{} {} {}", format_double2str(v[0]), format_double2str(v[1]), format_double2str(v[2]));
        self.print(&format!("(offset (xyz {}))", triple(&model.offset)));
        self.print(&format!("(scale (xyz {}))", triple(&model.scale)));
        self.print(&format!("(rotate (xyz {}))", triple(&model.rotation)));
        self.print(")");
    }
}
