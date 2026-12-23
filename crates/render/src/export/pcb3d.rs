use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::jobs::{DrillMarks, ExportPcb3d, ExportPcbSvg, LayerRef, MillimetresInFile, SvgGenMode, VrmlUnits};
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::board_bbox::board_edges_bbox;
use kelvin_engine::pcb::export::archive::zip;
use kelvin_engine::pcb::export::vrml::board_vrml_text;
use kelvin_engine::pcb::export::{DateTime, Reporter};
use kelvin_engine::pcb::footprint::{FP_SMD, FP_THROUGH_HOLE};
use kelvin_engine::pcb::footprint_bbox::{compute_bounding_box, BoardVisibility};
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::layer::{PcbLayerId, B_CU, B_MASK, B_PASTE, B_SILKS, F_CU, F_MASK, F_PASTE, F_SILKS};
use kelvin_engine::pcb::pad::{Pad, PadAttrib, PadProp};
use kelvin_engine::pcb::padstack::{DrillShape, PadShape};
use kelvin_engine::pcb::plot::jobs;
use kelvin_engine::pcb::plot::pcbplot::build_plot_file_name;
use kelvin_engine::pcb::setup::StackupItemType;
use kelvin_engine::pcb::units::mm_to_iu;

use super::{model_cache, sanitize, ExportError, Input, Options};
use crate::model3d::synth;

const SVG_MARGIN_MM: f64 = 1.0;
const LAYERS: [(&str, PcbLayerId); 8] = [("F_Cu", F_CU), ("B_Cu", B_CU), ("F_Paste", F_PASTE), ("B_Paste", B_PASTE), ("F_SilkS", F_SILKS), ("B_SilkS", B_SILKS), ("F_Mask", F_MASK), ("B_Mask", B_MASK)];

#[derive(Clone, Debug, Default)]
pub struct Pcb3dSummary {
    pub bytes: usize,
    pub component_files: usize,
    pub pads: usize,
    pub synthesized: usize,
    pub size_mm: [f64; 2],
}

struct Staging(PathBuf);

impl Staging {
    fn new() -> std::io::Result<Staging> {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("kelvin-pcb3d-{}-{stamp}", std::process::id()));
        fs::create_dir_all(&dir)?;
        Ok(Staging(dir))
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn written(error: std::io::Error) -> ExportError {
    ExportError::Files(error.to_string())
}

fn millimetres(value: i32) -> f64 {
    f64::from(value) / 1e6
}

fn vrml(input: &Input, board: &Board, options: &Options, path: &Path, reporter: &mut Reporter) -> Result<String, ExportError> {
    let job = ExportPcb3d {
        filename: input.file.to_string_lossy().into_owned(),
        vrml_units: VrmlUnits::Meters,
        vrml_model_dir: "components".into(),
        vrml_relative_paths: true,
        include_unspecified: true,
        include_dnp: options.include_dnp,
        has_user_origin: true,
        origin_x: MillimetresInFile(0.0),
        origin_y: MillimetresInFile(0.0),
        ..ExportPcb3d::default()
    };
    board_vrml_text(board, input.file, input.project, &job, path, true, reporter)
        .map_err(|error| ExportError::Board(error.message))?
        .ok_or_else(|| ExportError::Files("the VRML scene could not be written".into()))
}

fn replace_attribute(tag: &str, name: &str, value: &str) -> String {
    let opening = format!("{name}=\"");
    let Some(start) = tag.find(&opening).map(|at| at + opening.len()) else { return tag.to_string() };
    let Some(end) = tag[start..].find('"').map(|at| start + at) else { return tag.to_string() };
    format!("{}{value}{}", &tag[..start], &tag[end..])
}

fn framed(svg: &str, top_left: [f64; 2], size: [f64; 2]) -> Option<String> {
    let start = svg.find("<svg")?;
    let end = start + svg[start..].find('>')?;
    let mut tag = svg[start..end].to_string();
    tag = replace_attribute(&tag, "width", &format!("{:.6}mm", size[0]));
    tag = replace_attribute(&tag, "height", &format!("{:.6}mm", size[1]));
    tag = replace_attribute(&tag, "viewBox", &format!("{:.6} {:.6} {:.6} {:.6}", top_left[0], top_left[1], size[0], size[1]));
    Some(format!("{}{tag}{}", &svg[..start], &svg[end..]))
}

fn plot(input: &Input, directory: &Path) -> Result<Vec<(&'static str, String)>, ExportError> {
    let mut job = ExportPcbSvg::default();
    job.plot.filename = input.file.to_string_lossy().into_owned();
    job.plot.plot_layer_sequence = LAYERS.iter().map(|(_, layer)| LayerRef::Id(i64::from(layer.0))).collect();
    job.plot.plot_drawing_sheet = false;
    job.plot.drill_shape_option = DrillMarks::None;
    job.plot.black_and_white = true;
    job.gen_mode = SvgGenMode::Multi;
    job.base.output_path = format!("{}{}", directory.to_string_lossy(), std::path::MAIN_SEPARATOR);
    let loaded = jobs::loaded_from(input.board.clone(), input.file, input.project.map(|project| project.file.clone()));
    let stem = loaded.file.name();
    let outcome = jobs::export_svg_of(&job, loaded);
    if outcome.code != 0 {
        return Err(ExportError::Files(format!("the layers could not be plotted: {}", outcome.reporter.messages.iter().map(|(_, message)| message.trim()).collect::<Vec<_>>().join("; "))));
    }
    LAYERS
        .iter()
        .map(|&(name, layer)| {
            let path = build_plot_file_name(&stem, directory, &input.board.layer_name(layer), "svg");
            let svg = fs::read_to_string(&path).map_err(|error| ExportError::Files(format!("{}: {error}", path.display())))?;
            Ok((name, svg))
        })
        .collect()
}

fn named_colour(text: &str) -> (&'static str, [u8; 3]) {
    if let Some(hex) = text.strip_prefix('#').filter(|hex| hex.len() >= 6 && hex.is_ascii()) {
        let channel = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).unwrap_or(0);
        return ("CUSTOM", [channel(0), channel(2), channel(4)]);
    }
    let lower = text.to_ascii_lowercase();
    let name = ["GREEN", "RED", "BLUE", "PURPLE", "BLACK", "WHITE", "YELLOW"].into_iter().find(|name| lower.ends_with(&name.to_ascii_lowercase()));
    (name.unwrap_or(""), [0; 3])
}

fn stackup(board: &Board) -> String {
    let stackup = &board.design.stackup;
    let thickness: f64 = stackup.items.iter().flat_map(|item| &item.sublayers).map(|layer| millimetres(layer.thickness)).sum();
    let thickness = if board.design.has_stackup && thickness > 0.0 { thickness } else { millimetres(board.design.board_thickness) };
    let colour = |kind: StackupItemType, fallback: &'static str| {
        let text = stackup.items.iter().find(|item| item.item_type == kind).and_then(|item| item.sublayers.first()).map_or("", |layer| layer.color.as_str());
        let (name, rgb) = named_colour(text);
        (if name.is_empty() { fallback } else { name }, rgb)
    };
    let (mask, mask_rgb) = colour(StackupItemType::SolderMask, "GREEN");
    let (silk, silk_rgb) = colour(StackupItemType::Silkscreen, "WHITE");
    let finish = match stackup.finish_type.as_str() {
        "ENIG" | "ENEPIG" | "Hard gold" | "Immersion gold" => "ENIG",
        "HT_OSP" | "OSP" | "None" => "NONE",
        _ => "HASL",
    };
    let custom = |rgb: [u8; 3]| format!("[ {}, {}, {} ]", rgb[0], rgb[1], rgb[2]);
    format!(
        "thickness_mm = {thickness}\nmask_color = \"{mask}\"\nmask_color_custom = {}\nsilks_color = \"{silk}\"\nsilks_color_custom = {}\nsurface_finish = \"{finish}\"\n",
        custom(mask_rgb),
        custom(silk_rgb)
    )
}

fn ascii(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            'µ' | 'μ' => "u".to_string(),
            'Ω' | '\u{2126}' => "Ohm".to_string(),
            c if c.is_ascii() => c.to_string(),
            c => format!("_{:x}", u32::from(c)),
        })
        .collect()
}

fn sanitized(name: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    for c in name.chars() {
        if c.is_alphanumeric() || c == '_' {
            out.push(c);
            gap = false;
        } else if !std::mem::replace(&mut gap, true) {
            out.push('_');
        }
    }
    out
}

fn pad_toml(pad: &Pad, flipped: bool, has_model: bool, assembled: bool) -> String {
    let outer = if flipped { B_CU } else { F_CU };
    let copper = &pad.padstack.copper_layer(if pad.is_on_layer(outer) { outer } else { F_CU }).shape;
    let undrilled = sanitize::has_placeholder_drill(pad);
    let kind = match pad.attribute {
        PadAttrib::Pth if undrilled => "SMD",
        PadAttrib::Pth => "THT",
        PadAttrib::Smd => "SMD",
        PadAttrib::Conn => "CONN",
        PadAttrib::Npth => "NPTH",
    };
    let shape = match copper.shape {
        PadShape::Circle => "CIRCLE",
        PadShape::Rectangle => "RECT",
        PadShape::Oval => "OVAL",
        PadShape::Trapezoid => "TRAPEZOID",
        PadShape::RoundRect => "ROUNDRECT",
        PadShape::ChamferedRect => "CHAMFERED_RECT",
        PadShape::Custom => "CUSTOM",
    };
    let drill = &pad.padstack.drill;
    let drill_shape = if drill.shape == DrillShape::Oblong { "OVAL" } else { "CIRCULAR" };
    let fabrication = match pad.property {
        PadProp::Bga => "BGA",
        PadProp::FiducialGlbl | PadProp::FiducialLocal => "FIDUCIAL",
        PadProp::Testpoint => "TESTPOINT",
        PadProp::Heatsink => "HEATSINK",
        PadProp::Castellated => "CASTELLATED",
        PadProp::Mechanical => "MECHANICAL",
        PadProp::None | PadProp::Pressfit => "NONE",
    };
    let paste = pad.is_on_layer(if flipped { B_PASTE } else { F_PASTE });
    let hole = if undrilled { Default::default() } else { drill.size };
    format!(
        "position = [ {}, {} ]\nis_flipped = {flipped}\nhas_model = {has_model}\nis_tht_or_smd = {assembled}\nhas_paste = {paste}\npad_type = \"{kind}\"\nshape = \"{shape}\"\nsize = [ {}, {} ]\nrotation = {}\nroundness = {}\ndrill_shape = \"{drill_shape}\"\ndrill_size = [ {}, {} ]\nfab_type = \"{fabrication}\"\n",
        millimetres(pad.pos.x),
        millimetres(pad.pos.y),
        millimetres(copper.size.x),
        millimetres(copper.size.y),
        pad.padstack.orientation.as_radians(),
        copper.round_rect_radius_ratio,
        millimetres(hole.x),
        millimetres(hole.y),
    )
}

fn pads(board: &Board) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (index, footprint) in board.footprints.iter().enumerate() {
        let assembled = footprint.attributes & (FP_THROUGH_HOLE | FP_SMD) != 0;
        for (number, pad) in footprint.pads.iter().enumerate() {
            let name = sanitized(&format!("{}_{}_{index}_{number}", footprint.value(), footprint.reference()));
            out.push((format!("pads/{}.toml", ascii(&name)), pad_toml(pad, footprint.is_flipped(), !footprint.models.is_empty(), assembled)));
        }
    }
    out
}

fn marked_boards(board: &Board) -> Vec<(String, String)> {
    let mut corners: BTreeMap<String, [Option<[f64; 2]>; 2]> = BTreeMap::new();
    let mut stacks = Vec::new();
    for drawing in &board.drawings {
        let Drawing::Text(text) = drawing else { continue };
        let at = [millimetres(text.base.pos.x), millimetres(text.base.pos.y)];
        let content = text.base.text.as_str();
        if let Some(name) = content.strip_prefix("PCB3D_TL_") {
            corners.entry(sanitized(name)).or_default()[0].get_or_insert(at);
        } else if let Some(name) = content.strip_prefix("PCB3D_BR_") {
            corners.entry(sanitized(name)).or_default()[1].get_or_insert(at);
        } else if let Some(stack) = content.strip_prefix("PCB3D_STACK_") {
            stacks.push((stack.to_string(), at));
        }
    }
    let boards: BTreeMap<String, ([f64; 2], [f64; 2])> = corners
        .into_iter()
        .filter_map(|(name, [top, bottom])| {
            let (top, bottom) = (top?, bottom?);
            Some((name, (top, [bottom[0] - top[0], bottom[1] - top[1]])))
        })
        .collect();
    let mut out: Vec<(String, String)> = boards.iter().map(|(name, (top, size))| (format!("boards/{name}/bounds.toml"), format!("top_left = [ {}, {} ]\nsize = [ {}, {} ]\n", top[0], top[1], size[0], size[1]))).collect();
    for (stack, at) in stacks {
        let [other, "ONTO", target, height] = stack.split('_').collect::<Vec<_>>()[..] else { continue };
        let (other, target) = (sanitized(other), sanitized(target));
        let (Ok(height), Some((top, _))) = (height.parse::<f64>(), boards.get(&target)) else { continue };
        if boards.contains_key(&other) || other == "FPNL" {
            out.push((format!("boards/{target}/stacked_{other}.toml"), format!("offset = [ {}, {}, {height} ]", at[0] - top[0], at[1] - top[1])));
        }
    }
    out
}

fn frame(board: &Board) -> Box2I {
    let edges = board_edges_bbox(board);
    if edges.width() > 0 && edges.height() > 0 {
        return edges;
    }
    let mut bounds = compute_bounding_box(board, &BoardVisibility::default(), false, true);
    if bounds.width() <= 0 || bounds.height() <= 0 {
        bounds.inflate(mm_to_iu(10.0), mm_to_iu(10.0));
    }
    bounds
}

pub fn pcb3d(input: &Input, options: &Options, reporter: &mut Reporter) -> Result<(Vec<u8>, Pcb3dSummary), ExportError> {
    super::refuse_unread(input)?;
    let mut summary = Pcb3dSummary::default();
    let mut cache = model_cache(input);
    let board = if options.synthesize {
        let (board, made) = synth::with_stand_ins(input.board, &mut cache).map_err(written)?;
        summary.synthesized = made.iter().filter(|part| options.include_dnp || !board.footprints[part.footprint].is_dnp()).count();
        Cow::Owned(board)
    } else {
        Cow::Borrowed(input.board)
    };
    let bounds = frame(&board);
    let top_left = [f64::from(bounds.left()) / 1e6 - SVG_MARGIN_MM, f64::from(bounds.top()) / 1e6 - SVG_MARGIN_MM];
    let size = [bounds.width() as f64 / 1e6 + 2.0 * SVG_MARGIN_MM, bounds.height() as f64 / 1e6 + 2.0 * SVG_MARGIN_MM];
    summary.size_mm = size;
    let staging = Staging::new().map_err(written)?;
    let mut scene = vrml(input, &sanitize::for_vrml(&board), options, &staging.0.join("pcb.wrl"), reporter)?;
    let mut entries: Vec<(String, Vec<u8>)> = ["components/", "layers/", "boards/"].map(|name| (name.to_string(), Vec::new())).into();
    let components = staging.0.join("components");
    if components.is_dir() {
        let mut files: Vec<PathBuf> = fs::read_dir(&components).map_err(written)?.filter_map(Result::ok).map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|ext| ext == "wrl")).collect();
        files.sort();
        for file in files {
            let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let plain = ascii(&name);
            if plain != name {
                scene = scene.replace(&format!("components/{name}\""), &format!("components/{plain}\""));
            }
            entries.push((format!("components/{plain}"), fs::read(&file).map_err(written)?));
            summary.component_files += 1;
        }
    }
    entries.push(("pcb.wrl".into(), scene.into_bytes()));
    for (name, svg) in plot(input, &staging.0.join("plots"))? {
        let svg = framed(&svg, top_left, size).ok_or_else(|| ExportError::Files(format!("{name}.svg has no svg element")))?;
        entries.push((format!("layers/{name}.svg"), svg.into_bytes()));
    }
    let mut text = String::new();
    let _ = writeln!(text, "top_left = [ {}, {} ]\nsize = [ {}, {} ]", top_left[0], top_left[1], size[0], size[1]);
    entries.push(("layers/bounds.toml".into(), text.into_bytes()));
    entries.push(("layers/stackup.toml".into(), stackup(&board).into_bytes()));
    entries.extend(marked_boards(&board).into_iter().map(|(name, text)| (name, text.into_bytes())));
    let pads = pads(&board);
    summary.pads = pads.len();
    entries.extend(pads.into_iter().map(|(name, text)| (name, text.into_bytes())));
    let borrowed: Vec<(&str, &[u8])> = entries.iter().map(|(name, data)| (name.as_str(), data.as_slice())).collect();
    let bytes = zip(&borrowed, &DateTime::now()).map_err(|error| ExportError::Files(error.to_string()))?;
    summary.bytes = bytes.len();
    Ok((bytes, summary))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_the_ascii_names_the_archive_can_hold() {
        assert_eq!(ascii("100µF_C1.wrl"), "100uF_C1.wrl");
        assert_eq!(sanitized("4k7 (1%)_R1_0_1"), "4k7_1__R1_0_1");
    }

    #[test]
    fn the_svg_header_takes_the_board_frame() {
        let framed = framed("<?xml?><svg xmlns=\"x\" width=\"297mm\" height=\"210mm\" viewBox=\"0 0 297 210\"><g/></svg>", [1.0, 2.0], [30.0, 20.0]).expect("an svg element");
        assert_eq!(framed, "<?xml?><svg xmlns=\"x\" width=\"30.000000mm\" height=\"20.000000mm\" viewBox=\"1.000000 2.000000 30.000000 20.000000\"><g/></svg>");
    }
}
