use std::borrow::Cow;

use kelvin_engine::ax::{AxError, Fault};
use kelvin_engine::core::Engine;
use kelvin_engine::jobs::Job;
use kelvin_engine::library::{LibraryError, split_lib_id};
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::export::{BoardFile, Reporter, Severity};
use kelvin_engine::pcb::layer::{B_CU, B_SILKS, EDGE_CUTS, F_CU, F_SILKS, Lset, PcbLayerId};
use kelvin_engine::settings::layer_ids::{LAYER_ANCHOR, LAYER_BOARD_OUTLINE_AREA, LAYER_DRAWINGSHEET, LAYER_PAD_NETNAMES, LAYER_POINTS, LAYER_RATSNEST, LAYER_VIA_NETNAMES, PCB_LAYER_ID_COUNT};
use kelvin_render::library::{footprint_preview, symbol_preview};
use kelvin_render::model3d::encode_png;
use kelvin_render::pcb::{DisplayOptions, Palette, ViewOptions, Visibility};
use serde::Deserialize;

use super::case;
use super::save::{Delivered, SaveSpec, deliver};
use super::{Picture, RenderArgs, View, Views, box_mm, gpu};
use crate::cli::job_from_argv;
use crate::cli::pcb_render::trace_picture_owned;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub(super) enum Side {
    Top,
    Bottom,
    Front,
    Back,
}

impl TryFrom<String> for Side {
    type Error = String;

    fn try_from(word: String) -> Result<Side, String> {
        match word.as_str() {
            "top" => Ok(Side::Top),
            "bottom" => Ok(Side::Bottom),
            "front" => Ok(Side::Front),
            "back" => Ok(Side::Back),
            _ => Err(format!("{word:?} is not a side: pass \"front\" or \"back\", such as {{\"side\":\"back\"}}")),
        }
    }
}

impl Side {
    pub(super) fn copper(self) -> PcbLayerId {
        match self {
            Side::Top | Side::Front => F_CU,
            Side::Bottom | Side::Back => B_CU,
        }
    }

    pub(super) fn layers(self) -> Vec<PcbLayerId> {
        let copper = self.copper();
        let side = if copper == F_CU { Lset::front_mask() } else { Lset::back_mask() };
        let mut layers: Vec<PcbLayerId> = side.or(Lset::of(&[EDGE_CUTS])).seq().collect();
        layers.sort_by_key(|&layer| layer != copper);
        layers
    }
}

pub(super) fn scope_focus(engine: &Engine, args: &mut RenderArgs) -> Result<(), AxError> {
    let Some(focus) = args.focus.as_deref() else { return Ok(()) };
    let Some((prefix, name)) = focus.split_once(':') else { return Ok(()) };
    let view = match prefix {
        "pcb" => View::Board,
        "sch" => View::Schematic,
        _ => return Ok(()),
    };
    let ax = engine.ax();
    let names = ax.names();
    if names.is_net(focus) || names.is_part(focus) || names.is_symbol(focus) {
        return Ok(());
    }
    if name.trim().is_empty() || args.view.is_some_and(|given| given != view) {
        return Err(AxError::argument("focus", "the editor prefix needs a matching view and a reference", "use pcb:R1 or sch:R1 and omit view"));
    }
    if view == View::Board && args.side.is_none() && args.layers.is_empty() && !names.is_net(name)
        && let Some((_, board)) = engine.design().board.as_ref() && let Ok(i) = names.part(name)
    {
        let copper = board.footprints[i as usize].layer;
        let silk = if copper == B_CU { B_SILKS } else { F_SILKS };
        args.layers = [copper, silk, EDGE_CUTS].map(kelvin_engine::pcb::layer::PcbLayerId::standard_name).into();
    }
    args.view = Some(view);
    args.focus = Some(name.to_owned());
    Ok(())
}

fn plain_view(args: &RenderArgs, view: &str) -> Result<(), AxError> {
    let refused = |field: &str| AxError::argument(field, format!("{field} belongs to a board or schematic picture, not to {view}"), "leave it out for this view");
    if args.focus.is_some() {
        return Err(refused("focus"));
    }
    if args.violation.is_some() {
        return Err(refused("violation"));
    }
    if !args.annotate.is_empty() {
        return Err(refused("annotate"));
    }
    if !args.marks.is_empty() {
        return Err(refused("marks"));
    }
    if args.area.is_some() {
        return Err(refused("box"));
    }
    Ok(())
}

pub(super) fn render_3d(engine: &Engine, args: &RenderArgs, size: u32, save: Option<SaveSpec>, show: bool) -> Result<(Picture, Vec<u8>), AxError> {
    plain_view(args, "the 3D view")?;
    let Some((path, shared)) = engine.design().board.as_ref() else { return Err(AxError::no_board()) };
    let bottom = matches!(args.side, Some(Side::Bottom | Side::Back));
    let (width, height, file) = (size.to_string(), (size * 3 / 4).to_string(), path.to_string_lossy().into_owned());
    let argv = ["kelvin", "pcb", "render", "--side", if bottom { "bottom" } else { "top" }, "--width", &width, "--height", &height, "-o", "render.png", &file].map(str::to_owned);
    let job = match job_from_argv(&argv) {
        Ok(Job::PcbRender(job)) => job,
        Ok(_) => unreachable!("pcb render parses to a render job"),
        Err(failure) => return Err(AxError::new(Fault::Refused, None, failure.message.unwrap_or_default(), "run kelvin pcb render in a shell")),
    };
    let board_file = BoardFile::new(path);
    let mut reporter = Reporter::default();
    let Some(traced) = trace_picture_owned(&job, (**shared).clone(), &board_file, &mut reporter) else {
        let why = reporter.messages.iter().filter(|(severity, _)| *severity == Severity::Error).map(|(_, message)| message.trim()).filter(|message| !message.is_empty()).collect::<Vec<_>>().join("; ");
        let cause = if why.is_empty() { "the 3D picture could not be rendered".to_owned() } else { format!("the 3D picture could not be rendered: {why}") };
        return Err(AxError::new(Fault::Refused, None, cause, "run kelvin pcb render in a shell, or open the board in the 3D viewer"));
    };
    let pixels = (traced.size[0], traced.size[1]);
    let frame = engine.ax().outline().map_or([0.0; 4], |outline| box_mm(outline, 1e6));
    let rendered = [(size, encode_png(&traced.top_down_rgba(), pixels), pixels)];
    let Delivered { pixels: shown, png, saved } = deliver(&rendered, size, size, show, save.as_ref(), pixels, frame)?;
    Ok((Picture { view: View::ThreeD, sheet: None, box_mm: frame, size: [shown.0, shown.1], revision: engine.revision(), drawn: vec![format!("3d: {}", if bottom { "bottom" } else { "top" })], saved }, png))
}

pub(super) fn render_case(engine: &Engine, args: &RenderArgs, size: u32, save: Option<SaveSpec>, show: bool) -> Result<(Picture, Vec<u8>), AxError> {
    plain_view(args, "the case view")?;
    let Some((path, board)) = engine.design().board.as_ref() else { return Err(AxError::no_board()) };
    let outline = engine.ax().outline();
    let (png, pixels) = case::with_case(path, None, board, outline.is_some_and(|outline| outline.height() > outline.width()), size)
        .map_err(|cause| AxError::new(Fault::Refused, None, cause, "build one with kelvin.case.build"))?;
    let frame = outline.map_or([0.0; 4], |outline| box_mm(outline, 1e6));
    let rendered = [(size, png, pixels)];
    let Delivered { pixels: shown, png, saved } = deliver(&rendered, size, size, show, save.as_ref(), pixels, frame)?;
    Ok((Picture { view: View::Case, sheet: None, box_mm: frame, size: [shown.0, shown.1], revision: engine.revision(), drawn: vec!["case: front, back from below, and open when it has a lid".to_owned()], saved }, png))
}

pub(super) fn layer_named(board: &Board, name: &str) -> Option<PcbLayerId> {
    (0..PCB_LAYER_ID_COUNT).map(PcbLayerId).find(|layer| layer.name() == name || layer.standard_name() == name || board.layer_name(*layer) == name)
}

pub(super) fn layers_view(shown: &[PcbLayerId], numbers: bool) -> ViewOptions {
    let mut visibility = Visibility::all();
    visibility.layers = Lset::of(shown);
    visibility.hidden_elements.extend([LAYER_RATSNEST, LAYER_ANCHOR, LAYER_DRAWINGSHEET, LAYER_VIA_NETNAMES, LAYER_POINTS, LAYER_BOARD_OUTLINE_AREA]);
    if !numbers {
        visibility.hidden_elements.insert(LAYER_PAD_NETNAMES);
    }
    ViewOptions {
        display: DisplayOptions { net_names: 0, pad_numbers: numbers, pad_clearance: false, show_page_limits: false, ..DisplayOptions::default() },
        visibility,
        active_layer: shown[0].0,
        palette: Palette::KiCad,
        ..ViewOptions::default()
    }
}

pub(super) fn render_library(engine: &Engine, views: &mut Views, args: &RenderArgs, size: u32, save: Option<SaveSpec>, show: bool, footprint: bool) -> Result<(Picture, Vec<u8>), AxError> {
    let view_name = if footprint { "footprint" } else { "symbol" };
    let named = args.focus.as_ref().filter(|focus| args.of.is_none() && focus.contains(':')).map(|focus| RenderArgs { of: Some(focus.clone()), focus: None, ..args.clone() });
    let args = named.as_ref().unwrap_or(args);
    plain_view(args, if footprint { "a footprint picture" } else { "a symbol picture" })?;
    let Some(of) = args.of.as_deref() else {
        return Err(AxError::argument("of", format!("a {view_name} view names its library part"), "pass of: \"Lib:Name\""));
    };
    let (nickname, name) = split_lib_id(of).map_err(|error| AxError::argument("of", format!("{of:?} is not a library name: {error}"), "pass of as \"Lib:Name\", such as \"Device:R\""))?;
    let (design, libraries) = (engine.design(), engine.libraries());
    let gone = || LibraryError::NoSuchItem { library: nickname.to_owned(), name: name.to_owned() };
    let package = || {
        if !footprint {
            return None;
        }
        let symbol = match design.editor_symbol(nickname, name) {
            Some(edited) => edited?,
            None => libraries.symbol_library(nickname).ok()?.flattened(name).ok()?,
        };
        let linked = &symbol.field(kelvin_engine::sch::field::FieldId::Footprint)?.text.text;
        let (lib, part) = split_lib_id(linked).ok()?;
        if linked == of || !design.editor_footprint(lib, part).map_or_else(|| libraries.footprint(linked).is_ok(), |edited| edited.is_some()) {
            return None;
        }
        Some(format!("the symbol {of:?} specifies render {{view: \"footprint\", of: {linked:?}}}"))
    };
    let no_library = |error: LibraryError| AxError::argument("of", format!("no {view_name} library {nickname:?}: {error}"), package().unwrap_or_else(|| "kelvin.lib.libraries lists the libraries".into()));
    let no_part = |error: LibraryError| AxError::argument("of", format!("no {view_name} {of:?}: {error}"), package().unwrap_or_else(|| format!("kelvin.lib.find lists the {view_name}s")));
    let preview = if footprint {
        let part = match design.editor_footprint(nickname, name) {
            Some(edited) => Cow::Borrowed(edited.ok_or_else(|| no_part(gone()))?),
            None => Cow::Owned(libraries.footprint_library(nickname).map_err(no_library)?.footprint(name).map_err(no_part)?),
        };
        footprint_preview(&part, Palette::KiCad, (size, size))
    } else {
        let part = match design.editor_symbol(nickname, name) {
            Some(edited) => edited.ok_or_else(|| no_part(gone()))?,
            None => libraries.symbol_library(nickname).map_err(no_library)?.flattened(name).map_err(no_part)?,
        };
        let units = part.unit_count.max(1);
        (1..=units).find_map(|unit| symbol_preview(&part, unit, 0, (size, size), |_| {}))
    };
    let Some(mut preview) = preview else {
        return Err(AxError::new(Fault::Refused, Some(of), format!("the {view_name} draws nothing"), "pick another library part"));
    };
    let gpu = gpu(&mut views.gpu)?;
    let png = gpu.png(&mut preview.scene, &preview.camera, (size, size));
    let rendered = [(size, png, (size, size))];
    let Delivered { pixels: shown, png, saved } = deliver(&rendered, size, size, show, save.as_ref(), (size, size), [0.0; 4])?;
    Ok((Picture { view: if footprint { View::Footprint } else { View::Symbol }, sheet: None, box_mm: [0.0; 4], size: [shown.0, shown.1], revision: engine.revision(), drawn: vec![of.to_owned()], saved }, png))
}

pub(super) fn product_png(path: &std::path::Path, size: u32, hidden: Vec<String>, marked: Vec<String>) -> Result<Vec<u8>, String> {
    use kelvin_render::model3d::assembly::{Shot, caches, picture};
    let path = path.canonicalize().map_err(|e| e.to_string())?;
    let dir = path.parent().ok_or("Choose an assembly file.")?;
    let model = kelvin_engine::assembly::read(&path).map_err(|e| e.to_string())?;
    crate::assembly::validate(dir, &model)?;
    let product = kelvin_engine::assembly::Loaded::of(dir.to_owned(), model);
    if let Some(missing) = product.missing.first() { return Err(missing.message.clone()); }
    let shot = Shot { size: (size, size), tilt_degrees: 35., turn_degrees: 25., hidden, marked, apart: 0. };
    picture(&product, &mut caches(&product), &shot)
}

pub(super) fn render_product(engine: &Engine, args: RenderArgs, size: u32, save: Option<SaveSpec>, show: bool) -> Result<(Picture, Vec<u8>), AxError> {
    plain_view(&args, "the assembly view")?;
    let png = crate::assembly::locate(&engine.design().dir).and_then(|path| product_png(&path, size, args.hide, args.mark))
        .map_err(|cause| AxError::new(Fault::Refused, None, cause, "open the assembly and check its linked projects"))?;
    let frame = [0.; 4];
    let rendered = [(size, png, (size, size))];
    let Delivered { pixels, png, saved } = deliver(&rendered, size, size, show, save.as_ref(), (size, size), frame)?;
    Ok((Picture { view: View::Assembly, sheet: None, box_mm: frame, size: [pixels.0, pixels.1], revision: engine.revision(), drawn: vec!["assembly".into()], saved }, png))
}
