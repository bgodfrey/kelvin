use kelvin_engine::fab::canvas::{Canvas, Rgb};
use kelvin_engine::core::Engine;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::connectivity::ConnectivityData;
use kelvin_render::pcb::Inputs;

pub fn board_inputs(engine: &Engine, board: &Board) -> Inputs {
    engine.design().connectivity().map_or_else(|| rebuilt_inputs(board), |connectivity| Inputs::from_connectivity(board, connectivity))
}

pub fn rebuilt_inputs(board: &Board) -> Inputs {
    let mut connected = board.clone();
    let connectivity = ConnectivityData::build(&mut connected);
    Inputs::from_connectivity(&connected, &connectivity)
}

pub const PAPER: Rgb = [244, 242, 238];
pub const INK: Rgb = [30, 30, 32];
pub const MUTED: Rgb = [112, 110, 104];

pub const MARGIN: u32 = 32;
const HEADING: u32 = 44;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub size: (u32, u32),
    pub rgba: Vec<u8>,
}

impl Image {
    pub fn decode(png: &[u8]) -> Result<Image, String> {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(png));
        decoder.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
        let mut reader = decoder.read_info().map_err(|error| error.to_string())?;
        let mut pixels = vec![0; reader.output_buffer_size().ok_or("the picture is too large")?];
        let info = reader.next_frame(&mut pixels).map_err(|error| error.to_string())?;
        pixels.truncate(info.buffer_size());
        let rgba = match info.color_type {
            png::ColorType::Rgba => pixels,
            png::ColorType::GrayscaleAlpha => pixels.chunks_exact(2).flat_map(|pixel| [pixel[0], pixel[0], pixel[0], pixel[1]]).collect(),
            other => return Err(format!("the picture has the colour type {other:?}")),
        };
        Ok(Image { size: (info.width, info.height), rgba })
    }
}

pub struct Band<'a> {
    pub title: &'a str,
    pub note: &'a str,
    pub image: &'a Image,
}

pub fn stack(first: &Image, bands: &[Band]) -> Result<Vec<u8>, String> {
    let width = bands.iter().map(|band| band.image.size.0 + 2 * MARGIN).fold(first.size.0, u32::max);
    let height = first.size.1 + bands.iter().map(|band| HEADING + band.image.size.1 + MARGIN).sum::<u32>();
    let mut canvas = Canvas::new(width, height, PAPER);
    canvas.rgba(0, 0, first.size.0, &first.rgba);
    let mut top = first.size.1;
    for band in bands {
        let middle = f64::from(top + HEADING / 2);
        canvas.text(f64::from(MARGIN), middle, 20.0, INK, band.title);
        let after = f64::from(MARGIN) + canvas.text_width(band.title, 20.0) + 18.0;
        canvas.fitted_text(after, middle, 15.0, f64::from(width) - after - f64::from(MARGIN), MUTED, band.note);
        canvas.rgba(i64::from(MARGIN), i64::from(top + HEADING), band.image.size.0, &band.image.rgba);
        top += HEADING + band.image.size.1 + MARGIN;
    }
    canvas.png()
}

pub fn beside(title: &str, left: &Image, right: &Image) -> Result<Vec<u8>, String> {
    let width = left.size.0 + right.size.0 + 3 * MARGIN;
    let height = HEADING + left.size.1.max(right.size.1) + MARGIN;
    let mut canvas = Canvas::new(width, height, PAPER);
    canvas.fitted_text(f64::from(MARGIN), f64::from(HEADING / 2), 20.0, f64::from(width - 2 * MARGIN), INK, title);
    canvas.rgba(i64::from(MARGIN), i64::from(HEADING), left.size.0, &left.rgba);
    canvas.rgba(i64::from(2 * MARGIN + left.size.0), i64::from(HEADING), right.size.0, &right.rgba);
    canvas.png()
}
