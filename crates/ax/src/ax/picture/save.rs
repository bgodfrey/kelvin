use std::path::{Path, PathBuf};

use kelvin_engine::ax::{AxError, Fault};
use kelvin_engine::core::Engine;
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::geom::V2;
use serde::{Deserialize, Serialize};

pub(crate) const MAX_MARKS: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MarkColor {
    Red,
    Orange,
    Yellow,
    Green,
    Cyan,
    Magenta,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkArg {
    #[serde(default)]
    pub at: Option<[f64; 2]>,
    #[serde(default)]
    pub from: Option<[f64; 2]>,
    #[serde(default)]
    pub to: Option<[f64; 2]>,
    #[serde(default, rename = "box")]
    pub area: Option<[f64; 4]>,
    pub label: String,
    #[serde(default)]
    pub color: Option<MarkColor>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SavedPicture {
    pub path: String,
    pub bytes: u64,
    pub px: [u32; 2],
    pub box_mm: [f64; 4],
}

#[derive(Clone)]
pub(crate) struct SaveSpec {
    pub rel: String,
    pub full: PathBuf,
    pub overwrite: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MarkKind {
    At(V2),
    Line(V2, V2),
    Box(Box2I),
}

#[derive(Debug, Clone, PartialEq)]
pub struct MarkDraw {
    pub kind: MarkKind,
    pub label: String,
    pub color: usize,
}

pub(crate) fn validate_marks(marks: &[MarkArg]) -> Result<(), AxError> {
    if marks.len() > MAX_MARKS {
        return Err(AxError::argument("marks", format!("{} marks are more than the {MAX_MARKS} a picture carries", marks.len()), "pass at most 24 marks"));
    }
    for mark in marks {
        if mark.label.is_empty() || mark.label.chars().count() > 24 {
            return Err(AxError::argument("marks.label", format!("{:?} is not a label of 1 to 24 characters", mark.label), "shorten the label"));
        }
        let kinds = usize::from(mark.at.is_some()) + usize::from(mark.from.is_some() && mark.to.is_some()) + usize::from(mark.area.is_some());
        if mark.from.is_some() != mark.to.is_some() || kinds != 1 {
            return Err(AxError::argument("marks", format!("{:?} is neither a point, a line nor a box", mark.label), "pass at with a label, from and to, or box"));
        }
        let finite = [mark.at, mark.from, mark.to].into_iter().flatten().all(|[x, y]| x.is_finite() && y.is_finite()) && mark.area.is_none_or(|[x1, y1, x2, y2]| [x1, y1, x2, y2].iter().all(|value| value.is_finite()));
        if !finite {
            return Err(AxError::argument("marks", format!("{:?} has a mark outside the numbers", mark.label), "pass finite millimetre coordinates"));
        }
    }
    Ok(())
}

fn mark_point([x, y]: [f64; 2], per_mm: f64) -> V2 {
    let iu = |value: f64| (value * per_mm).round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
    V2::new(iu(x), iu(y))
}

pub(crate) fn to_draw(marks: &[MarkArg], per_mm: f64) -> Vec<MarkDraw> {
    marks
        .iter()
        .enumerate()
        .map(|(index, mark)| {
            let kind = if let Some(at) = mark.at {
                MarkKind::At(mark_point(at, per_mm))
            } else if let (Some(from), Some(to)) = (mark.from, mark.to) {
                MarkKind::Line(mark_point(from, per_mm), mark_point(to, per_mm))
            } else {
                let [x1, y1, x2, y2] = mark.area.expect("validated");
                MarkKind::Box(Box2I::by_corners(mark_point([x1, y1], per_mm), mark_point([x2, y2], per_mm)))
            };
            MarkDraw { kind, label: mark.label.clone(), color: mark.color.map_or(index % 3, |color| color as usize) }
        })
        .collect()
}

pub(crate) fn marks_bbox(marks: &[MarkDraw]) -> Option<Box2I> {
    let mut bbox: Option<Box2I> = None;
    let mut add = |at: V2| match &mut bbox {
        Some(held) => {
            held.merge_point(at);
        }
        None => bbox = Some(Box2I::by_corners(at, at)),
    };
    for mark in marks {
        match &mark.kind {
            MarkKind::At(at) => add(*at),
            MarkKind::Line(a, b) => {
                add(*a);
                add(*b);
            }
            MarkKind::Box(area) => {
                add(V2::new(area.left(), area.top()));
                add(V2::new(area.right(), area.bottom()));
            }
        }
    }
    bbox
}

fn taken(rel: &str) -> AxError {
    AxError::argument("save", format!("{rel} exists and is not replaced"), "pass {\"overwrite\":true} to replace it, or save under another name")
}

pub(crate) fn resolve_save(engine: &Engine, rel: &str, overwrite: bool) -> Result<SaveSpec, AxError> {
    let bad = |cause: String| AxError::argument("save", cause, "pictures are saved inside the project folder, such as \"review/f1.png\"");
    if !Path::new(rel).extension().is_some_and(|extension| extension.eq_ignore_ascii_case("png")) {
        return Err(bad(format!("{rel} does not end in .png")));
    }
    let full = kelvin_plugins::inside(engine, "render", rel).map_err(|failure| bad(format!("pictures are saved inside the project folder: {}", failure.cause)))?;
    if full.is_file() {
        if !std::fs::read(&full).is_ok_and(|bytes| bytes.starts_with(b"\x89PNG\r\n\x1a\n")) {
            return Err(AxError::argument("save", format!("{rel} exists and is not a PNG picture"), "choose another name"));
        }
        if !overwrite {
            return Err(taken(rel));
        }
    }
    Ok(SaveSpec { rel: rel.to_owned(), full, overwrite })
}

fn write_save(spec: &SaveSpec, bytes: &[u8], pixels: (u32, u32), frame_mm: [f64; 4]) -> Result<SavedPicture, AxError> {
    let failed = |error: std::io::Error| AxError::new(Fault::Refused, Some(spec.rel.as_str()), format!("{}: {error}", spec.full.display()), "check the folder is writable");
    if let Some(parent) = spec.full.parent() {
        std::fs::create_dir_all(parent).map_err(failed)?;
    }
    if !spec.overwrite {
        std::fs::File::create_new(&spec.full).map_err(|error| if error.kind() == std::io::ErrorKind::AlreadyExists { taken(&spec.rel) } else { failed(error) })?;
    }
    if let Err(error) = kelvin_engine::atomic_file::write(&spec.full, bytes) {
        if !spec.overwrite {
            std::fs::remove_file(&spec.full).map_err(failed)?;
        }
        return Err(failed(error));
    }
    Ok(SavedPicture { path: spec.rel.clone(), bytes: bytes.len() as u64, px: [pixels.0, pixels.1], box_mm: frame_mm })
}

pub(crate) fn targets(show: bool, save: Option<&SaveSpec>, size: u32, save_size: u32) -> Vec<u32> {
    let mut targets = if show { vec![size] } else { Vec::new() };
    if save.is_some() && !targets.contains(&save_size) {
        targets.push(save_size);
    }
    targets
}

pub(crate) struct Delivered {
    pub pixels: (u32, u32),
    pub png: Vec<u8>,
    pub saved: Option<SavedPicture>,
}

pub(crate) fn deliver(rendered: &[(u32, Vec<u8>, (u32, u32))], size: u32, save_size: u32, show: bool, save: Option<&SaveSpec>, shown: (u32, u32), frame_mm: [f64; 4]) -> Result<Delivered, AxError> {
    let at = |wanted: u32| rendered.iter().find(|(target, _, _)| *target == wanted);
    let saved = match (save, at(save_size)) {
        (Some(spec), Some((_, bytes, pixels))) => Some(write_save(spec, bytes, *pixels, frame_mm)?),
        _ => None,
    };
    let pixels = match &saved {
        Some(saved) if !show => (saved.px[0], saved.px[1]),
        _ => shown,
    };
    let png = match at(size) {
        Some((_, bytes, _)) if show => bytes.clone(),
        _ => Vec::new(),
    };
    Ok(Delivered { pixels, png, saved })
}
