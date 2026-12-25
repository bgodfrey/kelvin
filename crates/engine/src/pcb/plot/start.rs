// Port of KiCad 10.0.8 pcbnew/plot_board_layers.cpp (initializePlotter, plotPdfBackground, StartPlotBoard,
// setupPlotterNewPDFPage).

use std::path::Path;

use crate::drawing_sheet::PageInfo;
use crate::drawing_sheet::{build_draw_items, Clock, PageSizeType, ProjectVars, SheetContext};
use crate::font::strings::{expand_text_vars, ExpandFlags};
use crate::project::env_vars::Environment;
use crate::project::project_file::ProjectFile;
use crate::geom::{V2, V2D};
use crate::pcb::export::{DateTime, BUILD_VERSION};
use crate::pcb::layer::PcbLayerId;
use crate::geom::box2::Box2I;
use crate::pcb::footprint_bbox::compute_bounding_box;
use crate::pcb::units::{ki_round, mm_to_iu, IU_PER_MILS};
use crate::plot::dxf::{DxfPlotter, DxfUnits};
use crate::plot::gerber::GerberPlotter;
use crate::plot::pdf::PdfPlotter;
use crate::plot::drawing_sheet::plot_drawing_sheet;
use crate::plot::plotter::{FillT, PageSettings, Plotter};
use crate::plot::ps::{ctime, PsPlotter};
use crate::plot::render_settings::RenderSettings;
use crate::plot::svg::SvgPlotter;
use crate::plot::PlotFormat;
use crate::settings::color4d::Color4d;
use crate::settings::layer_ids::{LAYER_DRAWINGSHEET, LAYER_PCB_BACKGROUND};

use super::brditems::{AnyPlotter, BoardPlotter};
use super::layers::PlotBoard;
use super::params::{DxfOutlineMode, PlotParams};
use super::pcbplot::add_gerber_x2_attribute;

pub(super) const KICAD_VERSION: &str = "10.0.8";

pub fn gerber_plotter(date: &DateTime) -> GerberPlotter {
    let mut plotter = GerberPlotter::default();
    plotter.build_version = BUILD_VERSION.to_string();
    plotter.creation_date = date.date_time();
    plotter
}

fn fill_negative_knockout(plotter: &mut dyn Plotter, bbox: &Box2I) {
    let margin = mm_to_iu(5.0);
    plotter.set_negative(true);
    plotter.set_color(&Color4d::WHITE);
    let mut area = *bbox;
    area.inflate_by(margin);
    plotter.rect(area.origin(), area.end(), FillT::FilledShape, 0, 0);
    plotter.set_color(&Color4d::BLACK);
}

fn initialize_plotter(plotter: &mut BoardPlotter, ctx: &PlotBoard, opts: &PlotParams) {
    let page_a4 = PageInfo::standard(PageSizeType::A4, false);
    let page_info = &ctx.board.page;
    let size_iu = |page: &PageInfo| V2D::new(IU_PER_MILS * page.width_mils, IU_PER_MILS * page.height_mils).to_v2();
    let page_size_iu = size_iu(page_info);
    let (sheet_info, paper_size_iu, paperscale, autocenter) = if opts.a4_output {
        let paper_size_iu = size_iu(&page_a4);
        (&page_a4, paper_size_iu, f64::from(paper_size_iu.x) / f64::from(page_size_iu.x), true)
    } else {
        (page_info, page_size_iu, 1.0, opts.scale != 1.0 || opts.auto_scale)
    };
    let (compound_scale, offset) = if autocenter {
        let bbox = compute_bounding_box(ctx.board, ctx.visibility, false, false);
        let board_center = bbox.centre();
        let board_size = bbox.size();
        let compound_scale = if opts.auto_scale && board_size.x > 0 && board_size.y > 0 {
            let xscale = (f64::from(paper_size_iu.x) * 0.8) / board_size.x as f64;
            let yscale = (f64::from(paper_size_iu.y) * 0.8) / board_size.y as f64;
            xscale.min(yscale) * paperscale
        } else {
            opts.scale * paperscale
        };
        let offset = V2::new(
            ki_round(f64::from(board_center.x) - (f64::from(paper_size_iu.x) / 2.0) / compound_scale),
            ki_round(f64::from(board_center.y) - (f64::from(paper_size_iu.y) / 2.0) / compound_scale),
        );
        (compound_scale, offset)
    } else {
        (opts.scale * paperscale, if opts.use_aux_origin { ctx.board.design.aux_origin } else { V2::default() })
    };
    let p = plotter.p();
    p.set_page_settings(PageSettings {
        size_mils: V2D { x: sheet_info.width_mils, y: sheet_info.height_mils },
        type_name: sheet_info.type_as_string().to_string(),
        portrait: sheet_info.portrait,
    });
    p.set_viewport(offset, IU_PER_MILS / 10.0, compound_scale, opts.mirror);
    p.set_gerber_coordinates_format(opts.gerber_precision, false);
    p.set_svg_coordinates_format(opts.svg_precision as usize);
    p.set_creator("PCBNEW");
    p.set_color_mode(!opts.black_and_white);
    p.set_text_mode(opts.text_mode);
}

pub struct PlotPage<'s> {
    pub sheet_name: &'s str,
    pub sheet_path: &'s str,
    pub page_name: &'s str,
    pub page_number: &'s str,
    pub page_count: i32,
}

fn plot_board_drawing_sheet(plotter: &mut dyn Plotter, ctx: &PlotBoard, page: &PlotPage) {
    let board = ctx.board;
    let mut context = SheetContext::board();
    context.default_pen_width = plotter.render_settings().default_pen_width;
    context.page_number = page.page_number.to_string();
    context.sheet_count = page.page_count;
    context.file_name = ctx.board_path.to_string_lossy().into_owned();
    context.sheet_name = page.sheet_name.to_string();
    context.sheet_path = page.sheet_path.to_string();
    context.sheet_layer = plotter.render_settings().layer_name.clone();
    context.is_first_page = true;
    context.properties = board.properties.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    context.variant_name = ctx.variant.to_string();
    context.variant_description = board.variants.iter().find(|v| v.name == ctx.variant).map(|v| v.description.clone()).unwrap_or_default();
    context.project = ProjectVars {
        name: ctx.board_path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
        text_vars: ctx.project.map(|p| p.text_variables().into_iter().collect()).unwrap_or_default(),
        ..ProjectVars::default()
    };
    context.clock = Clock::now();
    context.kicad_version = ctx.kicad_version.map(str::to_string);
    let page_info = if board.page.is_custom() { board.page } else { PageInfo::standard(board.page.page_type, board.page.portrait) };
    let items = build_draw_items(ctx.drawing_sheet, &page_info, &board.title_block, &context);
    let color = plotter.render_settings().layer_colors.get(&LAYER_DRAWINGSHEET).cloned().unwrap_or(Color4d::UNSPECIFIED);
    plot_drawing_sheet(plotter, ctx.drawing_sheet, &items, &color);
}

pub fn plot_pdf_background(plotter: &mut dyn Plotter, opts: &PlotParams) {
    let base = plotter.base();
    let plot_offset = base.plot_offset;
    let page_size_iu = V2D::new(IU_PER_MILS * base.page_info.size_mils.x, IU_PER_MILS * base.page_info.size_mils.y).to_v2();
    if base.color_mode && opts.pdf_background_color != Color4d::UNSPECIFIED {
        plotter.set_color(&opts.pdf_background_color);
        plotter.rect(plot_offset, plot_offset + page_size_iu, FillT::FilledShape, 1, 0);
    }
}

pub fn setup_plotter_new_pdf_page(plotter: &mut BoardPlotter, ctx: &PlotBoard, opts: &mut PlotParams, layer_name: &str, page: &PlotPage) {
    plot_pdf_background(plotter.p(), opts);
    plotter.p().base_mut().render_settings.layer_name = layer_name.to_string();
    if opts.plot_drawing_sheet {
        let (old_mirror, old_auto_scale, old_scale) = (opts.mirror, opts.auto_scale, opts.scale);
        let revert_ops = old_mirror || old_auto_scale || old_scale != 1.0;
        if revert_ops {
            opts.mirror = false;
            opts.scale = 1.0;
            opts.auto_scale = false;
            initialize_plotter(plotter, ctx, opts);
        }
        plot_board_drawing_sheet(plotter.p(), ctx, page);
        if revert_ops {
            opts.mirror = old_mirror;
            opts.scale = old_scale;
            opts.auto_scale = old_auto_scale;
            initialize_plotter(plotter, ctx, opts);
        }
    }
}

fn unix_seconds() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs() as i64)
}

pub fn new_plotter(format: PlotFormat, date: &DateTime) -> Option<AnyPlotter> {
    Some(match format {
        PlotFormat::Dxf => AnyPlotter::Dxf(DxfPlotter::new()),
        PlotFormat::Post => {
            let mut ps = PsPlotter::new();
            ps.creation_date = ctime(unix_seconds());
            AnyPlotter::Ps(ps)
        }
        PlotFormat::Pdf => {
            let mut pdf = PdfPlotter::new();
            pdf.creation_date = format!("D:{:04}:{:02}:{:02}:{:02}:{:02}:{:02}", date.year, date.month, date.day, date.hour, date.minute, date.second);
            AnyPlotter::Pdf(pdf)
        }
        PlotFormat::Gerber => AnyPlotter::Gerber(gerber_plotter(date)),
        PlotFormat::Svg => {
            let mut svg = SvgPlotter::new();
            svg.date = date.iso8601();
            AnyPlotter::Svg(svg)
        }
        PlotFormat::Hpgl => return None,
    })
}

pub fn board_uri_resolver(project: Option<&ProjectFile>, board_path: &Path) -> Box<dyn Fn(&str) -> String> {
    let mut environment = Environment::from_process();
    if let Some(folder) = board_path.parent() {
        environment.set("KIPRJMOD", &folder.to_string_lossy());
    }
    let name = board_path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    let text_vars = project.map(ProjectFile::text_variables).unwrap_or_default();
    Box::new(move |uri| {
        let resolver = |token: &mut String| {
            let value = if token == "PROJECTNAME" { Some(&name) } else { text_vars.get(token.as_str()) };
            value.map(|value| token.clone_from(value)).is_some()
        };
        let uri = expand_text_vars(uri, Some(&resolver), ExpandFlags { for_uri: true, ..ExpandFlags::default() }, 0);
        environment.expand(&uri, false)
    })
}

pub fn start_plot_board(
    ctx: &PlotBoard,
    opts: &PlotParams,
    layer: PcbLayerId,
    layer_name: &str,
    full_file_name: &Path,
    page: &PlotPage,
    date: &DateTime,
) -> Option<BoardPlotter> {
    let mut any = new_plotter(opts.plot_format(), date)?;
    match &mut any {
        AnyPlotter::Dxf(dxf) => {
            dxf.set_units(if opts.dxf_units_inch { DxfUnits::Inch } else { DxfUnits::Mm });
            dxf.layers_to_export = opts.layers_to_export.iter().map(|(layer, name)| (layer.0, name.clone())).collect();
            dxf.set_sketch(opts.dxf_plot_mode == DxfOutlineMode::Sketch);
        }
        AnyPlotter::Ps(ps) => {
            ps.plot_scale_adj_x = opts.fine_scale_adjust_x;
            ps.plot_scale_adj_y = opts.fine_scale_adjust_y;
        }
        AnyPlotter::Pdf(pdf) => pdf.resolve_uri = board_uri_resolver(ctx.project, ctx.board_path),
        AnyPlotter::Gerber(_) | AnyPlotter::Svg(_) => {}
    }
    let mut plotter = BoardPlotter::new(any);
    let mut render_settings = RenderSettings::default();
    render_settings.layer_colors = opts.colors.colors.iter().map(|(&layer, color)| (layer, color.clone())).collect();
    render_settings.default_pen_width = mm_to_iu(0.0212);
    render_settings.background_color = render_settings.layer_color(LAYER_PCB_BACKGROUND);
    render_settings.layer_name = layer_name.to_string();
    render_settings.dash_length_ratio = opts.dashed_line_dash_ratio;
    render_settings.gap_length_ratio = opts.dashed_line_gap_ratio;
    plotter.p().set_render_settings(render_settings);
    let mut plot_opts = opts.clone();
    if plot_opts.plot_drawing_sheet {
        plot_opts.mirror = false;
        plot_opts.scale = 1.0;
        plot_opts.auto_scale = false;
    }
    initialize_plotter(&mut plotter, ctx, &plot_opts);
    plotter.p().open_file(&full_file_name.to_string_lossy());
    if let Some(gerber) = plotter.gerber() {
        let use_x2_mode = plot_opts.use_gerber_x2_format;
        gerber.disable_apert_macros = plot_opts.gerber_disable_apert_macros;
        gerber.use_x2_format = use_x2_mode;
        gerber.use_net_attributes = plot_opts.include_gerber_netlist_info;
        add_gerber_x2_attribute(gerber, ctx.board, ctx.board_path, layer, !use_x2_mode, date);
    }
    match &mut plotter.plotter {
        AnyPlotter::Pdf(pdf) => {
            pdf.start_plot_named(page.page_number, page.page_name);
            plot_pdf_background(pdf, opts);
        }
        _ => {
            plotter.p().start_plot(page.page_name);
        }
    }
    if opts.plot_drawing_sheet {
        plot_board_drawing_sheet(plotter.p(), ctx, page);
        if opts.mirror || opts.scale != 1.0 || opts.auto_scale {
            initialize_plotter(&mut plotter, ctx, opts);
        }
    }
    if opts.negative {
        let bbox = compute_bounding_box(ctx.board, ctx.visibility, false, false);
        fill_negative_knockout(plotter.p(), &bbox);
    }
    Some(plotter)
}
