mod geometry;
mod sheet;

pub use sheet::sheet;

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use flate2::write::GzEncoder;
use flate2::Compression;
use serde_json::{json, Value};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::sch::items::base64_encode;

use super::assembly::{parts, value_key, Part};
use super::bundle::{load, refuse_unread};
use super::{write, FabError};

const TEMPLATE: &str = include_str!("viewer.html");
const STYLE: &str = include_str!("viewer.css");
const SCRIPT: &str = include_str!("viewer.js");
const INTER: [(&str, &[u8]); 3] = [
    ("/*INTER-400*/", include_bytes!("inter-regular.woff")),
    ("/*INTER-500*/", include_bytes!("inter-medium.woff")),
    ("/*INTER-600*/", include_bytes!("inter-semibold.woff")),
];

pub struct Options {
    pub board: PathBuf,
    pub output: PathBuf,
    pub tracks: bool,
}

pub struct Summary {
    pub lines: usize,
    pub parts: usize,
    pub bytes: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub reference: String,
    pub footprint: Kiid,
    pub back: bool,
    pub pin_one: Vec<V2>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub value: String,
    pub footprint: String,
    pub mpn: String,
    pub lcsc: String,
    pub dnp: bool,
    pub placed: Vec<Placed>,
}

fn shown(all: &[Part]) -> Vec<&Part> {
    all.iter().filter(|part| part.has_pads || !part.excluded_from_bom).collect()
}

fn grouped<'a>(parts: &[&'a Part]) -> (Vec<(&'a Part, Vec<usize>)>, HashMap<usize, usize>) {
    let mut found: HashMap<(String, [&str; 5]), usize> = HashMap::new();
    let mut members: Vec<(&Part, Vec<usize>)> = Vec::new();
    let mut group_of = HashMap::new();
    for (at, part) in parts.iter().enumerate() {
        if part.excluded_from_bom {
            continue;
        }
        let key = (value_key(&part.value), [part.footprint.as_str(), &part.mpn, &part.manufacturer, &part.lcsc, if part.dnp { "dnp" } else { "" }]);
        let group = *found.entry(key).or_insert_with(|| {
            members.push((part, Vec::new()));
            members.len() - 1
        });
        members[group].1.push(at);
        group_of.insert(at, group);
    }
    (members, group_of)
}

pub fn lines(board: &Board, board_path: &Path) -> Vec<Line> {
    let all = parts(board, board_path);
    let shown = shown(&all);
    grouped(&shown)
        .0
        .into_iter()
        .map(|(first, members)| Line {
            value: first.value.clone(),
            footprint: first.footprint.clone(),
            mpn: first.mpn.clone(),
            lcsc: first.lcsc.clone(),
            dnp: first.dnp,
            placed: members
                .into_iter()
                .map(|at| {
                    let part = shown[at];
                    let footprint = &board.footprints[part.index];
                    Placed { reference: part.reference.clone(), footprint: footprint.uuid, back: part.bottom, pin_one: geometry::pin_one(footprint) }
                })
                .collect(),
        })
        .collect()
}

fn data(board: &Board, path: &Path, tracks: bool) -> Result<(Value, usize, usize), FabError> {
    let (all, layers) = rayon::join(|| parts(board, path), || geometry::plotted(board, path));
    let shown = shown(&all);
    let (members, group_of) = grouped(&shown);
    let groups: Vec<Value> = members
        .into_iter()
        .map(|(part, refs)| json!({ "refs": refs, "value": part.value, "footprint": part.footprint, "mpn": part.mpn, "maker": part.manufacturer, "lcsc": part.lcsc, "description": part.description, "dnp": part.dnp }))
        .collect();
    let placed: Vec<Value> = shown
        .iter()
        .enumerate()
        .map(|(at, part)| {
            let footprint = &board.footprints[part.index];
            json!({
                "ref": part.reference,
                "value": part.value,
                "back": part.bottom,
                "box": geometry::outline_box(board, footprint).as_flattened(),
                "pads": geometry::pads(board, footprint),
                "group": group_of.get(&at),
                "dnp": part.dnp,
            })
        })
        .collect();
    let layers = layers?;
    let bounds = layers.bounds.unwrap_or_else(|| geometry::footprint_bounds(board));
    let stem = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    let title = &board.title_block;
    let value = json!({
        "title": if title.title.trim().is_empty() { stem.clone() } else { title.title.clone() },
        "file": stem,
        "revision": title.revision,
        "date": title.date,
        "company": title.company,
        "bounds": bounds,
        "edges": layers.edges,
        "silk": [layers.front_silk, layers.back_silk],
        "fab": [layers.front_fab, layers.back_fab],
        "nets": board.nets,
        "tracks": tracks.then(|| geometry::tracks(board)),
        "parts": placed,
        "groups": groups,
    });
    Ok((value, groups.len(), shown.len()))
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub fn render(board_path: &Path, tracks: bool) -> Result<(String, Summary), FabError> {
    let board = load(board_path)?;
    refuse_unread(&board)?;
    let (value, lines, parts) = data(&board, board_path, tracks)?;
    let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
    let packed = encoder.write_all(value.to_string().as_bytes()).and_then(|()| encoder.finish()).map_err(|error| FabError::Io(board_path.to_path_buf(), error))?;
    let title = escaped(value["title"].as_str().unwrap_or_default());
    let (head, rest) = TEMPLATE.split_once("/*STYLE*/").expect("the template has a style slot");
    let (body, rest) = rest.split_once("/*DATA*/").expect("the template has a data slot");
    let (between, tail) = rest.split_once("/*SCRIPT*/").expect("the template has a script slot");
    let style = INTER.iter().fold(STYLE.to_owned(), |style, (slot, font)| style.replace(slot, &base64_encode(font)));
    let html = [&head.replace("{{title}}", &title), &style, &body.replace("{{title}}", &title), &base64_encode(&packed), between, SCRIPT, tail].concat();
    let bytes = html.len();
    Ok((html, Summary { lines, parts, bytes }))
}

pub fn build(options: &Options) -> Result<Summary, FabError> {
    let board = std::path::absolute(&options.board).map_err(|error| FabError::Io(options.board.clone(), error))?;
    let (html, summary) = render(&board, options.tracks)?;
    if let Some(parent) = options.output.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|error| FabError::Io(parent.to_path_buf(), error))?;
    }
    write(&options.output, html.as_bytes())?;
    Ok(summary)
}
