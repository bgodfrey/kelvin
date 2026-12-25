use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use kelvin_engine::geom::V2;
use kelvin_engine::project::drawing_sheet::DrawingSheet;
use kelvin_engine::project::project_file::ProjectFile;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::hierarchy::Schematic;
use kelvin_engine::sch::items::LineLayer;
use kelvin_engine::sch::bus_aliases::schematic_bus_aliases;
use kelvin_engine::sch::load_schematic;
use kelvin_engine::sch::screen::SchItem;
use kelvin_engine::settings::layer_ids::{LAYER_ERC_ERR, LAYER_ERC_EXCLUSION, LAYER_ERC_WARN};
use kelvin_render::sch::{build_sheet_scene, net_highlights, sheet_nets, Connectivity, ErcMarker, SchRenderSettings, SchematicSettings, SheetContext};
use kelvin_render::{render_png, render_rgba, Camera};

const USAGE: &str = "usage: sch_snap <file.kicad_sch> <sheet path | page number> <width>x<height> <scale> <out.png | out.pbm> [--view x0,y0,x1,y1 (mm)] [--plot-bw] [--time] \
[--nets] [--hop <choice>] [--netclass-highlight] [--highlight <net name>] [--select <uuid>] [--brighten <uuid>] [--op] \
[--marker <x,y (mm),err|warn|excl>] [--hidden-fields] [--hidden-pins] [--intersheet-refs]";

#[derive(Default)]
struct Extras {
    nets: bool,
    hop: Option<usize>,
    netclass_highlight: bool,
    highlight: Option<String>,
    select: Vec<String>,
    brighten: Vec<String>,
    op: bool,
    markers: Vec<String>,
    hidden_fields: bool,
    hidden_pins: bool,
    intersheet_refs: bool,
}

struct Args {
    file: PathBuf,
    sheet: String,
    size: (u32, u32),
    scale: f64,
    out: PathBuf,
    view: Option<[f64; 4]>,
    plot_bw: bool,
    time: bool,
    extras: Extras,
}

fn parse_args() -> Result<Args, String> {
    let mut positional = Vec::new();
    let (mut view, mut plot_bw, mut time) = (None, false, false);
    let mut extras = Extras::default();
    let mut raw = std::env::args().skip(1);
    while let Some(arg) = raw.next() {
        let mut value = || raw.next().ok_or(USAGE.to_string());
        match arg.as_str() {
            "--view" => {
                let numbers: Vec<f64> = value()?.split(',').map(|v| v.parse().map_err(|_| USAGE.to_string())).collect::<Result<_, _>>()?;
                let [x0, y0, x1, y1] = numbers[..] else { return Err(USAGE.to_string()) };
                view = Some([x0, y0, x1, y1]);
            }
            "--plot-bw" => plot_bw = true,
            "--time" => time = true,
            "--nets" => extras.nets = true,
            "--hop" => extras.hop = Some(value()?.parse().map_err(|_| USAGE)?),
            "--netclass-highlight" => extras.netclass_highlight = true,
            "--highlight" => extras.highlight = Some(value()?),
            "--select" => extras.select.push(value()?),
            "--brighten" => extras.brighten.push(value()?),
            "--op" => extras.op = true,
            "--marker" => extras.markers.push(value()?),
            "--hidden-fields" => extras.hidden_fields = true,
            "--hidden-pins" => extras.hidden_pins = true,
            "--intersheet-refs" => extras.intersheet_refs = true,
            _ => positional.push(arg),
        }
    }
    let [file, sheet, size, scale, out] = &positional[..] else { return Err(USAGE.to_string()) };
    let (w, h) = size.split_once('x').ok_or(USAGE)?;
    Ok(Args {
        file: PathBuf::from(file),
        sheet: sheet.clone(),
        size: (w.parse().map_err(|_| USAGE)?, h.parse().map_err(|_| USAGE)?),
        scale: scale.parse().map_err(|_| USAGE)?,
        out: PathBuf::from(out),
        view,
        plot_bw,
        time,
        extras,
    })
}

fn connectivity(args: &Args, schematic: &Schematic, project: Option<&ProjectFile>, settings: &SchematicSettings, index: usize) -> Result<Connectivity, String> {
    let extras = &args.extras;
    let mut connectivity = Connectivity::defaults(settings);
    if extras.nets {
        if let Some(nets) = sheet_nets(schematic, project, settings).get(index) {
            nets.apply(&mut connectivity);
        }
    }
    if let Some(net) = &extras.highlight {
        if let Some(highlight) = net_highlights(schematic, settings, net, false).get(index) {
            highlight.apply(&mut connectivity);
        }
    }
    let uuid = |text: &str| Kiid::parse(text).ok_or_else(|| format!("not a uuid: {text}"));
    for text in &extras.select {
        connectivity.states.entry(uuid(text)?).or_default().selected = true;
    }
    for text in &extras.brighten {
        connectivity.states.entry(uuid(text)?).or_default().brightened = true;
    }
    if extras.op {
        let screen = &schematic.screens[schematic.hierarchy[index].screen].screen;
        for item in &screen.items {
            match item {
                SchItem::Line(line) if line.layer == LineLayer::Wire => {
                    connectivity.operating_points.insert(line.uuid, "1.234V".to_owned());
                }
                SchItem::Symbol(symbol) => {
                    for pin in &symbol.pins {
                        connectivity.operating_points.insert(pin.uuid, "12.3mA".to_owned());
                    }
                }
                _ => {}
            }
        }
    }
    for (k, text) in extras.markers.iter().enumerate() {
        let parts: Vec<&str> = text.split(',').collect();
        let [x, y, kind] = parts[..] else { return Err(USAGE.to_string()) };
        let mm = |v: &str| v.parse::<f64>().map(|v| (v * 10_000.0).round() as i32).map_err(|_| USAGE.to_string());
        let layer = match kind {
            "err" => LAYER_ERC_ERR,
            "warn" => LAYER_ERC_WARN,
            "excl" => LAYER_ERC_EXCLUSION,
            _ => return Err(USAGE.to_string()),
        };
        connectivity.markers.push(ErcMarker { uuid: Kiid::parse(&format!("00000000-0000-0000-0000-{k:012}")).expect("a uuid"), position: V2::new(mm(x)?, mm(y)?), layer });
    }
    Ok(connectivity)
}

fn project_settings(file: &Path, schematic: &Schematic) -> (SchematicSettings, Option<DrawingSheet>, Option<ProjectFile>) {
    let project = file.with_extension("kicad_pro");
    let Ok(text) = std::fs::read_to_string(&project) else { return (SchematicSettings::default(), None, None) };
    let Ok(project_file) = ProjectFile::parse(&text) else { return (SchematicSettings::default(), None, None) };
    let settings = SchematicSettings::from_project(&project_file);
    let sheet_file = project_file.schematic_drawing_sheet_file();
    let drawing_sheet = (!sheet_file.is_empty())
        .then(|| {
            let dir = file.parent().unwrap_or(Path::new("."));
            let embedded = kelvin_engine::project::embedded_sheet::embedded_sheet_path(&sheet_file, |name| {
                schematic.embedded_files.get(name).map(|file| (file.data_hash.clone(), file.compressed_encoded_data.clone()))
            });
            let path = match embedded {
                Some((_, path)) => path,
                None => {
                    let resolved = sheet_file.replace("${KIPRJMOD}", &dir.to_string_lossy());
                    if Path::new(&resolved).is_absolute() { PathBuf::from(resolved) } else { dir.join(resolved) }
                }
            };
            std::fs::read_to_string(path).ok().and_then(|text| DrawingSheet::parse(&text).ok())
        })
        .flatten();
    (settings, drawing_sheet, Some(project_file))
}

fn pbm(rgba: &[u8], (w, h): (u32, u32)) -> Vec<u8> {
    let row_bytes = w.div_ceil(8) as usize;
    let mut out = format!("P4\n{w} {h}\n").into_bytes();
    let header = out.len();
    out.resize(header + row_bytes * h as usize, 0);
    for y in 0..h as usize {
        for x in 0..w as usize {
            let p = &rgba[(y * w as usize + x) * 4..][..3];
            if (u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])) / 3 < 128 {
                out[header + y * row_bytes + x / 8] |= 0x80 >> (x % 8);
            }
        }
    }
    out
}

fn run(args: Args) -> Result<(), String> {
    let project_name = args.file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut schematic = load_schematic(&args.file, &project_name).map_err(|e| format!("{}: {e:?}", args.file.display()))?;
    let (mut schematic_settings, drawing_sheet, project) = project_settings(&args.file, &schematic);
    let project_aliases = project.as_ref().map(ProjectFile::bus_aliases).unwrap_or_default();
    schematic.bus_aliases = schematic_bus_aliases(&project_aliases, std::mem::take(&mut schematic.bus_aliases));
    if let Some(choice) = args.extras.hop {
        schematic_settings.hop_over_size_choice = choice;
    }
    schematic_settings.intersheet_refs_show |= args.extras.intersheet_refs;
    let index = (0..schematic.hierarchy.len())
        .find(|&k| {
            let context = SheetContext::new(&schematic, k, &schematic_settings.text_vars);
            context.path_human_readable() == args.sheet || context.page_number() == args.sheet
        })
        .ok_or_else(|| format!("no sheet {} in {}", args.sheet, args.file.display()))?;
    let mut context = SheetContext::new(&schematic, index, &schematic_settings.text_vars);
    if let Some(sheet) = drawing_sheet {
        context.drawing_sheet = sheet;
    }
    let mut settings = if args.plot_bw { SchRenderSettings::black_and_white_plot(&schematic_settings) } else { SchRenderSettings::editor(&schematic_settings) };
    let page_size = context.page_size();
    let pixels = ((f64::from(args.size.0) * args.scale).round() as u32, (f64::from(args.size.1) * args.scale).round() as u32);
    let camera = match args.view {
        Some([x0, y0, x1, y1]) => {
            let mm = |v: f64| (v * 10_000.0).round() as i32;
            Camera::fit(V2::new(mm(x0), mm(y0)), V2::new(mm(x1), mm(y1)), pixels, 0.0)
        }
        None => Camera::fit(V2::new(0, 0), page_size, pixels, 0.0),
    };
    settings.world_per_pixel = 1.0 / camera.pixels_per_nm;
    settings.highlight_netclass_colors = args.extras.netclass_highlight;
    settings.show_hidden_fields = args.extras.hidden_fields;
    settings.show_hidden_pins = args.extras.hidden_pins;
    let connectivity = connectivity(&args, &schematic, project.as_ref(), &schematic_settings, index)?;
    let started = Instant::now();
    let built = build_sheet_scene(&context, &settings, &schematic_settings, &connectivity);
    let build_time = started.elapsed();
    if args.time {
        let items = context.screen.items.len();
        println!("{} items {} primitives build {:.1} ms", items, built.scene.primitive_count(), build_time.as_secs_f64() * 1000.0);
    }
    let bytes = if args.out.extension().is_some_and(|e| e == "pbm") {
        pbm(&render_rgba(&built.scene, &camera, pixels), pixels)
    } else {
        render_png(&built.scene, &camera, pixels)
    };
    std::fs::write(&args.out, bytes).map_err(|e| format!("{}: {e}", args.out.display()))?;
    Ok(())
}

fn main() -> ExitCode {
    match parse_args().and_then(run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
