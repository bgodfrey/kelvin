use std::path::Path;

use kelvin_engine::jobs::Job;
use kelvin_engine::pcb::export::Reporter;
use kelvin_engine::pcb::plot::controller::{plot_controller_layers, ControllerPlot};
use kelvin_engine::pcb::plot::jobs::{convert_layer_arg, get_board};
use kelvin_engine::pcb::plot::script::run_script;
use kelvin_engine::pcb::plot::{DxfOutlineMode, PlotParams};
use kelvin_engine::plot::PlotFormat;

use crate::cli::Outcome;

pub const USAGE: &str = "usage: kelvin pcb plot --output FILE --layers LAYER[,LAYER...] [--single-layer] [--no-kicad-version] [--sheet-name NAME] [--sheet-path PATH] \
                     [--color-mode on|off] [--script FILE] [--variant NAME] [--set OPTION=VALUE]... BOARD";

fn flag(value: &str) -> Result<bool, String> {
    match value {
        "true" | "1" => Ok(true),
        "false" | "0" => Ok(false),
        _ => Err(format!("{value} is not a boolean")),
    }
}

fn number<T: std::str::FromStr>(value: &str) -> Result<T, String> {
    value.parse().map_err(|_| format!("{value} is not a number"))
}

fn set_option(opts: &mut PlotParams, name: &str, value: &str) -> Result<(), String> {
    match name {
        "format" => {
            opts.set_format(match value {
                "gerber" => PlotFormat::Gerber,
                "ps" => PlotFormat::Post,
                "dxf" => PlotFormat::Dxf,
                "pdf" => PlotFormat::Pdf,
                "svg" => PlotFormat::Svg,
                _ => return Err(format!("no plot format {value}")),
            });
        }
        "plot_reference" => opts.plot_reference = flag(value)?,
        "plot_value" => opts.plot_value = flag(value)?,
        "plot_fp_text" => opts.plot_fp_text = flag(value)?,
        "plot_drawing_sheet" => opts.plot_drawing_sheet = flag(value)?,
        "use_aux_origin" => opts.use_aux_origin = flag(value)?,
        "mirror" => opts.mirror = flag(value)?,
        "negative" => opts.negative = flag(value)?,
        "black_and_white" => opts.black_and_white = flag(value)?,
        "a4_output" => opts.a4_output = flag(value)?,
        "sketch_pads_on_fab_layers" => opts.sketch_pads_on_fab_layers = flag(value)?,
        "plot_pad_numbers" => opts.plot_pad_numbers = flag(value)?,
        "hide_dnp_fps_on_fab_layers" => opts.hide_dnp_fps_on_fab_layers = flag(value)?,
        "sketch_dnp_fps_on_fab_layers" => opts.sketch_dnp_fps_on_fab_layers = flag(value)?,
        "crossout_dnp_fps_on_fab_layers" => opts.crossout_dnp_fps_on_fab_layers = flag(value)?,
        "subtract_mask_from_silk" => opts.subtract_mask_from_silk = flag(value)?,
        "svg_fit_page_to_board" => opts.svg_fit_page_to_board = flag(value)?,
        "dxf_units_inch" => opts.dxf_units_inch = flag(value)?,
        "dxf_polygon_mode" => opts.dxf_polygon_mode = flag(value)?,
        "dxf_sketch" => opts.dxf_plot_mode = if flag(value)? { DxfOutlineMode::Sketch } else { DxfOutlineMode::Filled },
        "auto_scale" => opts.auto_scale = flag(value)?,
        "drill_marks" => opts.drill_marks = number(value)?,
        "width_adjust" => opts.width_adjust = number(value)?,
        "svg_precision" => opts.set_svg_precision(number(value)?),
        "scale" => opts.scale = number(value)?,
        "fine_scale_adjust_x" => opts.fine_scale_adjust_x = number(value)?,
        "fine_scale_adjust_y" => opts.fine_scale_adjust_y = number(value)?,
        _ => return Err(format!("no plot option {name}")),
    }
    Ok(())
}

pub fn run(args: &[String]) -> Outcome {
    let (mut output, mut layers, mut board, mut script) = (None, None, None, None);
    let (mut sheet_name, mut sheet_path, mut variant) = (String::new(), String::new(), String::new());
    let (mut single_layer, mut color_mode, mut kicad_version) = (false, None, true);
    let mut opts = PlotParams::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let mut value = || rest.next().cloned().ok_or_else(|| format!("{arg} needs a value\n{USAGE}"));
        let taken = match arg.as_str() {
            "--output" => value().map(|text| output = Some(text)),
            "--layers" => value().map(|text| layers = Some(text)),
            "--sheet-name" => value().map(|text| sheet_name = text),
            "--sheet-path" => value().map(|text| sheet_path = text),
            "--variant" => value().map(|text| variant = text),
            "--script" => value().map(|text| script = Some(text)),
            "--color-mode" => value().and_then(|text| flag(&text.replace("on", "true").replace("off", "false")).map(|on| color_mode = Some(on))),
            "--single-layer" => {
                single_layer = true;
                Ok(())
            }
            "--no-kicad-version" => {
                kicad_version = false;
                Ok(())
            }
            "--set" => value().and_then(|text| {
                let (name, setting) = text.split_once('=').ok_or_else(|| format!("{text} is not OPTION=VALUE"))?;
                set_option(&mut opts, name, setting)
            }),
            path if !path.starts_with("--") && board.is_none() => {
                board = Some(path.to_string());
                Ok(())
            }
            _ => Err(format!("unknown argument {arg}\n{USAGE}")),
        };
        if let Err(message) = taken {
            return Outcome::failed(1, message);
        }
    }
    let (Some(output), Some(layers), Some(board)) = (output, layers, board) else { return Outcome::failed(1, USAGE) };
    let mut reporter = Reporter::default();
    let Some(loaded) = get_board(&board, &mut reporter) else { return Outcome::failed(1, format!("The board {board} could not be read: {}. Check the path.", crate::cli::common::board_read_error(&reporter))) };
    let layers = convert_layer_arg(&layers, &loaded.board, &mut reporter);
    let request = ControllerPlot { layers: &layers, single_layer, sheet_name: &sheet_name, sheet_path: &sheet_path, color_mode, kicad_version };
    if let Some(script) = script {
        let ops = std::fs::read_to_string(&script).map_err(|error| error.to_string()).and_then(|text| serde_json::from_str::<Vec<serde_json::Value>>(&text).map_err(|error| error.to_string()));
        return match ops.and_then(|ops| run_script(&loaded, &variant, &opts, &request, &ops, Path::new(&output))) {
            Ok(results) => Outcome::said(serde_json::to_string(&results).unwrap_or_default()),
            Err(message) => Outcome::failed(1, message),
        };
    }
    match plot_controller_layers(&loaded, &variant, &opts, &request, Path::new(&output)) {
        Ok(()) => Outcome::default(),
        Err(message) => Outcome::failed(1, message),
    }
}

pub fn run_drill(args: &[String]) -> Outcome {
    let (mut offset, mut format_unset, mut rest) = (None, false, vec!["kicad-cli".to_string(), "pcb".into(), "export".into(), "drill".into()]);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--drill-offset" => {
                let Some((x, y)) = args.next().and_then(|text| text.split_once(',')).and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?))) else {
                    return Outcome::failed(1, "--drill-offset needs X,Y in nanometres");
                };
                offset = Some((x, y));
            }
            "--gerber-format-unset" => format_unset = true,
            _ => rest.push(arg.clone()),
        }
    }
    let (outcome, job) = crate::cli::execute_to_job(&rest);
    match job {
        Some(Job::ExportPcbDrill(mut drill)) => {
            drill.drill_offset = offset;
            drill.gerber_format_unset = format_unset;
            crate::cli::finish(outcome, &Job::ExportPcbDrill(drill))
        }
        _ => outcome,
    }
}
