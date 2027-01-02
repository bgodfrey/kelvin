use kelvin_engine::core::Engine;
use kelvin_engine::geom::V2;
use kelvin_render::pcb::paint::board_outline_loops;
use kelvin_render::pcb::{BoardScene, Palette, ViewOptions};
use kelvin_render::{Camera, Scene};
use serde_json::{Value, json};

use crate::mcp::ToolOutput;

const SCH_IU_PER_MM: f64 = 10_000.0;
const PCB_IU_PER_MM: f64 = 1_000_000.0;
const FIT_PIXELS: f64 = 1600.0;
const MAX_PIXELS: f64 = kelvin_render::MAX_PICTURE_SIDE as f64;

pub const DESCRIPTION: &str = "Draws one schematic sheet or the board as a PNG in KiCad's default colours and returns the picture with the sheet, the region, and the size.";

pub fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "view": { "type": "string", "enum": ["schematic", "board"], "description": "What to draw. Default: the schematic, or the board when the project has no schematic." },
            "sheet": { "type": "string", "description": "The page number of the sheet. Default: the first sheet of the hierarchy." },
            "region": {
                "type": "array",
                "items": { "type": "number" },
                "minItems": 4,
                "maxItems": 4,
                "description": "[x1, y1, x2, y2] in mm on the page or the board. Default: the whole page, or the board outline.",
            },
            "zoom": { "type": "number", "exclusiveMinimum": 0, "description": "Pixels per mm. Default: the region fits in 1600 by 1600 pixels." },
        },
        "additionalProperties": false,
    })
}

pub fn render(engine: &Engine, args: &Value) -> Result<ToolOutput, String> {
    match args["view"].as_str() {
        Some("board") => render_board(engine, args),
        Some("schematic") => render_sheet(engine, args),
        Some(other) => Err(format!("argument `view`: expected \"schematic\" or \"board\", not \"{other}\"")),
        None if engine.design().schematic.is_none() => render_board(engine, args),
        None => render_sheet(engine, args),
    }
}

fn render_sheet(engine: &Engine, args: &Value) -> Result<ToolOutput, String> {
    let schematic = engine.design().schematic.as_ref().ok_or("the project has no schematic")?;
    let index = match args["sheet"].as_str() {
        Some(page) => schematic.hierarchy.iter().position(|path| path.page_number == page).ok_or_else(|| format!("no sheet has page number {page}"))?,
        None => 0,
    };
    let built = kelvin_ax::ax::sheet_scene(engine, index);
    let (lo, hi) = region(args, SCH_IU_PER_MM)?.unwrap_or((V2::ZERO, built.page_size));
    let frame = Frame::new(lo, hi, args, SCH_IU_PER_MM)?;
    let (mut numbers, png) = frame.picture(&built.scene)?;
    numbers["sheet"] = json!(schematic.hierarchy[index].page_number);
    Ok(output(numbers, &png))
}

fn render_board(engine: &Engine, args: &Value) -> Result<ToolOutput, String> {
    let (_, board) = engine.design().board.as_ref().ok_or("the project has no board")?;
    let inputs = kelvin_ax::rebuilt_inputs(board);
    let view = ViewOptions { palette: Palette::KiCad, ..ViewOptions::default() };
    let outline = board_outline_loops(board, board.design.max_error).into_iter().flatten().map(|p| (p, p)).reduce(|(a, b), (c, d)| {
        (V2::new(a.x.min(c.x), a.y.min(c.y)), V2::new(b.x.max(d.x), b.y.max(d.y)))
    });
    let extent = match (region(args, PCB_IU_PER_MM)?, outline) {
        (Some(r), _) | (None, Some(r)) => r,
        (None, None) => BoardScene::build(board, &inputs, view.clone(), 1e-5).bounds().ok_or("the board draws nothing")?,
    };
    let frame = Frame::new(extent.0, extent.1, args, PCB_IU_PER_MM)?;
    let built = BoardScene::build(board, &inputs, view, frame.pixels_per_iu);
    let (numbers, png) = frame.picture(&built.scene)?;
    Ok(output(numbers, &png))
}

fn region(args: &Value, iu_per_mm: f64) -> Result<Option<(V2, V2)>, String> {
    let Some(region) = args["region"].as_array() else { return Ok(None) };
    let mm: Vec<f64> = region.iter().filter_map(Value::as_f64).collect();
    let [x1, y1, x2, y2] = mm[..] else { return Err("argument `region`: expected four numbers".into()) };
    let iu = |v: f64| (v * iu_per_mm).round() as i32;
    Ok(Some((V2::new(iu(x1.min(x2)), iu(y1.min(y2))), V2::new(iu(x1.max(x2)), iu(y1.max(y2))))))
}

struct Frame {
    lo: V2,
    hi: V2,
    iu_per_mm: f64,
    pixels_per_iu: f64,
    size: (u32, u32),
}

impl Frame {
    fn new(lo: V2, hi: V2, args: &Value, iu_per_mm: f64) -> Result<Frame, String> {
        let [span_x, span_y] = [f64::from(hi.x - lo.x).max(1.0), f64::from(hi.y - lo.y).max(1.0)];
        let pixels_per_iu = match args["zoom"].as_f64() {
            Some(zoom) if zoom > 0.0 => zoom / iu_per_mm,
            Some(_) => return Err("argument `zoom`: expected a positive number".into()),
            None => (FIT_PIXELS / span_x).min(FIT_PIXELS / span_y),
        };
        let (width, height) = ((span_x * pixels_per_iu).round(), (span_y * pixels_per_iu).round());
        if width > MAX_PIXELS || height > MAX_PIXELS {
            return Err(format!("the picture would be {width} by {height} pixels; the limit is {MAX_PIXELS} on each side"));
        }
        Ok(Frame { lo, hi, iu_per_mm, pixels_per_iu, size: (width.max(1.0) as u32, height.max(1.0) as u32) })
    }

    fn picture(&self, scene: &Scene) -> Result<(Value, Vec<u8>), String> {
        let (lo, hi) = (self.lo, self.hi);
        let camera = Camera { center: [(f64::from(lo.x) + f64::from(hi.x)) / 2.0, (f64::from(lo.y) + f64::from(hi.y)) / 2.0], pixels_per_nm: self.pixels_per_iu, rotation_deg: 0.0 };
        let png = kelvin_render::try_render_png(scene, &camera, self.size)?;
        let to_mm = |v: i32| f64::from(v) / self.iu_per_mm;
        let numbers = json!({
            "region": [to_mm(lo.x), to_mm(lo.y), to_mm(hi.x), to_mm(hi.y)],
            "width": self.size.0,
            "height": self.size.1,
        });
        Ok((numbers, png))
    }
}

fn output(numbers: Value, png: &[u8]) -> ToolOutput {
    ToolOutput { text: numbers.to_string(), png_base64: vec![kelvin_ax::ax::base64(png)] }
}
