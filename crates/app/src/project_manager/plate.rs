use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use kelvin_engine::geom::V2;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::layer::{Lset, PcbLayerId};
use kelvin_engine::pcb::setup::StackupItemType;
use kelvin_engine::settings::color4d::Color4d;
use kelvin_engine::settings::layer_ids::*;
use kelvin_render::pcb::paint::board_outline_loops;
use kelvin_render::pcb::{BoardScene, DisplayOptions, Inputs, Palette, TrackClearanceMode, ViewOptions, Visibility};
use kelvin_render::{Camera, render_rgba};

pub const SCALE: f32 = 2.0;
const SUPER: u32 = 2;
const COPPER_ALPHA: f64 = 0.4;
const OVER_ALPHA: f64 = 0.2;

type Rgb = [f32; 3];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Materials {
    pub mask: Rgb,
    pub copper: Rgb,
    pub finish: Rgb,
    pub substrate: Rgb,
    pub silk: Rgb,
}

const FINISH: Rgb = [0.855, 0.714, 0.392];
const SUBSTRATE: Rgb = [0.52, 0.47, 0.3];
const SILK: Rgb = [0.955, 0.953, 0.93];

fn hex(value: u32) -> Rgb {
    [((value >> 16) & 255) as f32 / 255.0, ((value >> 8) & 255) as f32 / 255.0, (value & 255) as f32 / 255.0]
}

fn materials(mask: u32, copper: u32) -> Materials {
    Materials { mask: hex(mask), copper: hex(copper), finish: FINISH, substrate: SUBSTRATE, silk: SILK }
}

fn custom(text: &str) -> Option<Materials> {
    let digits = text.strip_prefix('#')?;
    let value = u32::from_str_radix(digits.get(..6)?, 16).ok()?;
    let mask = hex(value);
    let lift = |c: f32| c + (1.0 - c) * 0.2;
    Some(Materials { mask, copper: mask.map(lift), finish: FINISH, substrate: SUBSTRATE, silk: SILK })
}

pub fn materials_of(board: &Board) -> Materials {
    let named = board.design.stackup.items.iter().find(|item| item.item_type == StackupItemType::SolderMask && item.layer == PcbLayerId(F_MASK)).and_then(|item| item.sublayers.first()).map_or("", |layer| layer.color.as_str());
    match named {
        "Red" => materials(0x8A2020, 0xB23A36),
        "Blue" => materials(0x15396B, 0x2560A8),
        "Purple" => materials(0x3B2160, 0x5E3896),
        "Black" => materials(0x18191B, 0x313439),
        "Yellow" => materials(0xB08714, 0xCBA32B),
        "White" => Materials { silk: hex(0x1B1C1E), ..materials(0xE8E6E0, 0xD5D2CA) },
        other => custom(other).unwrap_or_else(|| materials(0x0E4630, 0x1D7150)),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Facts {
    pub width_nm: i64,
    pub height_nm: i64,
    pub copper_layers: i32,
    pub footprints: usize,
    pub nets: usize,
}

#[cfg_attr(test, derive(Clone))]
pub struct Picture {
    pub size: [u32; 2],
    pub rgba: Vec<u8>,
    pub facts: Facts,
}

fn color(rgb: [f64; 3], a: f64) -> Color4d {
    Color4d::new(rgb[0], rgb[1], rgb[2], a)
}

fn theme(base: Color4d, colors: &[(i32, Color4d)]) -> Arc<HashMap<i32, Color4d>> {
    let mut theme: HashMap<i32, Color4d> = (0..GAL_LAYER_ID_END).map(|layer| (layer, base.clone())).collect();
    theme.extend(colors.iter().cloned());
    Arc::new(theme)
}

fn view(theme: Arc<HashMap<i32, Color4d>>, layers: &[i32], hidden: &[i32], active: i32) -> ViewOptions {
    let mut hidden_elements: HashSet<i32> = (NETNAMES_LAYER_ID_START..NETNAMES_LAYER_ID_END).chain(LAYER_CLEARANCE_START..LAYER_CLEARANCE_END).chain(LAYER_POINT_START..GAL_LAYER_ID_END).collect();
    hidden_elements.extend([LAYER_RATSNEST, LAYER_GRID, LAYER_GRID_AXES, LAYER_ANCHOR, LAYER_DRC_ERROR, LAYER_DRC_WARNING, LAYER_DRC_EXCLUSION, LAYER_DRC_SHAPES, LAYER_MARKER_SHADOWS, LAYER_DRAWINGSHEET, LAYER_DRAWINGSHEET_PAGE1, LAYER_DRAWINGSHEET_PAGEN, LAYER_PAGE_LIMITS, LAYER_GP_OVERLAY, LAYER_SELECT_OVERLAY, LAYER_CURSOR, LAYER_AUX_ITEMS, LAYER_LOCKED_ITEM_SHADOW, LAYER_CONFLICTS_SHADOW, LAYER_POINTS]);
    hidden_elements.extend(hidden.iter().copied());
    let layers: Vec<PcbLayerId> = layers.iter().map(|&layer| PcbLayerId(layer)).collect();
    ViewOptions {
        display: DisplayOptions { net_names: 0, pad_clearance: false, track_clearance: TrackClearanceMode::DoNotShow, pad_numbers: false, show_page_limits: false, printing: true, ..DisplayOptions::default() },
        visibility: Visibility { layers: Lset::of(&layers), hidden_elements },
        active_layer: active,
        palette: Palette::KiCad,
        theme: Some(theme),
        ..ViewOptions::default()
    }
}

fn channels() -> ViewOptions {
    let colors = [
        (F_CU, color([1.0, 0.0, 0.0], COPPER_ALPHA)),
        (LAYER_VIA_THROUGH, color([1.0, 0.0, 0.0], COPPER_ALPHA)),
        (LAYER_VIA_BLIND, color([1.0, 0.0, 0.0], COPPER_ALPHA)),
        (LAYER_VIA_BURIED, color([1.0, 0.0, 0.0], COPPER_ALPHA)),
        (LAYER_VIA_MICROVIA, color([1.0, 0.0, 0.0], COPPER_ALPHA)),
        (LAYER_VIAS, color([1.0, 0.0, 0.0], COPPER_ALPHA)),
        (LAYER_PADS, color([1.0, 0.0, 0.0], COPPER_ALPHA)),
        (F_MASK, color([0.0, 1.0, 0.0], 1.0)),
        (F_SILKS, color([0.0, 0.0, 1.0], 1.0)),
    ];
    view(theme(Color4d::BLACK, &colors), &[F_CU, F_MASK, F_SILKS], &[LAYER_PAD_PLATEDHOLES, LAYER_PAD_HOLEWALLS, LAYER_NON_PLATEDHOLES, LAYER_VIA_HOLES, LAYER_VIA_HOLEWALLS, LAYER_BOARD_OUTLINE_AREA, LAYER_FOOTPRINTS_BK], F_SILKS)
}

fn silhouette() -> ViewOptions {
    let over = color([0.0, 1.0, 0.0], OVER_ALPHA);
    let colors = [(LAYER_BOARD_OUTLINE_AREA, color([1.0, 0.0, 0.0], 1.0)), (LAYER_PCB_BACKGROUND, Color4d::BLACK), (LAYER_PAD_PLATEDHOLES, Color4d::BLACK), (LAYER_NON_PLATEDHOLES, Color4d::BLACK), (LAYER_PAD_HOLEWALLS, Color4d::BLACK)];
    view(theme(over, &colors), &[F_CU, B_CU, EDGE_CUTS], &[], F_CU)
}

fn bounds_of(board: &Board, scene: &BoardScene) -> Option<(V2, V2)> {
    let outline = board_outline_loops(board, board.design.max_error).into_iter().flatten().map(|p| (p, p)).reduce(|(a, b), (c, d)| (V2::new(a.x.min(c.x), a.y.min(c.y)), V2::new(b.x.max(d.x), b.y.max(d.y))));
    outline.or_else(|| scene.bounds())
}

fn blur(values: &mut [f32], size: [usize; 2], radius: usize) {
    if radius == 0 {
        return;
    }
    let [w, h] = size;
    let mut line = vec![0.0f32; w.max(h)];
    let window = (2 * radius + 1) as f32;
    for _ in 0..3 {
        for y in 0..h {
            let row = &mut values[y * w..(y + 1) * w];
            line[..w].copy_from_slice(row);
            let mut sum: f32 = (0..=radius.min(w - 1)).map(|x| line[x]).sum();
            for x in 0..w {
                row[x] = sum / window;
                if x + radius + 1 < w {
                    sum += line[x + radius + 1];
                }
                if x >= radius {
                    sum -= line[x - radius];
                }
            }
        }
        for x in 0..w {
            for y in 0..h {
                line[y] = values[y * w + x];
            }
            let mut sum: f32 = (0..=radius.min(h - 1)).map(|y| line[y]).sum();
            for y in 0..h {
                values[y * w + x] = sum / window;
                if y + radius + 1 < h {
                    sum += line[y + radius + 1];
                }
                if y >= radius {
                    sum -= line[y - radius];
                }
            }
        }
    }
}

fn shifted(values: &[f32], size: [usize; 2], down: usize) -> Vec<f32> {
    let [w, h] = size;
    let mut out = vec![0.0f32; w * h];
    for y in down..h {
        out[y * w..(y + 1) * w].copy_from_slice(&values[(y - down) * w..(y - down + 1) * w]);
    }
    out
}

fn without_holes(body: &[f32], size: [usize; 2]) -> Vec<f32> {
    let [w, h] = size;
    let mut open = vec![false; w * h];
    let mut reach: Vec<usize> = (0..w).flat_map(|x| [x, (h - 1) * w + x]).chain((0..h).flat_map(|y| [y * w, y * w + w - 1])).collect();
    while let Some(at) = reach.pop() {
        if open[at] || body[at] >= 0.5 {
            continue;
        }
        open[at] = true;
        let (x, y) = (at % w, at / w);
        reach.extend([(x > 0).then(|| at - 1), (x + 1 < w).then(|| at + 1), (y > 0).then(|| at - w), (y + 1 < h).then(|| at + w)].into_iter().flatten());
    }
    body.iter().zip(&open).map(|(&cover, &open)| if open || cover >= 0.5 { cover } else { 1.0 }).collect()
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

const SHADOW: Rgb = [0.13, 0.11, 0.09];
const CONTACT: (f32, f32, f32) = (1.0, 2.0, 0.3);
const AMBIENT: (f32, f32, f32) = (9.0, 10.0, 0.19);
const THROUGH_HOLE: f32 = 0.3;

pub(crate) fn load(board_file: &Path) -> Option<(Board, V2, V2)> {
    let bytes = std::fs::read(board_file).ok()?;
    let board = kelvin_engine::pcb::parse_board(&kelvin_engine::richio::utf8_text(&bytes)).ok()?;
    let rough = BoardScene::build(&board, &Inputs::default(), silhouette(), 1e-5);
    let (lo, hi) = bounds_of(&board, &rough)?;
    Some((board, lo, hi))
}

pub struct Canvas {
    pub size: [u32; 2],
    pub rgba: Vec<u8>,
}

pub fn canvases(board_file: &Path, palettes: &[Palette], size: [u32; 2], margin: u32) -> Option<Vec<Canvas>> {
    let (board, lo, hi) = load(board_file)?;
    let inputs = Inputs::default();
    let span = [(f64::from(hi.x) - f64::from(lo.x)).max(1.0), (f64::from(hi.y) - f64::from(lo.y)).max(1.0)];
    let fine = [size[0] * SUPER, size[1] * SUPER];
    let room = fine.map(|side| f64::from(side.saturating_sub(2 * margin * SUPER).max(1)));
    let pixels_per_nm = (room[0] / span[0]).min(room[1] / span[1]);
    let camera = Camera { center: [(f64::from(lo.x) + f64::from(hi.x)) / 2.0, (f64::from(lo.y) + f64::from(hi.y)) / 2.0], pixels_per_nm };
    let one = |palette: &Palette| {
        let hidden = [LAYER_RATSNEST, LAYER_GRID, LAYER_GRID_AXES, LAYER_ANCHOR, LAYER_DRAWINGSHEET, LAYER_PAGE_LIMITS, LAYER_CURSOR, LAYER_POINTS];
        let layers = [F_CU, B_CU, F_SILKS, EDGE_CUTS].map(PcbLayerId);
        let options = ViewOptions {
            palette: *palette,
            display: DisplayOptions { net_names: 0, pad_numbers: false, show_page_limits: false, ..DisplayOptions::default() },
            visibility: Visibility { layers: Lset::of(&layers), hidden_elements: hidden.into_iter().collect() },
            active_layer: F_CU,
            ..ViewOptions::default()
        };
        let fine_pixels = render_rgba(&BoardScene::build(&board, &inputs, options, pixels_per_nm).scene, &camera, (fine[0], fine[1]));
        let mut rgba = Vec::with_capacity((size[0] * size[1] * 4) as usize);
        for y in 0..size[1] {
            for x in 0..size[0] {
                for channel in 0..4 {
                    let sum: u32 = (0..SUPER * SUPER).map(|n| u32::from(fine_pixels[(((y * SUPER + n / SUPER) * fine[0] + x * SUPER + n % SUPER) * 4 + channel) as usize])).sum();
                    rgba.push((sum / (SUPER * SUPER)) as u8);
                }
            }
        }
        Canvas { size, rgba }
    };
    Some(palettes.iter().map(one).collect())
}

#[cfg(test)]
pub fn draw(board_file: &Path, room: [f32; 2], margin: f32) -> Option<Picture> {
    type Key = (std::path::PathBuf, Option<(u64, std::time::SystemTime)>, [u32; 3]);
    type Drawn = Arc<std::sync::OnceLock<Option<Picture>>>;
    static DRAWN: std::sync::LazyLock<std::sync::Mutex<HashMap<Key, Drawn>>> = std::sync::LazyLock::new(Default::default);
    let stamp = std::fs::metadata(board_file).ok().and_then(|file| Some((file.len(), file.modified().ok()?)));
    let key = (board_file.to_owned(), stamp, [room[0], room[1], margin].map(f32::to_bits));
    let drawn = DRAWN.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(key).or_default().clone();
    drawn.get_or_init(|| drawn_afresh(board_file, room, margin)).clone()
}

#[cfg(not(test))]
pub fn draw(board_file: &Path, room: [f32; 2], margin: f32) -> Option<Picture> {
    drawn_afresh(board_file, room, margin)
}

fn drawn_afresh(board_file: &Path, room: [f32; 2], margin: f32) -> Option<Picture> {
    let (board, lo, hi) = load(board_file)?;
    let inputs = Inputs::default();
    let span = [f64::from(hi.x) - f64::from(lo.x), f64::from(hi.y) - f64::from(lo.y)];
    if span[0] < 1.0 || span[1] < 1.0 {
        return None;
    }
    let factor = f64::from(SCALE) * f64::from(SUPER);
    let pixels_per_nm = (f64::from(room[0]) * factor / span[0]).min(f64::from(room[1]) * factor / span[1]);
    let edge = (f64::from(margin) * factor).round() as u32;
    let fine = |length: f64| ((length * pixels_per_nm).round() as u32).div_ceil(SUPER) * SUPER;
    let size = (fine(span[0]) + 2 * edge, fine(span[1]) + 2 * edge);
    let camera = Camera { center: [(f64::from(lo.x) + f64::from(hi.x)) / 2.0, (f64::from(lo.y) + f64::from(hi.y)) / 2.0], pixels_per_nm };
    let paint = render_rgba(&BoardScene::build(&board, &inputs, channels(), pixels_per_nm).scene, &camera, size);
    let shape = render_rgba(&BoardScene::build(&board, &inputs, silhouette(), pixels_per_nm).scene, &camera, size);
    let look = materials_of(&board);
    let [w, h] = [(size.0 / SUPER) as usize, (size.1 / SUPER) as usize];
    let cells = (SUPER * SUPER) as f32;
    let mut body = vec![0.0f32; w * h];
    let mut tone = vec![[0.0f32; 3]; w * h];
    for y in 0..h {
        for x in 0..w {
            let (mut inside, mut sum) = (0.0f32, [0.0f32; 3]);
            for sy in 0..SUPER as usize {
                for sx in 0..SUPER as usize {
                    let at = ((y * SUPER as usize + sy) * size.0 as usize + x * SUPER as usize + sx) * 4;
                    let [r, g, b] = [f32::from(paint[at]) / 255.0, f32::from(paint[at + 1]) / 255.0, f32::from(paint[at + 2]) / 255.0];
                    let under = (1.0 - b).max(1e-3);
                    let copper = (r / under / COPPER_ALPHA as f32).min(1.0);
                    let opening = (g / (under - r).max(1e-3)).min(1.0);
                    let covered = mix(look.mask, look.copper, copper);
                    let open = mix(look.substrate, look.finish, copper);
                    let tint = mix(mix(covered, open, opening), look.silk, b.min(1.0));
                    sum = [sum[0] + tint[0], sum[1] + tint[1], sum[2] + tint[2]];
                    inside += (f32::from(shape[at]) / (255.0 - f32::from(shape[at + 1])).max(1.0)).min(1.0);
                }
            }
            body[y * w + x] = inside / cells;
            tone[y * w + x] = sum.map(|c| c / cells);
        }
    }
    let scale = SCALE;
    let solid = without_holes(&body, [w, h]);
    let shade = |(blur_by, drop, strength): (f32, f32, f32)| {
        let mut cast = shifted(&solid, [w, h], (drop * scale).round() as usize);
        blur(&mut cast, [w, h], (blur_by * scale / 2.0).round() as usize);
        (cast, strength)
    };
    let (contact, ambient) = (shade(CONTACT), shade(AMBIENT));
    let mut rgba = Vec::with_capacity(w * h * 4);
    for i in 0..w * h {
        let cover = body[i];
        let depth = 1.0 - (solid[i] - cover) * (1.0 - THROUGH_HOLE);
        let cast = (1.0 - (1.0 - contact.0[i] * contact.1) * (1.0 - ambient.0[i] * ambient.1)) * (1.0 - cover) * depth;
        let alpha = cover + cast;
        let rgb = if alpha > 0.0 { [0, 1, 2].map(|c| (tone[i][c] * cover + SHADOW[c] * cast) / alpha) } else { [0.0; 3] };
        rgba.extend(rgb.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8));
        rgba.push((alpha.clamp(0.0, 1.0) * 255.0).round() as u8);
    }
    Some(Picture {
        size: [w as u32, h as u32],
        rgba,
        facts: Facts { width_nm: span[0] as i64, height_nm: span[1] as i64, copper_layers: board.copper_layer_count, footprints: board.footprints.len(), nets: board.nets.len().saturating_sub(1) },
    })
}
