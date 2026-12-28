use super::*;
use kelvin_engine::jobs::PcbRender;
use kelvin_engine::pcb::export::BoardFile;
use kelvin_engine::pcb::layer::{B_CU, EDGE_CUTS, IN1_CU, IN30_CU};
use kelvin_engine::settings::layer_ids::{LAYER_ANCHOR, LAYER_PAGE_LIMITS};
use kelvin_render::model3d::encode_png;
use kelvin_render::sch::kelvin_sheet_theme;
use std::path::Path;

const EDGE: u32 = 1400;

pub struct ReplyView {
    pub png: Vec<u8>,
    pub frame: Box2I,
    pub parts: Vec<(String, Box2I)>,
    pub board: Option<(usize, [f64; 2])>,
}

fn presented(dark: bool) -> ViewOptions {
    let mut view = kelvin_render::diff::view_options(dark);
    let mut layers = Lset::of(&[F_CU, B_CU, F_SILKS, EDGE_CUTS]);
    layers.0 |= (IN1_CU.0..=IN30_CU.0).step_by(2).fold(0, |bits, layer| bits | 1 << layer);
    view.visibility.layers = layers;
    view.visibility.hidden_elements.extend([LAYER_ANCHOR, LAYER_PAGE_LIMITS]);
    view.display.pad_numbers = false;
    view.display.pad_clearance = false;
    view.active_layer = F_SILKS.0;
    view.opacity.zone = 0.45;
    view
}

fn without_zone_borders(board: &Board) -> Board {
    let mut board = board.clone();
    board.zones.iter_mut().for_each(|zone| zone.outline.clear());
    for part in board.footprints.iter_mut().filter(|part| !part.zones.is_empty()) {
        part.zones.iter_mut().for_each(|zone| zone.outline.clear());
    }
    board
}

fn counted(ax: &kelvin_engine::ax::Ax, board: &Board) -> (usize, [f64; 2]) {
    let size = ax.outline().map_or([0.0; 2], |outline| [outline.width(), outline.height()].map(|side| side as f64 / 1e6));
    (board.footprints.iter().filter(|part| !part.is_excluded_from_bom()).count(), size)
}

pub fn reply_view(project: &Path, models: Option<&Path>, view: &str, focus: Option<&str>, dark: bool) -> Result<ReplyView, String> {
    if !matches!(view, "schematic" | "board" | "3d") {
        return Err("Choose schematic, board or 3d.".into());
    }
    if view == "3d" && focus.is_some() {
        return Err("A 3D view shows the whole board.".into());
    }
    let wanted: Vec<&str> = focus.unwrap_or_default().split_whitespace().collect();
    if focus.is_some() && (wanted.is_empty() || wanted.iter().any(|name| name.contains(['/', '\\', ':']))) {
        return Err("Use reference designators such as R1.".into());
    }
    let engine = Engine::open(project).map_err(|error| error.to_string())?;
    let ax = engine.ax();
    let names = ax.names();
    let facts = engine.design().board.as_ref().map(|(_, board)| counted(&ax, board));
    let (mut scene, frame, parts) = if view == "schematic" {
        let schematic = engine.design().schematic.as_ref().ok_or("This project has no schematic.")?;
        if schematic.hierarchy.is_empty() {
            return Err("The schematic has no sheets.".into());
        }
        let symbols = wanted.iter().map(|name| names.symbols(name).map_err(|error| error.to_string())).collect::<Result<Vec<_>, _>>()?;
        let index = symbols.first().and_then(|places| places.first()).map_or(0, |symbol| symbol.sheet);
        let mut sheet = sheet::sheet_scene_in(&engine, index, kelvin_sheet_theme(dark));
        for handle in sheet.drawing_sheet {
            sheet.scene.remove(handle);
        }
        let boxes: HashMap<Kiid, Box2I> = sheet.items.iter().filter_map(|item| {
            let bounds = item.handles.iter().filter_map(|&handle| sheet.scene.bounds(handle));
            Some((item.uuid, bounds.map(|(lo, hi)| Box2I::by_corners(lo, hi)).reduce(|mut a, b| *a.merge(&b))?))
        }).collect();
        let parts = names.symbol_names().filter_map(|name| {
            let at = names.symbols(name).ok()?.iter().find(|symbol| symbol.sheet == index)?;
            Some((name.to_owned(), *boxes.get(&at.uuid)?))
        }).collect();
        let mut frame = if symbols.is_empty() {
            sheet.bounds.map(|(lo, hi)| Box2I::by_corners(lo, hi))
        } else {
            around(symbols.iter().flat_map(|places| places.iter()).filter(|symbol| symbol.sheet == index).filter_map(|symbol| boxes.get(&symbol.uuid).copied()))
        }.ok_or("Nothing to draw on this sheet.")?;
        pad(&mut frame, focus, SCH_IU_PER_MM, 52.0);
        (sheet.scene, frame, parts)
    } else {
        let (path, board) = engine.design().board.as_ref().ok_or("This project has no board.")?;
        let places = wanted.iter().map(|name| names.part(name).map(|part| names.part_boxes(board)[part as usize]).map_err(|error| error.to_string())).collect::<Result<Vec<_>, _>>()?;
        let mut frame = around(places.into_iter()).or_else(|| ax.outline()).or_else(|| content_box(board, names)).ok_or("The board is empty.")?;
        if view == "3d" {
            let png = angled(path, models, board, frame.height() > frame.width(), 0.76)?;
            return Ok(ReplyView { png, frame, parts: Vec::new(), board: facts });
        }
        let inputs = kelvin_plugins::board_inputs(&engine, board);
        pad(&mut frame, focus, 1e6, 24.0);
        let scene = BoardScene::build(&without_zone_borders(board), &inputs, presented(dark), camera(frame, EDGE).1.pixels_per_nm);
        let parts = board.footprints.iter().zip(names.part_boxes(board)).map(|(part, place)| (part.reference().to_owned(), *place)).collect();
        (scene.scene, frame, parts)
    };
    let (_, camera, pixels) = camera(frame, EDGE);
    let png = gpu(&mut None).map_err(|error| error.to_string())?.png(&mut scene, &camera, pixels);
    Ok(ReplyView { png, frame, parts, board: facts })
}

fn around(boxes: impl Iterator<Item = Box2I>) -> Option<Box2I> {
    boxes.reduce(|mut whole, part| *whole.merge(&part))
}

fn pad(frame: &mut Box2I, focus: Option<&str>, scale: f64, span: f64) {
    if focus.is_some() {
        pad_frame(frame, scale);
        let width = frame.width().max((span * scale) as i64).max(frame.height() * 12 / 5);
        let height = width * 5 / 12;
        frame.inflate(((width - frame.width()) / 2) as i32, ((height - frame.height()) / 2) as i32);
    } else {
        let margin = (frame.width().max(frame.height()) / 35) as i32;
        frame.inflate(margin, margin);
    }
}

fn angled(path: &Path, models: Option<&Path>, board: &Board, portrait: bool, zoom: f64) -> Result<Vec<u8>, String> {
    let job = PcbRender { zoom, rotation_x: -35.0, rotation_z: if portrait { 105.0 } else { 15.0 }, width: EDGE as i32, height: EDGE as i32, ..PcbRender::default() };
    let picture = crate::cli::pcb_render::trace_reply(&job, board.clone(), &BoardFile::new(path), models).ok_or("Could not render the board in 3D.")?;
    let [w, h] = picture.size;
    let rgba = picture.top_down_rgba();
    let (mut left, mut top, mut right, mut bottom) = (w, h, 0, 0);
    for (i, _) in rgba.chunks_exact(4).enumerate().filter(|(_, pixel)| pixel[3] != 0) {
        let (x, y) = (i as u32 % w, i as u32 / w);
        left = left.min(x);
        top = top.min(y);
        right = right.max(x);
        bottom = bottom.max(y);
    }
    if left == w {
        return Err("The board has no visible 3D geometry.".into());
    }
    if zoom > 0.25 && (left == 0 || top == 0 || right + 1 == w || bottom + 1 == h) {
        return angled(path, models, board, portrait, zoom * 0.75);
    }
    let (x, y) = (left.saturating_sub(32), top.saturating_sub(32));
    let (width, height) = ((right + 33).min(w) - x, (bottom + 33).min(h) - y);
    let mut cropped = Vec::with_capacity((width * height * 4) as usize);
    for row in y..y + height {
        let start = ((row * w + x) * 4) as usize;
        cropped.extend_from_slice(&rgba[start..start + width as usize * 4]);
    }
    Ok(encode_png(&cropped, (width, height)))
}
