use std::collections::{HashMap, HashSet};
use std::sync::Arc;

mod case;
mod look;
mod reply;
mod save;
mod sheet;
#[cfg(test)]
mod view_tests;
mod views;
mod window;

pub(super) use look::Look;
pub use reply::{ReplyView, reply_view};
pub use sheet::sheet_scene;
use sheet::{SheetFrame, render_sheet, sheet_frame};
use views::{Side, render_3d, render_case, render_library};
use window::{Target, framed_sheet, mark_inside, not_attached, violation_mark};
pub use window::Framed;

pub use save::{MarkDraw, MarkKind, SavedPicture};
use save::{Delivered, MarkArg, SaveSpec, deliver, marks_bbox, resolve_save, targets, to_draw, validate_marks};

use kelvin_engine::ax::{AxError, CheckArgs, CheckJob, Checked, Fault, Hint, Report, ReviewArgs, Violation, sch_mm};
use kelvin_engine::core::Engine;
use kelvin_engine::font::{Glyph, Metrics, TextAttributes, get_font};
use kelvin_engine::geom::V2;
use kelvin_engine::geom::box2::Box2I;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::connectivity::ConnectivityData;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::item_bbox::{drawing_bbox, track_bbox};
use kelvin_engine::pcb::layer::{B_FAB, F_CU, F_FAB, F_SILKS, Lset, PcbLayerId};
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_render::pcb::{BoardScene, Inputs, ItemId, Palette, ViewOptions, Visibility, flash_reads_connectivity};
use kelvin_render::sch::SheetScene;
use kelvin_render::{Camera, Emphasis, Handle, Headless, LayerId, LayerStyle, Scene, Shape};

use serde::{Deserialize, Serialize};

const DEFAULT_SIZE: u32 = 640;
pub(super) const MAX_SIZE: u32 = 1000;
const MAX_SAVE_SIZE: u32 = 2400;
const MARGIN: f64 = 0.15;
const MIN_SPAN_MM: f64 = 4.0;
const SPOT_SPAN_MM: f64 = 6.0;
const LABEL_PX: f64 = 16.0;
const MARK_NUMBERS: usize = 3;
const MAX_LABELS: usize = 400;
const SCH_IU_PER_MM: f64 = 10_000.0;
const PATCH_ZOOM: f64 = 1e-5;

#[derive(Default)]
pub struct Views {
    gpu: Option<Headless>,
    board: Option<BoardView>,
    sheet: Option<SheetView>,
    pub(super) search: kelvin_engine::ax::SearchIndex,
}

struct BoardView {
    revision: u64,
    board: Arc<Board>,
    inputs: Inputs,
    scene: BoardScene,
    overlay: Overlay,
}

struct SheetView {
    revision: u64,
    index: usize,
    built: SheetScene,
    overlay: Overlay,
}

#[derive(Clone, Copy)]
struct Overlay {
    halo: LayerId,
    marks: LayerId,
    ratsnest: LayerId,
    labels: LayerId,
    paint: [LayerId; 6],
}

impl Overlay {
    fn add(scene: &mut Scene) -> Overlay {
        let mut layer = |color: [f32; 3], opacity: f32| scene.add_layer(LayerStyle { color, opacity, visible: true });
        Overlay {
            halo: layer([0.0, 0.0, 0.0], 0.85),
            marks: layer([1.0, 0.18, 0.12], 1.0),
            ratsnest: layer([0.85, 0.85, 0.85], 0.9),
            labels: layer([1.0, 0.92, 0.2], 1.0),
            paint: [
                layer([1.0, 0.18, 0.12], 1.0),
                layer([1.0, 0.55, 0.1], 1.0),
                layer([1.0, 0.92, 0.2], 1.0),
                layer([0.25, 0.85, 0.35], 1.0),
                layer([0.2, 0.8, 1.0], 1.0),
                layer([0.9, 0.3, 0.9], 1.0),
            ],
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderArgs {
    #[serde(default)]
    view: Option<View>,
    #[serde(default)]
    hide: Vec<String>,
    #[serde(default)]
    mark: Vec<String>,
    #[serde(default)]
    focus: Option<String>,
    #[serde(default)]
    violation: Option<usize>,
    #[serde(default)]
    finding: Option<String>,
    #[serde(default, rename = "box")]
    area: Option<[f64; 4]>,
    #[serde(default)]
    sheet: Option<String>,
    #[serde(default)]
    annotate: Vec<Annotation>,
    #[serde(default)]
    size: Option<u32>,
    #[serde(default)]
    marks: Vec<MarkArg>,
    #[serde(default)]
    save: Option<String>,
    #[serde(default)]
    overwrite: bool,
    #[serde(default)]
    show: Option<bool>,
    #[serde(default)]
    save_size: Option<u32>,
    #[serde(default)]
    pub(super) changes: bool,
    #[serde(default)]
    side: Option<Side>,
    #[serde(default)]
    layers: Vec<String>,
    #[serde(default)]
    of: Option<String>,
    #[serde(default)]
    look: Option<Look>,
    #[serde(default)]
    to: Option<Target>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum View {
    Board,
    Schematic,
    #[serde(rename = "3d")]
    ThreeD,
    Case,
    Assembly,
    Footprint,
    Symbol,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Annotation {
    Refs,
    Nets,
    Drc,
    Ratsnest,
    Pads,
}

#[derive(Debug, Serialize)]
pub struct Picture {
    pub view: View,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sheet: Option<String>,
    pub box_mm: [f64; 4],
    pub size: [u32; 2],
    pub revision: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub drawn: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved: Option<SavedPicture>,
}

pub enum Drawing {
    Done(Picture, Vec<u8>),
    Board(Box<BoardDraw>),
    Window(Box<Framed>),
}

impl Drawing {
    pub fn finish(self, views: &mut Views) -> Result<(Picture, Vec<u8>), AxError> {
        match self {
            Drawing::Done(picture, png) => Ok((picture, png)),
            Drawing::Board(draw) => draw.run(views),
            Drawing::Window(_) => unreachable!("a window show frames and draws no picture"),
        }
    }
}

pub struct BoardDraw {
    revision: u64,
    board: Arc<Board>,
    inputs: Option<Inputs>,
    frame: Box2I,
    size: u32,
    lit: Vec<(ItemId, Emphasis)>,
    layers: Vec<Annotated>,
    shown: Vec<PcbLayerId>,
    side: Option<Side>,
    numbers: bool,
    mark: Option<(String, V2)>,
    said: Option<String>,
    marks: Vec<MarkDraw>,
    save: Option<SaveSpec>,
    show: bool,
    save_size: u32,
}

enum Annotated {
    Labels(Vec<(String, V2)>, String),
    Lines(Vec<(V2, V2)>, String),
    Drc(Spots),
}

enum Spots {
    Held(Arc<Report>),
    Numbered(CheckJob),
    Ran(Arc<Report>),
    Empty,
}

impl RenderArgs {
    pub(super) fn long_side(&self) -> Result<u32, AxError> {
        let size = self.size.unwrap_or(if self.changes { 800 } else { DEFAULT_SIZE }).min(MAX_SIZE);
        if size < 64 {
            return Err(AxError::argument("size", format!("{size} is under 64"), "pass 64 to 1000 pixels"));
        }
        Ok(size)
    }
}

pub fn start(engine: &Engine, views: &mut Views, args: RenderArgs) -> Result<Drawing, AxError> {
    if args.to.is_some() {
        return Err(not_attached());
    }
    plan(engine, views, args)
}

pub fn show(engine: &Engine, views: &mut Views, mut args: RenderArgs) -> Result<Framed, AxError> {
    args.window_asks()?;
    args.to = Some(Target::Window);
    match plan(engine, views, args)? {
        Drawing::Window(framed) => Ok(*framed),
        _ => unreachable!("a window show frames and draws no picture"),
    }
}

fn plan(engine: &Engine, views: &mut Views, mut args: RenderArgs) -> Result<Drawing, AxError> {
    let size = args.long_side()?;
    views::scope_focus(engine, &mut args)?;
    let mut finding_said: Option<String> = None;
    if let Some(wanted) = &args.finding {
        let id = wanted.clone();
        if args.focus.is_some() || args.violation.is_some() || !matches!(args.view, None | Some(View::Board)) {
            return Err(AxError::argument("finding", "`finding` draws one board review finding", "leave focus, violation and view out, or pass view: board"));
        }
        let review = engine.ax().review(&ReviewArgs { checks: None, per_rule: None, pin: None, area: None, from: None })?;
        let found = review.all.iter().find(|finding| finding.id == id).ok_or_else(|| AxError::argument("finding", format!("no finding {id}"), "kelvin.review() lists the finding ids"))?;
        if args.layers.is_empty() && args.side.is_none() && let Some((_, board)) = engine.design().board.as_ref() {
            let ax = engine.ax();
            let mut sides = found.refs.iter().map(|name| ax.names().part(name).ok().map(|i| board.footprints[i as usize].layer));
            if let Some(Some(side)) = sides.next() && sides.all(|other| other == Some(side)) {
                args.layers.push(side.standard_name());
            }
        }
        let [x, y] = found.at_mm;
        args.marks.push(MarkArg { at: None, from: None, to: None, area: Some([x - 3.0, y - 3.0, x + 3.0, y + 3.0]), label: id.clone(), color: None });
        finding_said = Some(format!("finding {id}: {}", found.what));
    }
    validate_marks(&args.marks)?;
    let save_size = args.save_size.unwrap_or(size).min(MAX_SAVE_SIZE);
    if save_size < 64 {
        return Err(AxError::argument("save_size", format!("{save_size} is under 64"), "leave it out to save at size"));
    }
    let show = args.show.unwrap_or(true);
    let save = args.save.as_deref().map(|rel| resolve_save(engine, rel, args.overwrite)).transpose()?;
    if matches!(args.view, Some(View::ThreeD | View::Case | View::Assembly | View::Footprint | View::Symbol)) && args.violation.is_some() {
        return Err(AxError::argument("violation", "violation numbers belong to a check picture", "leave violation out for this view"));
    }
    let design = engine.design();
    let spot = args
        .violation
        .map(|n| {
            let check = match args.view {
                Some(View::Schematic) => Checked::Erc,
                None if design.board.is_none() => Checked::Erc,
                _ => Checked::Drc,
            };
            engine.ax().violation(n, check)
        })
        .transpose()?;
    let names = engine.ax();
    let symbol = args.focus.as_deref().filter(|name| names.names().is_symbol(name) && !names.names().is_part(name) && !names.names().is_net(name));
    let view = match (args.view, &spot, symbol) {
        (Some(view), _, _) => view,
        (None, Some(Violation { check: Checked::Erc, .. }), _) | (None, None, Some(_)) => View::Schematic,
        (None, ..) if design.board.is_none() => View::Schematic,
        (None, ..) => View::Board,
    };
    if args.sheet.is_some() && view != View::Schematic {
        return Err(AxError::argument("sheet", "sheet picks a schematic page", "pass view: schematic with it"));
    }
    if !args.layers.is_empty() && view != View::Board {
        return Err(AxError::argument("layers", "named layers draw on the board", "leave layers out for this view"));
    }
    if args.of.is_some() && !matches!(view, View::Footprint | View::Symbol) {
        return Err(AxError::argument("of", "of names the library part of a footprint or symbol view", "pass view: footprint or symbol with it"));
    }
    if args.side.is_some() && !matches!(view, View::Board | View::ThreeD) {
        return Err(AxError::argument("side", "side picks a side of the board", r#"pass {"view":"board","side":"back"}, or leave side out"#));
    }
    match view {
        View::Board => {
            let mut marks = to_draw(&args.marks, 1e6);
            if args.to.is_some() {
                marks.extend(violation_mark(spot.as_ref()));
            }
            let draw = board_draw(engine, views, &args, spot, finding_said, size, marks, save, show, save_size)?;
            Ok(if args.to.is_some() { Drawing::Window(Box::new(draw.framed())) } else { Drawing::Board(Box::new(draw)) })
        }
        View::Schematic if args.to.is_some() => framed_sheet(engine, views, &args, spot.as_ref(), [to_draw(&args.marks, SCH_IU_PER_MM), violation_mark(spot.as_ref()).into_iter().collect()].concat()).map(|framed| Drawing::Window(Box::new(framed))),
        View::Schematic => {
            let marks = to_draw(&args.marks, SCH_IU_PER_MM);
            render_sheet(engine, views, &args, spot, size, marks, save, show, save_size).map(|(picture, png)| Drawing::Done(picture, png))
        }
        View::ThreeD => render_3d(engine, &args, size, save, show).map(|(picture, png)| Drawing::Done(picture, png)),
        View::Assembly => views::render_product(engine, args, size, save, show).map(|(picture, png)| Drawing::Done(picture, png)),
        View::Case => render_case(engine, &args, size, save, show).map(|(picture, png)| Drawing::Done(picture, png)),
        View::Footprint => render_library(engine, views, &args, size, save, show, true).map(|(picture, png)| Drawing::Done(picture, png)),
        View::Symbol => render_library(engine, views, &args, size, save, show, false).map(|(picture, png)| Drawing::Done(picture, png)),
    }
}

fn board_draw(engine: &Engine, views: &Views, args: &RenderArgs, spot: Option<Violation>, finding_said: Option<String>, size: u32, marks: Vec<MarkDraw>, save: Option<SaveSpec>, show: bool, save_size: u32) -> Result<BoardDraw, AxError> {
    let (_, shared) = engine.design().board.as_ref().ok_or_else(AxError::no_board)?;
    let board: &Board = shared;
    let ax = engine.ax();
    let names = ax.names();
    let mut lit: Vec<(ItemId, Emphasis)> = Vec::new();
    if args.focus.is_some() && args.violation.is_some() {
        return Err(AxError::argument("focus", "focus and violation each pick the frame", "pass one of them"));
    }
    let mut frame = match (&args.focus, &spot, args.area.filter(|_| args.focus.is_none())) {
        (Some(name), None, None) if names.is_part(name) && !names.is_net(name) => {
            let index = names.part(name)? as usize;
            lit.push((ItemId::Footprint(index), Emphasis::Highlight));
            names.part_boxes(board)[index]
        }
        (Some(name), None, None) if names.is_net(name) => {
            let code = names.net(name)?;
            lit = net_items(board, code);
            ax.net_box(name)?
        }
        (Some(name), None, None) if !names.is_symbol(name) || names.is_part(name) || name.contains('.') || name.starts_with("id:") => {
            let mut frame: Option<Box2I> = None;
            for item in ax.board_items_named(name)? {
                if let Some(lit_item) = scene_item(item) {
                    lit.push((lit_item, Emphasis::Highlight));
                }
                if let Some(bbox) = ax.item_box(item) {
                    frame = Some(frame.map_or(bbox, |mut frame| *frame.merge(&bbox)));
                }
            }
            frame.ok_or_else(|| AxError::new(Fault::Refused, Some(name), "the item has no place on the board", "render the whole board instead"))?
        }
        (Some(name), None, None) => return Err(unknown(name, names.is_symbol(name))),
        (None, Some(violation), None) => {
            let mut frame = around(violation.at, SPOT_SPAN_MM * 1e6);
            frame.merge(&violation.frame);
            frame
        }
        (None, None, Some(area)) => mm_box(area, 1e6),
        (None, None, None) if !marks.is_empty() => {
            let mut frame = marks_bbox(&marks).expect("marks are not empty");
            frame.inflate(5_000_000, 5_000_000);
            frame
        }
        (None, None, None) => ax.outline().or_else(|| content_box(board, names)).ok_or_else(|| AxError::new(Fault::Refused, None, "the board draws nothing", "open a board with an outline or items"))?,
        _ => return Err(AxError::argument("violation", "violation and box each pick the frame", "pass one of them")),
    };
    let mut shown = Vec::new();
    for name in &args.layers {
        let whole = match name.to_ascii_lowercase().as_str() {
            "f" | "front" | "top" => Some(Side::Front),
            "b" | "back" | "bottom" => Some(Side::Back),
            _ => None,
        };
        if let Some(side) = whole {
            shown.extend(side.layers().into_iter().filter(|layer| !shown.contains(layer)).collect::<Vec<_>>());
            continue;
        }
        let layer = views::layer_named(board, name).ok_or_else(|| AxError::argument("layers", format!("no layer is named {name}"), "use KiCad layer names such as F.Cu or B.Cu"))?;
        if !shown.contains(&layer) {
            shown.push(layer);
        }
    }
    if let Some(side) = args.side {
        let allowed = side.layers();
        if shown.is_empty() {
            shown = allowed;
        } else if let Some(other) = shown.iter().find(|layer| !allowed.contains(layer)) {
            let example = serde_json::json!({"layers":[side.copper().standard_name(),"Edge.Cuts"]});
            return Err(AxError::argument("side", format!("{} is outside the selected side", other.standard_name()), format!("choose layers on this side, for example {example}, or omit side")));
        }
    }
    if shown.is_empty() && args.focus.as_ref().is_some_and(|name| !names.is_net(name)) {
        match lit.as_slice() {
            [(ItemId::Footprint(i), _)] => shown.push(board.footprints[*i].layer),
            [(ItemId::FpPad(i, j), _)] => {
                let copper = board.footprints[*i].pads[*j].padstack.layer_set.copper_only().and(board.enabled_layers);
                if copper.count() == 1 {
                    shown.push(copper.first());
                }
            }
            _ => {}
        }
    }
    if let Some(area) = args.area {
        frame = mm_box(area, 1e6);
    } else if args.focus.is_some()
        && args.annotate.contains(&Annotation::Drc)
        && let Some(report) = ax.last_check(Checked::Drc)
    {
        let focus = frame;
        for spot in report.spots.iter().filter(|spot| focus.contains(spot.at)) {
            frame.merge(&spot.frame);
        }
    }
    if args.area.is_none() {
        pad_frame(&mut frame, 1e6);
    }
    let only = args.side.map(Side::copper);
    let revision = engine.revision();
    let fresh = shown.is_empty() && views.board.as_ref().is_some_and(|view| view.revision == revision);
    let mut layers = Vec::new();
    for annotation in &args.annotate {
        layers.push(match annotation {
            Annotation::Refs => {
                let boxes = names.part_boxes(board);
                let mut parts: Vec<usize> = (0..board.footprints.len()).filter(|&k| boxes[k].intersects(&frame) && only.is_none_or(|cu| board.footprints[k].layer == cu)).collect();
                parts.sort_by_key(|&k| std::cmp::Reverse(boxes[k].width() * boxes[k].height()));
                parts.truncate(MAX_LABELS);
                let labels: Vec<(String, V2)> = parts.iter().map(|&k| (board.footprints[k].reference().to_owned(), boxes[k].centre())).collect();
                let said = format!("refs: {}", labels.len());
                Annotated::Labels(labels, said)
            }
            Annotation::Nets => {
                let labels: Vec<(String, V2)> = net_anchors(board, frame, only).into_iter().map(|(code, at)| (board.net_name(code).to_owned(), at)).collect();
                let said = format!("nets: {}", labels.len());
                Annotated::Labels(labels, said)
            }
            Annotation::Pads => {
                let pads = board.footprints.iter().flat_map(|footprint| footprint.pads.iter().map(move |pad| (footprint, pad)));
                let labels: Vec<(String, V2)> = pads
                    .filter(|(_, pad)| frame.contains(pad.pos) && pad.net > 0 && only.is_none_or(|cu| pad.padstack.layer_set.contains(cu)))
                    .take(MAX_LABELS)
                    .map(|(footprint, pad)| (format!("{}.{} {}", footprint.reference(), pad.number, board.net_name(pad.net)), pad.pos))
                    .collect();
                let said = format!("pads: {}", labels.len());
                Annotated::Labels(labels, said)
            }
            Annotation::Ratsnest => {
                let lines: Vec<(V2, V2)> = ratsnest(engine, board).into_iter().filter(|&(a, b)| frame.intersects_segment(a, b)).collect();
                let said = format!("ratsnest: {} lines", lines.len());
                Annotated::Lines(lines, said)
            }
            Annotation::Drc => Annotated::Drc(drc_spots(engine, frame)?),
        });
    }
    Ok(BoardDraw {
        revision,
        board: shared.clone(),
        shown,
        side: args.side,
        numbers: args.focus.is_some() || finding_said.is_some(),
        inputs: (!fresh).then(|| kelvin_plugins::board_inputs(engine, board)),
        frame,
        size,
        lit,
        layers,
        mark: spot.as_ref().map(|violation| (violation.n.to_string(), violation.at)),
        said: match spot {
            Some(violation) => Some(violation.said),
            None => finding_said,
        },
        marks,
        save,
        show,
        save_size,
    })
}

impl BoardDraw {
    fn run(mut self, views: &mut Views) -> Result<(Picture, Vec<u8>), AxError> {
        for layer in &mut self.layers {
            if let Annotated::Drc(spots) = layer {
                let taken = std::mem::replace(spots, Spots::Empty);
                match taken {
                    Spots::Numbered(job) => *spots = Spots::Ran(Arc::new(job.run())),
                    other => *spots = other,
                }
            }
        }
        let BoardDraw { revision, board, inputs, shown, side, numbers, frame, size, lit, layers, mark: spot, said, marks, save, show, save_size } = self;
        let mut isolated;
        let view = if shown.is_empty() {
            if let Some(inputs) = inputs {
                views.board = Some(board_view(board, inputs, revision, views.board.take()));
            }
            views.board.as_mut().expect("a board view at this revision is held")
        } else {
            let inputs = inputs.expect("isolated layers have fresh inputs");
            let mut scene = BoardScene::build(&board, &inputs, views::layers_view(&shown, numbers), camera(frame, size).1.pixels_per_nm);
            let overlay = Overlay::add(&mut scene.scene);
            isolated = BoardView { revision, board, inputs, scene, overlay };
            &mut isolated
        };
        let shown_pixels = camera(frame, size).2;
        let mut drawn: Vec<String> = said.into_iter().collect();
        let mut rendered: Vec<(u32, Vec<u8>, (u32, u32))> = Vec::new();
        for (round, target) in targets(show, save.as_ref(), size, save_size).iter().enumerate() {
            let (px, camera, pixels) = camera(frame, *target);
            view.scene.set_zoom(camera.pixels_per_nm);
            let overlay = view.overlay;
            let scene = &mut view.scene;
            let mut added: Vec<Handle> = Vec::new();
            if !lit.is_empty() {
                for &(item, emphasis) in &lit {
                    scene.set_emphasis(item, emphasis);
                }
                scene.scene.dim_normal = shown.is_empty();
            }
            for layer in &layers {
                match layer {
                    Annotated::Labels(labels, text) => {
                        for (label_text, at) in labels {
                            label(&mut scene.scene, overlay, &mut added, label_text, *at, px);
                        }
                        if round == 0 {
                            drawn.push(text.clone());
                        }
                    }
                    Annotated::Lines(lines, text) => {
                        for (a, b) in lines {
                            added.push(scene.scene.insert(overlay.ratsnest, &Shape::Segment { a: *a, b: *b, width: px(1.5) }));
                        }
                        if round == 0 {
                            drawn.push(text.clone());
                        }
                    }
                    Annotated::Drc(spots) => {
                        let (report, source): (Arc<Report>, String) = match spots {
                            Spots::Held(report) => (report.clone(), format!("the check at revision {}", report.revision)),
                            Spots::Ran(report) => (report.clone(), "a new DRC of this frame; violation numbers now follow it".to_owned()),
                            Spots::Numbered(_) | Spots::Empty => continue,
                        };
                        if let Some(unread) = &report.unread {
                            if round == 0 {
                                drawn.push(format!("drc: not checked, {unread}"));
                            }
                            continue;
                        }
                        let shown: Vec<(usize, V2)> = report.spots.iter().enumerate().map(|(k, spot)| (k + 1, spot.at)).filter(|&(_, at)| frame.contains(at)).collect();
                        for &(_, at) in &shown {
                            ring(&mut scene.scene, overlay, &mut added, at, px);
                        }
                        for (numbers, at) in clustered(&shown, px(80.0), px(40.0)) {
                            label(&mut scene.scene, overlay, &mut added, &numbers, beside(at, px), px);
                        }
                        if round == 0 {
                            drawn.push(format!("drc: {} violations from {source}", shown.len()));
                        }
                    }
                }
            }
            if let Some((text, at)) = &spot {
                mark(&mut scene.scene, overlay, &mut added, text, *at, px);
            }
            let mut outside = draw_marks(&mut scene.scene, overlay, &mut added, &marks, &frame, px);
            if round == 0 {
                drawn.append(&mut outside);
            }
            for &handle in &added {
                scene.scene.set_emphasis(handle, Emphasis::Keep);
            }
            let png = preview_png(&mut views.gpu, &mut scene.scene, &camera, pixels);
            for handle in added {
                scene.scene.remove(handle);
            }
            if !lit.is_empty() {
                scene.scene.clear_emphasis();
            }
            rendered.push((*target, png?, pixels));
        }
        let Delivered { pixels, png, saved } = deliver(&rendered, size, save_size, show, save.as_ref(), shown_pixels, box_mm(frame, 1e6))?;
        if !shown.is_empty() {
            drawn.push(format!("layers: {}", shown.iter().map(|l| l.standard_name()).collect::<Vec<_>>().join(", ")));
        }
        if let Some(side) = side {
            drawn.push(format!("side: {}, seen from the front (not mirrored)", if side.copper() == F_CU { "front" } else { "back" }));
        }
        drawn.push(format!("scale: {:.3} px/mm", camera(frame, pixels.0.max(pixels.1)).1.pixels_per_nm * 1e6));
        let picture = Picture { view: View::Board, sheet: None, box_mm: box_mm(frame, 1e6), size: [pixels.0, pixels.1], revision, drawn, saved };
        Ok((picture, png))
    }
}

fn preview_png(held: &mut Option<Headless>, scene: &mut Scene, camera: &Camera, pixels: (u32, u32)) -> Result<Vec<u8>, AxError> {
    let result = gpu(held)?.png(scene, camera, pixels);
    result.map_err(|failure| {
        *held = None;
        AxError::new(Fault::Refused, None, failure, "Retry the preview or use another graphics adapter.")
    })
}

fn gpu(held: &mut Option<Headless>) -> Result<&mut Headless, AxError> {
    if held.is_none() {
        let made = Headless::new().map_err(|failure| AxError::new(Fault::Refused, None, format!("no GPU device for rendering: {failure}"), "run kelvin where Metal, Vulkan or DirectX 12 is available"))?;
        *held = Some(made);
    }
    Ok(held.as_mut().expect("the device was just made"))
}

fn unknown(name: &str, symbol: bool) -> AxError {
    if symbol {
        return AxError::argument("focus", format!("{name} is a symbol without a footprint on the board"), "pass view: schematic to see the symbol");
    }
    AxError::new(Fault::NotFound, Some(name), "no part, pad or net has this name", "find lists the parts and the nets").then(Hint::new("find", "the parts").arg("kind", "part")).then(Hint::new("find", "the nets").arg("kind", "net"))
}

fn content_box(board: &Board, names: &kelvin_engine::ax::Names) -> Option<Box2I> {
    let boxes = names.whole_boxes(board).iter().copied().chain(board.tracks.iter().map(|track| track_bbox(board, track))).chain(board.drawings.iter().filter_map(|drawing| drawing_bbox(board, None, drawing)));
    boxes.reduce(|mut hull, bbox| *hull.merge(&bbox))
}

fn scene_item(item: kelvin_engine::pcb::expr::item::ItemId) -> Option<ItemId> {
    use kelvin_engine::pcb::expr::item::ItemId as Engine;
    Some(match item {
        Engine::Footprint(f) => ItemId::Footprint(f as usize),
        Engine::Pad { footprint, pad } => ItemId::FpPad(footprint as usize, pad as usize),
        Engine::Track(t) => ItemId::Track(t as usize),
        Engine::Zone(z) => ItemId::Zone(z as usize),
        Engine::Drawing(d) => ItemId::Drawing(d as usize),
        Engine::Field { footprint, field } => ItemId::FpField(footprint as usize, field as usize),
        Engine::FpDrawing { footprint, drawing } => ItemId::FpDrawing(footprint as usize, drawing as usize),
        _ => return None,
    })
}

fn view_options() -> ViewOptions {
    let visibility = Visibility { layers: Lset(!Lset::of(&[F_FAB, B_FAB]).0), ..Visibility::all() };
    ViewOptions { palette: Palette::KiCad, visibility, active_layer: F_SILKS.0, ..ViewOptions::default() }
}

fn board_view(board: Arc<Board>, inputs: Inputs, revision: u64, held: Option<BoardView>) -> BoardView {
    if let Some(held) = held
        && let Some(changed) = changed_items(&held.board, &board)
    {
        let BoardView { board: old, inputs: before, scene, overlay, .. } = held;
        if let Ok(mut scene) = scene.patched(&old, &board, &inputs, view_options(), PATCH_ZOOM, &changed) {
            let flipped: HashSet<Kiid> = inputs.unconnected.symmetric_difference(&before.unconnected).map(|&(uuid, _)| uuid).collect();
            let changed: HashSet<Kiid> = changed.into_iter().collect();
            let stale: Vec<ItemId> = flashed_items(&board).filter(|&(item, uuid)| flipped.contains(&uuid) && !changed.contains(&uuid) && flash_reads_connectivity(&board, item)).map(|(item, _)| item).collect();
            scene.update_items(&board, &inputs, &stale);
            return BoardView { revision, board, inputs, scene, overlay };
        }
    }
    let mut scene = BoardScene::build(&board, &inputs, view_options(), PATCH_ZOOM);
    let overlay = Overlay::add(&mut scene.scene);
    BoardView { revision, board, inputs, scene, overlay }
}

fn flashed_items(board: &Board) -> impl Iterator<Item = (ItemId, Kiid)> + '_ {
    let vias = board.tracks.iter().enumerate().filter_map(|(t, track)| match track {
        BoardTrack::Via(via) => Some((ItemId::Track(t), via.uuid)),
        BoardTrack::Track(_) => None,
    });
    let pads = board.footprints.iter().enumerate().flat_map(|(f, footprint)| footprint.pads.iter().enumerate().map(move |(p, pad)| (ItemId::FpPad(f, p), pad.uuid)));
    vias.chain(pads)
}

fn changed_items(old: &Board, new: &Board) -> Option<Vec<Kiid>> {
    if (&old.layers, old.enabled_layers, old.copper_layer_count, &old.nets, &old.design) != (&new.layers, new.enabled_layers, new.copper_layer_count, &new.nets, &new.design) {
        return None;
    }
    let held: HashMap<Kiid, &Footprint> = old.footprints.iter().map(|footprint| (footprint.uuid, &**footprint)).collect();
    let mut changed: Vec<Kiid> = new.footprints.iter().filter(|footprint| held.get(&footprint.uuid).is_none_or(|was| !std::ptr::eq(*was, &***footprint) && **was != ***footprint)).map(|footprint| footprint.uuid).collect();
    let kept: HashSet<Kiid> = new.footprints.iter().map(|footprint| footprint.uuid).collect();
    changed.extend(old.footprints.iter().map(|footprint| footprint.uuid).filter(|uuid| !kept.contains(uuid)));
    changed.extend(changed_in(&old.tracks, &new.tracks, BoardTrack::uuid));
    changed.extend(changed_in(&old.drawings, &new.drawings, kelvin_engine::pcb::item::Drawing::uuid));
    changed.extend(changed_in(&old.zones, &new.zones, |zone| zone.uuid));
    changed.extend(changed_in(&old.points, &new.points, |point| point.uuid));
    Some(changed)
}

fn changed_in<T: PartialEq>(old: &[T], new: &[T], uuid: impl Fn(&T) -> Kiid) -> Vec<Kiid> {
    if std::ptr::eq(old, new) {
        return Vec::new();
    }
    let held: HashMap<Kiid, &T> = old.iter().map(|item| (uuid(item), item)).collect();
    let kept: HashSet<Kiid> = new.iter().map(&uuid).collect();
    let mut changed: Vec<Kiid> = new.iter().filter(|item| held.get(&uuid(item)).is_none_or(|was| *was != *item)).map(&uuid).collect();
    changed.extend(old.iter().map(&uuid).filter(|id| !kept.contains(id)));
    changed
}

fn net_items(board: &Board, code: i32) -> Vec<(ItemId, Emphasis)> {
    let mut items: Vec<(ItemId, Emphasis)> = Vec::new();
    for (f, footprint) in board.footprints.iter().enumerate() {
        items.extend(footprint.pads.iter().enumerate().filter(|(_, pad)| pad.net == code).map(|(p, _)| (ItemId::FpPad(f, p), Emphasis::Highlight)));
    }
    for (t, track) in board.tracks.iter().enumerate() {
        let net = match track {
            BoardTrack::Track(segment) => segment.net,
            BoardTrack::Via(via) => via.net,
        };
        if net == code {
            items.push((ItemId::Track(t), Emphasis::Highlight));
        }
    }
    items.extend(board.zones.iter().enumerate().filter(|(_, zone)| zone.net == code).map(|(z, _)| (ItemId::Zone(z), Emphasis::Keep)));
    items
}

fn net_anchors(board: &Board, frame: Box2I, only: Option<PcbLayerId>) -> Vec<(i32, V2)> {
    let mut best: Vec<Option<(i64, V2)>> = vec![None; board.nets.len()];
    let mut offer = |code: i32, weight: i64, at: V2| {
        let named = usize::try_from(code).ok().filter(|&code| code > 0 && !board.net_name(code as i32).starts_with("unconnected-"));
        if let Some(slot) = named.and_then(|code| best.get_mut(code)) {
            if slot.is_none_or(|(held, _)| weight > held) {
                *slot = Some((weight, at));
            }
        }
    };
    for track in &board.tracks {
        if let BoardTrack::Track(segment) = track
            && only.is_none_or(|cu| segment.layer == cu)
        {
            let middle = V2::new(((i64::from(segment.start.x) + i64::from(segment.end.x)) / 2) as i32, ((i64::from(segment.start.y) + i64::from(segment.end.y)) / 2) as i32);
            if frame.contains(middle) {
                let (dx, dy) = (i64::from(segment.end.x - segment.start.x), i64::from(segment.end.y - segment.start.y));
                offer(segment.net, 1 + dx.abs() + dy.abs(), middle);
            }
        }
    }
    for pad in board.footprints.iter().flat_map(|footprint| &footprint.pads) {
        if frame.contains(pad.pos) && only.is_none_or(|cu| pad.padstack.layer_set.contains(cu)) {
            offer(pad.net, 0, pad.pos);
        }
    }
    let mut anchors: Vec<(i32, V2)> = best.into_iter().enumerate().filter_map(|(code, held)| held.map(|(_, at)| (code as i32, at))).collect();
    anchors.truncate(MAX_LABELS);
    anchors
}

fn ratsnest(engine: &Engine, board: &Board) -> Vec<(V2, V2)> {
    let edges = match engine.design().connectivity() {
        Some(connectivity) => connectivity.unconnected_edges(),
        None => ConnectivityData::build(&mut board.clone()).unconnected_edges(),
    };
    edges.into_iter().filter(|edge| edge.visible).map(|edge| (edge.source_pos, edge.target_pos)).collect()
}

fn drc_spots(engine: &Engine, frame: Box2I) -> Result<Spots, AxError> {
    let ax = engine.ax();
    let args = CheckArgs { area: Some(box_mm(frame, 1e6)), per_rule: Some(usize::MAX), ..CheckArgs::default() };
    Ok(match ax.last_check(Checked::Drc) {
        Some(report) => Spots::Held(report),
        None => Spots::Numbered(ax.check(&args)?),
    })
}

fn around(at: V2, span: f64) -> Box2I {
    let half = (span / 2.0) as i32;
    Box2I::by_corners(V2::new(at.x - half, at.y - half), V2::new(at.x + half, at.y + half))
}

fn mm_box([x1, y1, x2, y2]: [f64; 4], per_mm: f64) -> Box2I {
    let iu = |v: f64| (v * per_mm).round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
    Box2I::by_corners(V2::new(iu(x1), iu(y1)), V2::new(iu(x2), iu(y2)))
}

fn box_mm(frame: Box2I, per_mm: f64) -> [f64; 4] {
    let mm = |v: i32| if per_mm == 1e6 { f64::from(v) / per_mm } else { sch_mm(i64::from(v)) };
    [mm(frame.left()), mm(frame.top()), mm(frame.right()), mm(frame.bottom())]
}

fn pad_frame(frame: &mut Box2I, per_mm: f64) {
    let least = MIN_SPAN_MM * per_mm;
    let grow = |span: i64| ((span as f64 * MARGIN).max((least - span as f64).max(0.0) / 2.0)) as i32;
    let (dx, dy) = (grow(frame.width()), grow(frame.height()));
    frame.inflate(dx, dy);
}

fn camera(frame: Box2I, size: u32) -> (impl Fn(f64) -> i32 + Copy, Camera, (u32, u32)) {
    let (width, height) = (frame.width().max(1) as f64, frame.height().max(1) as f64);
    let pixels_per_nm = f64::from(size) / width.max(height);
    let pixels = ((width * pixels_per_nm).round().max(1.0) as u32, (height * pixels_per_nm).round().max(1.0) as u32);
    let centre = frame.centre();
    let camera = Camera { center: [f64::from(centre.x), f64::from(centre.y)], pixels_per_nm, rotation_deg: 0.0 };
    (move |px: f64| (px / pixels_per_nm).round() as i32, camera, pixels)
}

fn clustered(spots: &[(usize, V2)], wide: i32, tall: i32) -> Vec<(String, V2)> {
    let mut clusters: Vec<(Vec<usize>, V2)> = Vec::new();
    for &(n, at) in spots {
        match clusters.iter_mut().find(|(_, first)| (first.x - at.x).abs() <= wide && (first.y - at.y).abs() <= tall) {
            Some((numbers, _)) => numbers.push(n),
            None => clusters.push((vec![n], at)),
        }
    }
    clusters
        .into_iter()
        .map(|(numbers, at)| {
            let mut text = numbers.iter().take(MARK_NUMBERS).map(usize::to_string).collect::<Vec<_>>().join(",");
            if numbers.len() > MARK_NUMBERS {
                text.push_str(&format!(" +{}", numbers.len() - MARK_NUMBERS));
            }
            (text, at)
        })
        .collect()
}

fn mark(scene: &mut Scene, overlay: Overlay, added: &mut Vec<Handle>, text: &str, at: V2, px: impl Fn(f64) -> i32 + Copy) {
    ring(scene, overlay, added, at, px);
    label(scene, overlay, added, text, beside(at, px), px);
}

fn ring(scene: &mut Scene, overlay: Overlay, added: &mut Vec<Handle>, at: V2, px: impl Fn(f64) -> i32 + Copy) {
    ring_on(scene, overlay, added, at, px, overlay.marks);
}

fn ring_on(scene: &mut Scene, overlay: Overlay, added: &mut Vec<Handle>, at: V2, px: impl Fn(f64) -> i32 + Copy, layer: LayerId) {
    added.push(scene.insert(overlay.halo, &Shape::Ring { center: at, radius: px(16.0), width: px(6.0) }));
    added.push(scene.insert(layer, &Shape::Ring { center: at, radius: px(16.0), width: px(3.0) }));
}

fn draw_marks(scene: &mut Scene, overlay: Overlay, added: &mut Vec<Handle>, marks: &[MarkDraw], frame: &Box2I, px: impl Fn(f64) -> i32 + Copy) -> Vec<String> {
    let mut outside = Vec::new();
    for mark in marks {
        if !mark_inside(mark, frame) {
            outside.push(format!("outside the frame: {}", mark.label));
            continue;
        }
        let layer = overlay.paint[mark.color];
        match &mark.kind {
            MarkKind::At(at) => {
                ring_on(scene, overlay, added, *at, px, layer);
                label_on(scene, overlay, added, &mark.label, beside(*at, px), px, layer);
            }
            MarkKind::Line(a, b) => {
                added.push(scene.insert(overlay.halo, &Shape::Segment { a: *a, b: *b, width: px(5.0) }));
                added.push(scene.insert(layer, &Shape::Segment { a: *a, b: *b, width: px(2.5) }));
                let mid = V2::new(((i64::from(a.x) + i64::from(b.x)) / 2) as i32, ((i64::from(a.y) + i64::from(b.y)) / 2) as i32);
                label_on(scene, overlay, added, &mark.label, beside(mid, px), px, layer);
            }
            MarkKind::Box(area) => {
                let corners = [V2::new(area.left(), area.top()), V2::new(area.right(), area.top()), V2::new(area.right(), area.bottom()), V2::new(area.left(), area.bottom())];
                for i in 0..4 {
                    let (a, b) = (corners[i], corners[(i + 1) % 4]);
                    added.push(scene.insert(overlay.halo, &Shape::Segment { a, b, width: px(5.0) }));
                    added.push(scene.insert(layer, &Shape::Segment { a, b, width: px(2.5) }));
                }
                label_on(scene, overlay, added, &mark.label, beside(corners[0], px), px, layer);
            }
        }
    }
    outside
}

fn beside(at: V2, px: impl Fn(f64) -> i32) -> V2 {
    V2::new(at.x + px(28.0), at.y - px(18.0))
}

fn label(scene: &mut Scene, overlay: Overlay, added: &mut Vec<Handle>, text: &str, at: V2, px: impl Fn(f64) -> i32 + Copy) {
    label_on(scene, overlay, added, text, at, px, overlay.labels);
}

fn label_on(scene: &mut Scene, overlay: Overlay, added: &mut Vec<Handle>, text: &str, at: V2, px: impl Fn(f64) -> i32 + Copy, layer: LayerId) {
    let height = px(LABEL_PX);
    let attrs = TextAttributes { size: V2::new(height, height), stroke_width: (height / 7).max(1), ..TextAttributes::default() };
    let glyphs = get_font("", false, false, &[]).draw(text, at, V2::ZERO, &attrs, &Metrics::DEFAULT);
    for glyph in glyphs {
        let Glyph::Stroke(glyph) = glyph else { continue };
        for stroke in glyph.strokes {
            let mut points: Vec<V2> = stroke.iter().map(|p| V2::new(p.x.round() as i32, p.y.round() as i32)).collect();
            if points.len() == 1 {
                points.push(points[0]);
            }
            added.push(scene.insert(overlay.halo, &Shape::Polyline { points: points.clone(), width: attrs.stroke_width * 3 }));
            added.push(scene.insert(layer, &Shape::Polyline { points, width: attrs.stroke_width }));
        }
    }
}
