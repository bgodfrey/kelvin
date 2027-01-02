// Port of KiCad 10.0.8 pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr_parser.cpp (Parse) and pcb_io_kicad_sexpr.cpp (Format).

pub mod barcode;
pub mod barcode_geom;
pub mod board;
pub mod board_cache;
mod board_pieces;
mod drawing_order;
pub mod board_bbox;
pub mod board_connected_item;
pub mod board_outline;
pub mod board_stackup;
pub mod board_stackup_reporter;
pub mod component_class;
pub mod connectivity;
pub mod design_settings;
pub mod dimension;
pub mod dimension_geom;
pub mod drc;
pub mod embedded;
pub mod expr;
pub mod export;
pub mod extruded;
pub mod fix_board_shape;
pub mod flex;
pub mod footprint;
pub mod footprint_bbox;
pub mod footprint_courtyard;
pub mod footprint_editor;
pub mod footprint_flip;
pub mod footprint_hull;
pub mod footprint_layers;
pub mod footprint_rotate;
mod footprint_transform;
pub mod footprint_query;
pub mod footprint_variant;
pub mod generator;
pub mod group;
pub mod image;
pub mod crosstalk;
pub mod signal_marks;
pub mod impedance;
pub mod item;
pub mod item_bbox;
pub mod item_hit;
pub mod item_polygons;
pub mod layer;
pub mod layer_direction;
pub mod route_costs;
pub mod layer_map;
pub mod legacy_settings;
pub mod line_ending;
pub mod line_shape;
pub mod length_delay;
pub mod lexer;
pub mod marker;
pub mod model3d;
pub mod net_settings;
pub mod netclass;
pub mod netlist_reader;
pub mod openems;
pub mod out;
pub mod overbar;
pub mod pad;
pub mod pad_geom;
pub mod pad_margins;
pub mod netinfo;
pub mod padstack;
pub mod padstack_backdrill;
#[cfg(test)]
mod padstack_backdrill_tests;
#[cfg(test)]
mod pad_setters_tests;
pub mod via_protection;
pub mod post_machining;
pub mod page;
pub mod plan;
pub mod parser;
pub mod plot;
pub mod point;
pub mod edit_constraints;
pub mod point_editor;
pub mod point_editor_dimension;
pub mod point_editor_group;
pub mod point_editor_table;
pub mod polyline;
pub mod render_cache;
pub mod roundrect;
pub mod setup;
pub mod shape;
pub mod shape_geom;
pub mod shape_hatch;
pub mod shared;
pub mod sort;
pub mod timing;
pub mod table;
pub mod table_geom;
pub mod target;
pub mod teardrop;
pub mod text;
pub mod text_polygons;
pub mod text_cross_refs;
pub mod text_vars;
pub mod textbox;
pub mod textbox_geom;
pub mod track;
pub mod track_geom;
pub mod trace_shape;
pub mod trigo;
pub mod units;
pub mod variants;
pub mod zone;
pub mod zone_fill;
pub mod zone_utils;
pub mod zone_layer_overrides;

use std::sync::Arc;

use crate::kicad11::{Kind, View, exact_image_ppi, header_version};
use crate::sexpr::FormatMode;

use footprint::Footprint;
use lexer::{PcbError, Tok};
use out::{Out, CTL_FOR_BOARD, CTL_FOR_LIBRARY};
use parser::Parser;

pub const LEGACY_ARC_FORMATTING: i32 = 20210925;
pub const LEGACY_NET_TIES: i32 = 20220815;

pub fn parse_footprint(source: &str) -> Result<Footprint, PcbError> {
    let Some(view) = view_of(source, Kind::Footprint)? else { return read_footprint(&mut Parser::new(source)) };
    let mut parser = Parser::new(&view.text);
    parser.kicad11_geometry = true;
    let mut footprint = read_footprint(&mut parser)?;
    footprint.file_format_version_at_load = header_version(source).unwrap_or(footprint.file_format_version_at_load);
    let base = footprint_text(&footprint);
    footprint.kicad11 = Some(Arc::new(view.origin(source, base)));
    Ok(footprint)
}

fn view_of(source: &str, kind: Kind) -> Result<Option<View>, PcbError> {
    View::of(source, kind).map_err(|error| PcbError { message: error.to_string(), line: 0, offset: 0 })
}

pub(crate) fn read_footprint(parser: &mut Parser<'_>) -> Result<Footprint, PcbError> {
    let comments = parser.lx.read_comment_lines()?.unwrap_or_default();
    match parser.lx.cur_tok() {
        Tok::Eof => return Err(parser.lx.unexpected()),
        Tok::Left => {}
        _ => return Err(parser.lx.expecting("(")),
    }
    parser.next()?;
    if crate::backplane::compatible() && parser.is("kicad_footprint_lib") {
        let mut footprint = parser.parse_footprint_lib_header()?;
        footprint.initial_comments = comments;
        footprint.locked = false;
        return Ok(footprint);
    }
    if !parser.is("footprint") && !parser.is("module") {
        return Err(parser.lx.error(format!("Unknown token '{}'", parser.lx.text())));
    }
    let mut footprint = parser.parse_footprint_body(comments)?;
    footprint.locked = false;
    Ok(footprint)
}

pub fn parse_board(source: &str) -> Result<board::Board, PcbError> {
    parse_board_from(source, board::Board::default(), board_pieces::PIECE_BYTES)
}

pub fn parse_board_items(board: &board::Board, text: &str) -> Result<board::Board, PcbError> {
    let mut out = Out::new(CTL_FOR_BOARD, Some(board.copper_layer_count), &board.nets);
    out.board_layers = Some(board.enabled_layers);
    out.format_board_header(board);
    out.print(")");
    let written = out.w.finish(FormatMode::Normal);
    let header = written.trim_end().strip_suffix(')').expect("the header ends with its closing parenthesis");
    let header_lines = header.matches('\n').count();
    let seed = board::Board { nets: board.nets.clone(), ..board::Board::default() };
    parse_board_from(&format!("{header}{text}\n)"), seed, board_pieces::PIECE_BYTES)
        .map_err(|error| PcbError { line: error.line.saturating_sub(header_lines), ..error })
}

pub(crate) fn parse_board_from(source: &str, board: board::Board, piece_bytes: usize) -> Result<board::Board, PcbError> {
    let Some(view) = view_of(source, Kind::Board)? else { return parse_board_text(source, board, piece_bytes, false) };
    let newer = header_version(source).is_some_and(|version| version > board::SEXPR_BOARD_FILE_VERSION);
    let mut board = parse_board_text(&view.text, board, piece_bytes, newer)?;
    board.file_format_version_at_load = header_version(source).unwrap_or(board.file_format_version_at_load);
    if exact_image_ppi(source) {
        for drawing in &mut board.drawings {
            if let item::Drawing::ReferenceImage(image) = drawing {
                image.exact_ppi = true;
            }
        }
    }
    let base = board_text(&board, false);
    board.kicad11 = Some(Arc::new(view.origin(source, base)));
    Ok(board)
}

fn parse_board_text(source: &str, board: board::Board, piece_bytes: usize, newer: bool) -> Result<board::Board, PcbError> {
    let mut parser = Parser::new(source);
    parser.kicad11_geometry = newer;
    parser.lx.read_comment_lines()?;
    match parser.lx.cur_tok() {
        Tok::Eof => return Err(parser.lx.unexpected()),
        Tok::Left => {}
        _ => return Err(parser.lx.expecting("(")),
    }
    parser.next()?;
    if !parser.is("kicad_pcb") {
        return Err(parser.lx.error(format!("Unknown token '{}'", parser.lx.text())));
    }
    let mut board = parser.parse_board_file(board, piece_bytes)?;
    track::share_via_padstacks(&mut board);
    Ok(board)
}

pub fn is_valid_board_header(source: &str) -> bool {
    let mut parser = Parser::new(source);
    parser.lx.read_comment_lines().is_ok() && parser.lx.cur_tok() == Tok::Left && parser.next().is_ok() && parser.is("kicad_pcb")
}

pub fn write_board(board: &board::Board) -> String {
    let written = board_text(board, false);
    match &board.kicad11 {
        Some(origin) => origin.save(written, FormatMode::Normal),
        None => written,
    }
}

impl board::Board {
    pub fn unread(&self) -> std::borrow::Cow<'_, [crate::kicad11::Unseen]> {
        crate::kicad11::unread(&self.kicad11, || write_board(self))
    }
}

impl Footprint {
    pub fn unread(&self) -> std::borrow::Cow<'_, [crate::kicad11::Unseen]> {
        crate::kicad11::unread(&self.kicad11, || write_footprint(self))
    }
}

pub fn board_matches_after_reload(open: &board::Board, saved: &board::Board) -> bool {
    if !saved.footprints.iter().any(|fp| !fp.generated_field_ids.is_empty()) {
        return board_text(open, true) == board_text(saved, true);
    }
    let originals: std::collections::BTreeMap<_, _> = open.footprints.iter().filter(|fp| !fp.generated_field_ids.is_empty()).map(|fp| (fp.uuid, fp)).collect();
    let mut normalized = saved.clone();
    for fp in &mut normalized.footprints {
        let Some(original) = originals.get(&fp.uuid) else { continue };
        let fp = &mut **fp;
        for field in &mut fp.fields {
            let Some((_, source)) = fp.generated_field_ids.iter().find(|(id, _)| *id == field.text.uuid) else { continue };
            if let Some(other) = original.fields.iter().find(|other| other.id == field.id && other.name == field.name
                && original.generated_field_ids.contains(&(other.text.uuid, *source))) {
                field.text.uuid = other.text.uuid;
            }
        }
    }
    board_text(open, true) == board_text(&normalized, true)
}

fn board_text(board: &board::Board, by_net_name: bool) -> String {
    let mut out = Out::new(CTL_FOR_BOARD, Some(board.copper_layer_count), &board.nets);
    out.board_layers = Some(board.enabled_layers);
    out.legacy = Some(&board.legacy);
    out.board = Some(board);
    out.format_board(board, by_net_name);
    out.w.finish(FormatMode::Normal)
}

pub fn write_board_for_clipboard(board: &board::Board) -> String {
    let mut out = Out::new(out::CTL_OMIT_INITIAL_COMMENTS, Some(board.copper_layer_count), &board.nets);
    out.board_layers = Some(board.enabled_layers);
    out.legacy = Some(&board.legacy);
    out.board = Some(board);
    out.format_board(board, false);
    out.w.finish(FormatMode::CompactTextProperties)
}

pub fn write_footprint(footprint: &Footprint) -> String {
    if crate::backplane::compatible() {
        return write_footprint_lib(footprint);
    }
    let written = footprint_text(footprint);
    match &footprint.kicad11 {
        Some(origin) => origin.save(written, FormatMode::Normal),
        None => written,
    }
}

pub(crate) fn footprint_text_with_ids(footprint: &Footprint) -> String {
    if crate::backplane::compatible() { footprint_text(footprint) } else { write_footprint(footprint) }
}

fn footprint_text(footprint: &Footprint) -> String {
    let mut out = Out::new(CTL_FOR_LIBRARY, None, &[]);
    out.format_footprint(footprint, None);
    out.w.finish(FormatMode::Normal)
}

fn write_footprint_lib(footprint: &Footprint) -> String {
    let mut out = Out::new(CTL_FOR_LIBRARY | out::CTL_OMIT_INITIAL_COMMENTS | out::CTL_OMIT_FOOTPRINT_VERSION, None, &[]);
    for comment in &footprint.initial_comments {
        out.print(&format!("{comment}\n"));
    }
    out.print(&format!(
        "(kicad_footprint_lib (version {}) (generator \"kicad_footprint_editor\") (generator_version \"{}\")\n",
        crate::backplane::FOOTPRINT_LIB_FILE_VERSION,
        crate::backplane::generator_version()
    ));
    out.format_footprint(footprint, None);
    out.print(")\n");
    out.w.finish(FormatMode::Normal)
}
