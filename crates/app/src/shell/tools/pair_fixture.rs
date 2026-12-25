use kelvin_engine::core::DocId;
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use serde_json::json;

use super::super::{BOARD, State};

const MM: i32 = 1_000_000;
const LENGTH_MM: i32 = 30;
const GAP_MM: f64 = 0.8;
const SKEW_MM: f64 = 1.5;

fn footprint(index: u32, at: (f64, f64), net: &str) -> String {
    format!(
        "(footprint \"P\" (layer \"F.Cu\") (uuid \"dddddddd-0000-4000-8000-00000000050{index}\") (at {} {}) \
         (property \"Reference\" \"P{index}\" (at 0 -2 0) (layer \"F.Fab\") (uuid \"dddddddd-0000-4000-8000-00000000051{index}\") (effects (font (size 1 1) (thickness 0.15)))) \
         (pad \"1\" smd rect (at 0 0) (size 0.6 0.6) (layers \"F.Cu\") (net \"{net}\") (uuid \"dddddddd-0000-4000-8000-00000000052{index}\")))",
        at.0, at.1
    )
}

fn pads(s: &mut State, skew: f64) -> Option<(f64, f64)> {
    let engine = s.engine.as_ref()?;
    let design = engine.design();
    let (file, (_, board)) = (design.file(DocId::Board).file_name().map(|name| name.to_string_lossy().into_owned())?, design.board.as_ref()?);
    let left = board.footprints.iter().map(|footprint| footprint.pos.x).min().unwrap_or(0);
    let below = board.footprints.iter().map(|footprint| footprint.pos.y).max().unwrap_or(0);
    let (x, y) = (f64::from(left) / f64::from(MM) + 4.0, f64::from(below) / f64::from(MM) + 10.0);
    let end = x + f64::from(LENGTH_MM);
    let layout = [(1, (x, y), "CLK_P"), (2, (x + skew, y + GAP_MM), "CLK_N"), (3, (end, y), "CLK_P"), (4, (end, y + GAP_MM), "CLK_N")];
    let text: Vec<String> = layout.iter().map(|&(index, at, net)| footprint(index, at, net)).collect();
    s.run_command("item.add", json!({ "document": file, "text": text.join(" ") }));
    let middle = V2::new(((x + f64::from(LENGTH_MM) / 2.0) * f64::from(MM)) as i32, ((y + GAP_MM / 2.0) * f64::from(MM)) as i32);
    let canvas = &mut s.canvases[BOARD];
    canvas.center = [f64::from(middle.x), f64::from(middle.y)];
    canvas.points_per_nm = 900.0 / f64::from(LENGTH_MM * MM) * 1.3;
    Some((x, y))
}

pub fn add_pads(s: &mut State) -> Option<V2> {
    let (x, y) = pads(s, 0.0)?;
    let nm = |value: f64| (value * f64::from(MM)) as i32;
    Some(V2::new(nm(x), nm(y)))
}

pub fn add(s: &mut State) -> Vec<Kiid> {
    let Some((x, y)) = pads(s, SKEW_MM) else { return Vec::new() };
    let end = x + f64::from(LENGTH_MM);
    let mut tracks = Vec::new();
    for (row, from) in [(0.0, x), (GAP_MM, x + SKEW_MM)] {
        let nm = |value: f64| (value * f64::from(MM)) as i32;
        s.run_command("board.add_track", json!({ "layer": "F.Cu", "start": [nm(from), nm(y + row)], "end": [nm(end), nm(y + row)] }));
        tracks.extend(std::mem::take(&mut s.last_added));
    }
    tracks
}
