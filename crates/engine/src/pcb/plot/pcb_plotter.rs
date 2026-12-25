// Port of KiCad 10.0.8 pcbnew/pcb_plotter.cpp.

use std::path::Path;

use crate::font::strings::{expand_text_vars, ExpandFlags};
use crate::jobs::{DrillMarks, DxfGenMode, DxfUnits, ExportPcbDxf, ExportPcbGerbers, ExportPcbPdf, ExportPcbPs, ExportPcbSvg, FpExportSvg, JobBase, PcbPlot};
use crate::pcb::board_outline::board_polygon_outlines;
use crate::pcb::export::jobs::native;
use crate::pcb::export::{DateTime, Reporter, Severity};
use crate::pcb::footprint_bbox::compute_bounding_box;
use crate::pcb::layer::*;
use crate::pcb::text_vars::board_resolve;
use crate::pcb::units::{IU_PER_MILS, IU_PER_MM};
use crate::plot::{default_plot_extension, PlotFormat};
use crate::project::env_vars::stock_data_dir;
use crate::project::user_settings_dir;
use crate::settings::color4d::Color4d;
use crate::settings::color_settings::ColorSettings;
use crate::settings::pcbnew_settings::new_pcbnew_settings;
use crate::settings::settings_manager::SettingsManager;

use super::brditems::{AnyPlotter, BoardPlotter};
use super::jobs::LoadedBoard;
use super::layers::{plot_board_layers, plot_interactive_layer};
use super::params::{DxfOutlineMode, PlotParams, FULL_DRILL_SHAPE, NO_DRILL_SHAPE, SMALL_DRILL_SHAPE};
use super::pcbplot::build_plot_file_name;
use super::start::{setup_plotter_new_pdf_page, start_plot_board, PlotPage};

const FP_SVG_PRECISION: i32 = 6;

pub enum PlotJob<'j> {
    Gerber(&'j ExportPcbGerbers),
    Svg(&'j ExportPcbSvg),
    Dxf(&'j ExportPcbDxf),
    Pdf(&'j ExportPcbPdf),
    Ps(&'j ExportPcbPs),
    FpSvg(&'j FpExportSvg),
}

impl PlotJob<'_> {
    fn plot(&self) -> &PcbPlot {
        match self {
            PlotJob::Gerber(job) => &job.plot,
            PlotJob::Svg(job) => &job.plot,
            PlotJob::Dxf(job) => &job.plot,
            PlotJob::Pdf(job) => &job.plot,
            PlotJob::Ps(job) => &job.plot,
            PlotJob::FpSvg(job) => &job.plot,
        }
    }

    fn base(&self) -> &JobBase {
        match self {
            PlotJob::Gerber(job) => &job.base,
            PlotJob::Svg(job) => &job.base,
            PlotJob::Dxf(job) => &job.base,
            PlotJob::Pdf(job) => &job.base,
            PlotJob::Ps(job) => &job.base,
            PlotJob::FpSvg(job) => &job.base,
        }
    }

    fn color_theme(&self) -> &str {
        match self {
            PlotJob::Svg(job) => &job.color_theme,
            PlotJob::Pdf(job) => &job.color_theme,
            PlotJob::Ps(job) => &job.color_theme,
            PlotJob::FpSvg(job) => &job.color_theme,
            PlotJob::Gerber(_) | PlotJob::Dxf(_) => "",
        }
    }
}

#[derive(Default)]
pub struct PlotNames<'s> {
    pub layer_name: Option<&'s str>,
    pub sheet_name: Option<&'s str>,
    pub sheet_path: Option<&'s str>,
}

impl<'s> PlotNames<'s> {
    pub fn from_overrides(base: &'s JobBase) -> PlotNames<'s> {
        let get = |key: &str| base.var_overrides.get(key).map(String::as_str);
        PlotNames { layer_name: get("LAYER"), sheet_name: get("SHEETNAME"), sheet_path: get("SHEETPATH") }
    }
}

fn scale_to_selection(scale: f64) -> i32 {
    if scale == 0.0 {
        0
    } else if scale == 1.5 {
        2
    } else if scale == 2.0 {
        3
    } else if scale == 3.0 {
        4
    } else {
        1
    }
}

fn plot_color_settings(theme: &str, black_and_white: bool, reporter: &mut Reporter) -> ColorSettings {
    let settings_dir = user_settings_dir();
    let mut theme = theme.to_string();
    if theme.is_empty() {
        let mut pcbnew = new_pcbnew_settings();
        let _ = pcbnew.load_from_file(settings_dir.as_deref());
        theme = pcbnew.values.base.params.appearance_color_theme.clone();
    }
    let mut manager = SettingsManager::new(settings_dir.unwrap_or_default());
    manager.stock_colors_path = stock_data_dir().map(|dir| dir.join("colors"));
    manager.load_all_color_settings();
    let colors = manager.get_color_settings(&theme);
    if colors.filename != theme && !black_and_white {
        reporter.report(format!("Color theme '{theme}' not found, will use theme from PCB Editor.\n"), Severity::Warning);
    }
    colors.values.clone()
}

pub fn plot_job_to_plot_opts(opts: &mut PlotParams, job: &PlotJob, layers: &[PcbLayerId], common_layers: &[PcbLayerId], reporter: &mut Reporter) {
    let plot = job.plot();
    let scale = match job {
        PlotJob::Gerber(gerber) => {
            opts.gerber_disable_apert_macros = gerber.gerber.disable_aperture_macros;
            opts.use_gerber_protel_extensions = gerber.gerber.use_protel_file_extension;
            opts.use_gerber_x2_format = gerber.gerber.use_x2_format;
            opts.include_gerber_netlist_info = gerber.gerber.include_netlist_attributes;
            opts.create_gerber_job_file = gerber.create_jobs_file;
            opts.set_gerber_precision(gerber.gerber.precision);
            opts.drill_marks = NO_DRILL_SHAPE;
            None
        }
        PlotJob::Svg(svg) => Some(svg.scale),
        PlotJob::Dxf(dxf) => Some(dxf.scale),
        PlotJob::Pdf(pdf) => Some(pdf.scale),
        PlotJob::Ps(ps) => Some(ps.scale),
        PlotJob::FpSvg(_) => Some(1.0),
    };
    if let Some(scale) = scale {
        opts.scale = scale;
        opts.auto_scale = scale == 0.0;
        opts.scale_selection = scale_to_selection(scale);
        opts.drill_marks = match plot.drill_shape_option {
            DrillMarks::None => NO_DRILL_SHAPE,
            DrillMarks::Small => SMALL_DRILL_SHAPE,
            DrillMarks::Full => FULL_DRILL_SHAPE,
        };
    }
    match job {
        PlotJob::Svg(svg) => {
            opts.set_svg_precision(svg.precision as i32);
            opts.svg_fit_page_to_board = svg.fit_page_to_board;
        }
        PlotJob::FpSvg(_) => {
            opts.set_svg_precision(FP_SVG_PRECISION);
        }
        PlotJob::Dxf(dxf) => {
            opts.dxf_units_inch = dxf.dxf_units == DxfUnits::Inch;
            opts.dxf_plot_mode = if dxf.plot_graphic_items_using_contours { DxfOutlineMode::Sketch } else { DxfOutlineMode::Filled };
            opts.dxf_polygon_mode = dxf.polygon_mode;
            opts.dxf_export_as_multi_layered_file = dxf.gen_mode == DxfGenMode::Single;
        }
        PlotJob::Pdf(pdf) => {
            opts.pdf_front_fp_property_popups = pdf.pdf_front_fp_property_popups;
            opts.pdf_back_fp_property_popups = pdf.pdf_back_fp_property_popups;
            opts.pdf_metadata = pdf.pdf_metadata;
            opts.pdf_single = pdf.pdf_single;
            opts.pdf_background_color = Color4d::from_string(&pdf.pdf_background_color);
        }
        PlotJob::Ps(ps) => {
            opts.width_adjust = (ps.track_width_correction * IU_PER_MM).round() as i32;
            opts.fine_scale_adjust_x = ps.x_scale_adjust;
            opts.fine_scale_adjust_y = ps.y_scale_adjust;
            opts.a4_output = ps.force_a4;
        }
        PlotJob::Gerber(_) => {}
    }
    opts.use_aux_origin = plot.use_drill_origin;
    opts.plot_drawing_sheet = plot.plot_drawing_sheet;
    opts.subtract_mask_from_silk = plot.subtract_solder_mask_from_silk;
    opts.plot_reference = plot.plot_ref_des;
    opts.plot_value = plot.plot_footprint_values;
    opts.sketch_pads_on_fab_layers = plot.sketch_pads_on_fab_layers;
    opts.hide_dnp_fps_on_fab_layers = plot.hide_dnp_fps_on_fab_layers;
    opts.sketch_dnp_fps_on_fab_layers = plot.sketch_dnp_fps_on_fab_layers;
    opts.crossout_dnp_fps_on_fab_layers = plot.crossout_dnp_fps_on_fab_layers;
    opts.plot_pad_numbers = plot.plot_pad_numbers;
    opts.black_and_white = plot.black_and_white;
    opts.mirror = plot.mirror;
    opts.negative = plot.negative;
    opts.layer_selection = Lset::of(layers);
    opts.plot_on_all_layers_sequence = common_layers.to_vec();
    opts.set_format(match job {
        PlotJob::Gerber(_) => PlotFormat::Gerber,
        PlotJob::Ps(_) => PlotFormat::Post,
        PlotJob::Svg(_) | PlotJob::FpSvg(_) => PlotFormat::Svg,
        PlotJob::Dxf(_) => PlotFormat::Dxf,
        PlotJob::Pdf(_) => PlotFormat::Pdf,
    });
    opts.colors = plot_color_settings(job.color_theme(), opts.black_and_white, reporter);
    opts.output_directory = job.base().output_path.clone();
}

pub fn get_plot_sequence(layer_to_plot: PcbLayerId, plot_with_all_layers_seq: &[PcbLayerId]) -> Vec<PcbLayerId> {
    let mut plot_sequence = vec![layer_to_plot];
    for &layer in plot_with_all_layers_seq {
        if !plot_sequence.contains(&layer) {
            plot_sequence.push(layer);
        }
    }
    plot_sequence
}

pub fn plot(
    loaded: &mut LoadedBoard,
    variant: &str,
    plot_opts: &mut PlotParams,
    output_path: &Path,
    layers_to_plot: &[PcbLayerId],
    common_layers: &[PcbLayerId],
    output_path_is_single: bool,
    names: &PlotNames,
    reporter: &mut Reporter,
) -> bool {
    if layers_to_plot.is_empty() {
        reporter.report("No layers selected for plotting.", Severity::Error);
        return false;
    }
    let existing_page_info = loaded.board.page;
    let existing_aux_origin = loaded.board.design.aux_origin;
    let fit_page_to_board = plot_opts.plot_format() == PlotFormat::Svg && plot_opts.svg_fit_page_to_board;
    if fit_page_to_board {
        let mut bbox = compute_bounding_box(&loaded.board, &loaded.visibility, false, false);
        let (ok, board_outlines) = board_polygon_outlines(&loaded.board, false);
        if ok && board_outlines.outline_count() > 0 {
            bbox = board_outlines.bbox(0);
        }
        loaded.board.page.set_width_mils(bbox.width() as f64 / IU_PER_MILS);
        loaded.board.page.set_height_mils(bbox.height() as f64 / IU_PER_MILS);
        plot_opts.use_aux_origin = true;
        loaded.board.design.aux_origin = bbox.origin();
    }
    let success = plot_layers(loaded, variant, plot_opts, output_path, layers_to_plot, common_layers, output_path_is_single, names, reporter);
    reporter.report("Done.", Severity::Info);
    if fit_page_to_board {
        loaded.board.page = existing_page_info;
        loaded.board.design.aux_origin = existing_aux_origin;
    }
    success
}

fn plot_layers(
    loaded: &LoadedBoard,
    variant: &str,
    plot_opts: &mut PlotParams,
    output_path: &Path,
    all_layers_to_plot: &[PcbLayerId],
    all_common_layers: &[PcbLayerId],
    output_path_is_single: bool,
    names: &PlotNames,
    reporter: &mut Reporter,
) -> bool {
    let board = &loaded.board;
    let ctx = loaded.plot_board(variant);
    let format = plot_opts.plot_format();
    let is_pdf_multi_page = format == PlotFormat::Pdf && plot_opts.pdf_single;
    let (layers_to_plot, common_layers) = if output_path_is_single && !plot_opts.dxf_export_as_multi_layered_file && !is_pdf_multi_page {
        (vec![all_layers_to_plot[0]], all_layers_to_plot[1..].to_vec())
    } else {
        (all_layers_to_plot.to_vec(), all_common_layers.to_vec())
    };
    let copper_layer_should_be_skipped = |layer: PcbLayerId| Lset::all_cu().without(board.enabled_layers).contains(layer);
    let layers_to_export: Vec<(PcbLayerId, String)> =
        layers_to_plot.iter().filter(|&&layer| !copper_layer_should_be_skipped(layer)).map(|&layer| (layer, board.layer_name(layer))).collect();
    let final_page_count = layers_to_export.len() as i32;
    let file_ext = default_plot_extension(format);
    let one_file_format = (format == PlotFormat::Pdf && plot_opts.pdf_single) || (format == PlotFormat::Dxf && plot_opts.dxf_export_as_multi_layered_file);
    let separate_files = !matches!(format, PlotFormat::Pdf | PlotFormat::Dxf) || (!plot_opts.pdf_single && !plot_opts.dxf_export_as_multi_layered_file);
    let mut sheet_path = String::new();
    let mut success = true;
    let mut plotter: Option<BoardPlotter> = None;
    let mut page_num = 1;
    for (i, &layer) in layers_to_plot.iter().enumerate() {
        if copper_layer_should_be_skipped(layer) {
            continue;
        }
        let plot_sequence = get_plot_sequence(layer, &common_layers);
        let mut layer_name = board.layer_name(layer);
        let path = if output_path_is_single {
            output_path.to_path_buf()
        } else if one_file_format {
            output_path.join(format!("{}.{file_ext}", loaded.file.name()))
        } else {
            build_plot_file_name(&loaded.file.name(), output_path, &layer_name, file_ext)
        };
        if separate_files || (page_num == 1 && one_file_format) {
            let page_number = page_num.to_string();
            let mut page_name = layer_name.clone();
            let mut sheet_name = layer_name.clone();
            if let Some(name) = names.layer_name {
                layer_name = name.to_string();
                page_name = name.to_string();
            }
            if let Some(name) = names.sheet_name {
                sheet_name = name.to_string();
            }
            if let Some(path) = names.sheet_path {
                sheet_path = path.to_string();
            }
            plot_opts.layers_to_export = layers_to_export.clone();
            let page = PlotPage { sheet_name: &sheet_name, sheet_path: &sheet_path, page_name: &page_name, page_number: &page_number, page_count: final_page_count };
            plotter = start_plot_board(&ctx, plot_opts, layer, &layer_name, &path, &page, &DateTime::now());
        }
        let Some(out) = plotter.as_mut() else {
            reporter.report(format!("Failed to create file '{}'.", native(&path)), Severity::Error);
            success = false;
            page_num += 1;
            continue;
        };
        out.p().base_mut().layer = layer.0;
        let resolver = |token: &mut String| board_resolve(board, token, 0);
        out.p().set_title(&expand_text_vars(&board.title_block.title, Some(&resolver), ExpandFlags::default(), 0));
        if plot_opts.pdf_metadata {
            let mut author = "AUTHOR".to_string();
            if board_resolve(board, &mut author, 0) {
                out.p().set_author(&author);
            }
            let mut subject = "SUBJECT".to_string();
            if board_resolve(board, &mut subject, 0) {
                out.p().set_subject(&subject);
            }
        }
        plot_board_layers(out, &ctx, &plot_sequence, plot_opts);
        plot_interactive_layer(out, &ctx, plot_opts);
        if format == PlotFormat::Pdf && plot_opts.pdf_single && page_num != final_page_count {
            let page_number = (page_num + 1).to_string();
            let mut next_i = i + 1;
            let mut next_layer = layers_to_plot[next_i];
            while copper_layer_should_be_skipped(next_layer) && next_i < layers_to_plot.len() - 1 {
                next_i += 1;
                next_layer = layers_to_plot[next_i];
            }
            layer_name = board.layer_name(next_layer);
            let page_name = layer_name.clone();
            let sheet_name = layer_name.clone();
            if let AnyPlotter::Pdf(pdf) = &mut out.plotter {
                pdf.close_page();
                pdf.start_page(&page_number, &page_name, "", "");
            }
            let page = PlotPage { sheet_name: &sheet_name, sheet_path: &sheet_path, page_name: &page_name, page_number: &page_number, page_count: final_page_count };
            setup_plotter_new_pdf_page(out, &ctx, plot_opts, &layer_name, &page);
        }
        if separate_files || i == all_layers_to_plot.len() - 1 || page_num == final_page_count {
            let mut done = plotter.take().expect("the plotter is open");
            done.p().end_plot();
            if done.write_output(&path).is_ok() {
                reporter.report(format!("Plotted to '{}'.", native(&path)), Severity::Action);
            } else {
                reporter.report(format!("Failed to create file '{}'.", native(&path)), Severity::Error);
                success = false;
            }
        }
        page_num += 1;
    }
    success
}
