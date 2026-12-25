// Port of KiCad 10.0.8 pcbnew/pcbplot.cpp.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use crate::drawing_sheet::Clock;
use crate::font::strings::ExpandFlags;
use crate::pcb::board::Board;
use crate::plot::gerber_metadata::gbr_make_project_guid_from_string;
use crate::pcb::export::{DateTime, BUILD_VERSION};
use crate::pcb::layer::*;
use crate::plot::Plotter;

pub fn copper_layer_to_ordinal(layer: PcbLayerId) -> i32 {
    match layer {
        F_CU => 0,
        B_CU => MAX_CU_LAYERS - 1,
        _ => (layer.0 - B_CU.0) / 2,
    }
}

pub fn gerber_protel_extension(layer: PcbLayerId) -> Cow<'static, str> {
    let extension = match layer {
        F_CU => "gtl",
        B_CU => "gbl",
        _ if layer.is_copper() => return format!("g{}", copper_layer_to_ordinal(layer)).into(),
        B_ADHES => "gba",
        F_ADHES => "gta",
        B_PASTE => "gbp",
        F_PASTE => "gtp",
        B_SILKS => "gbo",
        F_SILKS => "gto",
        B_MASK => "gbs",
        F_MASK => "gts",
        EDGE_CUTS => "gm1",
        _ => "gbr",
    };
    extension.into()
}

pub fn gerber_file_function_attribute(board: &Board, layer: PcbLayerId) -> String {
    let attrib = match layer {
        F_ADHES => "Glue,Top",
        B_ADHES => "Glue,Bot",
        F_SILKS => "Legend,Top",
        B_SILKS => "Legend,Bot",
        F_MASK => "Soldermask,Top",
        B_MASK => "Soldermask,Bot",
        F_PASTE => "Paste,Top",
        B_PASTE => "Paste,Bot",
        EDGE_CUTS => "Profile,NP",
        DWGS_USER => "OtherDrawing,Comment",
        CMTS_USER => "Other,Comment",
        ECO1_USER => "Other,ECO1",
        ECO2_USER => "Other,ECO2",
        B_FAB => "AssemblyDrawing,Bot",
        F_FAB => "AssemblyDrawing,Top",
        B_CU => return format!("%TF.FileFunction,Copper,L{},Bot*%", board.copper_layer_count),
        F_CU => "Copper,L1,Top",
        _ if layer.is_copper() => return format!("%TF.FileFunction,Copper,L{},Inr*%", (layer.0 - B_CU.0) / 2 + 1),
        _ => "Other,User",
    };
    format!("%TF.FileFunction,{attrib}*%")
}

fn gerber_file_polarity_attribute(layer: PcbLayerId) -> &'static str {
    match layer {
        F_ADHES | B_ADHES | F_SILKS | B_SILKS | F_PASTE | B_PASTE => "%TF.FilePolarity,Positive*%",
        F_MASK | B_MASK => "%TF.FilePolarity,Negative*%",
        _ if layer.is_copper() => "%TF.FilePolarity,Positive*%",
        _ => "",
    }
}

fn make_string_compat_x1(text: &str, use_x1_compatibility_mode: bool) -> Cow<'_, str> {
    if use_x1_compatibility_mode { format!("G04 #@! {}", text.replace('%', "")).into() } else { text.into() }
}

fn replace_reserved_chars_field(text: &str) -> String {
    text.replace(',', "_").replace('*', "\\u002A").replace('%', "\\u0025")
}

fn to_ascii(text: &str) -> String {
    text.chars().map(|c| if c.is_ascii() { c } else { '_' }).collect()
}

pub fn gbr_make_creation_date_attribute_string(x1: bool, date: &DateTime) -> String {
    if x1 {
        format!("G04 #@! TF.CreationDate,{}*", date.iso8601_with_offset())
    } else {
        format!("%TF.CreationDate,{}*%", date.iso8601_with_offset())
    }
}

pub(super) fn expanded_revision(board: &Board) -> String {
    let revision = &board.title_block.revision;
    board.project.as_ref().map_or_else(|| revision.clone(), |project| project.vars.expand(revision, &Clock::now(), ExpandFlags::default()))
}

pub fn add_gerber_x2_header(plotter: &mut dyn Plotter, board: &Board, board_path: &Path, use_x1_compatibility_mode: bool, date: &DateTime) {
    let text = format!("%TF.GenerationSoftware,KiCad,Pcbnew,{BUILD_VERSION}*%");
    plotter.add_line_to_header(&make_string_compat_x1(&text, use_x1_compatibility_mode));
    plotter.add_line_to_header(&gbr_make_creation_date_attribute_string(use_x1_compatibility_mode, date));
    let full_name = board_path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let guid = gbr_make_project_guid_from_string(&full_name);
    let name = replace_reserved_chars_field(&board_path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
    let mut rev = replace_reserved_chars_field(&expanded_revision(board));
    if rev.is_empty() {
        rev = "rev?".to_string();
    }
    let text = format!("%TF.ProjectId,{},{guid},{}*%", to_ascii(&name), to_ascii(&rev));
    plotter.add_line_to_header(&make_string_compat_x1(&text, use_x1_compatibility_mode));
    let aux = board.design.aux_origin;
    let registration_id: Cow<'static, str> = if board.plot_params.use_aux_origin && aux.x != 0 && aux.y != 0 {
        format!("PX{:x}PY{:x}", aux.x, aux.y).into()
    } else {
        "Original".into()
    };
    let text = format!("%TF.SameCoordinates,{registration_id}*%");
    plotter.add_line_to_header(&make_string_compat_x1(&text, use_x1_compatibility_mode));
}

pub fn add_gerber_x2_attribute(plotter: &mut dyn Plotter, board: &Board, board_path: &Path, layer: PcbLayerId, use_x1_compatibility_mode: bool, date: &DateTime) {
    add_gerber_x2_header(plotter, board, board_path, use_x1_compatibility_mode, date);
    let text = gerber_file_function_attribute(board, layer);
    plotter.add_line_to_header(&make_string_compat_x1(&text, use_x1_compatibility_mode));
    let text = gerber_file_polarity_attribute(layer);
    if !text.is_empty() {
        plotter.add_line_to_header(&make_string_compat_x1(text, use_x1_compatibility_mode));
    }
}

pub fn build_plot_file_name(name: &str, output_dir: &Path, suffix: &str, extension: &str) -> PathBuf {
    let mut suffix = suffix.trim().to_string();
    for bad in ['/', '\\', ':', '*', '?', '"', '<', '>', '|', '%', '.'] {
        suffix = suffix.replace(bad, "_");
    }
    let name = if suffix.is_empty() { name.to_string() } else { format!("{name}-{suffix}") };
    let file = if extension.is_empty() { name } else { format!("{name}.{extension}") };
    output_dir.join(file)
}
