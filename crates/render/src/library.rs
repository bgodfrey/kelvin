// Port of KiCad 10.0.8 eeschema/widgets/symbol_preview_widget.cpp and pcbnew/widgets/footprint_preview_widget.cpp and pcbnew/dialogs/panel_pcbnew_color_settings.cpp (g_previewBoard, zoomFitPreview) and common/dialogs/dialog_page_settings.cpp (UpdateDrawingSheetExample) and pcbnew/zone_manager/zone_preview_canvas.cpp (the board edges with the chosen zone): the
// scene of one library symbol and of one library footprint, with the camera that frames it.

use std::collections::HashSet;
use std::path::PathBuf;

use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::connectivity::build_connectivity;
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::item_bbox::footprint_bbox;
use kelvin_engine::project::drawing_sheet::DrawingSheet;
use kelvin_engine::sch::hierarchy::{LoadedScreen, Schematic, TopLevel};
use kelvin_engine::sch::lib_symbol::LibItem;
use kelvin_engine::sch::screen::{PageInfo, SchItem, Screen, TitleBlock};
use kelvin_engine::sch::symbol::{Symbol, SymbolPin};
use kelvin_engine::sch::LibSymbol;
use kelvin_engine::settings::layer_ids::LAYER_DRAWINGSHEET;

use crate::pcb::{BoardScene, Inputs, Palette, ViewOptions};
use crate::sch::{build_sheet_scene, Connectivity, PartHandles, SchRenderSettings, SchematicSettings, SheetContext};
use crate::{Camera, Handle, Scene, fit_margin_px};

pub struct Preview {
    pub scene: Scene,
    pub camera: Camera,
}

pub fn symbol_preview(lib: &LibSymbol, unit: i32, body_style: i32, size: (u32, u32), style: impl FnOnce(&mut SchRenderSettings)) -> Option<Preview> {
    let mut camera = None;
    let drawn = symbol_scene(lib, unit, body_style, style, |min, max| {
        let fitted = Camera::fit(min, max, size, fit_margin_px([f64::from(size.0), f64::from(size.1)]));
        camera = Some(fitted);
        1.0 / fitted.pixels_per_nm
    })?;
    Some(Preview { scene: drawn.scene, camera: camera? })
}

pub fn schematic_preview(file: &std::path::Path, size: (u32, u32), style: impl FnOnce(&mut SchRenderSettings)) -> Option<Preview> {
    let schematic = kelvin_engine::sch::hierarchy::load_schematic(file, "").ok()?;
    let mut context = SheetContext::new(&schematic, 0, &[]);
    context.drawing_sheet = DrawingSheet::empty_sheet();
    let schematic_settings = SchematicSettings::default();
    let connectivity = Connectivity::defaults(&schematic_settings);
    let mut settings = SchRenderSettings::editor(&schematic_settings);
    style(&mut settings);
    settings.show_page_limits = false;
    let first = build_sheet_scene(&context, &settings, &schematic_settings, &connectivity);
    let (min, max) = first.bounds?;
    let camera = Camera::fit(min, max, size, fit_margin_px([f64::from(size.0), f64::from(size.1)]));
    settings.world_per_pixel = 1.0 / camera.pixels_per_nm;
    let built = build_sheet_scene(&context, &settings, &schematic_settings, &connectivity);
    Some(Preview { scene: built.scene, camera })
}

pub fn page_preview(page: &PageInfo, title_block: &TitleBlock, drawing_sheet: DrawingSheet, size: (u32, u32)) -> Option<Preview> {
    let mut screen = Screen::new();
    screen.page = page.clone();
    screen.title_block = title_block.clone();
    let uuid = screen.uuid;
    let mut schematic = Schematic {
        screens: vec![LoadedScreen { file: PathBuf::new(), screen: screen.into() }],
        top_levels: vec![TopLevel { screen: 0, uuid }],
        sheet_screens: vec![Vec::new()],
        hierarchy: Vec::new(),
        project_name: String::new(),
        embedded_fonts: false,
        embedded_files: Default::default(),
        errors: Vec::new(),
        bus_aliases: Vec::new(),
        variants: Default::default(),
    };
    schematic.refresh_hierarchy();
    let mut context = SheetContext::new(&schematic, 0, &[]);
    context.drawing_sheet = drawing_sheet;
    let schematic_settings = SchematicSettings::default();
    let connectivity = Connectivity::defaults(&schematic_settings);
    let mut settings = SchRenderSettings::editor(&schematic_settings);
    settings.show_page_limits = true;
    let camera = Camera::fit(V2 { x: 0, y: 0 }, context.page_size(), size, fit_margin_px([f64::from(size.0), f64::from(size.1)]));
    settings.world_per_pixel = 1.0 / camera.pixels_per_nm;
    let built = build_sheet_scene(&context, &settings, &schematic_settings, &connectivity);
    Some(Preview { scene: built.scene, camera })
}

const COLOR_PREVIEW_SHEET: &str = include_str!("color_preview_sheet.kicad_sch");

pub fn color_preview_sheet(drawing_sheet: DrawingSheet, size: (u32, u32), style: impl FnOnce(&mut SchRenderSettings)) -> Option<Preview> {
    let screen = kelvin_engine::sch::parse_schematic(COLOR_PREVIEW_SHEET).ok()?;
    let uuid = screen.uuid;
    let mut schematic = Schematic {
        screens: vec![LoadedScreen { file: PathBuf::new(), screen: screen.into() }],
        top_levels: vec![TopLevel { screen: 0, uuid }],
        sheet_screens: vec![Vec::new()],
        hierarchy: Vec::new(),
        project_name: String::new(),
        embedded_fonts: false,
        embedded_files: Default::default(),
        errors: Vec::new(),
        bus_aliases: Vec::new(),
        variants: Default::default(),
    };
    schematic.refresh_hierarchy();
    let mut context = SheetContext::new(&schematic, 0, &[]);
    context.drawing_sheet = drawing_sheet;
    let schematic_settings = SchematicSettings::default();
    let connectivity = Connectivity::defaults(&schematic_settings);
    let mut settings = SchRenderSettings::editor(&schematic_settings);
    settings.show_page_limits = true;
    style(&mut settings);
    let camera = Camera::fit(V2 { x: 0, y: 0 }, context.page_size(), size, fit_margin_px([f64::from(size.0), f64::from(size.1)]));
    settings.world_per_pixel = 1.0 / camera.pixels_per_nm;
    let built = build_sheet_scene(&context, &settings, &schematic_settings, &connectivity);
    Some(Preview { scene: built.scene, camera })
}

pub struct SymbolScene {
    pub scene: Scene,
    pub min: V2,
    pub max: V2,
    pub parts: Vec<PartHandles>,
    pub backgrounds: HashSet<Handle>,
}

const EDITOR_FIT_PIXELS: f64 = 700.0;

pub fn symbol_editor_scene(lib: &LibSymbol, unit: i32, body_style: i32, style: impl FnOnce(&mut SchRenderSettings)) -> Option<SymbolScene> {
    symbol_scene(lib, unit, body_style, style, |min, max| f64::from((max.x - min.x).max(max.y - min.y)) / EDITOR_FIT_PIXELS)
}

fn symbol_scene(lib: &LibSymbol, unit: i32, body_style: i32, style: impl FnOnce(&mut SchRenderSettings), world_per_pixel: impl FnOnce(V2, V2) -> f64) -> Option<SymbolScene> {
    let schematic = symbol_schematic(lib, unit, body_style);
    let mut context = SheetContext::new(&schematic, 0, &[]);
    context.drawing_sheet = DrawingSheet::empty_sheet();
    let schematic_settings = SchematicSettings::default();
    let connectivity = Connectivity::defaults(&schematic_settings);
    let mut settings = SchRenderSettings::editor(&schematic_settings);
    style(&mut settings);
    settings.show_page_limits = false;
    settings.tag_parts = true;
    let first = build_sheet_scene(&context, &settings, &schematic_settings, &connectivity);
    let (min, max) = first.bounds?;
    settings.world_per_pixel = world_per_pixel(min, max);
    let built = build_sheet_scene(&context, &settings, &schematic_settings, &connectivity);
    Some(SymbolScene { scene: built.scene, min, max, parts: built.parts, backgrounds: built.backgrounds })
}

pub(crate) fn symbol_schematic(lib: &LibSymbol, unit: i32, body_style: i32) -> Schematic {
    let mut symbol = Symbol::new();
    symbol.lib_id = lib.lib_id.clone();
    symbol.unit = unit;
    symbol.body_style = body_style;
    symbol.fields = lib.fields.clone();
    symbol.pins = lib
        .items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| match item {
            LibItem::Pin(pin) => Some(SymbolPin { number: pin.number.clone(), alt: String::new(), uuid: Kiid::random(), base_name: pin.name.clone(), lib_pin: Some(index) }),
            _ => None,
        })
        .collect();
    let mut screen = Screen::new();
    screen.lib_symbols.insert(lib.lib_id.format(), lib.clone());
    screen.items.push(SchItem::Symbol(symbol));
    let uuid = screen.uuid;
    let mut schematic = Schematic {
        screens: vec![LoadedScreen { file: PathBuf::new(), screen: screen.into() }],
        top_levels: vec![TopLevel { screen: 0, uuid }],
        sheet_screens: vec![Vec::new()],
        hierarchy: Vec::new(),
        project_name: String::new(),
        embedded_fonts: false,
        embedded_files: Default::default(),
        errors: Vec::new(),
        bus_aliases: Vec::new(),
        variants: Default::default(),
    };
    schematic.refresh_hierarchy();
    schematic
}

pub fn footprint_preview(footprint: &Footprint, palette: Palette, size: (u32, u32)) -> Option<Preview> {
    footprints_preview(&[(footprint, 0)], palette, size)
}

pub fn footprint_preview_with_pin_functions(footprint: &Footprint, palette: Palette, size: (u32, u32), pin_function: impl Fn(&str) -> Option<String>) -> Option<Preview> {
    let mut shown = footprint.clone();
    let mut nets = vec![String::new()];
    for pad in &mut shown.pads {
        let Some(function) = pin_function(&pad.number).filter(|function| !function.is_empty()) else { continue };
        let code = nets.iter().position(|name| *name == function).unwrap_or_else(|| {
            nets.push(function);
            nets.len() - 1
        });
        pad.net = code as i32;
    }
    preview_of(vec![(shown, 0, 0)], nets, palette, size)
}

pub fn footprints_preview(footprints: &[(&Footprint, u8)], palette: Palette, size: (u32, u32)) -> Option<Preview> {
    preview_of(footprints.iter().map(|&(footprint, transparency)| (footprint.clone(), transparency, 0)).collect(), Vec::new(), palette, size)
}

pub fn footprints_preview_tinted(footprints: &[(&Footprint, u8, u32)], palette: Palette, size: (u32, u32)) -> Option<Preview> {
    preview_of(footprints.iter().map(|&(footprint, transparency, tint)| (footprint.clone(), transparency, tint)).collect(), Vec::new(), palette, size)
}

fn preview_of(footprints: Vec<(Footprint, u8, u32)>, nets: Vec<String>, palette: Palette, size: (u32, u32)) -> Option<Preview> {
    let mut board = Board::default();
    let transparencies: Vec<u8> = footprints.iter().map(|(_, transparency, _)| *transparency).collect();
    let tints: Vec<u32> = footprints.iter().map(|(_, _, tint)| *tint).collect();
    board.footprints = footprints.into_iter().map(|(footprint, _, _)| footprint.into()).collect();
    board.nets = nets;
    let connectivity = build_connectivity(&mut board);
    let inputs = Inputs::from_connectivity(&board, &connectivity);
    let mut bbox: Option<Box2I> = None;
    for footprint in &board.footprints {
        let one = footprint_bbox(&board, footprint, true)?;
        match bbox.as_mut() {
            Some(joined) => {
                joined.merge(&one);
            }
            None => bbox = Some(one),
        }
    }
    let camera = fit(&bbox?, size)?;
    let mut view = ViewOptions { forced_transparency: std::sync::Arc::new(transparencies), footprint_tints: std::sync::Arc::new(tints), palette, ..ViewOptions::default() };
    view.visibility.hidden_elements.extend([LAYER_DRAWINGSHEET]);
    view.display.show_page_limits = false;
    let scene = BoardScene::build(&board, &inputs, view, camera.pixels_per_nm).scene;
    Some(Preview { scene, camera })
}

pub fn zone_preview(board: &Board, zones: &[&kelvin_engine::pcb::zone::Zone], chosen: Kiid, palette: Palette, size: (u32, u32)) -> Option<Preview> {
    let index = zones.iter().position(|zone| zone.uuid == chosen)?;
    let mut points = zones.iter().flat_map(|zone| &zone.outline).flat_map(|chain| chain.points.iter().copied());
    let first = points.next()?;
    let mut bbox = Box2I::by_corners(first, first);
    for point in points { bbox.merge_point(point); }
    let camera = fit(&bbox, size)?;
    let mut shown = Board {
        layers: board.layers.clone(),
        enabled_layers: board.enabled_layers,
        copper_layer_count: board.copper_layer_count,
        design: board.design.clone(),
        nets: board.nets.clone(),
        drawings: board.drawings.iter().filter(|drawing| drawing.layer() == kelvin_engine::pcb::layer::EDGE_CUTS).cloned().collect::<Vec<_>>().into(),
        zones: zones.iter().copied().cloned().map(Into::into).collect(),
        ..Board::default()
    };
    let connectivity = build_connectivity(&mut shown);
    let inputs = Inputs::from_connectivity(&shown, &connectivity);
    let mut preview = BoardScene::build(&shown, &inputs, ViewOptions { palette, ..ViewOptions::default() }, camera.pixels_per_nm);
    preview.set_emphasis(crate::pcb::ItemId::Zone(index), crate::Emphasis::Highlight);
    Some(Preview { scene: preview.scene, camera })
}

const COLOR_PREVIEW_BOARD: &str = include_str!("color_preview_board.kicad_pcb");

pub fn color_preview(view: ViewOptions, size: (u32, u32)) -> Option<Preview> {
    let mut board = kelvin_engine::pcb::parse_board(COLOR_PREVIEW_BOARD).ok()?;
    board.page.set_width_mils(6000.0);
    board.page.set_height_mils(5000.0);
    board.title_block.title = "Color Preview".to_owned();
    let view = ViewOptions { drawing_sheet: kelvin_engine::project::read_drawing_sheet(None).ok().map(std::sync::Arc::new), ..view };
    let connectivity = build_connectivity(&mut board);
    let inputs = Inputs::from_connectivity(&board, &connectivity);
    let bbox = kelvin_engine::pcb::footprint_bbox::compute_bounding_box(&board, &kelvin_engine::pcb::footprint_bbox::BoardVisibility::default(), false, false);
    let camera = fit(&bbox, size)?;
    let scene = BoardScene::build(&board, &inputs, view, camera.pixels_per_nm).scene;
    Some(Preview { scene, camera })
}

pub fn board_preview(file: &std::path::Path, palette: Palette, size: (u32, u32)) -> Option<Preview> {
    let text = std::fs::read_to_string(file).ok()?;
    let mut board = kelvin_engine::pcb::parse_board(&text).ok()?;
    let connectivity = build_connectivity(&mut board);
    let inputs = Inputs::from_connectivity(&board, &connectivity);
    let bbox = kelvin_engine::pcb::footprint_bbox::compute_bounding_box(&board, &kelvin_engine::pcb::footprint_bbox::BoardVisibility::default(), false, false);
    let camera = fit(&bbox, size)?;
    let scene = BoardScene::build(&board, &inputs, ViewOptions { palette, ..ViewOptions::default() }, camera.pixels_per_nm).scene;
    Some(Preview { scene, camera })
}

fn fit(bbox: &Box2I, size: (u32, u32)) -> Option<Camera> {
    if bbox.width() <= 0 || bbox.height() <= 0 {
        return None;
    }
    let margin = fit_margin_px([f64::from(size.0), f64::from(size.1)]);
    let room = [(f64::from(size.0) - 2.0 * margin).max(1.0), (f64::from(size.1) - 2.0 * margin).max(1.0)];
    let scale = (room[0] / bbox.width() as f64).min(room[1] / bbox.height() as f64);
    let centre = bbox.centre();
    Some(Camera { center: [f64::from(centre.x), f64::from(centre.y)], pixels_per_nm: scale })
}
