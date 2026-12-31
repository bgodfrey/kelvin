use serde_json::{Value, json};

use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::item::Drawing;
use crate::pcb::line_shape::{DEFAULT_MITER, Ends, Taper};
use crate::pcb::polyline::file_poly;
use crate::pcb::shape::{FillType, LineStyle, Shape, ShapeType};
use crate::pcb::trace_shape::{self, CornerChoice, Made, Request, Shaped};
use crate::pcb::track::{BoardTrack, Track};

use super::CommandError;
use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_align::refuse_locked;
use super::pcb_item::BoardItem;

pub(super) const SHAPE_TRACES: CommandDef = CommandDef {
    name: "board_item.shape_traces",
    effects: &[],
    title: "Shape traces",
    description: "Gives traces square or cut-off ends, square, mitered or curved corners, or a taper, in one undo step. \
                  A KiCad track always has round ends, so a trace that needs another shape becomes one copper polygon \
                  on the same layer and net, which takes the place of its tracks; round ends with curved corners and \
                  no taper stay tracks and arcs. The tracks may not branch. ends: square goes half a width past the \
                  end point, truncate stops at it. corners: miter cuts the given part of the corner diagonal away; \
                  adaptive chooses that part from the width, the bend angle and the dielectric height (Douville and \
                  James: 52 + 65 exp(-1.35 width / height) percent at 90 degrees, less for flatter bends, at most \
                  80); curve bends the trace on a radius along its centre line. A cut or radius that finds no room \
                  is made smaller and counted in limited.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The tracks. Vias and other items among the ids are left out.").required(),
        ArgDef::new("whole", ArgKind::Bool, "Follow each track on both sides to the next pad, via, branch or change of width. Left out, true."),
        ArgDef::new("ends", ArgKind::Text, "The shape of both ends.").values(&["round", "square", "truncate"]).default("\"round\""),
        ArgDef::new("corners", ArgKind::Text, "The shape of each corner.").values(&["round", "square", "miter", "adaptive", "curve"]).default("\"round\""),
        ArgDef::new("miter", ArgKind::Number, "For miter: the part of the corner diagonal that is cut away, in percent from 1 to 90. Left out, 50."),
        ArgDef::new("radius", ArgKind::Integer, "For curve: the bend radius along the centre line, in nanometres. Left out, three times the width."),
        ArgDef::new("height", ArgKind::Integer, "For adaptive: the dielectric height to the nearest copper layer, in nanometres. Left out, taken from the board's layer stack."),
        ArgDef::new("taper_width", ArgKind::Integer, "The width at the far end, in nanometres. Left out, no taper."),
        ArgDef::new("taper_length", ArgKind::Integer, "The length over which the width changes, measured back from the far end, in nanometres. Left out, the whole trace."),
        ArgDef::new("from_other_end", ArgKind::Bool, "Put the taper at the other end. Left out, false."),
    ],
    kicad_actions: &[],
    run: shape_traces,
};

fn length(args: &Args, name: &str) -> Result<Option<i32>, CommandError> {
    args.opt_int(name).map(|value| i32::try_from(value).ok().filter(|&value| value > 0).ok_or_else(|| CommandError::argument(name, format!("{value} is not a length above 0")))).transpose()
}

fn request(args: &Args) -> Result<Request, CommandError> {
    let ends = match args.text("ends") {
        "square" => Ends::Square,
        "truncate" => Ends::Truncate,
        _ => Ends::Round,
    };
    let corners = match args.text("corners") {
        "square" => CornerChoice::Square,
        "miter" => {
            let percent = args.opt_number("miter").unwrap_or(DEFAULT_MITER);
            if !(1.0..=90.0).contains(&percent) {
                return Err(CommandError::argument("miter", format!("{percent} is not between 1 and 90 percent")));
            }
            CornerChoice::Miter(percent)
        }
        "adaptive" => CornerChoice::Adaptive { height: length(args, "height")? },
        "curve" => CornerChoice::Curve { radius: length(args, "radius")? },
        _ => CornerChoice::Round,
    };
    let taper = length(args, "taper_width")?.map(|width| Ok::<_, CommandError>(Taper { width, length: length(args, "taper_length")?.unwrap_or(0) })).transpose()?;
    Ok(Request { ids: args.ids("ids").to_vec(), whole: args.opt_bool("whole").unwrap_or(true), ends, corners, taper, from_other_end: args.opt_bool("from_other_end").unwrap_or(false) })
}

pub fn plan_traces(board: &Board, args: &Value) -> Result<Vec<Shaped>, CommandError> {
    let request = request(&Args::parse(SHAPE_TRACES.args, args)?)?;
    trace_shape::plan(board, &request).map_err(|error| CommandError::Refused(error.to_string()))
}

fn copper_shapes(pattern: &Track, outline: &Shaped) -> Vec<Shape> {
    let Made::Copper(made) = &outline.made else { return Vec::new() };
    let mut copper = made.copper.clone();
    if copper.has_holes() {
        copper.fracture(true);
    }
    file_poly(&copper)
        .into_iter()
        .map(|polygon| {
            let mut shape = Shape::new(ShapeType::Poly);
            shape.base.stroke.width = 0;
            shape.base.stroke.style = LineStyle::Solid;
            shape.base.fill = FillType::FilledShape;
            shape.base.poly = vec![polygon];
            shape.set_layer(pattern.layer);
            shape.net = pattern.net;
            shape.has_solder_mask = pattern.has_solder_mask;
            shape.local_solder_mask_margin = pattern.local_solder_mask_margin;
            shape
        })
        .collect()
}

fn write(commit: &mut Commit, shaped: Shaped) -> Result<Value, CommandError> {
    let net = commit.design().pcb().net_name(shaped.pattern.net).to_string();
    let mut added: Vec<Kiid> = Vec::new();
    for &id in &shaped.tracks {
        commit.remove(DocId::Board, id)?;
    }
    let kind = match &shaped.made {
        Made::Copper(_) => {
            for shape in copper_shapes(&shaped.pattern, &shaped) {
                added.push(shape.uuid);
                commit.add(DocId::Board, Item::Board(BoardItem::Drawing(Drawing::Shape(shape))))?;
            }
            "polygon"
        }
        Made::Tracks(legs) => {
            for leg in legs {
                let track = Track { start: leg.start, mid: leg.mid, end: leg.end, uuid: Kiid::random(), ..shaped.pattern.clone() };
                added.push(track.uuid);
                commit.add(DocId::Board, Item::Board(BoardItem::Track(BoardTrack::Track(track))))?;
            }
            "tracks"
        }
    };
    let cuts: Vec<f64> = shaped.cuts.iter().map(|cut| (cut * 10.0).round() / 10.0).collect();
    Ok(json!({ "net": net, "made": kind, "added": added, "removed": shaped.tracks, "length": shaped.length.round() as i64, "cut_percent": cuts, "limited": shaped.limited }))
}

fn shape_traces(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let request = request(args)?;
    let planned = trace_shape::plan(commit.design().pcb(), &request).map_err(|error| CommandError::Refused(error.to_string()))?;
    let ids: Vec<Kiid> = planned.iter().flat_map(|shaped| shaped.tracks.iter().copied()).collect();
    refuse_locked(commit, &ids)?;
    let mut traces = Vec::new();
    for shaped in planned {
        traces.push(write(commit, shaped)?);
    }
    commit.output(json!({ "traces": traces }));
    Ok(())
}
