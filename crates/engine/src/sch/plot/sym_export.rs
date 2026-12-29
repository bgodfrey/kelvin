// Port of KiCad 10.0.8 eeschema/eeschema_jobs_handler.cpp (JobSymExportSvg, doSymExportSvg).

use crate::kicad11::{Output, refusal};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

use crate::drawing_sheet::Clock;
use crate::font::{self, Font};
use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::util::ki_round;
use crate::geom::vector2d::V2D;
use crate::jobs::SymExportSvg;
use crate::kiid::Kiid;
use crate::plot::svg::SvgPlotter;
use crate::plot::{PageSettings, Plotter};
use crate::project::project_file::SchematicDrawing;
use crate::project::user_settings_dir;
use crate::sch::bbox::lib_unit_bbox;
use crate::sch::common::KiidPath;
use crate::sch::field::{Field, FieldId};
use crate::sch::hierarchy::{LoadedScreen, Schematic, SheetPath, TopLevel};
use crate::sch::lib_read::parse_symbol_lib;
use crate::sch::lib_symbol::{LibSymbol, SymbolLib};
use crate::sch::screen::Screen;
use crate::sch::symbol::{Symbol, Transform};
use crate::settings::layer_ids::LAYER_FIELDS;
use crate::settings::settings_manager::SettingsManager;

use super::field::plot_field;
use super::job::eeschema_defaults;
use super::resolve::FieldOwner;
use crate::sch::connectivity::design::letter_sub_reference;
use super::symbol::{LibPlot, plot_lib_symbol};
use super::{
    Connectivity, DEFAULT_LINE_WIDTH_MILS, EeschemaDrawingDefaults, MILS, PlotContext, ProjectInfo, SchPlotOpts,
    SchRenderSettings, SchematicSettings,
};

const IU_PER_MILS: f64 = 254.0;
const IU_PER_MM: f64 = 10_000.0;
const MIN_PLOT_PEN_WIDTH_MM: f64 = 0.0212;
const FORBIDDEN_CHARS: &str = "*?\\/:\"<>|";

#[derive(Debug)]
pub enum SymExportError {
    Load(String),
    NoSymbol,
    CreateDir { dir: PathBuf, error: std::io::Error },
    Open { file: PathBuf, error: std::io::Error },
}

impl fmt::Display for SymExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SymExportError::Load(message) if message.starts_with("Kelvin ") => f.write_str(message),
            SymExportError::Load(_) => f.write_str("Unable to load library"),
            SymExportError::NoSymbol => f.write_str("There is no symbol selected to save."),
            SymExportError::CreateDir { dir, .. } => write!(f, "Unable to create output directory '{}'.", dir.display()),
            SymExportError::Open { file, .. } => write!(f, "Unable to open destination '{}'", file.display()),
        }
    }
}

struct SymPlot {
    schematic: Schematic,
    settings: SchematicSettings,
    render: SchRenderSettings,
    connectivity: Connectivity,
    page_refs: BTreeMap<String, BTreeSet<usize>>,
    label_text_boxes: BTreeMap<(usize, Kiid), Box2I>,
    intersheet_ref_boxes: BTreeMap<(usize, Kiid), Box2I>,
    parsed_symbols: BTreeMap<(usize, usize), Symbol>,
    opts: SchPlotOpts,
    project: ProjectInfo,
    sheet_list: Vec<usize>,
    pin_font: Font,
    black_and_white: bool,
    include_hidden_fields: bool,
}

fn empty_schematic() -> Schematic {
    Schematic {
        screens: vec![LoadedScreen { file: PathBuf::new(), screen: Screen::default().into() }],
        top_levels: vec![TopLevel { screen: 0, uuid: Kiid::NIL }],
        sheet_screens: vec![Vec::new()],
        hierarchy: vec![SheetPath { path: KiidPath(Vec::new()), screen: 0, page_number: "1".to_string(), virtual_page_number: 1 }],
        project_name: String::new(),
        embedded_fonts: false,
        embedded_files: Default::default(),
        errors: Vec::new(),
        bus_aliases: Vec::new(),
        variants: Default::default(),
    }
}

fn field_less(a: &Field, b: &Field) -> bool {
    if a.id != b.id {
        return a.id < b.id;
    }
    if a.text.text != b.text.text {
        return a.text.text < b.text.text;
    }
    if a.text.pos.x != b.text.pos.x {
        return a.text.pos.x < b.text.pos.x;
    }
    if a.text.pos.y != b.text.pos.y {
        return a.text.pos.y < b.text.pos.y;
    }
    a.display_name() < b.display_name()
}

fn iu_to_mils(iu: f64) -> f64 {
    let mils = f64::from(iu as i32) / IU_PER_MILS;
    f64::from((if mils < 0.0 { mils - 0.5 } else { mils + 0.5 }) as i32)
}

fn svg_file_name(symbol: &LibSymbol, root: &LibSymbol, unit: i32, body_style: i32) -> String {
    let mut name: String = symbol.name.chars().map(|c| if FORBIDDEN_CHARS.contains(c) { ' ' } else { c }).collect();
    name.push_str(&format!("_unit{unit}"));
    if root.demorgan {
        if body_style == 2 {
            name.push_str("_demorgan");
        }
    } else if body_style as usize <= root.body_style_names.len() {
        name.push('_');
        name.push_str(&root.body_style_names[body_style as usize - 1].to_lowercase());
    }
    name.push_str(".svg");
    name
}

impl SymPlot {
    fn new(job: &SymExportSvg) -> SymPlot {
        let settings_dir = user_settings_dir();
        let (_, app_font) = eeschema_defaults(settings_dir.as_deref());
        let settings = SchematicSettings::new(&EeschemaDrawingDefaults::default(), &SchematicDrawing::default());
        let mut manager = SettingsManager::new(settings_dir.unwrap_or_default());
        manager.stock_colors_path = crate::project::env_vars::stock_data_dir().map(|dir| dir.join("colors"));
        manager.load_all_color_settings();
        let colors = manager.get_color_settings(&job.color_theme).values.clone();
        let mut render = SchRenderSettings::new(&colors, &settings, "", ki_round(MIN_PLOT_PEN_WIDTH_MM * IU_PER_MM));
        render.base.default_pen_width = DEFAULT_LINE_WIDTH_MILS * MILS;
        render.show_hidden_pins = job.include_hidden_pins;
        render.show_hidden_fields = job.include_hidden_fields;
        SymPlot {
            schematic: empty_schematic(),
            settings,
            render,
            connectivity: Connectivity::default(),
            page_refs: BTreeMap::new(),
            label_text_boxes: BTreeMap::new(),
            intersheet_ref_boxes: BTreeMap::new(),
            parsed_symbols: BTreeMap::new(),
            opts: SchPlotOpts::default(),
            project: ProjectInfo::default(),
            sheet_list: vec![0],
            pin_font: font::get_font(&app_font, false, false, &[]),
            black_and_white: job.black_and_white,
            include_hidden_fields: job.include_hidden_fields,
        }
    }

    fn context(&self) -> PlotContext<'_> {
        PlotContext {
            schematic: &self.schematic,
            sheet_index: 0,
            settings: &self.settings,
            render: &self.render,
            connectivity: &self.connectivity,
            page_refs: &self.page_refs,
            opts: &self.opts,
            project: &self.project,
            sheet_list: &self.sheet_list,
            earlier_sheet_lists: &[],
            label_text_boxes: &self.label_text_boxes,
            intersheet_ref_boxes: &self.intersheet_ref_boxes,
            virtual_page_override: None,
            parsed_symbols: &self.parsed_symbols,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn plot_fields(&self, plotter: &mut dyn Plotter, symbol: &LibSymbol, root: &LibSymbol, unit: i32, background: bool, offset: V2, ctx: &PlotContext) {
        plotter.set_color(&self.render.layer_color(LAYER_FIELDS));
        let mut fields: Vec<&Field> = symbol.fields.iter().collect();
        crate::geom::stl_sort::sort_by(&mut fields, |a, b| field_less(a, b));
        for field in fields {
            if !self.render.show_hidden_fields && !field.text.visible {
                continue;
            }
            let mut full = field.clone();
            if field.id == FieldId::Reference {
                full.text.text.push('?');
                if root.unit_count > 1 {
                    let unit_name = root.unit_display_names.get(&unit).cloned().unwrap_or_else(|| letter_sub_reference(unit, 'A' as u32));
                    full.text.text.push_str(&unit_name);
                }
            }
            plot_field(plotter, &full, FieldOwner::LibSymbol(symbol), background, &Transform::IDENTITY, offset, false, ctx);
        }
    }

    fn export_symbol(&self, lib: &SymbolLib, symbol: &LibSymbol, output_dir: &Path, written: &mut Vec<PathBuf>) -> Result<(), SymExportError> {
        let root = lib.root(symbol);
        for unit in 1..=root.unit_count {
            for body_style in 1..=root.body_style_count() {
                let file = output_dir.join(svg_file_name(symbol, root, unit, body_style));
                self.export_unit(lib, symbol, unit, body_style, &file)?;
                written.push(file);
            }
        }
        Ok(())
    }

    fn export_unit(&self, lib: &SymbolLib, symbol: &LibSymbol, unit: i32, body_style: i32, file: &Path) -> Result<(), SymExportError> {
        let ctx = self.context();
        let root = lib.root(symbol);
        let flat = lib.flatten(symbol);
        let bbox = lib_unit_bbox(&flat, unit, body_style, !self.include_hidden_fields, &self.pin_font, &ctx);
        let mut size = V2D { x: 17000.0, y: 11000.0 };
        let height = iu_to_mils(bbox.height() as f64 * 1.2);
        if size.y != height {
            size.y = height.max(10.0);
        }
        let width = iu_to_mils(bbox.width() as f64 * 1.2);
        if size.x != width {
            size.x = width.max(10.0);
        }
        let mut plotter = SvgPlotter::new();
        plotter.set_render_settings(self.render.base.clone());
        plotter.set_page_settings(PageSettings { size_mils: size, type_name: "User".to_string(), portrait: size.y > size.x });
        plotter.set_color_mode(!self.black_and_white);
        plotter.set_viewport(bbox.center(), IU_PER_MILS / 10.0, 1.0, false);
        plotter.base.creator = "Eeschema-SVG".to_string();
        plotter.base.filename = file.to_string_lossy().into_owned();
        let clock = Clock::now();
        plotter.date = format!("{}T{}", clock.date, clock.time_locale);
        plotter.start_plot("1");
        let offset = V2::new((IU_PER_MILS * size.x) as i32 / 2, (IU_PER_MILS * size.y) as i32 / 2);
        let plot = LibPlot { lib: root, unit, body_style, transform: Transform::IDENTITY, offset, dimmed: false, symbol: None };
        for background in [true, false] {
            plot_lib_symbol(&mut plotter, &plot, background, &ctx);
            self.plot_fields(&mut plotter, symbol, root, unit, background, offset, &ctx);
        }
        plotter.end_plot();
        crate::richio::write_text_output(file, &plotter.base.out).map_err(|error| SymExportError::Open { file: file.to_path_buf(), error })
    }

}

pub fn run_sym_export_svg(job: &SymExportSvg) -> Result<Vec<PathBuf>, SymExportError> {
    let path = std::path::absolute(&job.library_path).unwrap_or_else(|_| PathBuf::from(&job.library_path));
    let text = std::fs::read_to_string(&path).map_err(|error| SymExportError::Load(error.to_string()))?;
    let lib = parse_symbol_lib(&text).map_err(|error| SymExportError::Load(error.to_string()))?;
    if let Some(message) = refusal(crate::kicad11::unseen(&lib.kicad11), Output::SchematicPlot) {
        return Err(SymExportError::Load(message));
    }
    let selected = match job.symbol.as_str() {
        "" => None,
        name => Some(lib.symbol(name).ok_or(SymExportError::NoSymbol)?),
    };
    let output_dir = PathBuf::from(&job.output_directory);
    if !job.output_directory.is_empty() && !output_dir.is_dir() {
        std::fs::create_dir(&output_dir).map_err(|error| SymExportError::CreateDir { dir: output_dir.clone(), error })?;
    }
    let mut plot = SymPlot::new(job);
    if let Some(screen) = plot.schematic.screens.first_mut() {
        screen.screen.kicad11 = lib.kicad11.clone();
    }
    let mut written = Vec::new();
    match selected {
        Some(symbol) => plot.export_symbol(&lib, symbol, &output_dir, &mut written)?,
        None => {
            let mut symbols: Vec<&LibSymbol> = lib.symbols.iter().collect();
            symbols.sort_by(|a, b| a.name.cmp(&b.name));
            for symbol in symbols {
                plot.export_symbol(&lib, symbol, &output_dir, &mut written)?;
            }
        }
    }
    Ok(written)
}

pub fn run_symbol_unit_svg(job: &SymExportSvg, unit: i32, body_style: i32, file: &Path) -> Result<(), SymExportError> {
    let path = std::path::absolute(&job.library_path).unwrap_or_else(|_| PathBuf::from(&job.library_path));
    let text = std::fs::read_to_string(&path).map_err(|error| SymExportError::Load(error.to_string()))?;
    let lib = parse_symbol_lib(&text).map_err(|error| SymExportError::Load(error.to_string()))?;
    let symbol = lib.symbol(&job.symbol).ok_or(SymExportError::NoSymbol)?;
    SymPlot::new(job).export_unit(&lib, symbol, unit, body_style, file)
}
