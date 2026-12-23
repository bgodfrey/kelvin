use kelvin_engine::core::Engine;
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::connectivity::ConnectivityData;
use kelvin_engine::pcb::layer::{Lset, PcbLayerId};
use kelvin_engine::settings::layer_ids::{LAYER_ANCHOR, LAYER_BOARD_OUTLINE_AREA, LAYER_DRAWINGSHEET, LAYER_PAD_NETNAMES, LAYER_POINTS, LAYER_RATSNEST, LAYER_VIA_NETNAMES, PCB_LAYER_ID_COUNT};
use kelvin_engine::kicad11::{Output, refusal};
use kelvin_render::pcb::{BoardScene, DisplayOptions, Inputs, Palette, ViewOptions, Visibility};
use kelvin_render::{Camera, Headless};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::Failure;
use crate::outputs::{self, Outputs, Reach};
use crate::picture::{Band, Image, stack};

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
    let inputs = match engine.design().connectivity() {
        Some(connectivity) => Inputs::from_connectivity(board, connectivity),
        None => {
            let mut connected = board.clone();
            let connectivity = ConnectivityData::build(&mut connected);
            Inputs::from_connectivity(&connected, &connectivity)
        }
    };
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
    Ok(gpu.png(&mut scene.scene, &Camera { center: centre, pixels_per_nm }, size))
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
    let span = [(high[0] - low[0]).max(1.0), (high[1] - low[1]).max(1.0)];
    let wanted = f64::from(args.width.unwrap_or(2000).clamp(200, 6000));
    let pixels_per_nm = (wanted / span[0]).min(6000.0 / span[1]);
    let size = ((span[0] * pixels_per_nm).round().max(1.0) as u32, (span[1] * pixels_per_nm).round().max(1.0) as u32);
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
