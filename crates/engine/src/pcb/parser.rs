// Port of KiCad 10.0.8 pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr_parser.cpp (the shared helpers).

use std::collections::{BTreeSet, HashMap};

use crate::geom::V2;
use crate::kiid::Kiid;

use super::board::Board;
use super::layer::*;
use super::lexer::{Lexer, Result, Tok};
use super::polyline::{LineChain, ShapeArc};
use super::trigo::EdaAngle;
use super::units::{ki_round, IU_PER_MM};

const INT_LIMIT: f64 = (i32::MAX - 10) as f64;
const KEYWORD_INLINE: usize = 30;

#[derive(Debug, Clone)]
pub enum Keyword {
    Short([u8; KEYWORD_INLINE], u8),
    Long(String),
}

impl Keyword {
    pub fn new(text: &str) -> Keyword {
        if text.len() <= KEYWORD_INLINE {
            let mut bytes = [0; KEYWORD_INLINE];
            bytes[..text.len()].copy_from_slice(text.as_bytes());
            Keyword::Short(bytes, text.len() as u8)
        } else {
            Keyword::Long(text.to_string())
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            Keyword::Short(bytes, len) => std::str::from_utf8(&bytes[..*len as usize]).expect("a keyword is copied from a str"),
            Keyword::Long(text) => text,
        }
    }
}

impl std::ops::Deref for Keyword {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl PartialEq<&str> for Keyword {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl std::fmt::Display for Keyword {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FpFrame {
    pub pos: V2,
    pub orient: EdaAngle,
}

pub struct Parser<'a> {
    pub lx: Lexer<'a>,
    pub required_version: i32,
    pub kicad11_geometry: bool,
    pub too_recent: bool,
    pub layer_indices: HashMap<String, PcbLayerId>,
    pub layer_masks: HashMap<String, Lset>,
    pub net_codes: Vec<i32>,
    pub net_index: HashMap<String, i32>,
    pub undefined_layers: BTreeSet<String>,
    pub board: Option<Board>,
    pub piece_nets: Option<usize>,
    pub unsure: bool,
    pub widened: bool,
}

impl<'a> Parser<'a> {
    pub fn new(source: &'a str) -> Parser<'a> {
        let mut layer_indices = HashMap::new();
        let mut layer_masks = HashMap::new();
        for id in 0..PCB_LAYER_ID_COUNT {
            let layer = PcbLayerId(id);
            layer_indices.insert(layer.name(), layer);
            layer_masks.insert(layer.name(), Lset::of(&[layer]));
        }
        layer_masks.insert("*.Cu".into(), Lset::all_cu());
        layer_masks.insert("*In.Cu".into(), Lset::internal_cu());
        layer_masks.insert("F&B.Cu".into(), Lset::of(&[F_CU, B_CU]));
        layer_masks.insert("*.Adhes".into(), Lset::of(&[B_ADHES, F_ADHES]));
        layer_masks.insert("*.Paste".into(), Lset::of(&[B_PASTE, F_PASTE]));
        layer_masks.insert("*.Mask".into(), Lset::of(&[B_MASK, F_MASK]));
        layer_masks.insert("*.SilkS".into(), Lset::of(&[B_SILKS, F_SILKS]));
        layer_masks.insert("*.Fab".into(), Lset::of(&[B_FAB, F_FAB]));
        layer_masks.insert("*.CrtYd".into(), Lset::of(&[B_CRTYD, F_CRTYD]));
        for i in 1..=14 {
            layer_masks.insert(format!("Inner{i}.Cu"), Lset::of(&[PcbLayerId(IN15_CU.0 - 2 * i)]));
        }
        Parser {
            lx: Lexer::new(source),
            required_version: 0,
            kicad11_geometry: false,
            too_recent: false,
            layer_indices,
            layer_masks,
            net_codes: Vec::new(),
            net_index: HashMap::new(),
            undefined_layers: BTreeSet::new(),
            board: None,
            piece_nets: None,
            unsure: false,
            widened: false,
        }
    }

    pub fn next(&mut self) -> Result<Tok> {
        self.lx.next_tok()
    }

    pub(super) fn next_list(&mut self) -> Result<bool> {
        match self.next()? {
            Tok::Right => Ok(false),
            Tok::Left => self.next().map(|_| true),
            _ => Err(self.lx.expecting("(")),
        }
    }

    pub(super) fn closing<T>(&mut self, read: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let value = read(self)?;
        self.need_right()?;
        Ok(value)
    }

    pub(super) fn parse_text(&mut self) -> Result<String> {
        self.lx.need_symbol_or_number()?;
        Ok(self.text())
    }

    pub fn is(&self, keyword: &str) -> bool {
        self.lx.is(keyword)
    }

    pub fn text(&self) -> String {
        self.lx.text().to_string()
    }

    pub fn keyword(&self) -> Keyword {
        Keyword::new(self.lx.text())
    }

    pub fn need_left(&mut self) -> Result<()> {
        self.lx.need_left()
    }

    pub fn need_right(&mut self) -> Result<()> {
        self.lx.need_right()
    }

    pub fn need_keyword(&mut self, keyword: &str) -> Result<()> {
        self.need_left()?;
        self.next()?;
        if !self.is(keyword) {
            return Err(self.lx.expecting(keyword));
        }
        Ok(())
    }

    pub fn skip_current(&mut self) -> Result<()> {
        let mut level = 0;
        loop {
            match self.next()? {
                Tok::Eof => return Ok(()),
                Tok::Left => level -= 1,
                Tok::Right => {
                    level += 1;
                    if level > 0 {
                        return Ok(());
                    }
                }
                _ => {}
            }
        }
    }

    pub fn parse_double(&mut self, what: &str) -> Result<f64> {
        self.lx.parse_double(what)
    }

    pub fn parse_int(&mut self, what: &str) -> Result<i32> {
        self.lx.parse_int(what)
    }

    pub fn parse_board_units(&mut self, what: &str) -> Result<i32> {
        self.lx.need_number(what)?;
        self.parse_board_units_cur()
    }

    pub fn parse_board_units_cur(&mut self) -> Result<i32> {
        if let Some(units) = self.lx.parse_nm_cur() {
            return Ok(units);
        }
        let value = self.lx.parse_double_cur()? * IU_PER_MM;
        Ok(ki_round(value.clamp(-INT_LIMIT, INT_LIMIT)))
    }

    pub fn parse_xy_values(&mut self) -> Result<V2> {
        let x = self.parse_board_units("X coordinate")?;
        let y = self.parse_board_units("Y coordinate")?;
        Ok(V2 { x, y })
    }

    pub fn parse_bool(&mut self) -> Result<bool> {
        self.next()?;
        if self.is("yes") {
            Ok(true)
        } else if self.is("no") {
            Ok(false)
        } else {
            Err(self.lx.expecting("yes or no"))
        }
    }

    pub fn parse_opt_bool(&mut self) -> Result<Option<bool>> {
        self.next()?;
        if self.is("yes") {
            Ok(Some(true))
        } else if self.is("no") {
            Ok(Some(false))
        } else if self.is("none") {
            Ok(None)
        } else {
            Err(self.lx.expecting("yes, no or none"))
        }
    }

    pub fn parse_maybe_absent_bool(&mut self, default: bool) -> Result<bool> {
        if self.lx.prev_tok() != Tok::Left {
            return Ok(default);
        }
        if self.next()? == Tok::Right {
            return Ok(default);
        }
        self.widened = self.is("widened");
        let value = if self.widened || self.is("yes") || self.is("true") {
            true
        } else if self.is("no") || self.is("false") {
            false
        } else {
            return Err(self.lx.expecting("yes or no"));
        };
        self.need_right()?;
        Ok(value)
    }

    pub fn parse_xy(&mut self) -> Result<V2> {
        if self.lx.cur_tok() != Tok::Left {
            self.need_left()?;
        }
        self.next()?;
        if !self.is("xy") {
            return Err(self.lx.expecting("xy"));
        }
        let point = self.parse_xy_values()?;
        self.need_right()?;
        Ok(point)
    }

    pub fn parse_outline_points(&mut self, chain: &mut LineChain) -> Result<()> {
        if self.lx.cur_tok() != Tok::Left {
            self.need_left()?;
        }
        self.next()?;
        if self.is("xy") {
            let point = self.parse_xy_values()?;
            self.need_right()?;
            chain.append(point);
            return Ok(());
        }
        if !self.is("arc") {
            return Err(self.lx.expecting("xy or arc"));
        }
        let (mut start, mut mid, mut end) = (None, None, None);
        while self.next_list()? {
            let slot = if self.is("start") {
                &mut start
            } else if self.is("mid") {
                &mut mid
            } else if self.is("end") {
                &mut end
            } else {
                return Err(self.lx.expecting("start, mid or end"));
            };
            *slot = Some(V2 { x: self.parse_board_units("x")?, y: self.parse_board_units("y")? });
            self.need_right()?;
        }
        let start = start.ok_or_else(|| self.lx.expecting("start"))?;
        let mid = mid.ok_or_else(|| self.lx.expecting("mid"))?;
        let end = end.ok_or_else(|| self.lx.expecting("end"))?;
        chain.append_arc(ShapeArc::new(start, mid, end));
        Ok(())
    }

    pub fn cur_str_to_kiid(&self) -> Kiid {
        let text = self.lx.text();
        Kiid::parse(text).unwrap_or_else(Kiid::random)
    }

    pub fn parse_uuid(&mut self) -> Result<Kiid> {
        self.next()?;
        let id = self.cur_str_to_kiid();
        self.need_right()?;
        Ok(id)
    }

    pub(super) fn look_up_layer(&mut self) -> PcbLayerId {
        let layer = self.layer_indices.get(self.lx.text()).copied().unwrap_or(RESCUE);
        if layer == RESCUE {
            self.undefined_layers.insert(self.lx.text().to_string());
        }
        layer
    }

    pub fn parse_board_item_layer(&mut self) -> Result<PcbLayerId> {
        self.next()?;
        Ok(self.look_up_layer())
    }

    pub fn board_mut(&mut self) -> &mut Board {
        self.board.as_mut().expect("a board is being parsed")
    }

    pub fn parse_board_item_layers_as_mask(&mut self) -> Result<Lset> {
        let mut mask = Lset::EMPTY;
        while self.next()? != Tok::Right {
            mask = mask.or(self.layer_masks.get(self.lx.text()).copied().unwrap_or(Lset::of(&[RESCUE])));
        }
        Ok(mask)
    }

    pub fn parse_layers_for_cu_item_with_soldermask(&mut self) -> Result<Lset> {
        let mask = self.parse_board_item_layers_as_mask()?;
        let masks = Lset::of(&[F_MASK, B_MASK]);
        if mask.and(Lset::all_cu()).count() != 1 {
            return Err(self.lx.expecting("single copper layer"));
        }
        if mask.and(masks).count() > 1 {
            return Err(self.lx.expecting("max one soldermask layer"));
        }
        if mask.and(Lset::internal_cu()).any() && mask.and(masks).any() {
            return Err(self.lx.expecting("no mask layer when track is on internal layer"));
        }
        if mask.and(Lset::of(&[F_CU, B_MASK])).count() > 1 || mask.and(Lset::of(&[B_CU, F_MASK])).count() > 1 {
            return Err(self.lx.expecting("copper and mask on the same side"));
        }
        Ok(mask)
    }

    pub fn get_net_code(&self, code: i32) -> i32 {
        if code >= 0 && (code as usize) < self.net_codes.len() {
            self.net_codes[code as usize]
        } else {
            code
        }
    }

    pub fn push_value_into_map(&mut self, index: i32, value: i32) {
        let index = index.max(0) as usize;
        if self.net_codes.len() <= index {
            self.net_codes.resize(index + 1, 0);
        }
        self.net_codes[index] = value;
    }

    pub fn parse_net(&mut self, on_copper: bool) -> Result<Option<i32>> {
        let tok = self.next()?;
        if tok == Tok::Number {
            let code = if on_copper { self.get_net_code(self.lx.parse_int_cur()).max(0) } else { 0 };
            self.need_right()?;
            return Ok(self.net_count(code).map(|count| ((code as usize) < count).then_some(code)).unwrap_or(Some(0)));
        }
        if !Lexer::is_symbol(tok) {
            return Err(self.lx.expecting("net name"));
        }
        let mut name = self.text();
        if self.required_version < 20210606 {
            name = super::overbar::convert_to_new_overbar_notation(&name);
        }
        let code = if self.board.is_some() { self.find_or_add_net(&name) } else { 0 };
        self.need_right()?;
        Ok(Some(code))
    }

    pub fn net_count(&mut self, code: i32) -> Option<usize> {
        if self.piece_nets.is_some_and(|known| code >= known as i32) {
            self.unsure = true;
        }
        self.board.as_ref().map(|board| board.nets.len())
    }

    pub fn find_or_add_net(&mut self, name: &str) -> i32 {
        if let Some(&code) = self.net_index.get(name) {
            return code;
        }
        let nets = &mut self.board_mut().nets;
        nets.push(name.to_string());
        let code = nets.len() as i32 - 1;
        self.net_index.insert(name.to_string(), code);
        code
    }

    pub fn max_error(&self) -> i32 {
        self.board.as_ref().map(|b| b.design.max_error).unwrap_or(super::shape::ARC_HIGH_DEF)
    }
}
