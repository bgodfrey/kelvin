// Port of KiCad 10.0.8 kicad/cli/command_pcb_render.cpp, command_fp_export_svg.cpp, command_fp_upgrade.cpp,
// command_sym_export_svg.cpp, command_sym_upgrade.cpp, command_jobset_run.cpp and command_version.cpp.

use kelvin_engine::jobs::*;

use crate::cli::argparse::{Action, Arg, Command};
use crate::cli::common::*;

const FOLLOW_PCB: &str = "follow_pcb_editor";
const FOLLOW_PLOT_SETTINGS: &str = "follow_plot_settings";
use kelvin_engine::pcb::model3d::viewer::board_adapter::LEGACY_PRESET_FLAG;

fn names_text(names: &[&str]) -> String {
    names.join(", ")
}

fn enum_name(names: &[&str], input: &str) -> Option<usize> {
    names.iter().position(|name| name.eq_ignore_ascii_case(input))
}

fn to_c_double(text: &str) -> Option<f64> {
    let text = text.trim_end().trim_start_matches(|c: char| c.is_ascii_whitespace());
    if text.is_empty() || text.starts_with(['+', '-']) && text[1..].starts_with(['+', '-']) {
        return None;
    }
    text.parse::<f64>().ok()
}

fn unquote(input: &str) -> &str {
    let mut text = input;
    if text.starts_with('\'') {
        text = &text[1..];
    }
    if text.ends_with('\'') {
        text = &text[..text.len() - 1];
    }
    text
}

fn to_vector3(input: &str, target: &mut [f64; 3]) -> bool {
    if input.is_empty() {
        return true;
    }
    let parts: Vec<&str> = unquote(input).split(',').collect();
    if parts.len() != 3 {
        return false;
    }
    let parsed: Option<Vec<f64>> = parts.iter().map(|part| to_c_double(part)).collect();
    match parsed {
        Some(values) => {
            target.copy_from_slice(&values);
            true
        }
        None => false,
    }
}

fn color_or_intensity(input: &str, target: &mut [f64; 3]) -> bool {
    if input.is_empty() {
        return true;
    }
    let parts: Vec<&str> = unquote(input).split(',').collect();
    match parts.len() {
        3 => to_vector3(input, target),
        1 => match to_c_double(parts[0]) {
            Some(value) => {
                *target = [value; 3];
                true
            }
            None => false,
        },
        _ => false,
    }
}

pub fn render() -> Command {
    let arguments = vec![
        input(Io::File),
        output(Io::File),
        define_var(),
        variants(),
        Arg::int(&["--width", "-w"], 1600, "WIDTH", "Image width"),
        Arg::int(&["--height", "-h"], 900, "HEIGHT", "Image height"),
        Arg::string(&["--side"], "top", "SIDE", &format!("Render from side. Options: {}", names_text(&RENDER_SIDE_NAMES)))
            .with_choices(&RENDER_SIDE_NAMES),
        Arg::string(
            &["--background"],
            "",
            "BG",
            &format!("Image background. Options: {}. Default: transparent for PNG, opaque for JPEG", names_text(&RENDER_BACKGROUND_NAMES)),
        ),
        Arg::string(&["--quality"], "basic", "QUALITY", &format!("Render quality. Options: {}", names_text(&RENDER_QUALITY_NAMES)))
            .with_choices(&RENDER_QUALITY_NAMES),
        Arg::string(
            &["--preset"],
            FOLLOW_PLOT_SETTINGS,
            "PRESET",
            &format!("Appearance preset. Options: {FOLLOW_PCB}, {FOLLOW_PLOT_SETTINGS}, or user-defined preset name"),
        ),
        Arg::flag(&["--use-board-stackup-colors"], "Use colors defined in the board stackup instead of those in the preset"),
        Arg::flag(&["--floor"], "Enables floor, shadows and post-processing, even if disabled in quality setting"),
        Arg::flag(&["--perspective"], "Use perspective projection instead of orthogonal"),
        Arg::float(&["--zoom"], 1.0, "ZOOM", "Camera zoom"),
        Arg::string(&["--pan"], "", "VECTOR", "Pan camera, format 'X,Y,Z' e.g.: '3,0,0'"),
        Arg::string(&["--pivot"], "", "PIVOT", "Set pivot point relative to the board center in centimeters, format 'X,Y,Z' e.g.: '-10,2,0'"),
        Arg::string(&["--rotate"], "", "ANGLES", "Rotate board, format 'X,Y,Z' e.g.: '-45,0,45' for isometric view"),
        Arg::string(&["--light-top"], "", "COLOR", "Top light intensity, format 'R,G,B' or a single number, range: 0-1"),
        Arg::string(&["--light-bottom"], "", "COLOR", "Bottom light intensity, format 'R,G,B' or a single number, range: 0-1"),
        Arg::string(&["--light-side"], "", "COLOR", "Side lights intensity, format 'R,G,B' or a single number, range: 0-1"),
        Arg::string(&["--light-camera"], "", "COLOR", "Camera light intensity, format 'R,G,B' or a single number, range: 0-1"),
        Arg::int(&["--light-side-elevation"], 60, "ANGLE", "Side lights elevation angle in degrees, range: 0-90"),
    ];
    Command::new(
        "render",
        "Renders the PCB in 3D view to PNG or JPEG image",
        Action::Job(|args| {
            let mut job = PcbRender::default();
            job.base.set_configured_output_path(&args.output);
            job.filename = args.input.clone();
            job.base.var_overrides = args.define_vars.clone();
            job.variant = args.variant();
            job.appearance_preset = args.string("--preset");
            if job.appearance_preset == LEGACY_PRESET_FLAG {
                return Err(Failure::new(ERR_ARGS, "Invalid preset"));
            }
            job.use_board_stackup_colors = args.flag("--use-board-stackup-colors");
            job.width = args.int("--width") as i32;
            job.height = args.int("--height") as i32;
            job.zoom = args.float("--zoom");
            job.perspective = args.flag("--perspective");
            job.floor = args.flag("--floor");
            job.light_side_elevation = args.int("--light-side-elevation") as i32;
            let quality = args.string("--quality");
            if let Some(index) = enum_name(&RENDER_QUALITY_NAMES, &quality) {
                job.quality = [RenderQuality::Basic, RenderQuality::High, RenderQuality::User, RenderQuality::JobSettings][index];
            }
            let side = args.string("--side");
            if let Some(index) = enum_name(&RENDER_SIDE_NAMES, &side) {
                job.side =
                    [RenderSide::Top, RenderSide::Bottom, RenderSide::Left, RenderSide::Right, RenderSide::Front, RenderSide::Back][index];
            }
            let background = args.string("--background");
            if !background.is_empty() {
                match enum_name(&RENDER_BACKGROUND_NAMES, &background) {
                    Some(index) => {
                        job.bg_style = [RenderBackground::Default, RenderBackground::Transparent, RenderBackground::Opaque][index]
                    }
                    None => return Err(Failure::new(ERR_ARGS, "Invalid background")),
                }
            }
            let mut rotation = [job.rotation_x, job.rotation_y, job.rotation_z];
            if !to_vector3(&args.string("--rotate"), &mut rotation) {
                return Err(Failure::new(ERR_ARGS, "Invalid rotation format"));
            }
            [job.rotation_x, job.rotation_y, job.rotation_z] = rotation;
            let mut pan = [job.pan_x, job.pan_y, job.pan_z];
            if !to_vector3(&args.string("--pan"), &mut pan) {
                return Err(Failure::new(ERR_ARGS, "Invalid pan format"));
            }
            [job.pan_x, job.pan_y, job.pan_z] = pan;
            let mut pivot = [job.pivot_x, job.pivot_y, job.pivot_z];
            if !to_vector3(&args.string("--pivot"), &mut pivot) {
                return Err(Failure::new(ERR_ARGS, "Invalid pivot format"));
            }
            [job.pivot_x, job.pivot_y, job.pivot_z] = pivot;
            if !color_or_intensity(&args.string("--light-top"), &mut job.light_top_intensity) {
                return Err(Failure::new(ERR_ARGS, "Invalid light top intensity format"));
            }
            if !color_or_intensity(&args.string("--light-bottom"), &mut job.light_bottom_intensity) {
                return Err(Failure::new(ERR_ARGS, "Invalid light bottom intensity format"));
            }
            if !color_or_intensity(&args.string("--light-side"), &mut job.light_side_intensity) {
                return Err(Failure::new(ERR_ARGS, "Invalid light side intensity format"));
            }
            if !color_or_intensity(&args.string("--light-camera"), &mut job.light_camera_intensity) {
                return Err(Failure::new(ERR_ARGS, "Invalid light camera intensity format"));
            }
            let output = args.output.to_lowercase();
            if output.ends_with(".png") {
                job.format = RenderFormat::Png;
            } else if output.ends_with(".jpg") || output.ends_with(".jpeg") {
                job.format = RenderFormat::Jpeg;
            } else {
                return Err(Failure::new(ERR_ARGS, "Invalid image format"));
            }
            Ok(Job::PcbRender(job))
        }),
        arguments,
    )
}

fn fp_export_svg() -> Command {
    let mut arguments = vec![
        input(Io::FileOrDirectory),
        output(Io::Directory),
        layers(),
        define_var(),
        Arg::string(&["-t", "--theme"], "", "", "Color theme to use (will default to footprint editor settings)"),
        Arg::string(&["--fp", "--footprint"], "", "FOOTPRINT_NAME", "Specific footprint to export within the library"),
    ];
    arguments.extend(fab_layer_flags());
    arguments.push(Arg::flag(&["--black-and-white"], BLACK_AND_WHITE_DESC));
    Command::new(
        "svg",
        "Exports the footprint or entire footprint library to SVG",
        Action::Job(|args| {
            let mut job = FpExportSvg::default();
            job.library_path = args.input.clone();
            job.base.set_configured_output_path(&args.output);
            job.plot.black_and_white = args.flag("--black-and-white");
            read_fab_layer_flags(args, &mut job.plot);
            job.footprint = args.string("--footprint");
            job.base.var_overrides = args.define_vars.clone();
            if !directory_exists(&job.library_path) {
                return Err(Failure::new(ERR_INVALID_INPUT_FILE, "Footprint library does not exist or is not accessible"));
            }
            job.color_theme = args.string("--theme");
            job.plot.arg_layers = Some(args.string("--layers"));
            Ok(Job::FpExportSvg(job))
        }),
        arguments,
    )
}

fn fp_upgrade() -> Command {
    Command::new(
        "upgrade",
        "Upgrades the footprint library to the current kicad version format",
        Action::Job(|args| {
            let mut job = FpUpgrade::default();
            job.library_path = args.input.clone();
            job.output_library_path = args.output.clone();
            job.force = args.flag("--force");
            Ok(Job::FpUpgrade(job))
        }),
        vec![
            input(Io::FileOrDirectory),
            output(Io::Directory),
            Arg::flag(&["--force"], "Forces the footprint library to be resaved regardless of versioning"),
        ],
    )
}

fn sym_export_svg() -> Command {
    let arguments = vec![
        input(Io::File),
        output(Io::Directory),
        Arg::string(&["-t", "--theme"], "", "THEME_NAME", "Color theme to use (will default to symbol editor settings)"),
        Arg::string(&["-s", "--symbol"], "", "SYMBOL", "Specific symbol to export within the library"),
        Arg::flag(&["--black-and-white"], BLACK_AND_WHITE_DESC),
        Arg::flag(&["--include-hidden-pins"], "Include hidden pins"),
        Arg::flag(&["--include-hidden-fields"], "Include hidden fields"),
    ];
    Command::new(
        "svg",
        "Exports the symbol or entire symbol library to SVG",
        Action::Job(|args| {
            let mut job = SymExportSvg::default();
            job.library_path = args.input.clone();
            job.output_directory = args.output.clone();
            job.black_and_white = args.flag("--black-and-white");
            job.symbol = args.string("--symbol");
            job.include_hidden_fields = args.flag("--include-hidden-fields");
            job.include_hidden_pins = args.flag("--include-hidden-pins");
            if !file_exists(&job.library_path) && !directory_exists(&job.library_path) {
                return Err(Failure::new(ERR_INVALID_INPUT_FILE, "Symbol file does not exist or is not accessible"));
            }
            job.color_theme = args.string("--theme");
            Ok(Job::SymExportSvg(job))
        }),
        arguments,
    )
}

fn sym_upgrade() -> Command {
    Command::new(
        "upgrade",
        "Upgrades the symbol library to the current kicad version format",
        Action::Job(|args| {
            let mut job = SymUpgrade::default();
            job.library_path = args.input.clone();
            job.output_library_path = args.output.clone();
            job.force = args.flag("--force");
            if !file_exists(&job.library_path) && !directory_exists(&job.library_path) {
                return Err(Failure::new(ERR_INVALID_INPUT_FILE, "Symbol library does not exist or is not accessible"));
            }
            Ok(Job::SymUpgrade(job))
        }),
        vec![
            input(Io::FileOrDirectory),
            output(Io::FileOrDirectory),
            Arg::flag(&["--force"], "Forces the symbol library to be resaved regardless of versioning"),
        ],
    )
}

fn jobset_run() -> Command {
    Command::new(
        "run",
        "Runs a jobset file",
        Action::Job(|args| {
            Ok(Job::JobsetRun(JobsetRun {
                project_file: args.input.clone(),
                jobset_file: args.string("--file"),
                output_key: args.string("--output"),
                stop_on_error: args.flag("--stop-on-error"),
            }))
        }),
        vec![
            input(Io::File),
            Arg::flag(&["--stop-on-error"], "Stops processing jobs as they are executed sequentially on the first failure of a job"),
            Arg::string(&["--file", "-f"], "", "JOB_FILE", "Jobset file to be run"),
            Arg::string(&["--output"], "", "OUTPUT", "Jobset file output to generate, leave blank for all outputs defined in the jobset"),
        ],
    )
}

pub fn version() -> Command {
    Command::new(
        "version",
        "Reports the version info in various formats",
        Action::Version,
        vec![Arg::string(&["--format"], "plain", "", "version info format (plain, commit, about)")],
    )
}



pub fn fp_commands() -> (Command, Command) {
    (Command::group("export", "Export utilities (svg)", vec![fp_export_svg()]), fp_upgrade())
}

pub fn sym_commands() -> (Command, Command) {
    (Command::group("export", "Export utilities (svg)", vec![sym_export_svg()]), sym_upgrade())
}

pub fn jobset_commands() -> Vec<Command> {
    vec![jobset_run()]
}
