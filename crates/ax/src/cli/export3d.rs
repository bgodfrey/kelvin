// Port of KiCad 10.0.8 kicad/cli/command_pcb_export_3d.cpp.

use kelvin_engine::jobs::*;

use crate::cli::JobBuilder;
use crate::cli::argparse::{Action, Arg, Command};
use crate::cli::common::*;

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

// Forced by KiCad: it finds both values with std::regex_search, case-insensitively, and the unit is part of the match: a value
// without a unit gives 0. The unit text is then compared case-sensitively, and an inch value scales internal units.
fn quantity_end(text: &[u8], start: usize) -> usize {
    let mut index = start;
    let skip = |index: &mut usize, test: fn(u8) -> bool| {
        while *index < text.len() && test(text[*index]) {
            *index += 1;
        }
    };
    skip(&mut index, is_space);
    if index < text.len() && matches!(text[index], b'+' | b'-') {
        index += 1;
    }
    skip(&mut index, |b| b.is_ascii_digit());
    if index < text.len() && text[index] == b'.' {
        index += 1;
    }
    skip(&mut index, |b| b.is_ascii_digit());
    index
}

fn unit_at(text: &[u8], start: usize) -> Option<&str> {
    let candidate = text.get(start..start + 2)?;
    let lower = [candidate[0].to_ascii_lowercase(), candidate[1].to_ascii_lowercase()];
    (lower == *b"mm" || lower == *b"in").then(|| std::str::from_utf8(candidate).expect("ASCII letters are UTF-8"))
}

fn atof(text: &str) -> f64 {
    let trimmed = text.trim_start_matches(is_space_char);
    let (sign, rest) = match trimmed.strip_prefix('-') {
        Some(rest) => (-1.0, rest),
        None => (1.0, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    let end = rest.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(rest.len());
    let number = &rest[..end];
    let valid = match number.split_once('.') {
        Some((whole, fraction)) => !(whole.is_empty() && fraction.is_empty()) && !fraction.contains('.'),
        None => !number.is_empty(),
    };
    if valid { sign * number.parse::<f64>().unwrap_or_else(|_| 0.0) } else { 0.0 }
}

fn is_space_char(c: char) -> bool {
    c.is_ascii() && is_space(c as u8)
}

fn mm_to_iu(mm: f64) -> f64 {
    f64::from((if mm < 0.0 { mm * 1e6 - 0.5 } else { mm * 1e6 + 0.5 }) as i32)
}

struct Match<'a> {
    first: &'a str,
    second: &'a str,
    unit: &'a str,
}

fn search_origin(text: &str) -> Option<Match<'_>> {
    let bytes = text.as_bytes();
    (0..=bytes.len()).find_map(|start| {
        let first_end = quantity_end(bytes, start);
        let mut separator = first_end;
        while separator < bytes.len() && is_space(bytes[separator]) {
            separator += 1;
        }
        if !bytes.get(separator).is_some_and(|b| b.eq_ignore_ascii_case(&b'x')) {
            return None;
        }
        let second_end = quantity_end(bytes, separator + 1);
        let unit = unit_at(bytes, second_end)?;
        Some(Match { first: &text[start..first_end], second: &text[separator + 1..second_end], unit })
    })
}

fn search_distance(text: &str) -> Option<(&str, &str)> {
    let bytes = text.as_bytes();
    (0..=bytes.len()).find_map(|start| {
        let end = quantity_end(bytes, start);
        let unit = unit_at(bytes, end)?;
        Some((&text[start..end], unit))
    })
}

fn user_origin(args: &mut Args, job: &mut ExportPcb3d) -> Result<(), Failure> {
    let text = args.string("--user-origin");
    if text.is_empty() {
        return Ok(());
    }
    let (mut x, mut y, mut unit) = (0.0, 0.0, "");
    let mut forbidden = false;
    if let Some(found) = search_origin(&text) {
        x = mm_to_iu(atof(found.first));
        y = mm_to_iu(atof(found.second));
        unit = found.unit;
        forbidden = found.first == " " || found.second == " ";
    }
    if !unit.is_empty() {
        if forbidden {
            return Err(args.print_help_and_fail());
        }
        if unit == "in" || unit == "inch" {
            x *= 25.4;
            y *= 25.4;
        } else if unit != "mm" {
            return Err(args.print_help_and_fail());
        }
    }
    job.origin_x = MillimetresInFile(x);
    job.origin_y = MillimetresInFile(y);
    job.has_user_origin = true;
    Ok(())
}

fn min_distance(args: &mut Args, job: &mut ExportPcb3d) -> Result<(), Failure> {
    let text = args.string("--min-distance");
    if text.is_empty() {
        return Ok(());
    }
    let (mut epsilon, mut unit) = (0.0, "");
    if let Some((quantity, matched)) = search_distance(&text) {
        epsilon = atof(quantity);
        unit = matched;
    }
    if !unit.is_empty() {
        if unit == "in" || unit == "inch" {
            epsilon *= 25.4;
        } else if unit != "mm" {
            return Err(args.print_help_and_fail());
        }
    }
    job.board_outlines_chaining_epsilon = epsilon;
    Ok(())
}

fn build_3d(args: &mut Args, format: Export3dFormat) -> Result<Job, Failure> {
    let mut job = ExportPcb3d::default();
    let board_formats = format != Export3dFormat::Vrml;
    if board_formats {
        job.use_drill_origin = args.flag("--drill-origin");
        job.use_grid_origin = args.flag("--grid-origin");
        job.subst_models = args.flag("--subst-models");
        job.cut_vias_in_body = args.flag("--cut-vias-in-body");
        job.export_board_body = !args.flag("--no-board-body");
        job.export_components = !args.flag("--no-components");
        job.export_tracks_vias = args.flag("--include-tracks");
        job.export_pads = args.flag("--include-pads");
        job.export_zones = args.flag("--include-zones");
        job.export_inner_copper = args.flag("--include-inner-copper");
        job.export_silkscreen = args.flag("--include-silkscreen");
        job.export_soldermask = args.flag("--include-soldermask");
        job.fuse_shapes = args.flag("--fuse-shapes");
        job.fill_all_vias = args.flag("--fill-all-vias");
        job.extra_pad_thickness = !args.flag("--no-extra-pad-thickness");
        job.board_only = args.flag("--board-only");
        job.net_filter = args.string("--net-filter");
        job.component_filter = args.string("--component-filter");
    }
    if matches!(format, Export3dFormat::Step | Export3dFormat::Stpz) {
        job.optimize_step = !args.flag("--no-optimize-step");
    }
    job.include_unspecified = !args.flag("--no-unspecified");
    job.include_dnp = !args.flag("--no-dnp");
    job.overwrite = args.flag("--force");
    job.variant = args.variant();
    job.base.set_configured_output_path(&args.output);
    job.filename = args.input.clone();
    job.format = format;
    job.base.var_overrides = args.define_vars.clone();
    if format == Export3dFormat::Vrml {
        job.vrml_units = match args.string("--units").as_str() {
            "in" => VrmlUnits::Inch,
            "mm" => VrmlUnits::Mm,
            "m" => VrmlUnits::Meters,
            "tenths" => VrmlUnits::Tenths,
            _ => return Err(Failure::new(ERR_ARGS, "Invalid units specified")),
        };
        job.vrml_model_dir = args.string("--models-dir");
        job.vrml_relative_paths = args.flag("--models-relative");
    }
    user_origin(args, &mut job)?;
    if board_formats {
        min_distance(args, &mut job)?;
    }
    Ok(Job::ExportPcb3d(job))
}

fn command_3d(name: &'static str, description: &str, format: Export3dFormat) -> Command {
    let mut arguments = vec![
        input(Io::File),
        output(Io::File),
        define_var(),
        Arg::flag(&["--force", "-f"], "Overwrite output file"),
        Arg::flag(&["--no-unspecified"], "Exclude 3D models for components with 'Unspecified' footprint type"),
        Arg::flag(&["--no-dnp"], "Exclude 3D models for components with 'Do not populate' attribute"),
        variants(),
    ];
    if format != Export3dFormat::Vrml {
        let flags = [
            ("--grid-origin", "Use Grid Origin for output origin"),
            ("--drill-origin", "Use Drill Origin for output origin"),
            ("--subst-models", "Substitute STEP or IGS models with the same name in place of VRML models"),
            ("--board-only", "Only generate a board with no components"),
            ("--cut-vias-in-body", "Cut via holes in board body even if conductor layers are not exported."),
            ("--no-board-body", "Exclude board body"),
            ("--no-components", "Exclude 3D models for components"),
        ];
        arguments.extend(flags.map(|(name, help)| Arg::flag(&[name], help)));
        arguments.push(Arg::string(
            &["--component-filter"],
            "",
            "",
            "Only include component 3D models matching this list of reference designators (comma-separated, wildcards supported)",
        ));
        let flags = [
            ("--include-tracks", "Export tracks and vias"),
            ("--include-pads", "Export pads"),
            ("--include-zones", "Export zones"),
            ("--include-inner-copper", "Export elements on inner copper layers"),
            ("--include-silkscreen", "Export silkscreen graphics as a set of flat faces"),
            ("--include-soldermask", "Export soldermask layers as a set of flat faces"),
            ("--fuse-shapes", "Fuse overlapping geometry together"),
            ("--fill-all-vias", "Don't cut via holes in conductor layers."),
            ("--no-extra-pad-thickness", "Disable extra pad thickness (pads will have normal thickness)"),
        ];
        arguments.extend(flags.map(|(name, help)| Arg::flag(&[name], help)));
        arguments.push(Arg::string(&["--min-distance"], "0.01mm", "MIN_DIST", "Minimum distance between points to treat them as separate ones"));
        arguments.push(Arg::string(&["--net-filter"], "", "", "Only include copper items belonging to nets matching this wildcard"));
    }
    if matches!(format, Export3dFormat::Step | Export3dFormat::Stpz) {
        arguments.push(Arg::flag(&["--no-optimize-step"], "Do not optimize STEP file (enables writing parametric curves)"));
    }
    arguments.push(Arg::string(
        &["--user-origin"],
        "",
        "",
        "User-specified output origin ex. 1x1in, 1x1inch, 25.4x25.4mm (default unit mm)",
    ));
    if format == Export3dFormat::Vrml {
        arguments.push(Arg::string(&["--units"], "in", "", "Output units; valid options: mm, m, in, tenths"));
        arguments.push(Arg::string(
            &["--models-dir"],
            "",
            "",
            "Name of folder to create and store 3d models in, if not specified or empty, the models will be embedded in main exported VRML file",
        ));
        arguments.push(Arg::flag(&["--models-relative"], "Used with --models-dir to output relative paths in the resulting file"));
    }
    macro_rules! builder {
        ($($variant:ident),*) => {
            match format {
                $(Export3dFormat::$variant => (|args| build_3d(args, Export3dFormat::$variant)) as JobBuilder,)*
                Export3dFormat::Unknown => unreachable!("every registered command names its format"),
            }
        };
    }
    let build = builder!(Stpz, Step, Brep, Glb, Vrml, Xao, Ply, Stl, U3d, Pdf);
    Command::new(name, description, Action::Job(build), arguments)
}

pub fn export_3d_commands() -> Vec<Command> {
    vec![
        command_3d("3dpdf", "Export PDF", Export3dFormat::Pdf),
        command_3d("brep", "Export BREP", Export3dFormat::Brep),
        command_3d("glb", "Export GLB (binary GLTF)", Export3dFormat::Glb),
        command_3d("ply", "Export PLY", Export3dFormat::Ply),
        command_3d("step", "Export STEP", Export3dFormat::Step),
        command_3d("stl", "Export STL", Export3dFormat::Stl),
        command_3d("stpz", "Export STEPZ", Export3dFormat::Stpz),
        command_3d("u3d", "Export U3D", Export3dFormat::U3d),
        command_3d("vrml", "Export VRML", Export3dFormat::Vrml),
        command_3d("xao", "Export XAO", Export3dFormat::Xao),
    ]
}
