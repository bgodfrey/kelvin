// Port of KiCad 10.0.8 eeschema/sch_plotter.cpp (createPDFFile, plotOneSheetPDF, setupPlotPagePDF, createSVGFiles,
// plotOneSheetSVG, createPSFiles, plotOneSheetPS, createDXFFiles, plotOneSheetDXF, createPlotFileName) and eeschema/eeschema_jobs_handler.cpp (JobExportPlot,
// InitRenderSettings).

use crate::kicad11::{Output, refusal};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};

use rayon::prelude::*;

use crate::drawing_sheet::{self as ds, Clock, PageSizeType, ProjectVars, SheetContext, build_draw_items};
use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::rtree::RTree;
use crate::geom::vector2d::V2D;
use crate::jobs::{ExportSchPlot, SchPageSize, SchPlotFormat, SchPlotLevel};
use crate::pcb::export::jobs::native;
use crate::plot::drawing_sheet::plot_drawing_sheet;
use crate::plot::dxf::{DxfPlotter, DxfUnits};
use crate::plot::pdf::PdfPlotter;
use crate::plot::pdf_detached::DetachedPage;
use crate::sch::field::FieldId;
use crate::plot::ps::{PsPlotter, ctime};
use crate::plot::svg::SvgPlotter;
use crate::plot::{FillT, PageSettings, Plotter};
use crate::project::drawing_sheet::{DrawingSheet, DsItem, DsItemKind, PageOption};
use crate::project::embedded_sheet::embedded_sheet_path;
use crate::font::strings::{ExpandFlags, expand_text_vars};
use crate::project::env_vars::Environment;
use crate::project::{Project, user_settings_dir};
use crate::sch::erc::settings::ErcSettings;
use crate::import::common::string_utils::replace_illegal_file_name_chars;
use crate::sch::bounding_box::DrawingSettings;
use crate::sch::transform::label_autoplace_fields;
use crate::sch::tree::exclusion_markers;
use crate::sch::eeschema_helpers::{LoadedSchematic, SymbolsBefore, changed_symbols, load_schematic};
use crate::kiid::Kiid;
use crate::sch::bbox::label_text_box;
use crate::sch::label::LabelKind;
use crate::sch::common::KiidPath;
use crate::sch::hierarchy::{LoadError, Schematic, SheetPath, compare_page_num, load_top_level_sheets, remove_recursive_sheets};
use crate::sch::screen::{SchItem, Screen};
use crate::sch::symbol::Symbol;
use crate::settings::color4d::Color4d;
use crate::settings::eeschema_settings::new_eeschema_settings;
use crate::settings::layer_ids::*;
use crate::settings::settings_manager::SettingsManager;

use super::nets::{default_net_class_style, plot_connectivity};
use super::label::label_shown_text;
use super::resolve::{FieldOwner, project_var};
use super::{
    Connectivity, EeschemaDrawingDefaults, PageSizeSelect, PlotContext, PlotOrder, ProjectInfo, SchPlotOpts,
    SchRenderSettings, SchematicSettings, plot_order, plot_screen, plot_screen_after_bitmaps, plot_screen_bitmaps, plot_screen_in_order, plot_screen_item,
};

const KICAD_VERSION: &str = "10.0.8";
const IU_PER_MILS: f64 = 254.0;

#[derive(Debug)]
pub enum SchPlotError {
    Load(LoadError),
    Project(String),
    Unread(String),
    Write { file: PathBuf, error: std::io::Error },
}

impl fmt::Display for SchPlotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SchPlotError::Load(error) => write!(f, "{error}"),
            SchPlotError::Unread(message) => write!(f, "{message}"),
            SchPlotError::Project(message) => f.write_str(message),
            SchPlotError::Write { file, error } => write!(f, "Failed to create file '{}': {error}", file.display()),
        }
    }
}

pub struct SchPlotSession {
    pub schematic: Schematic,
    pub project: ProjectInfo,
    pub environment: Environment,
    pub page_refs: BTreeMap<String, BTreeSet<usize>>,
    pub settings: SchematicSettings,
    pub render: SchRenderSettings,
    pub connectivity: Connectivity,
    pub drawing_sheet: DrawingSheet,
    pub opts: SchPlotOpts,
    pub sheet_list: Vec<usize>,
    pub earlier_sheet_lists: Vec<Vec<usize>>,
    pub label_text_boxes: BTreeMap<(usize, Kiid), Box2I>,
    pub intersheet_ref_boxes: BTreeMap<(usize, Kiid), Box2I>,
    pub parsed_symbols: BTreeMap<(usize, usize), Symbol>,
    pub errors: Vec<String>,
}

fn page_size_select(size: SchPageSize) -> PageSizeSelect {
    match size {
        SchPageSize::Auto => PageSizeSelect::Auto,
        SchPageSize::A4 => PageSizeSelect::A4,
        SchPageSize::A => PageSizeSelect::A,
    }
}

fn load_drawing_sheet(path: &Path) -> Result<DrawingSheet, String> {
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    DrawingSheet::parse(&text).map_err(|error| error.to_string())
}

pub(super) fn eeschema_defaults(settings_dir: Option<&Path>) -> (EeschemaDrawingDefaults, String) {
    let mut eeschema = new_eeschema_settings();
    let _ = eeschema.load_from_file(settings_dir);
    let values = &eeschema.values;
    let defaults = EeschemaDrawingDefaults {
        default_line_thickness: values.drawing_default_line_thickness,
        default_text_size: values.drawing_default_text_size,
        pin_symbol_size: values.drawing_pin_symbol_size,
        junction_size_choice: values.drawing_junction_size_choice,
        hop_over_size_choice: values.drawing_hop_over_size_choice,
    };
    (defaults, values.appearance_default_font.clone())
}

pub fn open_session(job: &ExportSchPlot) -> Result<SchPlotSession, SchPlotError> {
    let plot = &job.plot;
    let root_file = std::path::absolute(&plot.filename).unwrap_or_else(|_| PathBuf::from(&plot.filename));
    let project_file = root_file.with_extension("kicad_pro");
    let project = if project_file.exists() {
        Some(Project::open(&project_file).map_err(|error| SchPlotError::Project(error.to_string()))?)
    } else {
        None
    };
    let mut loaded = load_schematic(&root_file).map_err(SchPlotError::Load)?;
    if let Some(message) = refusal(&loaded.schematic.kicad11_unseen(), Output::SchematicPlot) {
        return Err(SchPlotError::Unread(message));
    }
    let mut parsed_symbols = loaded.parsed_symbols.take().unwrap_or_default();
    let list = remove_recursive_sheets(&mut loaded.schematic);
    loaded.hierarchy = loaded.hierarchy.iter().filter_map(|&entry| list.new_index[entry]).collect();
    for (screen, removed) in list.removed_items {
        parsed_symbols = parsed_symbols
            .into_iter()
            .map(|((at, item), symbol)| ((at, if at == screen && item > removed { item - 1 } else { item }), symbol))
            .collect();
    }
    let session = session_of(job, root_file, project, loaded, parsed_symbols);
    Ok(session)
}

pub fn session_of_loaded(loaded: LoadedSchematic, root_file: PathBuf, project: Option<Project>) -> SchPlotSession {
    session_of(&ExportSchPlot::new(SchPlotFormat::Svg), root_file, project, loaded, BTreeMap::new())
}

fn session_of(job: &ExportSchPlot, root_file: PathBuf, project: Option<Project>, loaded: LoadedSchematic, parsed_symbols: BTreeMap<(usize, usize), Symbol>) -> SchPlotSession {
    let connectivity = plot_connectivity(&loaded);
    let mut schematic = loaded.schematic;
    let sorted = loaded.hierarchy.iter().enumerate();
    schematic.hierarchy = sorted.map(|(index, &entry)| SheetPath { virtual_page_number: index + 1, ..schematic.hierarchy[entry].clone() }).collect();
    let drawing = project.as_ref().map_or_else(DrawingSettings::default, |project| DrawingSettings::from_project(|key| project.file.get(key).and_then(|value| value.as_f64())));
    let mut session = session_for(job, root_file, project, schematic, loaded.top_names);
    session.connectivity = connectivity;
    session.parsed_symbols = parsed_symbols;
    session.page_refs = session.recompute_intersheet_refs();
    session.autoplace_intersheet_refs(&drawing);
    session.label_text_boxes = session.first_label_text_boxes();
    session.intersheet_ref_boxes = session.first_intersheet_ref_boxes(&job.plot);
    session
}

pub fn screen_load_trees(
    file: &Path,
    schematic: &Schematic,
    top_level_names: Vec<String>,
    parsed_symbols: Option<&BTreeMap<(usize, usize), Symbol>>,
) -> (Vec<RTree<usize, i32, 3>>, Vec<String>) {
    let mut job = ExportSchPlot::new(SchPlotFormat::Svg);
    job.plot.filename = file.to_string_lossy().into_owned();
    let root_file = std::path::absolute(file).unwrap_or_else(|_| file.to_path_buf());
    let project_file = root_file.with_extension("kicad_pro");
    let project = if project_file.exists() { Project::open(&project_file).ok() } else { None };
    let files: Vec<(PathBuf, Kiid)> = schematic.top_levels.iter().map(|top| (schematic.screens[top.screen].file.clone(), top.uuid)).collect();
    let project_name = project.as_ref().map_or("", |project| project.name.as_str());
    let parsed_symbols = match parsed_symbols {
        Some(parsed_symbols) => parsed_symbols.clone(),
        None => load_top_level_sheets(&files, project_name).map_or_else(|_| BTreeMap::new(), |parsed| changed_symbols(SymbolsBefore::of(&parsed), schematic)),
    };
    crate::trace::mark("trees: parsed symbols");
    let mut session = session_for(&job, root_file, project, schematic.clone(), top_level_names);
    session.parsed_symbols = parsed_symbols;
    crate::trace::mark("trees: session");
    let trees = (0..schematic.screens.len())
        .into_par_iter()
        .map(|screen| {
            session.schematic.hierarchy.iter().position(|entry| entry.screen == screen).map_or_else(RTree::new, |sheet| {
                crate::sch::tree::ScreenTree::at_load(&session.context(sheet)).into_rtree()
            })
        })
        .collect();
    (trees, session.project.erc_markers.into_iter().map(|(_, _, serialized)| serialized).collect())
}

fn session_for(job: &ExportSchPlot, root_file: PathBuf, project: Option<Project>, schematic: Schematic, top_level_names: Vec<String>) -> SchPlotSession {
    let plot = &job.plot;
    let settings_dir = user_settings_dir();
    let (app_defaults, app_font) = eeschema_defaults(settings_dir.as_deref());
    let drawing = project.as_ref().map(|project| project.file.schematic_drawing()).unwrap_or_default();
    let mut settings = SchematicSettings::new(&app_defaults, &drawing);
    if let Some(project) = &project {
        let templates = crate::sch::field::template_field_names(project.file.get("schematic.drawing.field_names"));
        settings.template_field_names = templates.into_iter().map(|(name, _)| name).collect();
    }

    let mut text_vars: BTreeMap<String, String> = project.as_ref().map(|project| project.text_variables()).unwrap_or_default();
    for (name, value) in &job.base.var_overrides {
        text_vars.insert(name.clone(), value.clone());
    }
    let subpart = |key: &str| -> Option<u32> {
        project.as_ref().and_then(|project| project.file.get(&format!("schematic.{key}"))).and_then(|value| value.as_i64()).map(|v| v as u32)
    };
    let project_info = ProjectInfo {
        name: project.as_ref().map(|project| project.name.clone()).unwrap_or_default(),
        text_vars,
        root_file: root_file.clone(),
        subpart_id_separator: subpart("subpart_id_separator").unwrap_or(0),
        subpart_first_id: subpart("subpart_first_id").unwrap_or('A' as u32),
        top_level_names,
        erc_markers: exclusion_markers(&schematic, &ErcSettings::from_project(project.as_ref().map(|project| &project.file)).exclusions),
    };

    let variant = if !plot.variant.is_empty() { plot.variant.clone() } else { plot.variant_names.first().cloned().unwrap_or_default() };
    let mut schematic = schematic;
    if variant != "all" {
        schematic.variants.set_current_variant(&variant);
    }
    let variant = schematic.variants.get_current_variant().to_string();

    let mut manager = SettingsManager::new(settings_dir.clone().unwrap_or_default());
    manager.stock_colors_path = crate::project::env_vars::stock_data_dir().map(|dir| dir.join("colors"));
    manager.load_all_color_settings();
    let colors = manager.get_color_settings(&plot.theme).values.clone();
    let font = if plot.default_font.is_empty() { app_font } else { plot.default_font.clone() };
    let render = SchRenderSettings::new(&colors, &settings, &font, plot.min_pen_width);

    let mut errors = Vec::new();
    let mut drawing_sheet = None;
    let base_dir = root_file.parent().unwrap_or(Path::new("")).to_path_buf();
    let try_sheet = |name: &str, errors: &mut Vec<String>| -> Option<DrawingSheet> {
        if name.is_empty() {
            return Some(DrawingSheet::default_sheet());
        }
        let expanded = project.as_ref().map_or_else(|| name.to_string(), |project| project.environment.expand(name, true));
        let embedded = embedded_sheet_path(name, |embedded| schematic.embedded_files.0.get(embedded).map(|file| (file.data_hash.clone(), file.compressed_encoded_data.clone())));
        let path = match embedded {
            Some((_, path)) => path,
            None if Path::new(&expanded).is_absolute() => PathBuf::from(&expanded),
            None => base_dir.join(&expanded),
        };
        if !path.is_file() {
            return Some(DrawingSheet::default_sheet());
        }
        match load_drawing_sheet(&path) {
            Ok(sheet) => Some(sheet),
            Err(message) => {
                errors.push(format!("Error loading drawing sheet '{name}'.\n{message}"));
                None
            }
        }
    };
    if !plot.drawing_sheet.is_empty() {
        drawing_sheet = try_sheet(&plot.drawing_sheet, &mut errors);
    }
    if drawing_sheet.is_none() {
        let name = project.as_ref().map(|project| project.file.schematic_drawing_sheet_file()).unwrap_or_default();
        drawing_sheet = try_sheet(&name, &mut errors);
    }

    let default_net_class = default_net_class_style(&project.as_ref().map(|project| project.file.net_settings()).unwrap_or_default());

    let opts = SchPlotOpts {
        plot_all: plot.plot_all,
        plot_drawing_sheet: plot.plot_drawing_sheet,
        plot_pages: plot.plot_pages.clone(),
        black_and_white: plot.black_and_white,
        use_background_color: plot.use_background_color,
        page_size_select: page_size_select(plot.page_size_select),
        plot_hop_over: plot.show_hop_over,
        pdf_property_popups: plot.pdf_property_popups,
        pdf_hierarchical_links: plot.pdf_hierarchical_links,
        pdf_metadata: plot.pdf_metadata,
        theme: plot.theme.clone(),
        output_directory: String::new(),
        output_file: String::new(),
        variant,
        dxf_units: DxfUnits::Mm,
    };
    let earlier_sheet_lists = job.earlier_plots.iter().map(|earlier| sheet_list(&schematic, earlier)).collect();
    let sheet_list = sheet_list(&schematic, plot);
    SchPlotSession {
        schematic,
        sheet_list,
        earlier_sheet_lists,
        label_text_boxes: BTreeMap::new(),
        intersheet_ref_boxes: BTreeMap::new(),
        parsed_symbols: BTreeMap::new(),
        project: project_info,
        environment: project.map_or_else(Environment::from_process, |project| project.environment),
        page_refs: BTreeMap::new(),
        settings,
        render,
        connectivity: Connectivity { default_net_class, items: HashMap::new() },
        drawing_sheet: drawing_sheet.unwrap_or_else(DrawingSheet::default_sheet),
        opts,
        errors,
    }
}

fn unfiltered_sheets(schematic: &Schematic, plot: &SchPlotLevel) -> Vec<usize> {
    let pdf = plot.plot_format == SchPlotFormat::Pdf;
    let all = plot.plot_all || (pdf && !plot.plot_pages.is_empty());
    if !all {
        let current = KiidPath(vec![schematic.top_levels[0].uuid]);
        return schematic.hierarchy.iter().position(|sheet| sheet.path == current).into_iter().collect();
    }
    let mut list: Vec<usize> = (0..schematic.hierarchy.len()).collect();
    if pdf {
        crate::geom::stl_sort::sort_by(&mut list, |&a, &b| compare_hierarchical(schematic, a, b).is_lt());
    }
    list
}

fn sheet_list(schematic: &Schematic, plot: &SchPlotLevel) -> Vec<usize> {
    let mut list = unfiltered_sheets(schematic, plot);
    if !plot.plot_pages.is_empty() {
        list.retain(|&index| plot.plot_pages.contains(&schematic.hierarchy[index].page_number));
    }
    list
}

fn compare_hierarchical(schematic: &Schematic, a: usize, b: usize) -> std::cmp::Ordering {
    let (sheet_a, sheet_b) = (&schematic.hierarchy[a], &schematic.hierarchy[b]);
    let (path_a, path_b) = (&sheet_a.path.0, &sheet_b.path.0);
    let common = path_a.iter().zip(path_b).take_while(|(x, y)| x == y).count();
    if common == path_a.len().min(path_b.len()) {
        return path_a.len().cmp(&path_b.len());
    }
    let page = |path: &[crate::kiid::Kiid]| {
        schematic.hierarchy.iter().find(|sheet| sheet.path.0 == path).map(|sheet| sheet.page_number.clone()).unwrap_or_default()
    };
    compare_page_num(&page(&path_a[..=common]), &page(&path_b[..=common]))
        .then(sheet_a.virtual_page_number.cmp(&sheet_b.virtual_page_number))
}

pub(super) fn screen_page(screen: &Screen) -> ds::PageInfo {
    let page = &screen.page;
    let page_type = PageSizeType::from_name(page.kind.name()).unwrap_or(PageSizeType::A4);
    if page_type == PageSizeType::User {
        ds::PageInfo { page_type, width_mils: page.width_mils, height_mils: page.height_mils, portrait: page.portrait }
    } else {
        ds::PageInfo::standard(page_type, page.portrait)
    }
}

fn title_block(screen: &Screen) -> ds::TitleBlock {
    let block = &screen.title_block;
    ds::TitleBlock {
        title: block.title.clone(),
        date: block.date.clone(),
        revision: block.revision.clone(),
        company: block.company.clone(),
        comments: block.comments.clone(),
    }
}

fn page_settings(page: &ds::PageInfo) -> PageSettings {
    PageSettings { size_mils: V2D { x: page.width_mils, y: page.height_mils }, type_name: page.type_as_string().to_string(), portrait: page.portrait }
}

impl SchPlotSession {
    pub(crate) fn context(&self, sheet_index: usize) -> PlotContext<'_> {
        PlotContext {
            schematic: &self.schematic,
            sheet_index,
            settings: &self.settings,
            render: &self.render,
            connectivity: &self.connectivity,
            page_refs: &self.page_refs,
            opts: &self.opts,
            project: &self.project,
            sheet_list: &self.sheet_list,
            earlier_sheet_lists: &self.earlier_sheet_lists,
            label_text_boxes: &self.label_text_boxes,
            intersheet_ref_boxes: &self.intersheet_ref_boxes,
            virtual_page_override: None,
            parsed_symbols: &self.parsed_symbols,
        }
    }

    fn first_label_text_boxes(&self) -> BTreeMap<(usize, Kiid), Box2I> {
        let mut boxes = BTreeMap::new();
        for &sheet in &self.sheet_list {
            let ctx = self.context(sheet);
            for item in &ctx.screen().items {
                if let SchItem::Label(label) = item {
                    boxes.entry((ctx.sheet().screen, label.uuid)).or_insert_with(|| label_text_box(label, &label_shown_text(label, &ctx), &ctx));
                }
            }
        }
        boxes
    }

    fn first_intersheet_ref_boxes(&self, plot: &SchPlotLevel) -> BTreeMap<(usize, Kiid), Box2I> {
        let mut boxes = BTreeMap::new();
        if plot.plot_format != SchPlotFormat::Pdf || (!plot.plot_all && plot.plot_pages.is_empty()) {
            return boxes;
        }
        let all = (!plot.plot_pages.is_empty()).then(|| unfiltered_sheets(&self.schematic, plot));
        for (index, &sheet) in all.as_ref().unwrap_or(&self.sheet_list).iter().enumerate() {
            if all.is_some() && !self.sheet_list.contains(&sheet) {
                continue;
            }
            let ctx = PlotContext { virtual_page_override: Some(index + 1), ..self.context(sheet) };
            for item in &ctx.screen().items {
                if let SchItem::Label(label) = item
                    && label.kind == LabelKind::Global
                    && let Some(field) = label.fields.iter().find(|field| field.id == FieldId::IntersheetRefs)
                {
                    boxes.entry((ctx.sheet().screen, label.uuid)).or_insert_with(|| {
                        let shown = ctx.field_shown_text(field, FieldOwner::Label(label), true, 0);
                        super::field::field_bounding_box(field, &shown, FieldOwner::Label(label), &ctx)
                    });
                }
            }
        }
        boxes
    }

    fn recompute_intersheet_refs(&self) -> BTreeMap<String, BTreeSet<usize>> {
        let mut page_refs: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
        for sheet in 0..self.schematic.hierarchy.len() {
            let ctx = self.context(sheet);
            for item in &ctx.screen().items {
                if let SchItem::Label(label) = item
                    && label.kind == LabelKind::Global
                {
                    page_refs.entry(label_shown_text(label, &ctx)).or_default().insert(ctx.sheet().virtual_page_number);
                }
            }
        }
        page_refs
    }

    fn autoplace_intersheet_refs(&mut self, drawing: &DrawingSettings) {
        if !self.settings.intersheet_refs_show {
            return;
        }
        let root = self.schematic.top_levels[0].screen;
        let Some(sheet) = self.schematic.hierarchy.iter().position(|sheet| sheet.screen == root) else { return };
        let ctx = self.context(sheet);
        let unplaced: Vec<(usize, String)> = ctx
            .screen()
            .items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| match item {
                SchItem::Label(label) if label.kind == LabelKind::Global && matches!(&label.fields[..], [field] if field.text.pos == label.text.pos) => {
                    Some((index, label_shown_text(label, &ctx)))
                }
                _ => None,
            })
            .collect();
        for (index, shown) in unplaced {
            if let SchItem::Label(label) = &mut self.schematic.screens[root].screen.items[index] {
                label_autoplace_fields(label, &shown, drawing);
            }
        }
    }

    fn uri_resolver(&self) -> Box<dyn Fn(&str) -> String> {
        let project = self.project.clone();
        let environment = self.environment.clone();
        Box::new(move |uri| {
            let resolver = |token: &mut String| project_var(&project, token);
            let uri = expand_text_vars(uri, Some(&resolver), ExpandFlags { for_uri: true, ..ExpandFlags::default() }, 0);
            environment.expand(&uri, false)
        })
    }

    pub fn plot_sheets(&self) -> Vec<usize> {
        self.sheet_list.clone()
    }

    pub fn unique_file_name(&self, sheet_index: usize) -> String {
        self.file_name_with_sheets(sheet_index, str::to_string)
    }

    fn written_file_name(&self, sheet_index: usize) -> String {
        // Forced by Windows: ':' in a file name opens an alternate data stream, and the plot is not seen.
        self.file_name_with_sheets(sheet_index, |name| if cfg!(windows) { replace_illegal_file_name_chars(name, '_') } else { name.to_string() })
    }

    fn file_name_with_sheets(&self, sheet_index: usize, sheet_name: impl Fn(&str) -> String) -> String {
        let ctx = self.context(sheet_index);
        let path = &ctx.sheet().path.0;
        let top = ctx.prefix_entry(1).map_or(ctx.sheet().screen, |entry| entry.screen);
        let mut name = self.schematic.screens[top].file.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        for len in 2..=path.len() {
            if let Some(sheet) = ctx.prefix_sheet(len) {
                name.push('-');
                name.push_str(&sheet_name(sheet.name()));
            }
        }
        name.replace(['/', '\\'], "_")
    }

    fn plot_sheet_frame(&self, plotter: &mut dyn Plotter, ctx: &PlotContext, page: &ds::PageInfo) {
        let screen = ctx.screen();
        let sheet = ctx.sheet();
        let mut context = SheetContext::schematic();
        context.default_pen_width = self.render.default_pen_width();
        context.page_number = sheet.page_number.clone();
        context.sheet_count = self.schematic.hierarchy.len() as i32;
        context.file_name = self.schematic.screens[sheet.screen].file.to_string_lossy().into_owned();
        context.sheet_name = ctx.sheet_name(sheet.path.0.len());
        context.sheet_path = ctx.path_human_readable();
        context.variant_name = self.opts.variant.clone();
        context.is_first_page = sheet.virtual_page_number == 1;
        context.project = ProjectVars {
            name: self.project.name.clone(),
            text_vars: self.project.text_vars.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
            ..ProjectVars::default()
        };
        context.clock = Clock::now();
        context.kicad_version = Some(KICAD_VERSION.to_string());
        let items = build_draw_items(&self.drawing_sheet, page, &title_block(screen), &context);
        let color = self.render.layer_color(LAYER_SCHEMATIC_DRAWINGSHEET);
        let color = if plotter.color_mode() { color } else { Color4d::BLACK };
        plot_drawing_sheet(plotter, &self.drawing_sheet, &items, &color);
    }

    fn plot_page(&self, actual_page: &ds::PageInfo) -> (ds::PageInfo, f64) {
        let plot_page = match self.opts.page_size_select {
            PageSizeSelect::Auto => *actual_page,
            PageSizeSelect::A4 => ds::PageInfo::standard(PageSizeType::A4, actual_page.portrait),
            PageSizeSelect::A => ds::PageInfo::standard(PageSizeType::A, actual_page.portrait),
        };
        let scale = (plot_page.width_mils / actual_page.width_mils).min(plot_page.height_mils / actual_page.height_mils);
        (plot_page, scale)
    }

    fn plot_sheet_content(&self, plotter: &mut dyn Plotter, ctx: &PlotContext, actual_page: &ds::PageInfo) {
        if self.opts.use_background_color && plotter.color_mode() {
            plotter.set_color(&self.render.layer_color(LAYER_SCHEMATIC_BACKGROUND));
            let end = V2::new((actual_page.width_mils * IU_PER_MILS) as i32, (actual_page.height_mils * IU_PER_MILS) as i32);
            plotter.rect(V2::ZERO, end, FillT::FilledShape, 1, 0);
        }
        if self.opts.plot_drawing_sheet {
            self.plot_sheet_frame(plotter, ctx, actual_page);
        }
        plot_screen(plotter, ctx);
        plotter.end_plot();
    }

    fn svg_plotter(&self, ctx: &PlotContext, file: &Path) -> SvgPlotter {
        let actual_page = screen_page(ctx.screen());
        let (plot_page, scale) = self.plot_page(&actual_page);
        let mut plotter = SvgPlotter::new();
        plotter.set_render_settings(self.render.base.clone());
        plotter.set_page_settings(page_settings(&plot_page));
        plotter.set_color_mode(!self.opts.black_and_white);
        plotter.set_viewport(V2::ZERO, IU_PER_MILS / 10.0, scale, false);
        plotter.base.creator = "Eeschema-SVG".to_string();
        plotter.base.filename = file.to_string_lossy().into_owned();
        let clock = Clock::now();
        plotter.date = format!("{}T{}", clock.date, clock.time_locale);
        plotter.start_plot(&ctx.sheet().page_number);
        plotter
    }

    pub fn plot_one_sheet_svg(&self, sheet_index: usize, file: &Path) -> Vec<u8> {
        let ctx = self.context(sheet_index);
        let mut plotter = self.svg_plotter(&ctx, file);
        self.plot_sheet_content(&mut plotter, &ctx, &screen_page(ctx.screen()));
        std::mem::take(&mut plotter.base.out)
    }

    pub fn svg_item_passes(&self, sheet_index: usize) -> (PlotOrder, Vec<[String; 2]>) {
        let ctx = self.context(sheet_index);
        let mut plotter = self.svg_plotter(&ctx, Path::new(""));
        let passes = ctx
            .screen()
            .items
            .iter()
            .map(|item| {
                [true, false].map(|background| {
                    let start = plotter.base.out.len();
                    plot_screen_item(&mut plotter, item, background, &ctx);
                    String::from_utf8_lossy(&plotter.base.out[start..]).into_owned()
                })
            })
            .collect();
        (plot_order(&ctx, &crate::sch::tree::ScreenTree::at_plot(&ctx)), passes)
    }

    pub fn plot_one_sheet_ps(&self, sheet_index: usize, file: &Path) -> Vec<u8> {
        let ctx = self.context(sheet_index);
        let actual_page = screen_page(ctx.screen());
        let (_, scale) = self.plot_page(&actual_page);
        let mut plotter = PsPlotter::new();
        plotter.set_render_settings(self.render.base.clone());
        plotter.set_page_settings(page_settings(&actual_page));
        plotter.set_color_mode(!self.opts.black_and_white);
        plotter.set_viewport(V2::ZERO, IU_PER_MILS / 10.0, scale, false);
        plotter.base.creator = "Eeschema-PS".to_string();
        plotter.base.filename = file.to_string_lossy().into_owned();
        plotter.creation_date = ctime(unix_seconds());
        plotter.start_plot(&ctx.sheet().page_number);
        self.plot_sheet_content(&mut plotter, &ctx, &actual_page);
        std::mem::take(&mut plotter.base.out)
    }
}

impl SchPlotSession {
    pub fn plot_one_sheet_dxf(&self, sheet_index: usize, file: &Path) -> Vec<u8> {
        let ctx = self.context(sheet_index);
        let page = screen_page(ctx.screen());
        let mut plotter = DxfPlotter::new();
        plotter.set_units(self.opts.dxf_units);
        plotter.set_render_settings(self.render.base.clone());
        plotter.set_page_settings(page_settings(&page));
        plotter.set_color_mode(!self.opts.black_and_white);
        plotter.set_viewport(V2::ZERO, IU_PER_MILS / 10.0, 1.0, false);
        plotter.base.creator = "Eeschema-DXF".to_string();
        plotter.base.filename = file.to_string_lossy().into_owned();
        plotter.start_plot(&ctx.sheet().page_number);
        if self.opts.plot_drawing_sheet {
            self.plot_sheet_frame(&mut plotter, &ctx, &page);
        }
        plot_screen(&mut plotter, &ctx);
        plotter.end_plot();
        std::mem::take(&mut plotter.base.out)
    }
}

pub(super) type PdfPageOrder = (crate::sch::tree::ScreenTree, PlotOrder);

fn sheet_shown_name(ctx: &PlotContext, len: usize) -> String {
    match ctx.prefix_sheet(len) {
        Some(sheet) => sheet
            .fields
            .iter()
            .find(|field| field.id == FieldId::SheetName)
            .map(|field| ctx.field_shown_text(field, FieldOwner::Sheet(sheet), false, 0))
            .unwrap_or_default(),
        None => ctx.sheet_name(len),
    }
}

impl SchPlotSession {
    pub(super) fn setup_plot_page_pdf(&self, plotter: &mut PdfPlotter, actual_page: &ds::PageInfo) {
        let (plot_page, scale) = self.plot_page(actual_page);
        plotter.set_page_settings(page_settings(&plot_page));
        plotter.set_viewport(V2::ZERO, IU_PER_MILS / 10.0, scale, false);
    }

    pub(super) fn new_pdf_page_plotter(&self) -> PdfPlotter {
        let mut plotter = PdfPlotter::new();
        plotter.set_render_settings(self.render.base.clone());
        plotter.set_color_mode(!self.opts.black_and_white);
        plotter
    }

    fn plot_pdf_page_frame(&self, plotter: &mut PdfPlotter, ctx: &PlotContext, actual_page: &ds::PageInfo) {
        if self.opts.use_background_color && plotter.color_mode() {
            plotter.set_color(&self.render.layer_color(LAYER_SCHEMATIC_BACKGROUND));
            let end = V2::new((actual_page.width_mils * IU_PER_MILS) as i32, (actual_page.height_mils * IU_PER_MILS) as i32);
            plotter.rect(V2::ZERO, end, FillT::FilledShape, 1, 0);
        }
        if self.opts.plot_drawing_sheet {
            self.plot_sheet_frame(plotter, ctx, actual_page);
        }
    }

    pub(super) fn pdf_page_order(&self, index: usize) -> PdfPageOrder {
        let ctx = self.context(index);
        let tree = crate::sch::tree::ScreenTree::at_plot(&ctx);
        let order = plot_order(&ctx, &tree);
        (tree, order)
    }

    fn every_page_needs_the_document(&self) -> bool {
        let on_every_page = |item: &DsItem| matches!(item.kind, DsItemKind::Bitmap(_)) && item.page_option != PageOption::FirstPageOnly;
        (self.opts.plot_drawing_sheet && self.drawing_sheet.items.iter().any(on_every_page))
            || crate::font::get_font(self.render.default_font(), false, false, &[]).is_outline()
    }

    pub(super) fn detached_pdf_page(&self, index: usize, order: &PdfPageOrder) -> Option<DetachedPage> {
        let ctx = self.context(index);
        let actual_page = screen_page(ctx.screen());
        let mut plotter = self.new_pdf_page_plotter();
        self.setup_plot_page_pdf(&mut plotter, &actual_page);
        plotter.begin_detached_page();
        self.plot_pdf_page_frame(&mut plotter, &ctx, &actual_page);
        plotter.leave_detached_gap((!order.1.bitmaps.is_empty()).then(|| ctx.render.default_pen_width()));
        plot_screen_after_bitmaps(&mut plotter, &ctx, &order.0, &order.1);
        plotter.into_detached_page()
    }

    pub fn plot_pdf(&self, file: &Path) -> Vec<u8> {
        self.plot_pdf_pages(file, !self.every_page_needs_the_document())
    }

    pub(super) fn plot_pdf_pages(&self, file: &Path, in_workers: bool) -> Vec<u8> {
        let mut plotter = self.new_pdf_page_plotter();
        plotter.base.creator = "Eeschema-PDF".to_string();
        plotter.base.filename = file.to_string_lossy().into_owned();
        let root_screen = &self.schematic.screens[self.schematic.top_levels[0].screen].screen;
        plotter.base.title = self.context(0).expand_project_text(&root_screen.title_block.title);
        plotter.creation_date = pdf_date(unix_seconds());
        plotter.resolve_uri = self.uri_resolver();
        let sheets = self.plot_sheets();
        let orders: Vec<PdfPageOrder> = sheets.par_iter().map(|&index| self.pdf_page_order(index)).collect();
        let window = 2 * rayon::current_num_threads();
        let mut detached = Vec::new().into_iter();
        for (i, &index) in sheets.iter().enumerate() {
            if in_workers && i % window == 0 {
                let pages: Vec<Option<DetachedPage>> = (i..sheets.len().min(i + window))
                    .into_par_iter()
                    .map(|page| self.detached_pdf_page(sheets[page], &orders[page]))
                    .collect();
                detached = pages.into_iter();
            }
            let ctx = self.context(index);
            let len = ctx.sheet().path.0.len();
            let sheet_name = sheet_shown_name(&ctx, len);
            if self.opts.pdf_metadata {
                if let Some(author) = ctx.schematic_text_var("AUTHOR") {
                    plotter.base.author = author;
                }
                if let Some(subject) = ctx.schematic_text_var("SUBJECT") {
                    plotter.base.subject = subject;
                }
            }
            let actual_page = screen_page(ctx.screen());
            if i == 0 {
                self.setup_plot_page_pdf(&mut plotter, &actual_page);
                plotter.start_plot_named(&ctx.sheet().page_number, &sheet_name);
            } else {
                plotter.close_page();
                self.setup_plot_page_pdf(&mut plotter, &actual_page);
                let parent_len = if len > 1 { len - 1 } else { len };
                let parent_number = ctx.prefix_entry(parent_len).map(|entry| entry.page_number.clone()).unwrap_or_default();
                plotter.start_page(&ctx.sheet().page_number, &sheet_name, &parent_number, &sheet_shown_name(&ctx, parent_len));
            }
            let placed = detached
                .next()
                .flatten()
                .is_some_and(|page| plotter.place_detached_page(page, |plotter| plot_screen_bitmaps(plotter, &ctx, &orders[i].1)));
            if !placed {
                self.plot_pdf_page_frame(&mut plotter, &ctx, &actual_page);
                plot_screen_in_order(&mut plotter, &ctx, &orders[i].0, &orders[i].1);
            }
        }
        plotter.end_plot();
        std::mem::take(&mut plotter.output)
    }
}

fn pdf_date(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let second_of_day = seconds.rem_euclid(86_400);
    let (year, month, day) = crate::drawing_sheet::civil_from_days(days);
    format!("D:{year:04}:{month:02}:{day:02}:{:02}:{:02}:{:02}", second_of_day / 3600, second_of_day / 60 % 60, second_of_day % 60)
}

fn unix_seconds() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs() as i64)
}

pub fn run_export(job: &ExportSchPlot) -> Result<(Vec<String>, Vec<String>), SchPlotError> {
    run_export_in(job, DxfUnits::Mm)
}

pub fn run_export_in(job: &ExportSchPlot, dxf_units: DxfUnits) -> Result<(Vec<String>, Vec<String>), SchPlotError> {
    let mut session = open_session(job)?;
    session.opts.dxf_units = dxf_units;
    if job.plot.plot_format == SchPlotFormat::Pdf {
        let mut base = job.base.clone();
        if base.output_path.is_empty() {
            base.output_path = session.project.root_file.with_extension("pdf").file_name().unwrap_or_default().to_string_lossy().into_owned();
        }
        let out_path = base.full_output_path();
        let file = std::path::absolute(&out_path).unwrap_or_else(|_| PathBuf::from(&out_path));
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).map_err(|error| SchPlotError::Write { file: parent.to_path_buf(), error })?;
        }
        let data = session.plot_pdf(&file);
        crate::atomic_file::write(&file, &data).map_err(|error| SchPlotError::Write { file: file.clone(), error })?;
        return Ok((vec![native(Path::new(&out_path))], session.errors));
    }
    let (extension, plot_one): (&str, fn(&SchPlotSession, usize, &Path) -> Vec<u8>) = match job.plot.plot_format {
        SchPlotFormat::Svg => ("svg", SchPlotSession::plot_one_sheet_svg),
        SchPlotFormat::Post => ("ps", SchPlotSession::plot_one_sheet_ps),
        SchPlotFormat::Dxf => {
            session.render.base.default_pen_width = 0;
            ("dxf", SchPlotSession::plot_one_sheet_dxf)
        }
        _ => return Err(SchPlotError::Project(format!("{:?} plotting is not ported yet", job.plot.plot_format))),
    };
    let out_path = job.base.full_output_path();
    let output_dir = if out_path.is_empty() {
        std::env::current_dir().unwrap_or_default()
    } else {
        std::path::absolute(&out_path).unwrap_or_else(|_| PathBuf::from(&out_path))
    };
    std::fs::create_dir_all(&output_dir).map_err(|error| SchPlotError::Write { file: output_dir.clone(), error })?;
    let mut plotted = Vec::new();
    let sheets = session.plot_sheets();
    for chunk in sheets.chunks(2 * rayon::current_num_threads()) {
        let outputs: Vec<(PathBuf, Vec<u8>)> = chunk
            .par_iter()
            .map(|&index| {
                let path = |name: String| output_dir.join(format!("{}.{extension}", if name.is_empty() { "Schematic" } else { &name }));
                let data = plot_one(&session, index, &path(session.unique_file_name(index)));
                (path(session.written_file_name(index)), data)
            })
            .collect();
        for (file, data) in outputs {
            crate::richio::write_text(&file, &data).map_err(|error| SchPlotError::Write { file: file.clone(), error })?;
            plotted.push(native(&file));
        }
    }
    Ok((plotted, session.errors))
}
