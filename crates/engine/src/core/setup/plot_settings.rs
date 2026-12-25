// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_plot.cpp (DIALOG_PLOT::applyPlotSettings: the plot options that the Plot dialog writes into the board, with the layers that the board does not use selected).

use crate::core::args::set_if_given;
use crate::core::FileArg;
use serde_json::{Map, Value, json};

use crate::pcb::board::Board;
use crate::pcb::layer::{Lset, PCB_LAYER_ID_COUNT, PcbLayerId};
use crate::pcb::plot::{FULL_DRILL_SHAPE, PlotParams, SMALL_DRILL_SHAPE};
use crate::plot::PlotFormat;

use super::{ArgDef, ArgKind, Args, CommandDef, CommandError, Commit};

pub const LAST_PLOT_PATH: &str = "pcbnew.last_paths.plot";

type Flag = fn(&mut PlotParams) -> &mut bool;

const FLAGS: [(&str, Flag); 19] = [
    ("plot_drawing_sheet", |p| &mut p.plot_drawing_sheet),
    ("subtract_solder_mask_from_silk", |p| &mut p.subtract_mask_from_silk),
    ("sketch_pads_on_fab_layers", |p| &mut p.sketch_pads_on_fab_layers),
    ("plot_pad_numbers", |p| &mut p.plot_pad_numbers),
    ("use_drill_origin", |p| &mut p.use_aux_origin),
    ("mirror", |p| &mut p.mirror),
    ("negative", |p| &mut p.negative),
    ("use_x2_format", |p| &mut p.use_gerber_x2_format),
    ("include_netlist_attributes", |p| &mut p.include_gerber_netlist_info),
    ("use_protel_file_extension", |p| &mut p.use_gerber_protel_extensions),
    ("create_gerber_job_file", |p| &mut p.create_gerber_job_file),
    ("disable_aperture_macros", |p| &mut p.gerber_disable_apert_macros),
    ("fit_page_to_board", |p| &mut p.svg_fit_page_to_board),
    ("polygon_mode", |p| &mut p.dxf_polygon_mode),
    ("single_file", |p| &mut p.pdf_single),
    ("pdf_metadata", |p| &mut p.pdf_metadata),
    ("front_fp_property_popups", |p| &mut p.pdf_front_fp_property_popups),
    ("back_fp_property_popups", |p| &mut p.pdf_back_fp_property_popups),
    ("force_a4", |p| &mut p.a4_output),
];

pub const PLOT_SETTINGS: CommandDef = CommandDef {
    name: "plot_settings.set",
    effects: &[],
    title: "Set plot settings",
    description: "Writes the plot options of the board, as the Plot dialog does when it plots: format, layers, \
                  the layers that print on every plotted layer (in their order), output directory and the options \
                  of each format. Copper layers that the board does not use stay selected. An absent argument keeps \
                  its value.",
    args: &[
        ArgDef::new("format", ArgKind::Text, "Plot format. Omit to keep.").values(&["gerber", "post", "svg", "dxf", "pdf"]),
        ArgDef::new("layers", ArgKind::Texts, "Layer names to plot, e.g. [\"F.Cu\",\"Edge.Cuts\"]; replaces the selection. Omit to keep."),
        ArgDef::new("layers_to_include_on_all_layers", ArgKind::Texts, "Layer names printed on every plotted layer, in order, e.g. [\"Edge.Cuts\"]; [] clears them. Omit to keep."),
        ArgDef::new("output_directory", ArgKind::Text, "Output folder, absolute or relative to the board file. Omit to keep.").file(FileArg::Target),
        ArgDef::new("drill_shape", ArgKind::Text, "Drill marks. Omit to keep.").values(&["none", "small", "full"]),
        ArgDef::new("scale_selection", ArgKind::Integer, "Scale: 0 auto, 1 is 1:1, 2 is 3:2, 3 is 2:1, 4 is 3:1. Omit to keep."),
        ArgDef::new("dnp", ArgKind::Text, "Do-not-populate footprints on fabrication layers. Omit to keep.").values(&["show", "hide", "crossout"]),
        ArgDef::new("black_and_white", ArgKind::Bool, "Plot in black and white. Omit to keep."),
        ArgDef::new("gerber_precision", ArgKind::Integer, "Gerber coordinate format: 5 for 4.5, 6 for 4.6; any other value stores 6. Omit to keep."),
        ArgDef::new("svg_precision", ArgKind::Integer, "SVG digits below 1 mm, clamped to 3 to 6. Omit to keep."),
        ArgDef::new("dxf_units", ArgKind::Text, "DXF export units. Omit to keep.").values(&["in", "mm"]),
        ArgDef::new("plot_drawing_sheet", ArgKind::Bool, "Plot the drawing sheet. Omit to keep."),
        ArgDef::new("subtract_solder_mask_from_silk", ArgKind::Bool, "Remove silkscreen from areas without solder mask. Omit to keep."),
        ArgDef::new("sketch_pads_on_fab_layers", ArgKind::Bool, "Sketch pads on the fabrication layers. Omit to keep."),
        ArgDef::new("plot_pad_numbers", ArgKind::Bool, "Include pad numbers. Omit to keep."),
        ArgDef::new("use_drill_origin", ArgKind::Bool, "Use the drill and place file origin. Omit to keep."),
        ArgDef::new("mirror", ArgKind::Bool, "Mirrored plot. Omit to keep."),
        ArgDef::new("negative", ArgKind::Bool, "Negative plot. Omit to keep."),
        ArgDef::new("use_x2_format", ArgKind::Bool, "Gerber: extended X2 format. Omit to keep."),
        ArgDef::new("include_netlist_attributes", ArgKind::Bool, "Gerber: netlist attributes. Omit to keep."),
        ArgDef::new("use_protel_file_extension", ArgKind::Bool, "Gerber: Protel file name extensions. Omit to keep."),
        ArgDef::new("create_gerber_job_file", ArgKind::Bool, "Gerber: write the job file. Omit to keep."),
        ArgDef::new("disable_aperture_macros", ArgKind::Bool, "Gerber: no aperture macros. Omit to keep."),
        ArgDef::new("fit_page_to_board", ArgKind::Bool, "SVG: fit the page to the board. Omit to keep."),
        ArgDef::new("polygon_mode", ArgKind::Bool, "DXF: plot graphic items as their contours. Omit to keep."),
        ArgDef::new("single_file", ArgKind::Bool, "PDF: one document for all layers. Omit to keep."),
        ArgDef::new("pdf_metadata", ArgKind::Bool, "PDF: metadata from the AUTHOR and SUBJECT text variables. Omit to keep."),
        ArgDef::new("front_fp_property_popups", ArgKind::Bool, "PDF: property popups for front footprints. Omit to keep."),
        ArgDef::new("back_fp_property_popups", ArgKind::Bool, "PDF: property popups for back footprints. Omit to keep."),
        ArgDef::new("force_a4", ArgKind::Bool, "PostScript: force A4 output. Omit to keep."),
    ],
    kicad_actions: &[],
    run: plot_settings_set,
};

fn layer_names(set: Lset) -> Vec<String> {
    (0..PCB_LAYER_ID_COUNT).filter(|id| set.contains(PcbLayerId(*id))).map(|id| PcbLayerId(id).name()).collect()
}

pub fn read_plot_settings(board: Option<&Board>) -> Value {
    let Some(board) = board else { return json!({ "board_only": true }) };
    let plot = &board.plot_params;
    let mut out = Map::new();
    match plot.plot_format() {
        PlotFormat::Gerber => out.insert("format".into(), json!("gerber")),
        PlotFormat::Post => out.insert("format".into(), json!("post")),
        PlotFormat::Svg => out.insert("format".into(), json!("svg")),
        PlotFormat::Dxf => out.insert("format".into(), json!("dxf")),
        PlotFormat::Pdf => out.insert("format".into(), json!("pdf")),
        PlotFormat::Hpgl => None,
    };
    out.insert("layers".into(), json!(layer_names(plot.layer_selection)));
    let on_all = if plot.plot_on_all_layers_sequence.is_empty() {
        layer_names(plot.plot_on_all_layers)
    } else {
        plot.plot_on_all_layers_sequence.iter().map(|layer| layer.name()).collect()
    };
    out.insert("layers_to_include_on_all_layers".into(), json!(on_all));
    out.insert("output_directory".into(), json!(plot.output_directory));
    let drill = match plot.drill_marks {
        SMALL_DRILL_SHAPE => "small",
        FULL_DRILL_SHAPE => "full",
        _ => "none",
    };
    out.insert("drill_shape".into(), json!(drill));
    out.insert("scale_selection".into(), json!(plot.scale_selection));
    let dnp = if plot.hide_dnp_fps_on_fab_layers {
        "hide"
    } else if plot.crossout_dnp_fps_on_fab_layers {
        "crossout"
    } else {
        "show"
    };
    out.insert("dnp".into(), json!(dnp));
    out.insert("black_and_white".into(), json!(plot.black_and_white));
    out.insert("gerber_precision".into(), json!(plot.gerber_precision));
    out.insert("svg_precision".into(), json!(plot.svg_precision));
    out.insert("dxf_units".into(), json!(if plot.dxf_units_inch { "in" } else { "mm" }));
    let mut owned = plot.clone();
    for (name, flag) in FLAGS {
        out.insert(name.into(), json!(*flag(&mut owned)));
    }
    Value::Object(out)
}

fn layer_set(names: &[String], argument: &str) -> Result<Vec<PcbLayerId>, CommandError> {
    names.iter().map(|name| PcbLayerId::name_to_layer(name).ok_or_else(|| CommandError::argument(argument, format!("`{name}` is not a layer name")))).collect()
}

fn plot_settings_set(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let layers = args.opt_texts("layers").map(|names| layer_set(names, "layers")).transpose()?;
    let on_all_layers = args.opt_texts("layers_to_include_on_all_layers").map(|names| layer_set(names, "layers_to_include_on_all_layers")).transpose()?;
    let last_path = args.opt_text("output_directory").map(|directory| directory.replace('\\', "/"));
    commit.edit_board_settings(|settings| {
        let plot = &mut settings.plot;
        if let Some(format) = args.opt_text("format") {
            plot.set_format(match format {
                "post" => PlotFormat::Post,
                "svg" => PlotFormat::Svg,
                "dxf" => PlotFormat::Dxf,
                "pdf" => PlotFormat::Pdf,
                _ => PlotFormat::Gerber,
            });
        }
        if let Some(layers) = &layers {
            plot.layer_selection = Lset::of(layers).or(Lset::all_cu().without(settings.enabled_layers));
        }
        if let Some(sequence) = on_all_layers {
            plot.plot_on_all_layers = Lset::of(&sequence);
            plot.plot_on_all_layers_sequence = sequence;
        }
        if let Some(directory) = args.opt_text("output_directory") {
            plot.output_directory = directory.replace('\\', "/");
        }
        if let Some(shape) = args.opt_text("drill_shape") {
            plot.drill_marks = match shape {
                "small" => SMALL_DRILL_SHAPE,
                "full" => FULL_DRILL_SHAPE,
                _ => 0,
            };
        }
        if let Some(selection) = args.opt_int("scale_selection") {
            plot.scale_selection = selection as i32;
        }
        if let Some(dnp) = args.opt_text("dnp") {
            plot.hide_dnp_fps_on_fab_layers = dnp == "hide";
            plot.sketch_dnp_fps_on_fab_layers = dnp == "crossout";
            plot.crossout_dnp_fps_on_fab_layers = dnp == "crossout";
        }
        set_if_given(&mut plot.black_and_white, args.opt_bool("black_and_white"));
        if let Some(precision) = args.opt_int("gerber_precision") {
            plot.set_gerber_precision(precision as i32);
        }
        if let Some(precision) = args.opt_int("svg_precision") {
            plot.set_svg_precision(precision as i32);
        }
        if let Some(units) = args.opt_text("dxf_units") {
            plot.dxf_units_inch = units == "in";
        }
        for (name, flag) in FLAGS {
            set_if_given(flag(plot), args.opt_bool(name));
        }
        Ok(())
    })?;
    match last_path {
        Some(directory) => commit.edit_project(|file| {
            file.set(LAST_PLOT_PATH, json!(directory));
            Ok(())
        }),
        None => Ok(()),
    }
}
