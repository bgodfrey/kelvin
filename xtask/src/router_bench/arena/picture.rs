use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;

use kelvin_engine::core::Engine;
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::connectivity::ConnectivityData;
use kelvin_engine::pcb::item_bbox::footprint_bbox;
use kelvin_engine::pcb::layer::{Lset, PcbLayerId};
use kelvin_engine::settings::layer_ids::EDGE_CUTS;
use kelvin_render::pcb::{BoardScene, DisplayOptions, Inputs, Opacities, Palette, ViewOptions, Visibility};
use kelvin_render::{Camera, Headless, LayerStyle, Shape};

use super::referee::Finding;

const LONG_SIDE: f64 = 1800.0;
const BUILD_ZOOM: f64 = 1e-5;
const MARGIN_NM: i32 = 1_500_000;
const OPEN: [f32; 3] = [0.90, 0.05, 0.10];
const FAULT: [f32; 3] = [0.95, 0.0, 0.85];

pub(super) struct Frame {
    min: V2,
    max: V2,
    size: (u32, u32),
}

impl Frame {
    pub(super) fn of(board: &Board) -> Option<Frame> {
        let hull = board.footprints.iter().filter_map(|footprint| footprint_bbox(board, footprint, false)).chain(board.tracks.iter().map(|track| kelvin_engine::pcb::item_bbox::track_bbox(board, track))).reduce(|mut hull, next| {
            hull.merge(&next);
            hull
        })?;
        let half = V2::new((hull.width() / 2) as i32 + MARGIN_NM, (hull.height() / 2) as i32 + MARGIN_NM);
        let (width, height) = (f64::from(half.x), f64::from(half.y));
        let scale = LONG_SIDE / width.max(height);
        Some(Frame { min: hull.centre() - half, max: hull.centre() + half, size: ((width * scale) as u32, (height * scale) as u32) })
    }

    pub(super) fn close_ups(&self, board: &Board) -> Vec<Frame> {
        let half = (self.max.x - self.min.x).max(self.max.y - self.min.y) / 10;
        let cell = |at: V2| ((at.x - self.min.x) / half, (at.y - self.min.y) / half);
        let mut pads: BTreeMap<(i32, i32), usize> = BTreeMap::new();
        for pad in board.footprints.iter().flat_map(|footprint| &footprint.pads) {
            *pads.entry(cell(pad.pos)).or_default() += 1;
        }
        let mut crowded: Vec<((i32, i32), usize)> = pads.into_iter().collect();
        crowded.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let first = crowded.first().map(|(cell, _)| *cell);
        let second = crowded.iter().map(|(cell, _)| *cell).find(|cell| first.is_some_and(|first| (cell.0 - first.0).abs() > 2 || (cell.1 - first.1).abs() > 2));
        [first, second].into_iter().flatten().map(|(x, y)| {
            let centre = V2::new(self.min.x + x * half + half / 2, self.min.y + y * half + half / 2);
            Frame { min: centre - V2::new(half, half), max: centre + V2::new(half, half), size: (LONG_SIDE as u32, LONG_SIDE as u32) }
        }).collect()
    }
}

pub(super) struct Painter {
    headless: Headless,
}

fn view(layers: &[PcbLayerId], zone: f64) -> ViewOptions {
    let display = DisplayOptions { pad_clearance: false, show_page_limits: false, net_names: 0, pad_numbers: false, ..DisplayOptions::default() };
    ViewOptions { display, visibility: Visibility { layers: Lset::of(layers), hidden_elements: HashSet::new() }, palette: Palette::Porcelain, opacity: Opacities { zone, ..Opacities::default() }, ..ViewOptions::default() }
}

fn at(x_mm: f64, y_mm: f64) -> V2 {
    V2::new((x_mm * 1e6) as i32, (y_mm * 1e6) as i32)
}

impl Painter {
    pub(super) fn new() -> Result<Painter, String> {
        Ok(Painter { headless: Headless::new()? })
    }

    fn paint(&mut self, board: &Board, inputs: &Inputs, layers: &[PcbLayerId], frame: &Frame, marks: Option<(&[Finding], &[&Finding])>) -> Vec<u8> {
        let mut scene = BoardScene::build(board, inputs, view(layers, if marks.is_some() { 0.12 } else { 0.4 }), BUILD_ZOOM);
        let camera = Camera::fit(frame.min, frame.max, frame.size, 0.0);
        scene.set_zoom(camera.pixels_per_nm);
        let line = (2.5 / camera.pixels_per_nm) as i32;
        if let Some((open, faults)) = marks {
            let red = scene.scene.add_layer(LayerStyle { color: OPEN, opacity: 1.0, visible: true });
            for finding in open {
                let ends: Vec<V2> = finding.items.iter().map(|item| at(item.x_mm, item.y_mm)).collect();
                if let [a, b] = ends[..] {
                    scene.scene.insert(red, &Shape::Segment { a, b, width: line });
                }
                for center in ends {
                    scene.scene.insert(red, &Shape::Ring { center, radius: line * 3, width: line });
                }
            }
            let pink = scene.scene.add_layer(LayerStyle { color: FAULT, opacity: 1.0, visible: true });
            for item in faults.iter().filter_map(|fault| fault.items.first()) {
                scene.scene.insert(pink, &Shape::Ring { center: at(item.x_mm, item.y_mm), radius: line * 6, width: line });
            }
        }
        self.headless.png(&mut scene.scene, &camera, frame.size).expect("render the benchmark frame")
    }

    pub(super) fn copper(&mut self, file: &Path, frames: &[(&str, Frame)], dir: &Path) -> Result<(), String> {
        let engine = Engine::open(file).map_err(|e| format!("open {}: {e}", file.display()))?;
        let mut board = engine.design().pcb().clone();
        let connectivity = ConnectivityData::build(&mut board);
        let inputs = Inputs::from_connectivity(&board, &connectivity);
        for (at, &layer) in board.enabled_layers.cu_stack().iter().enumerate() {
            for (name, frame) in frames {
                let png = self.paint(&board, &inputs, &[layer, PcbLayerId(EDGE_CUTS)], frame, None);
                fs::write(dir.join(format!("layer{}-{name}.png", at + 1)), png).map_err(|e| format!("write a picture: {e}"))?;
            }
        }
        Ok(())
    }

    pub(super) fn layers(&mut self, file: &Path, frame: &Frame, dir: &Path, name: &str, marks: Option<(&[Finding], &[&Finding])>) -> Result<Vec<String>, String> {
        let engine = Engine::open(file).map_err(|e| format!("open {}: {e}", file.display()))?;
        let mut board = engine.design().pcb().clone();
        let connectivity = ConnectivityData::build(&mut board);
        let inputs = Inputs::from_connectivity(&board, &connectivity);
        let stack = board.enabled_layers.cu_stack();
        let mut written = Vec::new();
        let mut keep = |name: String, png: Vec<u8>| {
            fs::write(dir.join(&name), png).map_err(|e| format!("write {name}: {e}"))?;
            written.push(name);
            Ok::<(), String>(())
        };
        for &layer in &stack {
            keep(format!("{name}-{}.png", board.layer_name(layer).replace(['.', '/', ' '], "_")), self.paint(&board, &inputs, &[layer, PcbLayerId(EDGE_CUTS)], frame, None))?;
        }
        if marks.is_some() {
            let all: Vec<PcbLayerId> = stack.iter().copied().chain([PcbLayerId(EDGE_CUTS)]).collect();
            keep(format!("{name}-faults.png"), self.paint(&board, &inputs, &all, frame, marks))?;
        }
        Ok(written)
    }
}
