// Port of KiCad 10.0.8 kicad/kicad_cli.cpp (command registration and `PGM_KICAD::OnPgmRun`) and
// kicad/cli/command_version.cpp.

pub mod api;
pub mod argparse;
pub mod bounded;
mod circuit_json;
pub mod common;
mod doc_args;
mod export3d;
mod fab_check;
mod import;
pub use import::HELP as IMPORT_HELP;
pub mod gate;
pub mod jobset_run;
mod misc;
mod pcb;
pub mod pcb_render;
pub mod pcb_studio;
mod sch;
mod sch_jobs;
mod sim;
mod sim_json;
mod sim_netlist;
pub mod schema;
#[cfg(test)]
mod tests;

use std::fmt;

use kelvin_engine::jobs::{Export3dFormat, Job};

use argparse::{Action, Arg, Command, Parsed};
pub use common::{Args, Failure};
use common::{ERR_ARGS, ERR_NOT_IMPLEMENTED, EXIT_OK};

pub type JobBuilder = fn(&mut Args) -> Result<Job, Failure>;

pub const PROGRAM_NAME: &str = "kicad-cli";

pub const KELVIN_COMMANDS: &[(&str, &str)] = &[
    ("mcp", "MCP server for agents: kelvin mcp [PROJECT], or --attach [PORT] for a running app"),
    ("crew", "manage bot crews and answer questions (kelvin crew --help)"),
    ("do", "run one script on one project without MCP, preview or checked save: kelvin do PROJECT CODE [--save] [--json] [--discard-draft] [--keep-stopped]"),
    ("ax", "run agent tool calls from the shell"),
    ("api", "KiCad IPC API server: kelvin api serve FILE"),
    ("circuit-json", "Circuit JSON interchange for a board: kelvin circuit-json import|export SOURCE [--to DEST] [--json]"),
    ("check", "the datasheet check: parts, findings, allow downloads, dismiss. See kelvin check --help"),
    ("lib", "deprecated alias for kelvin parts. Use kelvin parts --help"),
    ("parts", "check and create local parts or search and import LCSC parts. See kelvin parts --help"),
    ("parts check", "check local files and pin to pad mapping: kelvin parts check [LIBRARY.kicad_sym] [FOOTPRINT.kicad_mod] [--symbol NAME] [--json]"),
    ("update", "download, check and install a newer Kelvin: kelvin update [--check] [--install] [--relaunch]"),
    ("plugin", "list, scaffold, test and run plugins: kelvin plugin --help"),
    ("render", "render a symbol or footprint to PNG: kelvin render --snap OUT.png"),
    ("pcb fab", "board-house fab package: kelvin pcb fab BOARD --preset ..."),
    ("pcb ibom", "interactive HTML BOM: kelvin pcb ibom BOARD"),
    ("pcb stitch", "stitching vias along an edge or zone: kelvin pcb stitch BOARD --net NAME"),
    ("pcb optimize-tracks", "shorten and straighten routed tracks: kelvin pcb optimize-tracks BOARD --help"),
    ("pcb autoroute", "route the open connections: kelvin pcb autoroute BOARD --help"),
    ("pcb update", "update the board from its schematic: kelvin pcb update BOARD"),
    ("pcb diff", "compare two board versions: kelvin pcb diff --help"),
    ("pcb xray", "voltage drop, crowded copper and heat: kelvin pcb xray BOARD --help"),
    ("pcb place", "placement file with options: kelvin pcb place BOARD"),
    ("pcb plot", "plot layers to one image file: kelvin pcb plot BOARD"),
    ("pcb models", "3D models: fetch and cache status: kelvin pcb models BOARD"),
    ("pcb stackup", "house stackups and impedance widths: kelvin pcb stackup --list"),
    ("pcb vrml", "export VRML: kelvin pcb vrml BOARD"),
    ("pcb jobfile", "write a Gerber job file: kelvin pcb jobfile BOARD"),
    ("pcb drill", "drill export with an offset: kelvin pcb drill BOARD"),
    ("pcb export factory-drawing", "dimensioned PDF with drill and layer tables: kelvin pcb export factory-drawing BOARD -o DRAWING.pdf"),
    ("pcb export pcb3d", "export for the pcb2blender Blender importer: kelvin pcb export pcb3d BOARD"),
    ("pcb export glb --studio", "glb with studio materials and synthesized parts: kelvin pcb export glb --studio BOARD"),
    ("pcb render --studio", "studio-lit board picture or turntable: kelvin pcb render --studio BOARD"),
    ("sch diff", "compare two schematic versions: kelvin sch diff --help"),
    ("sch sim", "measure with ngspice: kelvin sch sim SCHEMATIC --signal 'V(/out)' --brief [--json]"),
    ("assembly guide", "write an illustrated manual and parts list: kelvin assembly guide FILE"),
    ("assembly package", "check and pack a box build: kelvin assembly package FILE"),
    ("fab check", "verify a fab folder against the saved board, read only: kelvin fab check PROJECT FOLDER"),
    ("import", "convert an Altium, Eagle or other project, or a folder of them: kelvin import SOURCE [--check]"),
    ("sim netlist", "measure a SPICE file: kelvin sim netlist FILE --signal 'V(out)' [--brief] [--json] [--at VALUE] [--cross LEVEL]"),
];

fn kelvin_commands_text() -> String {
    let mut text = String::from("Kelvin commands:\n");
    for (name, about) in KELVIN_COMMANDS {
        text.push_str(&format!("  {name:<24}{about}\n"));
    }
    text.trim_end().to_owned()
}
const HELP_DESCRIPTION: &str = "Shows help message and exits";

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Outcome {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
    pub jobset_log: Vec<jobset_run::DestinationRunLog>,
}

impl Outcome {
    pub(crate) fn said(stdout: impl Into<String>) -> Outcome {
        Outcome { stdout: stdout.into(), ..Outcome::default() }
    }

    pub(crate) fn failed(code: i32, message: impl fmt::Display) -> Outcome {
        Outcome { code, stderr: format!("{message}\n"), ..Outcome::default() }
    }

    fn out(&mut self, text: &str) {
        self.stdout.push_str(text);
        if !text.ends_with('\n') {
            self.stdout.push('\n');
        }
    }

    fn err(&mut self, text: &str) {
        self.stderr.push_str(text);
        self.stderr.push('\n');
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum CliError {
    NotImplemented(&'static str),
    Failed(i32, String),
}

impl CliError {
    pub fn code(&self) -> i32 {
        match self {
            CliError::NotImplemented(_) => ERR_NOT_IMPLEMENTED,
            CliError::Failed(code, _) => *code,
        }
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CliError::NotImplemented(path) => write!(f, "not implemented yet: {path}"),
            CliError::Failed(_, message) => f.write_str(message),
        }
    }
}

impl std::error::Error for CliError {}

pub fn command_path(job: &Job) -> &'static str {
    match job {
        Job::PcbDrc(_) => "pcb drc",
        Job::PcbImport(_) => "pcb import",
        Job::PcbRender(_) => "pcb render",
        Job::PcbUpgrade(_) => "pcb upgrade",
        Job::ExportPcbDrill(_) => "pcb export drill",
        Job::ExportPcbDxf(_) => "pcb export dxf",
        Job::ExportPcbGerbers(_) => "pcb export gerbers",
        Job::ExportPcbHpgl(_) => "pcb export hpgl",
        Job::ExportPcbGencad(_) => "pcb export gencad",
        Job::ExportPcbIpc2581(_) => "pcb export ipc2581",
        Job::ExportPcbIpcd356(_) => "pcb export ipcd356",
        Job::ExportPcbOdb(_) => "pcb export odb",
        Job::ExportPcbPdf(_) => "pcb export pdf",
        Job::ExportPcbPos(_) => "pcb export pos",
        Job::ExportPcbPs(_) => "pcb export ps",
        Job::ExportPcbStats(_) => "pcb export stats",
        Job::ExportPcbSvg(_) => "pcb export svg",
        Job::ExportPcb3d(job) => match job.format {
            Export3dFormat::Pdf => "pcb export 3dpdf",
            Export3dFormat::Brep => "pcb export brep",
            Export3dFormat::Glb => "pcb export glb",
            Export3dFormat::Ply => "pcb export ply",
            Export3dFormat::Step => "pcb export step",
            Export3dFormat::Stl => "pcb export stl",
            Export3dFormat::Stpz => "pcb export stpz",
            Export3dFormat::U3d => "pcb export u3d",
            Export3dFormat::Vrml => "pcb export vrml",
            Export3dFormat::Xao => "pcb export xao",
            Export3dFormat::Unknown => "pcb export",
        },
        Job::SchErc(_) => "sch erc",
        Job::SchUpgrade(_) => "sch upgrade",
        Job::ExportSchBom(_) => "sch export bom",
        Job::ExportSchNetlist(_) => "sch export netlist",
        Job::ExportSchPythonBom(_) => "sch export python-bom",
        Job::ExportSchPlot(job) => match job.plot.plot_format {
            kelvin_engine::jobs::SchPlotFormat::Dxf => "sch export dxf",
            kelvin_engine::jobs::SchPlotFormat::Hpgl => "sch export hpgl",
            kelvin_engine::jobs::SchPlotFormat::Pdf => "sch export pdf",
            kelvin_engine::jobs::SchPlotFormat::Post => "sch export ps",
            kelvin_engine::jobs::SchPlotFormat::Svg => "sch export svg",
        },
        Job::FpExportSvg(_) => "fp export svg",
        Job::FpUpgrade(_) => "fp upgrade",
        Job::SymExportSvg(_) => "sym export svg",
        Job::SymUpgrade(_) => "sym upgrade",
        Job::JobsetRun(_) => "jobset run",
        Job::SpecialCopyFiles(_) | Job::SpecialExecute(_) | Job::Unknown(_) => "jobset run",
    }
}

pub fn run(job: &Job, out: &mut Outcome) -> Result<i32, CliError> {
    match job {
        Job::ExportSchNetlist(job) => sch_jobs::export_netlist(job, out),
        Job::ExportSchPythonBom(job) => sch_jobs::export_python_bom(job, out),
        Job::SchErc(job) => sch_jobs::erc(job, out),
        Job::ExportSchPlot(plot)
            if matches!(
                plot.plot.plot_format,
                kelvin_engine::jobs::SchPlotFormat::Svg | kelvin_engine::jobs::SchPlotFormat::Post | kelvin_engine::jobs::SchPlotFormat::Dxf
                    | kelvin_engine::jobs::SchPlotFormat::Pdf
            ) =>
        {
            use kelvin_engine::sch::plot::job::{SchPlotError, run_export};
            match run_export(plot) {
                Ok((plotted, errors)) => {
                    for path in plotted {
                        out.out(&format!("Plotted to '{path}'."));
                    }
                    out.out("Done.");
                    if errors.is_empty() { Ok(EXIT_OK) } else { Err(CliError::Failed(common::ERR_UNKNOWN, errors.join("\n"))) }
                }
                Err(SchPlotError::Unread(message)) => Err(CliError::Failed(common::ERR_UNKNOWN, message)),
                Err(SchPlotError::Load(error)) => Err(CliError::Failed(common::ERR_INVALID_INPUT_FILE, format!("The schematic could not be loaded: {error}."))),
                Err(error) => Err(CliError::Failed(common::ERR_UNKNOWN, error.to_string())),
            }
        }
        Job::SymExportSvg(svg) => {
            use kelvin_engine::sch::plot::sym_export::{SymExportError, run_sym_export_svg};
            match run_sym_export_svg(svg) {
                Ok(_) => Ok(EXIT_OK),
                Err(error @ SymExportError::NoSymbol) => Err(CliError::Failed(common::ERR_ARGS, error.to_string())),
                Err(error @ SymExportError::Open { .. }) => Err(CliError::Failed(common::ERR_INVALID_INPUT_FILE, error.to_string())),
                Err(error) => Err(CliError::Failed(common::ERR_UNKNOWN, error.to_string())),
            }
        }
        _ => Err(CliError::NotImplemented(command_path(job))),
    }
}

pub fn tree() -> Command {
    let (drc, import, pcb_upgrade) = pcb::pcb_commands();
    let mut export = pcb::export_commands();
    export.extend(export3d::export_3d_commands());
    let pcb = Command::group(
        "pcb",
        "PCB",
        vec![
            drc,
            Command::group("export", "Export utilities (Gerbers, drill, position files, etc)", export),
            import,
            misc::render(),
            pcb_upgrade,
        ],
    );
    let (erc, sch_export, sch_upgrade) = sch::sch_commands();
    let sch = Command::group("sch", "Schematics", vec![erc, sch_export, sch_upgrade]);
    let (fp_export, fp_upgrade) = misc::fp_commands();
    let fp = Command::group("fp", "Footprint and Footprint Libraries", vec![fp_export, fp_upgrade]);
    let (sym_export, sym_upgrade) = misc::sym_commands();
    let sym = Command::group("sym", "Symbol and Symbol Libraries", vec![sym_export, sym_upgrade]);
    let jobset = Command::group("jobset", "Jobset", misc::jobset_commands());
    Command {
        name: PROGRAM_NAME,
        description: kelvin_commands_text(),
        arguments: vec![
            Arg::flag(&["-v", "--version"], "prints version information and exits"),
            Arg::flag(&["-h", "--help"], HELP_DESCRIPTION),
        ],
        subcommands: vec![jobset, fp, pcb, sch, sym, misc::version()],
        action: Action::Group,
    }
}

fn parser_path(chain: &[&Command], depth: usize) -> String {
    if depth == 0 { chain[0].name.to_owned() } else { format!("{} {}", chain[depth - 1].name, chain[depth].name) }
}

fn looks_like_negative_vector_value(value: &str) -> bool {
    value.starts_with('-') && value.contains(',') && value[1..].chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '-' | '+'))
}

fn preprocess_args(argv: &[String]) -> Vec<String> {
    let mut result = Vec::with_capacity(argv.len());
    let mut index = 0;
    while index < argv.len() {
        let current = &argv[index];
        if matches!(current.as_str(), "--rotate" | "--pan" | "--pivot") && index + 1 < argv.len() {
            let next = &argv[index + 1];
            if looks_like_negative_vector_value(next) {
                result.push(format!("{current}='{next}'"));
                index += 2;
                continue;
            }
        }
        result.push(current.clone());
        index += 1;
    }
    result
}

fn is_used(command: &Command, parsed: &Parsed, name: &str) -> bool {
    command.arguments.iter().position(|a| a.names.contains(&name)).is_some_and(|index| parsed.states[index].used)
}

fn print_version(format: &str, out: &mut Outcome) {
    match format {
        "plain" => out.out(env!("CARGO_PKG_VERSION")),
        "commit" => out.out(option_env!("KELVIN_COMMIT_HASH").unwrap_or("unknown")),
        "about" => out.out(&format!(
            "Application: kelvin\nVersion: {}\nPort of: KiCad 10.0.8\nLicence: GPL-3.0-or-later",
            env!("CARGO_PKG_VERSION")
        )),
        _ => {
            out.err("Invalid format");
            out.code = ERR_ARGS;
            return;
        }
    }
    out.code = EXIT_OK;
}

fn perform(command: &Command, parsed: &Parsed, path: &str, out: &mut Outcome) -> Result<Job, Failure> {
    let mut args = Args::resolve(command, parsed, path)?;
    let Action::Job(build) = command.action else {
        unreachable!("only job commands are performed")
    };
    let result = build(&mut args);
    for line in &args.stdout {
        out.out(line);
    }
    for line in &args.stderr {
        out.err(line);
    }
    result
}

fn fail(failure: &Failure, out: &mut Outcome) {
    if let Some(message) = &failure.message {
        out.err(message);
    }
    out.code = failure.code;
}

fn parse_failure(root: &Command, argv: &[String], error: argparse::ParseError, out: &mut Outcome) {
    let requested_help = argv.iter().any(|arg| arg == "-h" || arg == "--help");
    if !requested_help {
        out.out(&error.message);
    }
    let mut command = root;
    let mut path = PROGRAM_NAME.to_owned();
    for name in error.chain.iter().skip(1) {
        let parent = command.name;
        command = command.find(name).expect("a parse error names commands of the tree");
        path = format!("{parent} {}", command.name);
    }
    out.out(&command.help(&path));
    out.code = if requested_help { EXIT_OK } else { ERR_ARGS };
}

pub fn execute(argv: &[String]) -> Outcome {
    if argv.get(1..3).is_some_and(|words| words == ["assembly", "guide"] || words == ["assembly", "package"]) {
        return crate::assembly_guide::run(&argv[3..], argv[2] == "package");
    }
    if argv.get(1).is_some_and(|group| group == "sch") && argv.get(2).is_some_and(|command| command == "sim") {
        return sim::run(&argv[3..]);
    }
    if argv.get(1..4).is_some_and(|words| words == ["pcb", "export", "factory-drawing"]) {
        return crate::factory_drawing::run(&argv[4..]);
    }
    if argv.get(1..3).is_some_and(|words| words == ["fab", "check"]) {
        return fab_check::run(&argv[3..]);
    }
    if argv.get(1).is_some_and(|group| group == "import") {
        return import::run(&argv[2..]);
    }
    if argv.get(1).is_some_and(|group| group == "sim") {
        return sim_netlist::run(&argv[2..]);
    }
    if argv.get(1).is_some_and(|group| group == "circuit-json") {
        return circuit_json::run(&argv[2..]);
    }
    let (outcome, job) = execute_to_job(argv);
    match job {
        Some(job) => finish(outcome, &job),
        None => outcome,
    }
}

pub fn finish(mut out: Outcome, job: &Job) -> Outcome {
    if let Job::JobsetRun(jobset) = job {
        out.code = jobset_run::run(jobset, &mut out);
        return out;
    }
    let mut job = job.clone();
    if let Some(input) = kelvin_engine::jobs::project_files::input_file(&job).map(str::to_owned) {
        kelvin_engine::jobs::project_files::open_project(&input);
        let project = std::path::absolute(&input).unwrap_or_else(|_| input.into());
        if let Some(base) = job.base_mut() {
            base.path_variables = kelvin_engine::jobs::project_path_variables(&project, &base.var_overrides);
        }
    }
    out.code = run_job(&job, &mut out);
    out
}

fn run_job(job: &Job, out: &mut Outcome) -> i32 {
    if let Some(result) = kelvin_engine::pcb::export::jobs::run(job)
        .or_else(|| kelvin_engine::pcb::plot::jobs::run(job))
        .or_else(|| kelvin_engine::pcb::drc::job::run(job))
        .or_else(|| kelvin_engine::import::common::pcbnew_jobs_handler::run(job))
        .or_else(|| kelvin_engine::import::common::eeschema_jobs_handler::run(job))
        .or_else(|| kelvin_engine::jobs::upgrade::run(job))
        .or_else(|| kelvin_engine::jobs::sch_bom::run(job))
        .or_else(|| pcb_render::run(job))
    {
        for (severity, message) in &result.reporter.messages {
            let target = if *severity == kelvin_engine::pcb::export::Severity::Error { &mut out.stderr } else { &mut out.stdout };
            target.push_str(message);
            if !message.ends_with('\n') {
                target.push('\n');
            }
        }
        return result.code;
    }
    match run(job, out) {
        Ok(code) => code,
        Err(error) => {
            out.err(&error.to_string());
            error.code()
        }
    }
}

pub fn execute_to_job(argv: &[String]) -> (Outcome, Option<Job>) {
    if argv.len() == 2 && matches!(argv[1].as_str(), "--version" | "-v") {
        let mut out = Outcome::default();
        if std::env::var("KELVIN_PLOT_COMPAT").as_deref() == Ok("1") {
            let (major, minor, patch) = kelvin_engine::project::pcm::KICAD_VERSION;
            out.out(&format!("{major}.{minor}.{patch}"));
        } else {
            print_version("plain", &mut out);
        }
        return (out, None);
    }
    let root = tree();
    let mut out = Outcome::default();
    let processed = preprocess_args(argv);
    let result = match argparse::parse(&root, &processed) {
        Ok(result) => result,
        Err(error) => {
            parse_failure(&root, argv, error, &mut out);
            return (out, None);
        }
    };
    if is_used(&root, &result.parsed[0], "--help") {
        out.out(&root.help(PROGRAM_NAME));
        return (out, None);
    }
    if is_used(&root, &result.parsed[0], "--version") {
        print_version("plain", &mut out);
        return (out, None);
    }
    let depth = result.chain.len() - 1;
    if depth == 0 {
        out.out(&root.help(PROGRAM_NAME));
        out.code = ERR_ARGS;
        return (out, None);
    }
    let command = result.chain[depth];
    let parsed = &result.parsed[depth];
    let path = parser_path(&result.chain, depth);
    if is_used(command, parsed, "--help") {
        out.out(&command.help(&path));
        return (out, None);
    }
    match command.action {
        Action::Group => {
            out.out(&command.help(&path));
            (out, None)
        }
        Action::Version => {
            let format = command.arguments.iter().position(|a| a.key() == "--format").map(|i| &parsed.states[i]);
            print_version(format.and_then(|state| state.values.first()).map_or("plain", String::as_str), &mut out);
            (out, None)
        }
        Action::Job(_) => match perform(command, parsed, &path, &mut out) {
            Ok(job) => (out, Some(job)),
            Err(failure) => {
                fail(&failure, &mut out);
                (out, None)
            }
        },
    }
}

pub fn job_from_argv(argv: &[String]) -> Result<Job, Failure> {
    let (out, job) = execute_to_job(argv);
    job.ok_or_else(|| Failure { code: out.code, message: Some(format!("{}{}", out.stdout, out.stderr).trim_end().to_owned()) })
}

pub fn shell_docs() -> Vec<kelvin_engine::ax::Doc> {
    fn doc(name: String, about: &str, args: Vec<kelvin_engine::ax::DocArg>) -> kelvin_engine::ax::Doc {
        let about = format!("{}. A shell command: `{name} --help` lists its options.", about.trim_end_matches('.'));
        kelvin_engine::ax::Doc { about, name, via: "shell", args }
    }
    fn walk(command: &Command, prefix: &mut Vec<&'static str>, docs: &mut Vec<kelvin_engine::ax::Doc>) {
        for sub in &command.subcommands {
            prefix.push(sub.name);
            if matches!(sub.action, Action::Job(_)) && sub.name != "hpgl" {
                let line = format!("kelvin {}", prefix.join(" "));
                let args = doc_args::of_command(&line, sub);
                docs.push(doc(line, &sub.description, args));
            }
            walk(sub, prefix, docs);
            prefix.pop();
        }
    }
    let mut docs = Vec::new();
    walk(&tree(), &mut Vec::new(), &mut docs);
    for (name, about) in KELVIN_COMMANDS.iter().filter(|(name, _)| *name != "ax") {
        docs.push(doc(format!("kelvin {name}"), about, doc_args::of_kelvin(name)));
    }
    docs
}

pub fn job_command_paths() -> Vec<Vec<&'static str>> {
    fn walk(command: &Command, prefix: &mut Vec<&'static str>, paths: &mut Vec<Vec<&'static str>>) {
        for sub in &command.subcommands {
            prefix.push(sub.name);
            if matches!(sub.action, Action::Job(_)) {
                paths.push(prefix.clone());
            }
            walk(sub, prefix, paths);
            prefix.pop();
        }
    }
    let mut paths = Vec::new();
    walk(&tree(), &mut Vec::new(), &mut paths);
    paths
}
