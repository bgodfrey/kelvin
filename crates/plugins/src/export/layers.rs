use kelvin_engine::core::Engine;
use kelvin_engine::fab::house::layer_list;
use kelvin_engine::geom::V2;
use kelvin_engine::jobs::{DxfGenMode, DxfUnits, ExportPcbDxf, ExportPcbGerbers, ExportPcbPdf, ExportPcbSvg, Job, PcbPlot};
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::layer::{Lset, PcbLayerId};
use kelvin_engine::pcb::plot::jobs::run;
use kelvin_engine::settings::layer_ids::{LAYER_ANCHOR, LAYER_BOARD_OUTLINE_AREA, LAYER_DRAWINGSHEET, LAYER_PAD_NETNAMES, LAYER_POINTS, LAYER_RATSNEST, LAYER_VIA_NETNAMES, PCB_LAYER_ID_COUNT};
use kelvin_engine::kicad11::{Output, refusal};
use kelvin_render::pcb::{BoardScene, DisplayOptions, Palette, ViewOptions, Visibility};
use kelvin_render::{Camera, Headless};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::Failure;
use crate::outputs::{self, Outputs, Reach};
use crate::testing::Scratch;
use crate::picture::{Band, Image, board_inputs, stack};

const OP: &str = "kelvin.export.layers";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LayersArgs {
    layers: Vec<String>,
    #[serde(default)]
    file: String,
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    margin: Option<f64>,
    #[serde(default, rename = "box")]
    area: Option<[f64; 4]>,
    #[serde(default)]
    picture: bool,
}

fn refused(cause: impl Into<String>, hint: &str) -> Failure {
    Failure::new("the layer picture failed", OP, cause.into(), hint)
}

fn layer_named(board: &Board, name: &str) -> Option<PcbLayerId> {
    (0..PCB_LAYER_ID_COUNT).map(PcbLayerId).find(|layer| layer.name() == name || layer.standard_name() == name || board.layer_name(*layer) == name)
}

fn draw(engine: &Engine, shown: &[PcbLayerId], centre: [f64; 2], pixels_per_nm: f64, size: (u32, u32)) -> Result<Vec<u8>, String> {
    let board = engine.design().pcb();
    let inputs = board_inputs(engine, board);
    let mut visibility = Visibility::all();
    visibility.layers = Lset::of(shown);
    visibility.hidden_elements.extend([LAYER_RATSNEST, LAYER_ANCHOR, LAYER_DRAWINGSHEET, LAYER_PAD_NETNAMES, LAYER_VIA_NETNAMES, LAYER_POINTS, LAYER_BOARD_OUTLINE_AREA]);
    let view = ViewOptions {
        display: DisplayOptions { net_names: 0, pad_numbers: false, pad_clearance: false, show_page_limits: false, ..DisplayOptions::default() },
        visibility,
        active_layer: shown[0].0,
        palette: Palette::KiCad,
        ..ViewOptions::default()
    };
    let mut scene = BoardScene::build(board, &inputs, view, pixels_per_nm);
    let mut gpu = Headless::new()?;
    Ok(gpu.png(&mut scene.scene, &Camera { center: centre, pixels_per_nm, rotation_deg: 0.0 }, size))
}

fn plotted(engine: &Engine, reach: &Reach, written: &mut Outputs, args: &LayersArgs, shown: &[PcbLayerId], file: &str, extension: &str) -> Result<Value, Failure> {
    if extension == "gbr" && shown.len() > 1 {
        return Err(refused("a Gerber file holds one layer", "call it once for each layer, or kelvin.export.fab({layers}) for a folder of them"));
    }
    if args.width.is_some() || args.margin.is_some() || args.area.is_some() || args.picture {
        return Err(refused(format!("width, margin, box and picture belong to a .png, and {file} is a plot at 1:1"), "leave them out, or name a .png file"));
    }
    let target = outputs::target(engine, OP, file, extension)?;
    if reach.dry {
        return Ok(json!({ "would_write": file }));
    }
    let (_changed, board) = outputs::board_on_disk(engine, OP)?;
    let staging = Scratch::empty().map_err(|error| refused(error.to_string(), "free space in the temporary folder"))?;
    let single = staging.path().join(format!("plot.{extension}"));
    let set = |plot: &mut PcbPlot| {
        plot.filename = board.to_string_lossy().into_owned();
        plot.arg_layers = Some(layer_list(shown));
        plot.arg_common_layers = Some(String::new());
        plot.plot_drawing_sheet = false;
        plot.sketch_dnp_fps_on_fab_layers = false;
        plot.crossout_dnp_fps_on_fab_layers = false;
    };
    let job = match extension {
        "gbr" => {
            let mut job = ExportPcbGerbers::default();
            set(&mut job.plot);
            job.gerber.precision = 6;
            job.create_jobs_file = false;
            job.gerber.use_protel_file_extension = false;
            job.base.set_configured_output_path(&staging.path().join("").to_string_lossy());
            Job::ExportPcbGerbers(job)
        }
        "svg" => {
            let mut job = ExportPcbSvg::default();
            set(&mut job.plot);
            job.fit_page_to_board = true;
            job.base.set_configured_output_path(&single.to_string_lossy());
            Job::ExportPcbSvg(job)
        }
        "pdf" => {
            let mut job = ExportPcbPdf::default();
            set(&mut job.plot);
            job.base.set_configured_output_path(&single.to_string_lossy());
            Job::ExportPcbPdf(job)
        }
        _ => {
            let mut job = ExportPcbDxf::default();
            set(&mut job.plot);
            job.dxf_units = DxfUnits::Mm;
            job.gen_mode = DxfGenMode::Single;
            job.base.set_configured_output_path(&single.to_string_lossy());
            Job::ExportPcbDxf(job)
        }
    };
    let outcome = run(&job).ok_or_else(|| refused("no runner for the plot", ""))?;
    let made = std::fs::read_dir(staging.path()).ok().and_then(|mut entries| entries.find_map(|entry| entry.ok().map(|entry| entry.path()).filter(|path| path.is_file())));
    let Some(made) = made.filter(|_| outcome.code == 0) else {
        let why: Vec<&str> = outcome.reporter.messages.iter().map(|(_, message)| message.trim()).collect();
        return Err(refused(format!("the plot failed with code {}: {}", outcome.code, why.join("; ")), ""));
    };
    let bytes = std::fs::read(&made).map_err(|error| refused(format!("{}: {error}", made.display()), ""))?;
    written.write(OP, &target, &bytes)?;
    Ok(json!({ "file": super::shown(&outputs::project_dir(engine, OP)?, &target), "layers": args.layers, "bytes": bytes.len() }))
}

pub(crate) fn layers(engine: &Engine, reach: &Reach, written: &mut Outputs, args: LayersArgs) -> Result<Value, Failure> {
    let path = outputs::board_path(engine, OP)?;
    let board = engine.design().pcb();
    if args.layers.is_empty() {
        return Err(refused("no layer was named", "pass layers: [\"F.Cu\", \"Edge.Cuts\"]"));
    }
    let mut shown = Vec::new();
    for name in &args.layers {
        shown.push(layer_named(board, name).ok_or_else(|| refused(format!("no layer is named {name}"), "KiCad's names: F.Cu, B.Cu, In1.Cu, F.SilkS, F.Mask, Edge.Cuts"))?);
    }
    if let Some(message) = refusal(&board.unread(), Output::Plot(&shown)) {
        return Err(refused(message, "draw these layers in KiCad 11"));
    }
    let file = if args.file.is_empty() { format!("layers/{}-{}.png", outputs::stem(&path), args.layers.join("-").replace('.', "_")) } else { args.file.clone() };
    let root = outputs::project_dir(engine, OP)?;
    let extension = file.rsplit_once('.').map_or(String::new(), |(_, extension)| extension.to_lowercase());
    if matches!(extension.as_str(), "gbr" | "svg" | "pdf" | "dxf") {
        return plotted(engine, reach, written, &args, &shown, &file, &extension);
    }
    let target = outputs::target(engine, OP, &file, "png")?;
    if reach.dry {
        return Ok(json!({ "would_write": file }));
    }
    let nm = |mm: f64| mm * 1e6;
    let (low, high) = match args.area {
        Some([x1, y1, x2, y2]) => ([nm(x1.min(x2)), nm(y1.min(y2))], [nm(x1.max(x2)), nm(y1.max(y2))]),
        None => {
            let outline = engine.ax().outline().ok_or_else(|| refused("the board has no outline on Edge.Cuts", "pass box: [x1, y1, x2, y2] in mm"))?;
            let (a, b): (V2, V2) = (outline.origin(), outline.end());
            let margin = args.margin.map_or_else(|| 0.03 * f64::from((b.x - a.x).max(b.y - a.y)), nm);
            ([f64::from(a.x) - margin, f64::from(a.y) - margin], [f64::from(b.x) + margin, f64::from(b.y) + margin])
        }
    };
    let [span_x, span_y] = [(high[0] - low[0]).max(1.0), (high[1] - low[1]).max(1.0)];
    let wanted = f64::from(args.width.unwrap_or(2000).clamp(200, 6000));
    let pixels_per_nm = (wanted / span_x).min(6000.0 / span_y);
    let size = ((span_x * pixels_per_nm).round().max(1.0) as u32, (span_y * pixels_per_nm).round().max(1.0) as u32);
    let centre = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0];
    let png = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| draw(engine, &shown, centre, pixels_per_nm, size)))
        .map_err(|_| refused("this machine has no graphics adapter that can draw it", ""))?
        .map_err(|cause| refused(cause, ""))?;
    written.write(OP, &target, &png)?;
    if args.picture {
        let title = args.layers.join(" + ");
        let together = written.picture.as_deref().and_then(|earlier| {
            let (first, next) = (Image::decode(earlier).ok()?, Image::decode(&png).ok()?);
            stack(&first, &[Band { title: &title, note: "", image: &next }]).ok()
        });
        written.picture = Some(together.unwrap_or(png));
        written.asked_to_show = true;
    }
    Ok(json!({ "file": super::shown(&root, &target), "layers": args.layers, "size": [size.0, size.1] }))
}
