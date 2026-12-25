// Port of KiCad 10.0.8 kicad/cli/command.h, command.cpp, command_pcb_export_base.h and exit_codes.h.

use std::collections::BTreeMap;
use std::path::Path;

use kelvin_engine::jobs::{JobBase, PcbPlot};
use kelvin_engine::pcb::export::{Reporter, Severity};

use crate::cli::argparse::{Arg, Command, Parsed, parse_float, parse_int};

pub const EXIT_OK: i32 = 0;
pub const ERR_ARGS: i32 = 1;
pub const ERR_UNKNOWN: i32 = 2;
pub const ERR_INVALID_INPUT_FILE: i32 = 3;
pub const ERR_INVALID_OUTPUT_CONFLICT: i32 = 4;
pub const ERR_RC_VIOLATIONS: i32 = 5;
pub const ERR_JOBS_RUN_FAILED: i32 = 6;
pub const ERR_NOT_IMPLEMENTED: i32 = 70;

#[derive(Debug, Clone, PartialEq)]
pub struct Failure {
    pub code: i32,
    pub message: Option<String>,
}

impl Failure {
    pub fn new(code: i32, message: &str) -> Failure {
        Failure { code, message: Some(message.to_string()) }
    }

    pub fn silent(code: i32) -> Failure {
        Failure { code, message: None }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Io {
    File,
    Directory,
    FileOrDirectory,
}

pub fn board_read_error(reporter: &Reporter) -> String {
    reporter
        .messages
        .iter()
        .rev()
        .find(|(severity, _)| *severity == Severity::Error)
        .map(|(_, message)| {
            let text = message.trim_end_matches('\n');
            text.strip_prefix("Failed to load board: ").unwrap_or(text).to_string()
        })
        .unwrap_or_else(|| "unknown error".to_string())
}

pub fn input(io: Io) -> Arg {
    match io {
        Io::File => Arg::positional("input", "INPUT_FILE", "Input file"),
        Io::Directory => Arg::positional("input", "INPUT_DIR", "Input directory"),
        Io::FileOrDirectory => Arg::positional("input", "INPUT_FILE_OR_DIR", "Input file or directory"),
    }
}

pub fn output(io: Io) -> Arg {
    match io {
        Io::File => Arg::string(&["-o", "--output"], "", "OUTPUT_FILE", "Output file"),
        Io::Directory => Arg::string(&["-o", "--output"], "", "OUTPUT_DIR", "Output directory"),
        Io::FileOrDirectory => Arg::string(&["-o", "--output"], "", "OUTPUT_FILE_OR_DIR", "Output file or directory"),
    }
}

pub fn drawing_sheet() -> Arg {
    Arg::string(
        &["--drawing-sheet"],
        "",
        "SHEET_PATH",
        "Path to drawing sheet, this overrides any existing project defined sheet when used",
    )
}

pub fn define_var() -> Arg {
    Arg::list(
        &["--define-var", "-D"],
        "KEY=VALUE",
        "Overrides or adds project variables, can be used multiple times to declare multiple variables.\nUse in the format of '--define-var key=value' or '-D key=value'",
    )
}

pub fn variants() -> Arg {
    Arg::list(
        &["--variant"],
        "",
        "The variant name(s) to output, can be used multiple times to specify multiple variants.\nWhen specifying multiple variants, use ${VARIANT} in the output path to generate separate files for each variant.\nWhen no --variant argument is provided, the default variant is output.",
    )
}

pub fn layers() -> Arg {
    Arg::string(
        &["-l", "--layers"],
        "",
        "LAYER_LIST",
        "Comma separated list of untranslated layer names to include such as F.Cu,B.Cu",
    )
}

pub fn common_layers() -> Arg {
    Arg::string(
        &["--cl", "--common-layers"],
        "",
        "COMMON_LAYER_LIST",
        "Layers to include on each plot, comma separated list of untranslated layer names to include such as F.Cu,B.Cu",
    )
}

pub const SKETCH_PADS_DESC: &str = "Draw pad outlines and their numbers on front and back fab layers";
pub const HIDE_DNP_DESC: &str = "Don't plot text & graphics of DNP footprints on fab layers";
pub const SKETCH_DNP_DESC: &str = "Plot graphics of DNP footprints in sketch mode on fab layers";
pub const CROSSOUT_DNP_DESC: &str = "Plot an 'X' over the courtyard of DNP footprints on fab layers, and strikeout their reference designators";
pub const BLACK_AND_WHITE_DESC: &str = "Black and white only";
pub const DRILL_SHAPE_DESC: &str = "Set pad/via drill shape option (0 = no shape, 1 = small shape, 2 = actual shape)";
pub const NEGATIVE_DESC: &str = "Plot as negative (useful for directly etching from the export)";
pub const SCALE_DESC: &str = "Scale for the PCB, not for the border and title. Use 0 for autoscale";
pub const CHECK_ZONES_DESC: &str = "Check and refill zones if required";

pub fn exclude_refdes() -> Arg {
    Arg::flag(&["--erd", "--exclude-refdes"], "Exclude the reference designator text")
}

pub fn exclude_value() -> Arg {
    Arg::flag(&["--ev", "--exclude-value"], "Exclude the value text")
}

pub fn include_border_title() -> Arg {
    Arg::flag(&["--ibt", "--include-border-title"], "Include the border and title block")
}

pub fn subtract_soldermask() -> Arg {
    Arg::flag(&["--subtract-soldermask"], "Subtract soldermask from silkscreen")
}

pub fn fab_layer_flags() -> Vec<Arg> {
    vec![
        Arg::flag(&["--sp", "--sketch-pads-on-fab-layers"], SKETCH_PADS_DESC),
        Arg::flag(&["--hdnp", "--hide-DNP-footprints-on-fab-layers"], HIDE_DNP_DESC),
        Arg::flag(&["--sdnp", "--sketch-DNP-footprints-on-fab-layers"], SKETCH_DNP_DESC),
        Arg::flag(&["--cdnp", "--crossout-DNP-footprints-on-fab-layers"], CROSSOUT_DNP_DESC),
    ]
}

pub fn check_zones() -> Arg {
    Arg::flag(&["--check-zones"], CHECK_ZONES_DESC)
}

pub fn drill_shape(metavar: &'static str) -> Arg {
    Arg::int(&["--drill-shape-opt"], 2, metavar, DRILL_SHAPE_DESC)
}

pub fn mode_single() -> Arg {
    Arg::flag(
        &["--mode-single"],
        "Generates a single file with the output arg path acting as the complete directory and filename path. COMMON_LAYER_LIST does not function in this mode. Instead LAYER_LIST controls all layers plotted.",
    )
}

pub fn mode_multi() -> Arg {
    Arg::flag(
        &["--mode-multi"],
        "Generates one or more files with behavior similar to the KiCad GUI plotting. The given output path specifies a directory in which files may be output.",
    )
}

pub fn scale() -> Arg {
    Arg::float(&["--scale"], 1.0, "SCALE", SCALE_DESC)
}

pub struct Args<'a> {
    command: &'a Command,
    parsed: &'a Parsed,
    path: String,
    pub input: String,
    pub output: String,
    pub drawing_sheet: String,
    pub define_vars: BTreeMap<String, String>,
    pub variants: Vec<String>,
    pub stdout: Vec<String>,
    pub stderr: Vec<String>,
}

impl<'a> Args<'a> {
    fn lookup(&self, name: &str) -> (&'a Arg, &'a crate::cli::argparse::ArgState) {
        let index = self
            .command
            .arguments
            .iter()
            .position(|a| a.key() == name || a.names.contains(&name))
            .unwrap_or_else(|| panic!("command `{}` has no argument `{name}`", self.command.name));
        (&self.command.arguments[index], &self.parsed.states[index])
    }

    pub fn has(&self, name: &str) -> bool {
        self.command.argument(name).is_some()
    }

    pub fn is_used(&self, name: &str) -> bool {
        self.lookup(name).1.used
    }

    pub fn flag(&self, name: &str) -> bool {
        self.lookup(name).1.used
    }

    pub fn string(&self, name: &str) -> String {
        let (arg, state) = self.lookup(name);
        match (state.values.first(), &arg.kind) {
            (Some(value), _) => value.clone(),
            (None, crate::cli::argparse::Kind::Str(default)) => default.to_string(),
            _ => String::new(),
        }
    }

    pub fn int(&self, name: &str) -> i64 {
        let (arg, state) = self.lookup(name);
        match (state.values.first(), &arg.kind) {
            (Some(value), _) => parse_int(value).expect("integers are checked while parsing"),
            (None, crate::cli::argparse::Kind::Int(default)) => *default,
            _ => 0,
        }
    }

    pub fn float(&self, name: &str) -> f64 {
        let (arg, state) = self.lookup(name);
        match (state.values.first(), &arg.kind) {
            (Some(value), _) => parse_float(value).expect("numbers are checked while parsing"),
            (None, crate::cli::argparse::Kind::Float(default)) => *default,
            _ => 0.0,
        }
    }

    pub fn boolean(&self, name: &str) -> Result<bool, Failure> {
        let (arg, state) = self.lookup(name);
        match (state.values.first(), &arg.kind) {
            (Some(text), _) => text.parse().map_err(|_| Failure::new(ERR_ARGS, "bad any cast")),
            (None, crate::cli::argparse::Kind::Bool(default)) => Ok(*default),
            _ => Ok(false),
        }
    }

    pub fn list(&self, name: &str) -> Vec<String> {
        self.lookup(name).1.values.clone()
    }

    pub fn variant(&self) -> String {
        self.variants.first().cloned().unwrap_or_default()
    }

    pub fn print(&mut self, text: &str) {
        self.stdout.push(text.to_string());
    }

    pub fn warn(&mut self, text: &str) {
        self.stderr.push(text.to_string());
    }

    pub fn print_help_and_fail(&mut self) -> Failure {
        let help = self.command.help(&self.path);
        self.stdout.push(help.trim_end_matches('\n').to_string());
        Failure::silent(ERR_ARGS)
    }

    pub fn resolve(command: &'a Command, parsed: &'a Parsed, path: &str) -> Result<Args<'a>, Failure> {
        let mut args = Args {
            command,
            parsed,
            path: path.to_string(),
            input: String::new(),
            output: String::new(),
            drawing_sheet: String::new(),
            define_vars: BTreeMap::new(),
            variants: Vec::new(),
            stdout: Vec::new(),
            stderr: Vec::new(),
        };
        if args.has("input") {
            args.input = args.string("input");
        }
        if args.has("--output") {
            args.output = args.string("--output");
        }
        if args.has("--drawing-sheet") {
            args.drawing_sheet = args.string("--drawing-sheet");
        }
        if args.has("--define-var") {
            for definition in args.list("--define-var") {
                let mut parts: Vec<&str> = definition.split('=').collect();
                if parts.last() == Some(&"") {
                    parts.pop();
                }
                if parts.len() != 2 {
                    return Err(Failure::silent(ERR_ARGS));
                }
                args.define_vars.insert(parts[0].to_string(), parts[1].to_string());
            }
        }
        if args.has("--variant") && args.is_used("--variant") {
            args.variants = args.list("--variant");
            if args.variants.len() > 1 && args.has("--output") && !args.output.is_empty() && !args.output.contains("${VARIANT}") {
                return Err(Failure::new(
                    ERR_ARGS,
                    "When specifying multiple variants, the output path must contain ${VARIANT} to generate separate output files for each variant.",
                ));
            }
        }
        Ok(args)
    }
}

pub fn tokenize_default(list: &str) -> Vec<String> {
    if list.is_empty() {
        return Vec::new();
    }
    let mut tokens: Vec<String> = list.split(',').map(str::to_string).collect();
    if tokens.last().is_some_and(String::is_empty) {
        tokens.pop();
    }
    tokens
}

pub fn tokenize_strtok(list: &str) -> Vec<String> {
    list.split(',').filter(|token| !token.is_empty()).map(str::to_string).collect()
}

pub fn file_exists(path: &str) -> bool {
    Path::new(path).is_file()
}

pub fn directory_exists(path: &str) -> bool {
    Path::new(path).is_dir()
}

pub fn require_board_file(args: &Args) -> Result<(), Failure> {
    if file_exists(&args.input) { Ok(()) } else { Err(Failure::new(ERR_INVALID_INPUT_FILE, "Board file does not exist or is not accessible")) }
}

pub fn require_schematic_file(args: &Args) -> Result<(), Failure> {
    if file_exists(&args.input) { Ok(()) } else { Err(Failure::new(ERR_INVALID_INPUT_FILE, "Schematic file does not exist or is not accessible")) }
}

pub fn read_plot_input(args: &Args, base: &mut JobBase, plot: &mut PcbPlot) {
    plot.filename = args.input.clone();
    base.set_configured_output_path(&args.output);
    plot.drawing_sheet = args.drawing_sheet.clone();
    base.var_overrides = args.define_vars.clone();
    plot.variant = args.variant();
}

pub fn read_fab_layer_flags(args: &Args, plot: &mut PcbPlot) {
    plot.sketch_pads_on_fab_layers = args.flag("--sketch-pads-on-fab-layers");
    if plot.sketch_pads_on_fab_layers {
        plot.plot_pad_numbers = true;
    }
    plot.hide_dnp_fps_on_fab_layers = args.flag("--hide-DNP-footprints-on-fab-layers");
    plot.sketch_dnp_fps_on_fab_layers = args.flag("--sketch-DNP-footprints-on-fab-layers");
    plot.crossout_dnp_fps_on_fab_layers = args.flag("--crossout-DNP-footprints-on-fab-layers");
}

pub fn read_plot_layers(args: &Args, plot: &mut PcbPlot) {
    plot.arg_layers = Some(args.string("--layers"));
    plot.arg_common_layers = Some(args.string("--common-layers"));
}
