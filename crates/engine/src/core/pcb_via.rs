// Port of KiCad 10.0.8 pcbnew/tools/drawing_tool.cpp (DrawVia: VIA_PLACER::CreateItem, findTrack, findPad,
// findGraphic, findStitchedZoneNet, PlaceItem, SnapItem), pcbnew/board_design_settings.cpp (GetCurrentViaSize,
// GetCurrentViaDrill) and pcbnew/pcb_track.cpp (ValidateViaParameters for a diameter and a drill). The DRC check of
// the new via is in pcb_via_drc.rs.

use std::collections::BTreeSet;

use crate::action::grid_helper::GridHelper;
use crate::action::pcb_grid_helper::align_to_segment;
use crate::geom::V2;
use crate::geom::seg::Seg;
use crate::geom::shape::{ARC_LOW_DEF, ErrorLoc};
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::trigo::test_segment_hit;
use crate::pcb::board::Board;
use crate::pcb::item::Drawing;
use crate::pcb::item_hit::shape_hit_point;
use crate::pcb::layer::{F_CU, Lset};
use crate::pcb::pad::Pad;
use crate::pcb::shape::{Shape, ShapeType};
use crate::pcb::track::{BoardTrack, Track, Via};
use crate::pcb::units::mm_to_iu;
use crate::project::Project;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::pcb_create::coordinate;
use super::pcb_item::{BoardItem, shape_position};
use super::pcb_route_why::mm;
use super::pcb_track::split_track;
use super::pcb_via_drc::violates_drc;
use super::CommandError;

pub(super) const ADD_VIA: CommandDef = CommandDef {
    name: "board.add_via",
    effects: &[],
    title: "Place a via",
    description: "Places a through via, as KiCad's Place Via tool does with snapping on. The via takes the net of the \
                  track under it, else of the pad, else of a copper graphic with a net, else of the filled zone at \
                  the point; a via on a zone net is free. A via inside a straight track, off its ends, splits the \
                  track there. The size is the via size of the default net class, or the custom diameter and drill. \
                  A via that violates DRC (a clearance or hole clearance of the board's rules, a rule area that \n                  keeps vias out, a disallow rule) is refused, as KiCad refuses it with its router setting for DRC \n                  violations off. Example: {\"at\":[100000000,80000000],\"diameter\":600000,\"drill\":300000}.",
    args: &[
        ArgDef::new("at", ArgKind::Point, "The via's centre, [x, y] in nanometres.").required(),
        ArgDef::new("allow_drc_violations", ArgKind::Bool, "Place the via although it violates DRC. Omit or false to refuse such a via."),
        ArgDef::new("diameter", ArgKind::Integer, "A custom via diameter in nanometres, larger than drill; give it with drill. Omit both to use the Default net class via size."),
        ArgDef::new("drill", ArgKind::Integer, "A custom drill diameter in nanometres, smaller than diameter; give it with diameter. Omit both to use the Default net class via size."),
        ArgDef::new(
            "net",
            ArgKind::Text,
            "A net name of the board. Used where no copper is at the point (the via is then free and keeps it) or to choose among filled zones of several nets (then required). Omit where the copper decides the net, or for a via with no net; a different net than the copper gives is refused.",
        ),
    ],
    kicad_actions: &["pcbnew.InteractiveDrawing.via"],
    run: add_via,
};

const DEFAULT_VIA_DIAMETER: i32 = 600_000;
const DEFAULT_VIA_DRILL: i32 = 300_000;
const GEOMETRY_MIN_SIZE: i32 = 1_000;

pub(super) fn current_via_size(project: Option<&Project>) -> (i32, i32) {
    let settings = project.map(|project| project.file.net_settings());
    let default = settings.as_ref().and_then(|settings| settings.classes.iter().rev().find(|class| class.name == "Default"));
    let (diameter, drill) = match default {
        Some(class) => (class.via_diameter.map_or(-1, mm_to_iu), class.via_drill.map_or(-1, mm_to_iu)),
        None => (DEFAULT_VIA_DIAMETER, DEFAULT_VIA_DRILL),
    };
    (diameter, if drill > 0 { drill } else { -1 })
}

fn custom_via_size(args: &Args) -> Result<Option<(i32, i32)>, CommandError> {
    let value = |name: &str| -> Result<Option<i32>, CommandError> {
        args.opt_int(name)
            .map(|value| i32::try_from(value).map_err(|_| CommandError::argument(name, format!("{value} is out of range"))))
            .transpose()
    };
    let (diameter, drill) = (value("diameter")?, value("drill")?);
    if diameter.is_some_and(|diameter| diameter < GEOMETRY_MIN_SIZE) {
        return Err(CommandError::argument("diameter", "Via diameter is too small.".to_string()));
    }
    if drill.is_some_and(|drill| drill < GEOMETRY_MIN_SIZE) {
        return Err(CommandError::argument("drill", "Via drill is too small.".to_string()));
    }
    match (diameter, drill) {
        (Some(_), None) => Err(CommandError::argument("drill", "No via hole size defined.".to_string())),
        (None, Some(_)) => Err(CommandError::argument("diameter", "No via diameter defined.".to_string())),
        (Some(diameter), Some(drill)) if diameter <= drill => {
            Err(CommandError::argument("drill", "Via hole size must be smaller than via diameter.".to_string()))
        }
        (Some(diameter), Some(drill)) => Ok(Some((diameter, drill))),
        (None, None) => Ok(None),
    }
}

fn create_via(size: (i32, i32), at: V2) -> Via {
    let mut via = Via::new();
    via.net = 0;
    let (diameter, drill) = size;
    via.padstack.copper_layer_mut(F_CU).shape.size = V2::new(diameter, diameter);
    via.padstack.drill.size = V2::new(drill, drill);
    via.pos = at;
    via
}

fn find_track<'b>(board: &'b Board, via: &Via, lset: Lset) -> Option<&'b Track> {
    let mut found = None;
    let mut min_d = i32::MAX;
    for item in &board.tracks {
        let BoardTrack::Track(track) = item else { continue };
        if !lset.contains(track.layer) {
            continue;
        }
        let hit = match track.mid {
            None => test_segment_hit(via.pos, track.start, track.end, (track.width + via.width(track.layer)) / 2),
            Some(_) => track.hit_test(via.pos, via.width(track.layer) / 2),
        };
        if !hit {
            continue;
        }
        let dist = (Seg::new(track.start, track.end).nearest_point(via.pos) - via.pos).euclidean_norm();
        if dist < min_d {
            min_d = dist;
            found = Some(track);
        }
    }
    found
}

fn find_pad<'b>(board: &'b Board, via: &Via, lset: Lset) -> Option<&'b Pad> {
    board.footprints.iter().flat_map(|footprint| &footprint.pads).find(|pad| {
        pad.padstack.layer_set.and(lset).any() && pad.hit_test(via.pos, 0, board.design.max_error)
    })
}

fn find_graphic<'b>(board: &'b Board, via: &Via, lset: Lset) -> Option<&'b Shape> {
    let lset = lset.and(Lset::all_cu());
    let accuracy = via.width(F_CU) / 2;
    let footprint_shapes = board.footprints.iter().flat_map(|footprint| &footprint.drawings);
    let mut found = None;
    let mut min_d = i32::MAX;
    for drawing in footprint_shapes.chain(&board.drawings) {
        let Drawing::Shape(shape) = drawing else { continue };
        if !shape.layer_set().and(lset).any() || !shape_hit_point(&shape.base, via.pos, accuracy, board.design.max_error) {
            continue;
        }
        let dist = (shape_position(&shape.base).unwrap_or_default() - via.pos).euclidean_norm();
        if dist < min_d {
            min_d = dist;
            found = Some(shape);
        }
    }
    found
}

#[derive(Clone, Copy)]
pub struct ViaMagnetic {
    pub tracks: bool,
    pub pads: bool,
    pub graphics: bool,
}

pub fn via_snap(design: &Design, project: Option<&Project>, size: Option<(i32, i32)>, mouse: V2, helper: &GridHelper, magnetic: ViaMagnetic) -> Option<V2> {
    if !helper.enable_snap {
        return None;
    }
    let board = design.pcb();
    let via = create_via(size.unwrap_or_else(|| current_via_size(project)), mouse);
    let lset = via.board_layer_set(board);
    if magnetic.tracks && let Some(track) = find_track(board, &via, lset) {
        return Some(align_to_segment(helper, mouse, &Seg::new(track.start, track.end)));
    }
    if magnetic.pads && let Some(pad) = find_pad(board, &via, lset) {
        return Some(pad.pos);
    }
    if magnetic.graphics && let Some(shape) = find_graphic(board, &via, lset) {
        return graphic_snap(helper, &via, shape, mouse);
    }
    None
}

fn graphic_snap(helper: &GridHelper, via: &Via, item: &Shape, mouse: V2) -> Option<V2> {
    let shape = &item.base;
    let position = shape_position(shape).unwrap_or_default();
    if shape.is_any_fill() {
        let mut poly = ShapePolySet::new();
        shape.transform_shape_to_polygon(&mut poly, 0, ARC_LOW_DEF, ErrorLoc::Inside, false);
        let radius = f64::from(via.width(item.layer) / 2);
        let via_area = std::f64::consts::PI * radius * radius;
        return (via_area * 4.0 > poly.area()).then_some(position);
    }
    match shape.shape {
        ShapeType::Segment => Some(align_to_segment(helper, mouse, &Seg::new(shape.start, shape.end))),
        ShapeType::Arc => Some(if (shape.end - mouse).squared_euclidean_norm() < (shape.start - mouse).squared_euclidean_norm() { shape.end } else { shape.start }),
        ShapeType::Poly => {
            if !shape.is_poly_shape_valid() {
                return Some(position);
            }
            let mut nearest: Option<(i32, Seg)> = None;
            for polygon in &shape.poly {
                let Some(outline) = polygon.first() else { continue };
                let count = outline.points.len();
                for index in 0..count {
                    let segment = Seg::new(outline.points[index], outline.points[(index + 1) % count]);
                    let distance = segment.distance(mouse);
                    if nearest.as_ref().is_none_or(|(best, _)| distance < *best) {
                        nearest = Some((distance, segment));
                    }
                }
            }
            nearest.map(|(_, segment)| align_to_segment(helper, mouse, &segment))
        }
        _ => Some(position),
    }
}

fn stitched_zone_nets(board: &Board, via: &Via, lset: Lset) -> BTreeSet<i32> {
    let mut nets = BTreeSet::new();
    for zone in board.zones.iter().filter(|zone| !zone.is_rule_area) {
        if lset.seq().into_iter().any(|layer| zone.layers.contains(layer) && zone.hit_test_filled_area(layer, via.pos, 0)) {
            nets.insert(zone.net.max(0));
        }
    }
    nets
}

fn chosen_net(board: &Board, nets: &BTreeSet<i32>, args: &Args) -> Result<i32, CommandError> {
    let names: Vec<&str> = nets.iter().map(|&net| board.net_name(net)).collect();
    let Some(name) = args.opt_text("net") else {
        return Err(CommandError::argument("net", format!("filled zones of the nets {names:?} cover the point; name one")));
    };
    nets.iter()
        .copied()
        .find(|&net| board.net_name(net) == name)
        .ok_or_else(|| CommandError::argument("net", format!("{name:?} is not one of the zone nets {names:?} at the point")))
}

fn host_net(board: &Board, via: &Via, lset: Lset) -> (Option<Track>, Option<i32>) {
    let track = find_track(board, via, lset).cloned();
    let pad_net = find_pad(board, via, lset).map(|pad| pad.net);
    let shape_net = find_graphic(board, via, lset).map(|shape| shape.net).filter(|&net| net > 0);
    let net = match (&track, pad_net, shape_net) {
        (Some(track), _, _) => Some(track.net),
        (None, Some(net), _) | (None, None, Some(net)) => Some(net),
        (None, None, None) => None,
    };
    (track, net)
}

pub(super) fn ambiguous_zone_nets(board: &Board, project: Option<&Project>, at: V2) -> Vec<String> {
    let via = create_via(current_via_size(project), at);
    let lset = via.board_layer_set(board);
    if host_net(board, &via, lset).1.is_some() {
        return Vec::new();
    }
    let nets = stitched_zone_nets(board, &via, lset);
    if nets.len() < 2 {
        return Vec::new();
    }
    nets.iter().map(|&net| board.net_name(net).to_string()).collect()
}

fn add_via(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let [x, y] = args.point("at");
    let at = V2::new(coordinate(x)?, coordinate(y)?);
    let size = custom_via_size(args)?.unwrap_or_else(|| current_via_size(commit.project()));
    let mut via = create_via(size, at);
    let board = commit.design().pcb();
    let lset = via.board_layer_set(board);
    let (track, net) = host_net(board, &via, lset);
    let mut asked = false;
    match net {
        Some(net) => via.net = net,
        None => {
            let nets = stitched_zone_nets(board, &via, lset);
            asked = nets.len() > 1;
            via.net = match nets.first() {
                None => match args.opt_text("net") {
                    Some(name) => board.find_net_by_name(name).ok_or_else(|| super::pcb_net_query::missing_net(board, "net", name))?,
                    None => 0,
                },
                Some(&net) if !asked => net,
                Some(_) => chosen_net(board, &nets, args)?,
            };
            via.is_free = via.net > 0;
        }
    }
    if !asked && args.opt_text("net").is_some_and(|name| name != board.net_name(via.net)) {
        return Err(CommandError::argument("net", format!("the via at this point takes the net {:?}; leave `net` out, or move the point", board.net_name(via.net))));
    }
    let rules = commit.design().rules_source();
    if !args.opt_bool("allow_drc_violations").unwrap_or(false)
        && let Some(cause) = violates_drc(board, commit.project(), &rules, via.clone())
    {
        return Err(CommandError::Refused(format!("Via location violates DRC: at {}, {cause}; next: move the via, or pass allow_drc_violations:true", mm(at))));
    }
    commit.add(DocId::Board, Item::Board(BoardItem::Track(BoardTrack::Via(via))))?;
    let Some(track) = track else { return Ok(()) };
    if at == track.start || at == track.end || !Seg::new(track.start, track.end).contains(at) {
        return Ok(());
    }
    split_track(commit, &track, at)
}
