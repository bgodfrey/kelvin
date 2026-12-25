// Port of KiCad 10.0.8 kicad/cli/command_sch_erc.cpp, command_sch_upgrade.cpp, command_sch_export_bom.cpp,
// command_sch_export_netlist.cpp, command_sch_export_plot.cpp and command_sch_export_pythonbom.cpp.

use kelvin_engine::jobs::*;

use crate::cli::argparse::{Action, Arg, Command};
use crate::cli::common::*;
use crate::cli::pcb::{rc_format, rc_severity, rc_severity_flags, rc_units};

fn erc() -> Command {
    let mut arguments = vec![
        input(Io::File),
        output(Io::File),
        define_var(),
        Arg::string(&["--format"], "report", "", "Output file format, options: json, report"),
        Arg::string(&["--units"], "mm", "", "Report units; valid options: in, mm, mils"),
    ];
    arguments.extend(rc_severity_flags("ERC"));
    Command::new(
        "erc",
        "Runs the Electrical Rules Check (ERC) on the schematic and creates a report",
        Action::Job(|args| {
            let mut job = SchErc::default();
            job.base.set_configured_output_path(&args.output);
            job.rc.filename = args.input.clone();
            job.rc.exit_code_violations = args.flag("--exit-code-violations");
            job.base.var_overrides = args.define_vars.clone();
            rc_severity(args, &mut job.rc);
            rc_units(args, &mut job.rc)?;
            rc_format(args, &mut job.rc)?;
            Ok(Job::SchErc(job))
        }),
        arguments,
    )
}

fn upgrade() -> Command {
    Command::new(
        "upgrade",
        "Upgrade the schematic file's format to the latest one",
        Action::Job(|args| {
            let mut job = SchUpgrade::default();
            job.filename = args.input.clone();
            job.force = args.flag("--force");
            require_schematic_file(args)?;
            Ok(Job::SchUpgrade(job))
        }),
        vec![input(Io::File), Arg::flag(&["--force"], "Forces the schematic file to be resaved regardless of versioning")],
    )
}

fn bom() -> Command {
    let arguments = vec![
        input(Io::File),
        output(Io::File),
        variants(),
        Arg::string(&["--preset"], "", "PRESET", "Use a named BOM preset setting from the schematic, e.g. \"Grouped By Value\"."),
        Arg::string(&["--format-preset"], "", "FMT_PRESET", "Use a named BOM format preset setting from the schematic, e.g. CSV."),
        Arg::string(
            &["--fields"],
            "Reference,Value,Footprint,QUANTITY,DNP",
            "FIELDS",
            "An ordered list of fields to export. Generated fields such as QUANTITY, ITEM_NUMBER, DNP, EXCLUDE_FROM_BOM, EXCLUDE_FROM_BOARD, and EXCLUDE_FROM_SIM can be specified with or without ${} delimiters.",
        ),
        Arg::string(&["--labels"], "Refs,Value,Footprint,Qty,DNP", "LABELS", "An ordered list of labels to apply the exported fields."),
        Arg::string(&["--group-by"], "", "GROUP_BY", "Fields to group references by when field values match."),
        Arg::string(&["--sort-field"], "Reference", "SORT_BY", "Field name to sort by."),
        Arg::boolean(&["--sort-asc"], true, "Sort ascending (true) or descending (false)."),
        Arg::string(&["--filter"], "", "FILTER", "Filter string to remove output lines."),
        Arg::flag(&["--exclude-dnp"], "Exclude symbols marked Do-Not-Populate."),
        Arg::flag(&["--include-excluded-from-bom"], "Deprecated.  Has no effect."),
        Arg::string(&["--field-delimiter"], ",", "FIELD_DELIM", "Separator between output fields/columns."),
        Arg::string(&["--string-delimiter"], "\"", "STR_DELIM", "Character to surround fields with."),
        Arg::string(&["--ref-delimiter"], ",", "REF_DELIM", "Character to place between individual references."),
        Arg::string(&["--ref-range-delimiter"], "-", "REF_RANGE_DELIM", "Character to place in ranges of references. Leave blank for no ranges."),
        Arg::flag(&["--keep-tabs"], "Keep tab characters from input fields. Stripped by default."),
        Arg::flag(&["--keep-line-breaks"], "Keep line break characters from input fields. Stripped by default."),
    ];
    Command::new(
        "bom",
        "Generate a Bill of Materials (BOM)",
        Action::Job(|args| {
            let mut job = ExportSchBom::default();
            job.filename = args.input.clone();
            job.base.set_configured_output_path(&args.output);
            job.variant_names = args.variants.clone();
            job.bom_preset_name = args.string("--preset");
            job.bom_fmt_preset_name = args.string("--format-preset");
            job.field_delimiter = args.string("--field-delimiter");
            job.string_delimiter = args.string("--string-delimiter");
            job.ref_delimiter = args.string("--ref-delimiter");
            job.ref_range_delimiter = args.string("--ref-range-delimiter");
            job.keep_tabs = args.flag("--keep-tabs");
            job.keep_line_breaks = args.flag("--keep-line-breaks");
            job.fields_ordered = tokenize_default(&args.string("--fields"));
            job.fields_labels = tokenize_default(&args.string("--labels"));
            if args.is_used("--fields") && !args.is_used("--labels") {
                job.fields_labels.clear();
            }
            job.fields_group_by = tokenize_default(&args.string("--group-by"));
            job.sort_field = args.string("--sort-field");
            job.sort_asc = args.boolean("--sort-asc")?;
            job.filter_string = args.string("--filter");
            job.exclude_dnp = args.flag("--exclude-dnp");
            if args.flag("--include-excluded-from-bom") {
                args.print("--include-excluded-from-bom has been deprecated as of KiCad 10.0.0.  It will have no effect.");
            }
            require_schematic_file(args)?;
            Ok(Job::ExportSchBom(job))
        }),
        arguments,
    )
}

fn netlist() -> Command {
    let arguments = vec![
        input(Io::File),
        output(Io::File),
        variants(),
        Arg::string(
            &["--format"],
            "kicadsexpr",
            "FORMAT",
            "Netlist output format, valid options: kicadsexpr, kicadxml, cadstar, orcadpcb2, spice, spicemodel, pads, allegro",
        ),
    ];
    Command::new(
        "netlist",
        "Export a netlist",
        Action::Job(|args| {
            let mut job = ExportSchNetlist::default();
            job.filename = args.input.clone();
            job.base.set_configured_output_path(&args.output);
            job.variant_names = args.variants.clone();
            require_schematic_file(args)?;
            job.format = match args.string("--format").as_str() {
                "kicadsexpr" => SchNetlistFormat::KicadSexpr,
                "kicadxml" => SchNetlistFormat::KicadXml,
                "cadstar" => SchNetlistFormat::Cadstar,
                "orcadpcb2" => SchNetlistFormat::OrcadPcb2,
                "spice" => SchNetlistFormat::Spice,
                "spicemodel" => SchNetlistFormat::SpiceModel,
                "pads" => SchNetlistFormat::Pads,
                "allegro" => SchNetlistFormat::Allegro,
                _ => return Err(Failure::new(ERR_ARGS, "Invalid format")),
            };
            Ok(Job::ExportSchNetlist(job))
        }),
        arguments,
    )
}

fn python_bom() -> Command {
    Command::new(
        "python-bom",
        "Export the legacy BOM XML format used in the schematic editor with Python scripts",
        Action::Job(|args| {
            let mut job = ExportSchPythonBom::default();
            job.filename = args.input.clone();
            job.base.set_configured_output_path(&args.output);
            require_schematic_file(args)?;
            Ok(Job::ExportSchPythonBom(job))
        }),
        vec![input(Io::File), output(Io::File)],
    )
}

fn plot_command(name: &'static str, description: &str, format: SchPlotFormat) -> Command {
    let output_io = if format == SchPlotFormat::Pdf { Io::File } else { Io::Directory };
    let mut arguments = vec![
        input(Io::File),
        output(output_io),
        drawing_sheet(),
        define_var(),
        variants(),
        Arg::string(&["-t", "--theme"], "", "THEME_NAME", "Color theme to use (will default to schematic settings)"),
        Arg::flag(&["-b", "--black-and-white"], "Black and white only"),
        Arg::flag(&["-e", "--exclude-drawing-sheet"], "No drawing sheet"),
        Arg::string(&["--default-font"], "", "", "Default font name"),
        Arg::flag(&["--draw-hop-over"], "Draw hop over at wire crossings"),
    ];
    if format == SchPlotFormat::Pdf {
        arguments.push(Arg::flag(&["--exclude-pdf-property-popups"], "Do not generate property popups in PDF"));
        arguments.push(Arg::flag(&["--exclude-pdf-hierarchical-links"], "Do not generate clickable links for hierarchical elements in PDF"));
        arguments.push(Arg::flag(&["--exclude-pdf-metadata"], "Do not generate PDF metadata from AUTHOR and SUBJECT variables"));
    }
    if matches!(format, SchPlotFormat::Pdf | SchPlotFormat::Post | SchPlotFormat::Svg) {
        arguments.push(Arg::flag(&["-n", "--no-background-color"], "Avoid setting a background color (regardless of theme)"));
    }
    arguments.push(Arg::string(
        &["--pages"],
        "",
        "PAGE_LIST",
        "List of page numbers separated by comma to print, blank or unspecified is equivalent to all pages",
    ));
    if format == SchPlotFormat::Hpgl {
        arguments.push(Arg::float(&["-p", "--pen-size"], 0.5, "PEN_SIZE", "Deprecated.  Has no effect."));
        arguments.push(Arg::int(&["-r", "--origin"], 1, "ORIGIN", "Deprecated.  Has no effect."));
    }
    let build: crate::cli::JobBuilder = match format {
        SchPlotFormat::Hpgl => |_| Err(Failure::new(ERR_ARGS, "Plotting to HPGL is no longer supported as of KiCad 10.0.")),
        SchPlotFormat::Pdf => |args| build_plot(args, SchPlotFormat::Pdf),
        SchPlotFormat::Post => |args| build_plot(args, SchPlotFormat::Post),
        SchPlotFormat::Svg => |args| build_plot(args, SchPlotFormat::Svg),
        SchPlotFormat::Dxf => |args| build_plot(args, SchPlotFormat::Dxf),
    };
    Command::new(name, description, Action::Job(build), arguments)
}

fn build_plot(args: &mut Args, format: SchPlotFormat) -> Result<Job, Failure> {
    require_schematic_file(args)?;
    let pages: Vec<String> = tokenize_strtok(&args.string("--pages")).iter().map(|page| page.trim().to_owned()).collect();
    let mut job = ExportSchPlot::new(format);
    let plot = &mut job.plot;
    plot.filename = args.input.clone();
    plot.plot_format = format;
    plot.plot_drawing_sheet = !args.flag("--exclude-drawing-sheet");
    plot.page_size_select = SchPageSize::Auto;
    plot.default_font = args.string("--default-font");
    plot.show_hop_over = args.flag("--draw-hop-over");
    if matches!(format, SchPlotFormat::Pdf | SchPlotFormat::Post | SchPlotFormat::Svg) {
        plot.use_background_color = !args.flag("--no-background-color");
    }
    plot.black_and_white = args.flag("--black-and-white");
    plot.theme = args.string("--theme");
    plot.plot_all = pages.is_empty();
    plot.plot_pages = pages;
    plot.drawing_sheet = args.drawing_sheet.clone();
    plot.variant_names = args.variants.clone();
    if format == SchPlotFormat::Pdf {
        plot.pdf_property_popups = !args.flag("--exclude-pdf-property-popups");
        plot.pdf_hierarchical_links = !args.flag("--exclude-pdf-hierarchical-links");
        plot.pdf_metadata = !args.flag("--exclude-pdf-metadata");
    }
    job.base.set_configured_output_path(&args.output);
    job.base.var_overrides = args.define_vars.clone();
    Ok(Job::ExportSchPlot(job))
}

pub fn sch_commands() -> (Command, Command, Command) {
    let export = vec![
        plot_command("dxf", "Export DXF", SchPlotFormat::Dxf),
        plot_command("hpgl", "Export HPGL", SchPlotFormat::Hpgl),
        netlist(),
        plot_command("pdf", "Export PDF", SchPlotFormat::Pdf),
        plot_command("ps", "Export PS", SchPlotFormat::Post),
        bom(),
        python_bom(),
        plot_command("svg", "Export SVG", SchPlotFormat::Svg),
    ];
    (erc(), Command::group("export", "Export utilities (netlist, pdf, bom, etc)", export), upgrade())
}
