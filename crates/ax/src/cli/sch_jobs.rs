// Port of KiCad 10.0.8 eeschema/eeschema_jobs_handler.cpp (JobExportNetlist, JobExportPythonBom, JobSchErc).

use std::fs;
use std::path::Path;

use kelvin_engine::io_error::IoError;
use kelvin_engine::jobs::{ExportSchNetlist, ExportSchPythonBom, JobBase, RcFormat, RcUnits, SchErc, SchNetlistFormat};
use kelvin_engine::sch::erc;
use kelvin_engine::sch::erc::describe::Units;
use kelvin_engine::sch::netlist;

use crate::cli::common::{ERR_INVALID_INPUT_FILE, ERR_INVALID_OUTPUT_CONFLICT, ERR_RC_VIOLATIONS, ERR_UNKNOWN, EXIT_OK};
use crate::cli::{CliError, Outcome};

pub fn export_netlist(job: &ExportSchNetlist, out: &mut Outcome) -> Result<i32, CliError> {
    let extension = match job.format {
        SchNetlistFormat::KicadSexpr => "net",
        SchNetlistFormat::OrcadPcb2 => "net",
        SchNetlistFormat::Cadstar => "frp",
        SchNetlistFormat::KicadXml => "xml",
        SchNetlistFormat::Pads => "asc",
        SchNetlistFormat::Allegro => "txt",
        SchNetlistFormat::Spice | SchNetlistFormat::SpiceModel => "cir",
    };
    let loaded = match netlist::load_with_variant(Path::new(&job.filename), &job.variant_names) {
        Ok(loaded) => loaded,
        Err(error) => {
            out.err(&format!("The schematic {} could not be loaded: {error}.", job.filename));
            return Ok(ERR_INVALID_INPUT_FILE);
        }
    };
    let mut warnings = Warnings::new();
    let written = netlist::with_loaded(&loaded, |netlist| {
        warnings = erc::annotation::export_job_warnings(netlist);
        netlist.write(job.format)
    });
    report_warnings(&warnings, out);
    let text = match written {
        Err(error) => {
            out.err(error.message());
            return Ok(ERR_UNKNOWN);
        }
        Ok(text) => text,
    };
    let out_path = output_path(&job.base, &job.filename, "", extension);
    Ok(write_output(&out_path, &text, job.format != SchNetlistFormat::KicadXml, out).unwrap_or(EXIT_OK))
}

pub fn export_python_bom(job: &ExportSchPythonBom, out: &mut Outcome) -> Result<i32, CliError> {
    let Some((warnings, text)) = load(&job.filename, out, |file| export_with_warnings(file, &[], netlist::python_bom)) else {
        return Ok(ERR_INVALID_INPUT_FILE);
    };
    report_warnings(&warnings, out);
    let out_path = output_path(&job.base, &job.filename, "-bom", "xml");
    if let Some(code) = write_output(&out_path, &text, false, out) {
        return Ok(code);
    }
    out.out(&format!("Wrote bill of materials to '{out_path}'."));
    Ok(EXIT_OK)
}

pub fn erc(job: &SchErc, out: &mut Outcome) -> Result<i32, CliError> {
    let units = match job.rc.units {
        RcUnits::Inch => Units::Inch,
        RcUnits::Mils => Units::Mils,
        RcUnits::Mm => Units::Mm,
    };
    let json = job.rc.format == RcFormat::Json;
    let file = Path::new(&job.rc.filename);
    let (report, violations) = match erc::report_file(file, job.rc.severity, units, json, &job.base.var_overrides) {
        Ok(loaded) => loaded,
        Err(error) => {
            out.err(&format!("The schematic {} could not be loaded: {error}.", job.rc.filename));
            return Ok(ERR_INVALID_INPUT_FILE);
        }
    };
    let out_path = output_path(&job.base, &job.rc.filename, "-erc", if json { "json" } else { "rpt" });
    out.out(&format!("Found {violations} violations"));
    if let Some(code) = write_output(&out_path, &report, true, out) {
        return Ok(code);
    }
    out.out(&format!("Saved ERC Report to {out_path}"));
    Ok(if job.rc.exit_code_violations && violations > 0 { ERR_RC_VIOLATIONS } else { EXIT_OK })
}

type Warnings = Vec<&'static str>;

fn export_with_warnings(
    file: &Path,
    variant_names: &[String],
    export: impl FnOnce(&mut netlist::Netlist) -> Result<String, IoError>,
) -> Result<(Warnings, String), IoError> {
    netlist::with_variant_netlist(file, variant_names, |netlist| {
        let warnings = erc::annotation::export_job_warnings(netlist);
        export(netlist).map(|text| (warnings, text))
    })
}

fn report_warnings(warnings: &Warnings, out: &mut Outcome) {
    for warning in warnings {
        out.out(warning);
    }
}

fn load<T>(file: &str, out: &mut Outcome, export: impl FnOnce(&Path) -> Result<T, IoError>) -> Option<T> {
    match export(Path::new(file)) {
        Ok(text) => Some(text),
        Err(error) => {
            out.err(&format!("The schematic {file} could not be loaded: {error}."));
            None
        }
    }
}

pub fn output_path(base: &JobBase, schematic: &str, suffix: &str, extension: &str) -> String {
    let configured = if base.working_output_path.is_empty() { &base.output_path } else { &base.working_output_path };
    if !configured.is_empty() {
        return base.resolve_output_path(configured);
    }
    let stem = Path::new(schematic).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    base.resolve_output_path(&format!("{stem}{suffix}.{extension}"))
}

// Forced by KiCad: it opens these files with `wxFopen( name, "wt" )`, a text-mode formatter or a text-mode
// `std::ofstream`, so the C runtime of the Windows build writes CRLF. The XML exporters write
// through a binary stream.
pub fn write_output(path: &str, text: &str, text_mode: bool, out: &mut Outcome) -> Option<i32> {
    if let Some(parent) = Path::new(path).parent().filter(|p| !p.as_os_str().is_empty())
        && let Err(error) = fs::create_dir_all(parent)
    {
        out.err(&format!("The output folder {} could not be created: {error}.", parent.display()));
        return Some(ERR_INVALID_OUTPUT_CONFLICT);
    }
    let written = if text_mode { kelvin_engine::richio::write_text_output(Path::new(path), text.as_bytes()) } else { kelvin_engine::atomic_file::write_output(Path::new(path), text.as_bytes()) };
    match written {
        Ok(()) => None,
        Err(error) => {
            out.err(&error.to_string());
            Some(ERR_UNKNOWN)
        }
    }
}
