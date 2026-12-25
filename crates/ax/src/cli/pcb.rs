// Port of KiCad 10.0.8 kicad/cli/command_pcb_drc.cpp, command_pcb_import.cpp, command_pcb_upgrade.cpp and
// command_pcb_export_{drill,dxf,gencad,gerber,gerbers,hpgl,ipc2581,ipcd356,odb,pdf,pos,ps,stats,svg}.cpp.

use kelvin_engine::jobs::*;

use crate::cli::argparse::{Action, Arg, Command};
use crate::cli::common::*;

const DEPRECATED_NOTICE: [&str; 2] = [
    "\u{1b}[33;1mThis command has deprecated behavior as of KiCad 9.0, the default behavior of this command will change in a future release.\u{1b}[0m",
    "\u{1b}[33;1mThe new behavior will match --mode-multi\u{1b}[0m",
];

fn drill_marks(value: i64) -> DrillMarks {
    match value {
        0 => DrillMarks::None,
        1 => DrillMarks::Small,
        _ => DrillMarks::Full,
    }
}

pub fn rc_severity(args: &Args, rc: &mut RulesCheck) {
    let mut severity = 0;
    if args.flag("--severity-all") {
        severity = RPT_SEVERITY_ERROR | RPT_SEVERITY_WARNING | RPT_SEVERITY_EXCLUSION;
    }
    if args.flag("--severity-error") {
        severity |= RPT_SEVERITY_ERROR;
    }
    if args.flag("--severity-warning") {
        severity |= RPT_SEVERITY_WARNING;
    }
    if args.flag("--severity-exclusions") {
        severity |= RPT_SEVERITY_EXCLUSION;
    }
    if severity != 0 {
        rc.severity = severity;
    }
}

pub fn rc_units(args: &Args, rc: &mut RulesCheck) -> Result<(), Failure> {
    match args.string("--units").as_str() {
        "mm" => rc.units = RcUnits::Mm,
        "in" => rc.units = RcUnits::Inch,
        "mils" => rc.units = RcUnits::Mils,
        "" => {}
        _ => return Err(Failure::new(ERR_ARGS, "Invalid units specified")),
    }
    Ok(())
}

pub fn rc_format(args: &Args, rc: &mut RulesCheck) -> Result<(), Failure> {
    match args.string("--format").as_str() {
        "report" => rc.format = RcFormat::Report,
        "json" => rc.format = RcFormat::Json,
        _ => return Err(Failure::new(ERR_ARGS, "Invalid report format")),
    }
    Ok(())
}

pub fn rc_severity_flags(kind: &str) -> Vec<Arg> {
    vec![
        Arg::flag(&["--severity-all"], &format!("Report all {kind} violations, this is equivalent to including all the other severity arguments")),
        Arg::flag(&["--severity-error"], &format!("Report all {kind} error level violations, this can be combined with the other severity arguments")),
        Arg::flag(&["--severity-warning"], &format!("Report all {kind} warning level violations, this can be combined with the other severity arguments")),
        Arg::flag(&["--severity-exclusions"], &format!("Report all excluded {kind} violations, this can be combined with the other severity arguments")),
        Arg::flag(&["--exit-code-violations"], &format!("Return a nonzero exit code if {kind} violations exist")),
    ]
}

fn drc() -> Command {
    let mut arguments = vec![input(Io::File), output(Io::File), define_var()];
    arguments.push(Arg::string(&["--format"], "report", "FORMAT", "Output file format, options: json, report"));
    arguments.push(Arg::flag(&["--all-track-errors"], "Report all errors for each track"));
    arguments.push(Arg::flag(&["--schematic-parity"], "Test for parity between PCB and schematic"));
    arguments.push(Arg::string(&["--units"], "mm", "UNITS", "Report units; valid options: in, mm, mils"));
    arguments.extend(rc_severity_flags("DRC"));
    arguments.push(Arg::flag(&["--refill-zones"], "Refill zones before running DRC"));
    arguments.push(Arg::flag(&["--save-board"], "Save the board after DRC, must be used with --refill-zones"));
    Command::new(
        "drc",
        "Runs the Design Rules Check (DRC) on the PCB and creates a report",
        Action::Job(|args| {
            let mut job = PcbDrc::default();
            job.base.set_configured_output_path(&args.output);
            job.rc.filename = args.input.clone();
            job.base.var_overrides = args.define_vars.clone();
            job.report_all_track_errors = args.flag("--all-track-errors");
            job.rc.exit_code_violations = args.flag("--exit-code-violations");
            rc_severity(args, &mut job.rc);
            rc_units(args, &mut job.rc)?;
            rc_format(args, &mut job.rc)?;
            job.parity = args.flag("--schematic-parity");
            job.refill_zones = args.flag("--refill-zones");
            job.save_board = args.flag("--save-board");
            Ok(Job::PcbDrc(job))
        }),
        arguments,
    )
}

fn import() -> Command {
    let arguments = vec![
        input(Io::File),
        output(Io::File),
        Arg::string(
            &["--format"],
            "auto",
            "FORMAT",
            "Input format hint: auto, pads, altium, eagle, cadstar, fabmaster, pcad, solidworks (default: auto)",
        ),
        Arg::string(&["--report-format"], "none", "FORMAT", "Import report format: none, json, text (default: none)"),
        Arg::string(&["--report-file"], "", "FILE", "File path for import report (default: stdout)"),
    ];
    Command::new(
        "import",
        "Import a non-KiCad PCB file to KiCad format",
        Action::Job(|args| {
            let mut job = PcbImport::default();
            job.input_file = args.input.clone();
            job.base.set_configured_output_path(&args.output);
            let format = args.string("--format");
            job.format = match format.as_str() {
                "auto" => ImportFormat::Auto,
                "pads" => ImportFormat::PadsAscii,
                "altium" => ImportFormat::Altium,
                "eagle" => ImportFormat::Eagle,
                "cadstar" => ImportFormat::Cadstar,
                "fabmaster" => ImportFormat::Fabmaster,
                "pcad" => ImportFormat::Pcad,
                "solidworks" => ImportFormat::Solidworks,
                _ => return Err(Failure::new(ERR_ARGS, &format!("Invalid format: {format}"))),
            };
            let report_format = args.string("--report-format");
            job.report_format = match report_format.as_str() {
                "none" => ImportReportFormat::None,
                "json" => ImportReportFormat::Json,
                "text" => ImportReportFormat::Text,
                _ => return Err(Failure::new(ERR_ARGS, &format!("Invalid report format: {report_format}"))),
            };
            job.report_file = args.string("--report-file");
            Ok(Job::PcbImport(job))
        }),
        arguments,
    )
}

fn upgrade() -> Command {
    let arguments = vec![input(Io::File), Arg::flag(&["--force"], "Forces the board file to be resaved regardless of versioning")];
    Command::new(
        "upgrade",
        "Upgrade the board file's format to the latest one",
        Action::Job(|args| {
            let mut job = PcbUpgrade::default();
            job.filename = args.input.clone();
            job.force = args.flag("--force");
            require_board_file(args)?;
            Ok(Job::PcbUpgrade(job))
        }),
        arguments,
    )
}

fn drill() -> Command {
    let arguments = vec![
        input(Io::File),
        output(Io::Directory),
        Arg::string(&["--format"], "excellon", "FORMAT", "Valid options excellon, gerber."),
        Arg::string(&["--drill-origin"], "absolute", "DRILL_ORIGIN", "Valid options are: absolute, plot"),
        Arg::string(
            &["--excellon-zeros-format"],
            "decimal",
            "ZEROS_FORMAT",
            "Valid options are: decimal, suppressleading, suppresstrailing, keep.",
        ),
        Arg::string(&["--excellon-oval-format"], "alternate", "OVAL_FORMAT", "Valid options are: route, alternate."),
        Arg::string(&["-u", "--excellon-units"], "mm", "UNITS", "Output units, valid options: in, mm"),
        Arg::flag(&["--excellon-mirror-y"], "Mirror Y axis"),
        Arg::flag(&["--excellon-min-header"], "Minimal header"),
        Arg::flag(&["--excellon-separate-th"], "Generate independent files for NPTH and PTH holes"),
        Arg::flag(&["--generate-map"], "Generate map / summary of drill hits"),
        Arg::flag(&["--generate-report"], "Generate report of drill hits"),
        Arg::string(&["--report-path"], "", "REPORT_FILE", "Report output file path"),
        Arg::flag(&["--generate-tenting"], "Generate a file specifically for tenting"),
        Arg::string(&["--map-format"], "pdf", "MAP_FORMAT", "Valid options: pdf, gerberx2, ps, dxf, svg"),
        Arg::int(&["--gerber-precision"], 6, "", "Precision of Gerber coordinates (5 or 6)"),
    ];
    Command::new(
        "drill",
        "Generate Drill Files",
        Action::Job(|args| {
            let mut job = ExportPcbDrill::default();
            job.filename = args.input.clone();
            job.base.set_configured_output_path(&args.output);
            job.format = match args.string("--format").as_str() {
                "excellon" => DrillFormat::Excellon,
                "gerber" => DrillFormat::Gerber,
                _ => return Err(Failure::new(ERR_ARGS, "Invalid drill format")),
            };
            job.drill_units = match args.string("--excellon-units").as_str() {
                "mm" => DrillUnits::Mm,
                "in" => DrillUnits::Inch,
                _ => return Err(Failure::new(ERR_ARGS, "Invalid units specified")),
            };
            job.zero_format = match args.string("--excellon-zeros-format").as_str() {
                "decimal" => ZerosFormat::Decimal,
                "suppressleading" => ZerosFormat::SuppressLeading,
                "suppresstrailing" => ZerosFormat::SuppressTrailing,
                "keep" => ZerosFormat::KeepZeros,
                _ => return Err(Failure::new(ERR_ARGS, "Invalid zeros format specified")),
            };
            job.excellon_oval_drill_route = match args.string("--excellon-oval-format").as_str() {
                "route" => true,
                "alternate" => false,
                _ => return Err(Failure::new(ERR_ARGS, "Invalid oval drill format specified")),
            };
            job.map_format = match args.string("--map-format").as_str() {
                "pdf" => DrillMapFormat::Pdf,
                "ps" => DrillMapFormat::Postscript,
                "gerberx2" => DrillMapFormat::GerberX2,
                "dxf" => DrillMapFormat::Dxf,
                "svg" => DrillMapFormat::Svg,
                _ => return Err(Failure::new(ERR_ARGS, "Invalid map format specified")),
            };
            job.drill_origin = match args.string("--drill-origin").as_str() {
                "absolute" => DrillOrigin::Abs,
                "plot" => DrillOrigin::Plot,
                _ => return Err(Failure::new(ERR_ARGS, "Invalid origin mode specified")),
            };
            job.excellon_mirror_y = args.flag("--excellon-mirror-y");
            job.excellon_minimal_header = args.flag("--excellon-min-header");
            job.excellon_combine_pth_npth = !args.flag("--excellon-separate-th");
            job.generate_map = args.flag("--generate-map");
            job.generate_report = args.flag("--generate-report");
            job.generate_tenting = args.flag("--generate-tenting");
            job.gerber_precision = args.int("--gerber-precision") as i32;
            if job.gerber_precision != 5 && job.gerber_precision != 6 {
                return Err(Failure::new(ERR_ARGS, "Gerber coordinate precision should be either 5 or 6"));
            }
            job.report_path = args.string("--report-path");
            if !job.generate_report && !job.report_path.is_empty() {
                args.warn("Warning: Report path supplied without --generate-report, no report will be generated");
            }
            Ok(Job::ExportPcbDrill(job))
        }),
        arguments,
    )
}

fn dxf() -> Command {
    let mut arguments = vec![input(Io::File), output(Io::Directory), layers(), common_layers(), drawing_sheet(), define_var()];
    arguments.push(exclude_refdes());
    arguments.push(exclude_value());
    arguments.extend(fab_layer_flags());
    arguments.push(subtract_soldermask());
    arguments.push(Arg::flag(&["--uc", "--use-contours"], "Plot graphic items using their contours"));
    arguments.push(Arg::flag(&["--udo", "--use-drill-origin"], "Plot using the drill/place file origin"));
    arguments.push(include_border_title());
    arguments.push(Arg::string(&["--ou", "--output-units"], "in", "UNITS", "Output units, valid options: mm, in"));
    arguments.push(drill_shape(""));
    arguments.push(mode_single());
    arguments.push(mode_multi());
    arguments.push(scale());
    arguments.push(check_zones());
    arguments.push(variants());
    Command::new(
        "dxf",
        "Generate a DXF from a list of layers",
        Action::Job(|args| {
            let mut job = ExportPcbDxf::default();
            read_plot_input(args, &mut job.base, &mut job.plot);
            read_fab_layer_flags(args, &mut job.plot);
            require_board_file(args)?;
            job.plot.plot_footprint_values = args.flag("--exclude-value");
            job.plot.plot_ref_des = !args.flag("--exclude-refdes");
            job.plot_graphic_items_using_contours = args.flag("--use-contours");
            job.polygon_mode = args.flag("--use-contours");
            job.plot.use_drill_origin = args.flag("--use-drill-origin");
            job.plot.plot_drawing_sheet = args.flag("--include-border-title");
            job.plot.subtract_solder_mask_from_silk = args.flag("--subtract-soldermask");
            job.scale = args.float("--scale");
            job.plot.check_zones_before_plot = args.flag("--check-zones");
            job.plot.drill_shape_option = drill_marks(args.int("--drill-shape-opt"));
            job.dxf_units = match args.string("--output-units").as_str() {
                "mm" => DxfUnits::Mm,
                "in" => DxfUnits::Inch,
                _ => return Err(Failure::new(ERR_ARGS, "Invalid units specified")),
            };
            read_plot_layers(args, &mut job.plot);
            if args.flag("--mode-multi") {
                job.gen_mode = DxfGenMode::Multi;
            } else if args.flag("--mode-single") {
                job.gen_mode = DxfGenMode::Single;
            } else {
                for line in DEPRECATED_NOTICE {
                    args.print(line);
                }
            }
            Ok(Job::ExportPcbDxf(job))
        }),
        arguments,
    )
}

fn gencad() -> Command {
    let mut arguments = vec![input(Io::File), output(Io::Directory), define_var()];
    arguments.push(Arg::flag(&["-f", "--flip-bottom-pads"], "Flip bottom footprint padstacks"));
    arguments.push(Arg::flag(&["", "--unique-pins"], "Generate unique pin names"));
    arguments.push(Arg::flag(&["", "--unique-footprints"], "Generate a new shape for each footprint instance (do not reuse shapes)"));
    arguments.push(Arg::flag(&["", "--use-drill-origin"], "Use drill/place file origin as origin"));
    arguments.push(Arg::flag(&["", "--store-origin-coord"], "Save the origin coordinates in the file"));
    Command::new(
        "gencad",
        "Export the PCB in Gencad format",
        Action::Job(|args| {
            let mut job = ExportPcbGencad::default();
            job.filename = args.input.clone();
            job.base.set_configured_output_path(&args.output);
            job.base.var_overrides = args.define_vars.clone();
            job.flip_bottom_pads = args.flag("--flip-bottom-pads");
            job.use_unique_pins = args.flag("--unique-pins");
            job.use_individual_shapes = args.flag("--unique-footprints");
            job.use_drill_origin = args.flag("--use-drill-origin");
            job.store_origin_coords = args.flag("--store-origin-coord");
            require_board_file(args)?;
            Ok(Job::ExportPcbGencad(job))
        }),
        arguments,
    )
}

fn gerbers() -> Command {
    let mut arguments = vec![input(Io::File), output(Io::Directory), layers(), common_layers(), drawing_sheet(), define_var()];
    arguments.push(exclude_refdes());
    arguments.push(exclude_value());
    arguments.push(include_border_title());
    arguments.extend(fab_layer_flags());
    arguments.push(Arg::flag(&["--no-x2"], "Do not use the extended X2 format"));
    arguments.push(Arg::flag(&["--no-netlist"], "Do not generate netlist attributes"));
    arguments.push(subtract_soldermask());
    arguments.push(Arg::flag(&["--disable-aperture-macros"], "Disable aperture macros"));
    arguments.push(Arg::flag(&["--use-drill-file-origin"], "Use drill/place file origin"));
    arguments.push(Arg::int(&["--precision"], 6, "PRECISION", "Precision of Gerber coordinates, valid options: 5 or 6"));
    arguments.push(Arg::flag(&["--no-protel-ext"], "Use KiCad Gerber file extension"));
    arguments.push(check_zones());
    arguments.push(variants());
    arguments.push(Arg::flag(&["--board-plot-params"], "Use the Gerber plot settings already configured in the board file"));
    arguments.push(Arg::string(&["--plot-sequence"], "", "LAYER_LIST", "Plot exactly this layer sequence into the file of its first layer").hidden());
    Command::new(
        "gerbers",
        "Plot multiple Gerbers for a PCB, including the ability to use stored board plot settings",
        Action::Job(|args| {
            let mut job = ExportPcbGerbers::default();
            read_plot_input(args, &mut job.base, &mut job.plot);
            read_fab_layer_flags(args, &mut job.plot);
            job.plot.plot_footprint_values = !args.flag("--exclude-value");
            job.plot.plot_ref_des = !args.flag("--exclude-refdes");
            job.plot.plot_drawing_sheet = args.flag("--include-border-title");
            job.gerber.disable_aperture_macros = args.flag("--disable-aperture-macros");
            job.plot.subtract_solder_mask_from_silk = args.flag("--subtract-soldermask");
            job.gerber.include_netlist_attributes = !args.flag("--no-netlist");
            job.gerber.use_x2_format = !args.flag("--no-x2");
            job.plot.use_drill_origin = args.flag("--use-drill-file-origin");
            job.gerber.use_protel_file_extension = !args.flag("--no-protel-ext");
            job.gerber.precision = args.int("--precision") as i32;
            job.plot.check_zones_before_plot = args.flag("--check-zones");
            read_plot_layers(args, &mut job.plot);
            require_board_file(args)?;
            if job.gerber.precision != 5 && job.gerber.precision != 6 {
                return Err(Failure::new(ERR_ARGS, "Gerber coordinate precision should be either 5 or 6"));
            }
            job.use_board_plot_params = args.flag("--board-plot-params");
            job.plot_sequence = Some(args.string("--plot-sequence")).filter(|sequence| !sequence.is_empty());
            Ok(Job::ExportPcbGerbers(job))
        }),
        arguments,
    )
}

fn hpgl() -> Command {
    Command::new(
        "hpgl",
        "No longer supported as of KiCad 10.0.",
        Action::Job(|_| Err(Failure::new(ERR_ARGS, "Plotting to HPGL is no longer supported as of KiCad 10.0."))),
        vec![input(Io::File), output(Io::Directory)],
    )
}

fn ipc2581() -> Command {
    let field = |name: &'static str, help: &str| Arg::string(&[name], "", "FIELD_NAME", help);
    let arguments = vec![
        input(Io::File),
        output(Io::File),
        drawing_sheet(),
        define_var(),
        Arg::int(&["--precision"], 6, "PRECISION", "Precision"),
        Arg::flag(&["--compress"], "Compress the output"),
        Arg::string(&["--version"], "C", "", "IPC-2581 standard version").with_choices(&["B", "C"]),
        Arg::string(&["--units"], "mm", "", "Units").with_choices(&["mm", "in"]),
        field("--bom-col-int-id", "Name of the part field to use for the Bill of Material Internal Id Column"),
        field("--bom-col-mfg-pn", "Name of the part field to use for the Bill of Material Manufacturer Part Number Column"),
        field("--bom-col-mfg", "Name of the part field to use for the Bill of Material Manufacturer Column"),
        field("--bom-col-dist-pn", "Name of the part field to use for the Bill of Material Distributor Part Number Column"),
        field("--bom-col-dist", "Name to insert into Bill of Material Distributor Column"),
        Arg::string(
            &["--bom-rev"],
            "",
            "REVISION",
            "BOM revision to use in the output file. Defaults to schematic revision from the project file",
        ),
        variants(),
    ];
    Command::new(
        "ipc2581",
        "Export the PCB in IPC-2581 format",
        Action::Job(|args| {
            let mut job = ExportPcbIpc2581::default();
            job.filename = args.input.clone();
            job.base.set_configured_output_path(&args.output);
            job.drawing_sheet = args.drawing_sheet.clone();
            job.base.var_overrides = args.define_vars.clone();
            job.variant = args.variant();
            require_board_file(args)?;
            job.compress = args.flag("--compress");
            job.precision = args.int("--precision") as i32;
            match args.string("--version").as_str() {
                "B" => job.version = Ipc2581Version::B,
                "C" => job.version = Ipc2581Version::C,
                _ => {}
            }
            match args.string("--units").as_str() {
                "mm" => job.units = Ipc2581Units::Mm,
                "in" => job.units = Ipc2581Units::Inch,
                _ => {}
            }
            job.col_internal_id = args.string("--bom-col-int-id");
            job.col_mfg_pn = args.string("--bom-col-mfg-pn");
            job.col_mfg = args.string("--bom-col-mfg");
            job.col_dist_pn = args.string("--bom-col-dist-pn");
            job.col_dist = args.string("--bom-col-dist");
            job.bom_rev = args.string("--bom-rev");
            Ok(Job::ExportPcbIpc2581(job))
        }),
        arguments,
    )
}

fn ipcd356() -> Command {
    Command::new(
        "ipcd356",
        "Generate IPC-D-356 netlist file",
        Action::Job(|args| {
            let mut job = ExportPcbIpcd356::default();
            job.filename = args.input.clone();
            job.base.set_configured_output_path(&args.output);
            require_board_file(args)?;
            job.do_not_export_unconnected_pads = args.flag("--do-not-export-unconnected-pads");
            Ok(Job::ExportPcbIpcd356(job))
        }),
        vec![input(Io::File), output(Io::File), Arg::flag(&["--do-not-export-unconnected-pads"], "Skip the pads without a net").hidden()],
    )
}

fn odb() -> Command {
    let arguments = vec![
        input(Io::File),
        output(Io::File),
        drawing_sheet(),
        define_var(),
        Arg::int(&["--precision"], 2, "PRECISION", "Precision"),
        Arg::string(&["--compression"], "zip", "", "Compression mode").with_choices(&["none", "zip", "tgz"]),
        Arg::string(&["--units"], "mm", "", "Units").with_choices(&["mm", "in"]),
        check_zones(),
        variants(),
    ];
    Command::new(
        "odb",
        "Export the PCB in ODB++ format",
        Action::Job(|args| {
            let mut job = ExportPcbOdb::default();
            job.filename = args.input.clone();
            job.base.set_configured_output_path(&args.output);
            job.drawing_sheet = args.drawing_sheet.clone();
            job.base.var_overrides = args.define_vars.clone();
            job.variant = args.variant();
            require_board_file(args)?;
            job.precision = args.int("--precision") as i32;
            job.check_zones_before_export = args.flag("--check-zones");
            match args.string("--units").as_str() {
                "mm" => job.units = OdbUnits::Mm,
                "in" => job.units = OdbUnits::Inch,
                _ => {}
            }
            match args.string("--compression").to_lowercase().as_str() {
                "zip" => job.compression_mode = OdbCompression::Zip,
                "tgz" => job.compression_mode = OdbCompression::Tgz,
                "none" => job.compression_mode = OdbCompression::None,
                _ => {}
            }
            Ok(Job::ExportPcbOdb(job))
        }),
        arguments,
    )
}

fn page_plot_arguments() -> Vec<Arg> {
    let mut arguments = vec![input(Io::File), output(Io::Directory), layers(), common_layers(), drawing_sheet(), define_var()];
    arguments.push(Arg::flag(&["-m", "--mirror"], "Mirror the board (useful for trying to show bottom layers)"));
    arguments.push(exclude_refdes());
    arguments.push(exclude_value());
    arguments.push(include_border_title());
    arguments.push(subtract_soldermask());
    arguments.extend(fab_layer_flags());
    arguments.push(Arg::flag(&["-n", "--negative"], NEGATIVE_DESC));
    arguments.push(Arg::flag(&["--black-and-white"], BLACK_AND_WHITE_DESC));
    arguments.push(Arg::string(&["-t", "--theme"], "", "THEME_NAME", "Color theme to use (will default to PCB Editor settings)"));
    arguments.push(drill_shape(""));
    arguments.push(mode_single());
    arguments
}

fn read_page_plot(args: &Args, plot: &mut PcbPlot) -> (String, f64) {
    plot.plot_footprint_values = !args.flag("--exclude-value");
    plot.plot_ref_des = !args.flag("--exclude-refdes");
    plot.plot_drawing_sheet = args.flag("--include-border-title");
    plot.subtract_solder_mask_from_silk = args.flag("--subtract-soldermask");
    plot.mirror = args.flag("--mirror");
    plot.black_and_white = args.flag("--black-and-white");
    plot.negative = args.flag("--negative");
    plot.check_zones_before_plot = args.flag("--check-zones");
    read_fab_layer_flags(args, plot);
    plot.drill_shape_option = drill_marks(args.int("--drill-shape-opt"));
    (args.string("--theme"), args.float("--scale"))
}

fn pdf() -> Command {
    let mut arguments = page_plot_arguments();
    arguments.push(Arg::flag(&["--mode-separate"], "Plot the layers to individual PDF files"));
    arguments.push(Arg::flag(&["--mode-multipage"], "Plot the layers to a single PDF file with multiple pages"));
    arguments.push(scale());
    arguments.push(Arg::string(
        &["--bg-color"],
        "",
        "COLOR",
        "Background color, can be in hex #rrggbb, #rrggbbaa; or css rgb(r,g,b), rgba(r,g,b,a) format",
    ));
    arguments.push(check_zones());
    arguments.push(Arg::flag(&["--no-property-popups"], "Suppress footprint property popups"));
    arguments.push(variants());
    Command::new(
        "pdf",
        "Generate PDF from a list of layers",
        Action::Job(|args| {
            let mut job = ExportPcbPdf::default();
            read_plot_input(args, &mut job.base, &mut job.plot);
            require_board_file(args)?;
            (job.color_theme, job.scale) = read_page_plot(args, &mut job.plot);
            if args.flag("--no-property-popups") {
                job.pdf_front_fp_property_popups = false;
                job.pdf_back_fp_property_popups = false;
            }
            let background = args.string("--bg-color");
            if !background.is_empty() {
                job.pdf_background_color = background;
            }
            let multi = args.flag("--mode-multipage");
            let separate = args.flag("--mode-separate");
            let single = args.flag("--mode-single");
            if multi && separate {
                return Err(Failure::new(ERR_ARGS, "Cannot use more than one mode flag"));
            }
            read_plot_layers(args, &mut job.plot);
            if multi {
                job.pdf_gen_mode = PdfGenMode::OnePagePerLayerOneFile;
                job.pdf_single = true;
            } else if separate {
                job.pdf_gen_mode = PdfGenMode::AllLayersSeparateFile;
            } else if single {
                job.pdf_gen_mode = PdfGenMode::AllLayersOneFile;
            }
            Ok(Job::ExportPcbPdf(job))
        }),
        arguments,
    )
}

fn pos() -> Command {
    let arguments = vec![
        input(Io::File),
        output(Io::File),
        Arg::string(&["--side"], "both", "", "Valid options: front, back, both. Gerber format only supports \"front\" or \"back\"."),
        Arg::string(&["--format"], "ascii", "FORMAT", "Valid options: ascii, csv, gerber"),
        Arg::string(&["--units"], "in", "UNITS", "Output units; ascii or csv format only; valid options: in, mm"),
        Arg::flag(&["--bottom-negate-x"], "Use negative X coordinates for footprints on bottom layer (ascii or csv formats only)"),
        Arg::flag(&["--use-drill-file-origin"], "Use drill/place file origin (ascii or csv only)"),
        Arg::flag(&["--smd-only"], "Include only SMD footprints (ascii or csv only)"),
        Arg::flag(&["--exclude-fp-th"], "Exclude all footprints with through-hole pads (ascii or csv only)"),
        Arg::flag(&["--exclude-dnp"], "Exclude all footprints with the Do Not Populate flag set"),
        Arg::flag(&["--gerber-board-edge"], "Include board edge layer (Gerber only)"),
        variants(),
    ];
    Command::new(
        "pos",
        "Generate Position File",
        Action::Job(|args| {
            let mut job = ExportPcbPos::default();
            job.filename = args.input.clone();
            job.base.set_configured_output_path(&args.output);
            require_board_file(args)?;
            job.negate_bottom_x = args.flag("--bottom-negate-x");
            job.single_file = true;
            job.naked_filename = true;
            job.smd_only = args.flag("--smd-only");
            job.exclude_footprints_with_th = args.flag("--exclude-fp-th");
            job.use_drill_place_file_origin = args.flag("--use-drill-file-origin");
            job.exclude_dnp = args.flag("--exclude-dnp");
            job.gerber_board_edge = args.flag("--gerber-board-edge");
            job.variant = args.variant();
            job.format = match args.string("--format").as_str() {
                "ascii" => PosFormat::Ascii,
                "csv" => PosFormat::Csv,
                "gerber" => PosFormat::Gerber,
                _ => return Err(Failure::new(ERR_ARGS, "Invalid format")),
            };
            job.units = match args.string("--units").as_str() {
                "mm" => PosUnits::Mm,
                "in" => PosUnits::Inch,
                _ => return Err(Failure::new(ERR_ARGS, "Invalid units specified")),
            };
            job.side = match args.string("--side").as_str() {
                "both" => {
                    if job.format == PosFormat::Gerber {
                        return Err(Failure::new(ERR_ARGS, "\"both\" not supported for Gerber format"));
                    }
                    PosSide::Both
                }
                "front" => PosSide::Front,
                "back" => PosSide::Back,
                _ => return Err(Failure::new(ERR_ARGS, "Invalid side specified")),
            };
            Ok(Job::ExportPcbPos(job))
        }),
        arguments,
    )
}

fn ps() -> Command {
    let mut arguments = page_plot_arguments();
    arguments.push(mode_multi());
    arguments.push(Arg::float(
        &["-C", "--track-width-correction"],
        0.0,
        "TRACK_COR",
        "Track width correction [mm]. Used to compensate errors in track widths, pad and via sizes.",
    ));
    arguments.push(Arg::float(&["-X", "--x-scale-factor"], 1.0, "X_SCALE", "X scale adjust for exact scale."));
    arguments.push(Arg::float(&["-Y", "--y-scale-factor"], 1.0, "Y_SCALE", "Y scale adjust for exact scale."));
    arguments.push(Arg::flag(&["-A", "--force-a4"], "Force A4 paper size."));
    arguments.push(scale());
    arguments.push(check_zones());
    arguments.push(variants());
    Command::new(
        "ps",
        "Generate Postscript from a list of layers",
        Action::Job(|args| {
            let mut job = ExportPcbPs::default();
            read_plot_input(args, &mut job.base, &mut job.plot);
            require_board_file(args)?;
            (job.color_theme, job.scale) = read_page_plot(args, &mut job.plot);
            read_plot_layers(args, &mut job.plot);
            if args.flag("--mode-multi") {
                job.gen_mode = PsGenMode::Multi;
            } else if args.flag("--mode-single") {
                job.gen_mode = PsGenMode::Single;
            }
            job.track_width_correction = args.float("--track-width-correction");
            job.x_scale_adjust = args.float("--x-scale-factor");
            job.y_scale_adjust = args.float("--y-scale-factor");
            job.force_a4 = args.flag("--force-a4");
            Ok(Job::ExportPcbPs(job))
        }),
        arguments,
    )
}

fn stats() -> Command {
    let arguments = vec![
        input(Io::File),
        output(Io::File),
        Arg::string(&["--format"], "report", "FORMAT", "Output file format, options: json, report"),
        Arg::string(&["--units"], "mm", "UNITS", "Report units; valid options: in, mm"),
        Arg::flag(&["--exclude-footprints-without-pads"], "Exclude footprints without pads"),
        Arg::flag(&["--subtract-holes-from-board"], "Subtract holes from the board area"),
        Arg::flag(&["--subtract-holes-from-copper"], "Subtract holes from copper areas"),
    ];
    Command::new(
        "stats",
        "Generate a board statistics report",
        Action::Job(|args| {
            let mut job = ExportPcbStats::default();
            job.filename = args.input.clone();
            require_board_file(args)?;
            job.exclude_footprints_without_pads = args.flag("--exclude-footprints-without-pads");
            job.subtract_holes_from_board_area = args.flag("--subtract-holes-from-board");
            job.subtract_holes_from_copper_areas = args.flag("--subtract-holes-from-copper");
            job.format = match args.string("--format").as_str() {
                "report" => StatsFormat::Report,
                "json" => StatsFormat::Json,
                _ => return Err(Failure::new(ERR_ARGS, "Invalid report format")),
            };
            job.units = match args.string("--units").as_str() {
                "mm" => StatsUnits::Mm,
                "in" | "inch" => StatsUnits::Inch,
                _ => return Err(Failure::new(ERR_ARGS, "Invalid units specified")),
            };
            job.base.set_configured_output_path(&args.output);
            Ok(Job::ExportPcbStats(job))
        }),
        arguments,
    )
}

fn svg() -> Command {
    let mut arguments = vec![input(Io::File), output(Io::Directory), layers(), common_layers(), drawing_sheet(), define_var()];
    arguments.push(subtract_soldermask());
    arguments.push(Arg::flag(&["-m", "--mirror"], "Mirror the board (useful for trying to show bottom layers)"));
    arguments.push(Arg::string(&["-t", "--theme"], "", "THEME_NAME", "Color theme to use (will default to PCB editor settings)"));
    arguments.push(Arg::flag(&["-n", "--negative"], NEGATIVE_DESC));
    arguments.push(Arg::flag(&["--black-and-white"], BLACK_AND_WHITE_DESC));
    arguments.extend(fab_layer_flags());
    arguments.push(Arg::int(
        &["--page-size-mode"],
        0,
        "MODE",
        "Set page sizing mode (0 = page with frame and title block, 1 = current page size, 2 = board area only)",
    ));
    arguments.push(Arg::flag(&["--fit-page-to-board"], "Fit the page to the board"));
    arguments.push(Arg::flag(&["--exclude-drawing-sheet"], "No drawing sheet"));
    arguments.push(drill_shape("SHAPE_OPTION"));
    arguments.push(mode_single());
    arguments.push(mode_multi());
    arguments.push(scale());
    arguments.push(check_zones());
    arguments.push(variants());
    Command::new(
        "svg",
        "Generate SVG outputs of a given layer list",
        Action::Job(|args| {
            let mut job = ExportPcbSvg::default();
            read_plot_input(args, &mut job.base, &mut job.plot);
            job.plot.mirror = args.flag("--mirror");
            job.plot.black_and_white = args.flag("--black-and-white");
            job.plot.negative = args.flag("--negative");
            read_fab_layer_flags(args, &mut job.plot);
            job.plot.drill_shape_option = drill_marks(args.int("--drill-shape-opt"));
            job.plot.subtract_solder_mask_from_silk = args.flag("--subtract-soldermask");
            job.scale = args.float("--scale");
            job.plot.check_zones_before_plot = args.flag("--check-zones");
            job.fit_page_to_board = args.flag("--fit-page-to-board");
            match args.int("--page-size-mode") {
                0 => job.plot.plot_drawing_sheet = true,
                1 => job.plot.plot_drawing_sheet = false,
                2 => {
                    job.fit_page_to_board = true;
                    job.plot.plot_drawing_sheet = false;
                }
                _ => {}
            }
            job.color_theme = args.string("--theme");
            job.plot.plot_drawing_sheet = !args.flag("--exclude-drawing-sheet");
            read_plot_layers(args, &mut job.plot);
            require_board_file(args)?;
            if args.flag("--mode-multi") {
                job.gen_mode = SvgGenMode::Multi;
            } else if args.flag("--mode-single") {
                job.gen_mode = SvgGenMode::Single;
            } else if job.gen_mode == SvgGenMode::Single {
                for line in DEPRECATED_NOTICE {
                    args.print(line);
                }
            }
            Ok(Job::ExportPcbSvg(job))
        }),
        arguments,
    )
}

pub fn export_commands() -> Vec<Command> {
    vec![drill(), dxf(), gerbers(), hpgl(), gencad(), ipc2581(), ipcd356(), odb(), pdf(), pos(), ps(), stats(), svg()]
}

pub fn pcb_commands() -> (Command, Command, Command) {
    (drc(), import(), upgrade())
}
