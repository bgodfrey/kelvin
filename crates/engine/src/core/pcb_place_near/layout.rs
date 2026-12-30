use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::ax::mm;
use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_bbox::board_edges_bbox;
use crate::pcb::footprint::Footprint;
use crate::pcb::item_bbox::footprint_bbox;

use crate::core::args::{ArgDef, ArgKind, Args};
use crate::core::commands::{CommandDef, set_item_property};
use crate::core::commit::Commit;
use crate::core::design::DocId;
use crate::core::pcb_create::footprint_of;
use crate::core::pcb_place_near::{self, Spot, Target};
use crate::core::pcb_route_pair::named_footprint;
use crate::core::CommandError;

pub(in crate::core) const PLACE_GROUP: CommandDef = CommandDef {
    name: "board.place_group",
    effects: &[],
    title: "Place a group of footprints",
    description: "Places named footprints as one block, in one undo step: in a row along a board edge (edge), beside an anchor part \
                  (anchor and side), or from a point (at_mm). Parts are named by reference and every length is in millimetres. \
                  The row is ordered by where each part's connections outside the group lie, so the ratsnest stays short (order: \
                  given keeps the order of parts). Each part then goes to the nearest free spot of its slot: no courtyard overlap, pads \
                  clear of other nets, inside the board outline, as board.place_footprint near does. Parts outside the group never \
                  move; a locked part in the group is refused. The output lists the parts that moved with their old and new position, \
                  and in left each part that could not take its slot, with what is in the way. Tracks and vias already routed to \
                  a moved part stay where they are: unroute them first, or reroute afterwards.",
    args: &[
        ArgDef::new("parts", ArgKind::Texts, "The references of the footprints to place, such as [\"C1\",\"C2\"].").required(),
        ArgDef::new("edge", ArgKind::Text, "Line the parts up along this board edge: N is the top edge, S the bottom, W the left, E the right. Give exactly one of edge, anchor and at_mm.").values(&["N", "S", "E", "W"]),
        ArgDef::new("anchor", ArgKind::Text, "The reference of a part that stays where it is; the group goes beside it, on side."),
        ArgDef::new("side", ArgKind::Text, "With anchor: the side of the anchor that the group goes on.").values(&["N", "S", "E", "W"]).default("\"E\""),
        ArgDef::new("at_mm", ArgKind::Json, "[x, y] in millimetres: the centre of the first part. The row runs to the right of it."),
        ArgDef::new("spacing_mm", ArgKind::Number, "The gap between neighbouring parts, and between the group and the edge or anchor.").default("0.5"),
        ArgDef::new("align", ArgKind::Text, "Where the row sits along the edge or the anchor's side.").values(&["start", "center", "end"]).default("\"center\""),
        ArgDef::new("rotate", ArgKind::Number, "Set every part to this orientation in degrees, counterclockwise, before placing. Omit to keep each part's turn."),
        ArgDef::new("order", ArgKind::Text, "How the parts are ordered along the row.").values(&["ratsnest", "given"]).default("\"ratsnest\""),
    ],
    kicad_actions: &[],
    run: place_group,
};

pub(in crate::core) const DECOUPLE: CommandDef = CommandDef {
    name: "board.decouple",
    effects: &[],
    title: "Place decoupling capacitors at a part's power pins",
    description: "Moves capacitors beside the power pins of one part, in one undo step. For each capacitor the power net is the net it shares \
                  with the part that is not ground (names holding GND, VSS, VEE, GROUND or EARTH are ground); the capacitor goes to the \
                  nearest free spot beside the nearest pin of that net that no earlier capacitor took, turned so that its two pads face \
                  the part's power and ground pins. Free means no courtyard overlap, pads clear of other nets, inside the board outline. \
                  Capacitors on the back stay on the back. The output lists the capacitors that moved with their pin, old and new position \
                  and distance to the pin in mm; left lists each one that is farther than max_dist_mm from its pin and why. Tracks and vias \
                  already routed to a moved capacitor stay where they are: unroute them first, or reroute afterwards.",
    args: &[
        ArgDef::new("ic", ArgKind::Text, "The reference of the part whose pins are decoupled, such as U1.").required(),
        ArgDef::new("caps", ArgKind::Texts, "The references of the capacitors, such as [\"C1\",\"C2\"].").required(),
        ArgDef::new("max_dist_mm", ArgKind::Number, "The farthest a capacitor's power pad may be from its pin before it is listed in left.").default("3"),
    ],
    kicad_actions: &[],
    run: decouple,
};

fn nanometres(arg: &str, value: f64) -> Result<i32, CommandError> {
    let nm = (value * 1e6).round();
    if !nm.is_finite() || nm.abs() > f64::from(i32::MAX) {
        return Err(CommandError::argument(arg, format!("{value} mm is outside the board coordinate range")));
    }
    Ok(nm as i32)
}

fn point_mm(arg: &str, value: &Value) -> Result<V2, CommandError> {
    let pair = value.as_array().filter(|pair| pair.len() == 2).and_then(|pair| Some((pair[0].as_f64()?, pair[1].as_f64()?)));
    let Some((x, y)) = pair else { return Err(CommandError::argument(arg, format!("expected [x, y] in millimetres, found {value}"))) };
    Ok(V2::new(nanometres(arg, x)?, nanometres(arg, y)?))
}

fn at_mm(at: V2) -> Value {
    json!([mm(i64::from(at.x)), mm(i64::from(at.y))])
}

fn parts_named(board: &Board, arg: &str, names: &[String]) -> Result<Vec<Kiid>, CommandError> {
    let mut ids = Vec::new();
    for name in names {
        let id = named_footprint(board, arg, name)?.uuid;
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    if ids.is_empty() {
        return Err(CommandError::bad_argument(arg, "name at least one footprint by reference"));
    }
    Ok(ids)
}

fn unlocked(board: &Board, arg: &str, ids: &[Kiid]) -> Result<(), CommandError> {
    match board.footprints.iter().find(|footprint| ids.contains(&footprint.uuid) && footprint.locked) {
        Some(footprint) => Err(CommandError::argument(arg, format!("{} is locked and was not moved; board_item.lock with mode unlock frees it", footprint.reference()))),
        None => Ok(()),
    }
}

pub(in crate::core) type Turn = fn(&mut Commit, Kiid, f64) -> Result<(), CommandError>;

fn set_orientation(commit: &mut Commit, id: Kiid, angle: f64) -> Result<(), CommandError> {
    set_item_property(commit, id, None, "Orientation", &json!(angle))
}

pub(in crate::core) fn settle(commit: &mut Commit, id: Kiid, target: &Target, turn: Option<Turn>) -> Result<Spot, CommandError> {
    let angles: &[f64] = if turn.is_some() { &[0.0, 180.0, 90.0, -90.0] } else { &[] };
    let mut best: Option<((bool, i64), Option<f64>, Spot)> = None;
    let mut refused = None;
    for angle in angles.iter().copied().map(Some).chain(angles.is_empty().then_some(None)) {
        if let (Some(turn), Some(angle)) = (turn, angle) {
            turn(commit, id, angle)?;
        }
        match pcb_place_near::spot(commit.design(), commit.project(), id, target) {
            Ok(found) => {
                let rank = (!target.faces(footprint_of(commit, id)?, found.by), found.cost);
                if best.as_ref().is_none_or(|(kept, ..)| rank < *kept) {
                    best = Some((rank, angle, found));
                }
            }
            Err(error) => refused = Some(error),
        }
    }
    let Some((_, angle, found)) = best else { return Err(refused.expect("each angle gives a spot or a refusal")) };
    if let (Some(turn), Some(angle)) = (turn, angle) {
        turn(commit, id, angle)?;
    }
    commit.modify(DocId::Board, id, |slot| slot.move_by(found.by))?;
    Ok(found)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    North,
    South,
    East,
    West,
}

impl Side {
    fn parse(text: &str) -> Side {
        match text {
            "N" => Side::North,
            "S" => Side::South,
            "W" => Side::West,
            _ => Side::East,
        }
    }

    fn along_x(self) -> bool {
        matches!(self, Side::North | Side::South)
    }
}

enum Flush {
    Min(i32),
    Max(i32),
    Centre(i32),
}

struct Frame {
    side: Side,
    lo: i32,
    hi: i32,
    flush: Flush,
    from_start: bool,
}

fn span(bbox: Box2I, along_x: bool) -> (i32, i32) {
    if along_x { (bbox.left(), bbox.right()) } else { (bbox.top(), bbox.bottom()) }
}

fn frame(board: &Board, args: &Args, gap: i32) -> Result<Frame, CommandError> {
    let given = [args.opt_text("edge").is_some(), args.opt_text("anchor").is_some(), args.opt_json("at_mm").is_some_and(|at| !at.is_null())];
    if given.iter().filter(|given| **given).count() != 1 {
        return Err(CommandError::bad_argument("edge", "give exactly one of edge, anchor and at_mm"));
    }
    if let Some(edge) = args.opt_text("edge") {
        let bbox = board_edges_bbox(board);
        if bbox.width() == 0 || bbox.height() == 0 {
            return Err(CommandError::Refused("Board edges must be defined on the Edge.Cuts layer.".to_string()));
        }
        let side = Side::parse(edge);
        let (lo, hi) = span(bbox, side.along_x());
        let flush = match side {
            Side::North => Flush::Min(bbox.top() + gap),
            Side::South => Flush::Max(bbox.bottom() - gap),
            Side::West => Flush::Min(bbox.left() + gap),
            Side::East => Flush::Max(bbox.right() - gap),
        };
        return Ok(Frame { side, lo, hi, flush, from_start: false });
    }
    if let Some(anchor) = args.opt_text("anchor") {
        let part = named_footprint(board, "anchor", anchor)?;
        let bbox = footprint_bbox(board, part, false).ok_or_else(|| CommandError::argument("anchor", format!("{anchor} has no pad or outline to place beside")))?;
        let side = Side::parse(args.text("side"));
        let (lo, hi) = span(bbox, side.along_x());
        let flush = match side {
            Side::North => Flush::Max(bbox.top() - gap),
            Side::South => Flush::Min(bbox.bottom() + gap),
            Side::West => Flush::Max(bbox.left() - gap),
            Side::East => Flush::Min(bbox.right() + gap),
        };
        return Ok(Frame { side, lo, hi, flush, from_start: false });
    }
    let at = point_mm("at_mm", args.json("at_mm"))?;
    Ok(Frame { side: Side::North, lo: at.x, hi: at.x, flush: Flush::Centre(at.y), from_start: true })
}

fn outside_pull(board: &Board, id: Kiid, along_x: bool, group: &[Kiid]) -> Option<f64> {
    let part = board.footprints.iter().find(|footprint| footprint.uuid == id)?;
    let nets: BTreeSet<i32> = part.pads.iter().map(|pad| pad.net).filter(|net| *net != 0).collect();
    let others: Vec<f64> = board
        .footprints
        .iter()
        .filter(|footprint| !group.contains(&footprint.uuid))
        .flat_map(|footprint| footprint.pads.iter())
        .filter(|pad| nets.contains(&pad.net))
        .map(|pad| f64::from(if along_x { pad.pos.x } else { pad.pos.y }))
        .collect();
    (!others.is_empty()).then(|| others.iter().sum::<f64>() / others.len() as f64)
}

fn row_order(board: &Board, ids: &[Kiid], along_x: bool, by_ratsnest: bool) -> Vec<Kiid> {
    if !by_ratsnest {
        return ids.to_vec();
    }
    let mut keyed: Vec<(f64, usize, Kiid)> = ids
        .iter()
        .enumerate()
        .map(|(at, &id)| {
            let own = board.footprints.iter().find(|footprint| footprint.uuid == id).map_or(0.0, |footprint| f64::from(if along_x { footprint.pos.x } else { footprint.pos.y }));
            (outside_pull(board, id, along_x, ids).unwrap_or(own), at, id)
        })
        .collect();
    keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    keyed.into_iter().map(|(_, _, id)| id).collect()
}

fn slots(board: &Board, ids: &[Kiid], frame: &Frame, gap: i32, align: &str) -> Result<Vec<(Kiid, V2)>, CommandError> {
    let along_x = frame.side.along_x();
    let mut sizes = Vec::new();
    for &id in ids {
        let part = board.footprints.iter().find(|footprint| footprint.uuid == id).expect("the part was named from this board");
        let bbox = footprint_bbox(board, part, false).ok_or_else(|| CommandError::Refused(format!("{} has no pad or outline to place by", part.reference())))?;
        let (length, depth) = if along_x { (bbox.width(), bbox.height()) } else { (bbox.height(), bbox.width()) };
        sizes.push((length as i32, depth as i32));
    }
    let total: i64 = sizes.iter().map(|(length, _)| i64::from(*length)).sum::<i64>() + i64::from(gap) * (ids.len() as i64 - 1);
    let start = if frame.from_start {
        i64::from(frame.lo) - i64::from(sizes[0].0) / 2
    } else {
        match align {
            "start" => i64::from(frame.lo),
            "end" => i64::from(frame.hi) - total,
            _ => (i64::from(frame.lo) + i64::from(frame.hi)) / 2 - total / 2,
        }
    };
    let mut cursor = start;
    let mut placed = Vec::new();
    for (&id, (length, depth)) in ids.iter().zip(&sizes) {
        let along = cursor + i64::from(*length) / 2;
        let across = match frame.flush {
            Flush::Min(edge) => edge + depth / 2,
            Flush::Max(edge) => edge - depth / 2,
            Flush::Centre(centre) => centre,
        };
        let (x, y) = if along_x { (along, i64::from(across)) } else { (i64::from(across), along) };
        let at = (i32::try_from(x), i32::try_from(y));
        let (Ok(x), Ok(y)) = at else { return Err(CommandError::Refused("the row leaves the board coordinate range".to_string())) };
        placed.push((id, V2::new(x, y)));
        cursor += i64::from(*length) + i64::from(gap);
    }
    Ok(placed)
}

fn place_group(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let ids = parts_named(commit.design().pcb(), "parts", args.texts("parts"))?;
    unlocked(commit.design().pcb(), "parts", &ids)?;
    let gap = nanometres("spacing_mm", args.opt_number("spacing_mm").unwrap_or(0.5))?.max(0);
    if let Some(angle) = args.opt_number("rotate") {
        for &id in &ids {
            set_item_property(commit, id, None, "Orientation", &json!(angle))?;
        }
    }
    let board = commit.design().pcb();
    let frame = frame(board, args, gap)?;
    let ordered = row_order(board, &ids, frame.side.along_x(), args.opt_text("order") != Some("given"));
    let slots = slots(board, &ordered, &frame, gap, args.opt_text("align").unwrap_or("center"))?;
    let before: Vec<(Kiid, V2)> = ordered.iter().map(|&id| (id, footprint_of(commit, id).map_or(V2::ZERO, |footprint| footprint.pos))).collect();
    let mut landed: Vec<(Kiid, Spot, V2)> = Vec::new();
    for _pass in 0..2 {
        landed.clear();
        for &(id, centre) in &slots {
            let target = pcb_place_near::point_target(centre);
            let found = settle(commit, id, &target, None)?;
            landed.push((id, found, centre));
        }
    }
    let mut placed = Vec::new();
    let mut left = Vec::new();
    let mut warning = None;
    for ((id, found, centre), (_, from)) in landed.iter().zip(&before) {
        let part = footprint_of(commit, *id)?;
        if !found.edge_checked {
            warning = Some("the board outline is not a closed loop, so the placement did not check the board edge");
        }
        if part.pos != *from {
            placed.push(json!({ "ref": part.reference(), "from_mm": at_mm(*from), "to_mm": at_mm(part.pos), "orientation": part.orient.degrees() }));
        }
        let off = footprint_bbox(commit.design().pcb(), part, false).map_or(0.0, |bbox| f64::from((bbox.center() - *centre).euclidean_norm()));
        if found.silk || !found.blockers.is_empty() || off > f64::from(gap.max(1_000_000)) * 2.0 {
            let why = if found.blockers.is_empty() { "the slot is not free of copper or silk text".to_string() } else { format!("blocked by {}", found.blockers.join(", ")) };
            left.push(json!({ "what": format!("slot of {}", part.reference()), "why": why, "at": at_mm(part.pos), "fix": "give at_mm for the part, or move the part that blocks it" }));
        }
    }
    let mut output = json!({ "placed": placed });
    if !left.is_empty() {
        output["left"] = json!(left);
    }
    if let Some(warning) = warning {
        output["warning"] = json!(warning);
    }
    commit.output(output);
    Ok(())
}

fn is_ground(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    ["GND", "VSS", "VEE", "GROUND", "EARTH"].iter().any(|word| name.contains(word))
}

fn power_net(board: &Board, ic: &Footprint, cap: &Footprint) -> Option<i32> {
    let mut nets: Vec<i32> = cap.pads.iter().map(|pad| pad.net).filter(|net| *net != 0 && ic.pads.iter().any(|pad| pad.net == *net)).collect();
    nets.sort_unstable();
    nets.dedup();
    let pins = |net: i32| ic.pads.iter().filter(|pad| pad.net == net).count();
    nets.iter().copied().filter(|net| !is_ground(board.net_name(*net))).min_by_key(|net| (pins(*net), *net)).or_else(|| nets.first().copied())
}

fn pin_for(ic: &Footprint, cap: &Footprint, net: i32, taken: &BTreeSet<Kiid>) -> Option<usize> {
    let mut pins: Vec<usize> = ic.pads.iter().enumerate().filter(|(_, pad)| pad.net == net).map(|(at, _)| at).collect();
    pins.sort_by_key(|&at| ((taken.contains(&ic.pads[at].uuid)), !ic.pads[at].pin_type.starts_with("power"), (ic.pads[at].pos - cap.pos).squared_euclidean_norm(), ic.pads[at].number.clone()));
    pins.first().copied()
}

fn decouple(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().pcb();
    let ic = named_footprint(board, "ic", args.text("ic"))?.uuid;
    let caps = parts_named(board, "caps", args.texts("caps"))?;
    if caps.contains(&ic) {
        return Err(CommandError::bad_argument("caps", "the part to decouple is not one of its capacitors"));
    }
    unlocked(board, "caps", &caps)?;
    let limit = nanometres("max_dist_mm", args.opt_number("max_dist_mm").unwrap_or(3.0))?;
    let mut taken: BTreeSet<Kiid> = BTreeSet::new();
    let mut placed = Vec::new();
    let mut left = Vec::new();
    let mut kept = Vec::new();
    for id in caps {
        let board = commit.design().pcb();
        let ic_part = footprint_of(commit, ic)?;
        let cap = footprint_of(commit, id)?;
        let reference = cap.reference().to_string();
        let net = power_net(board, ic_part, cap).ok_or_else(|| CommandError::argument("caps", format!("{reference} shares no net with {}; give the capacitor's pads their nets first", ic_part.reference())))?;
        let pin = pin_for(ic_part, cap, net, &taken).expect("the power net has a pin on the part");
        let (pad_uuid, number) = (ic_part.pads[pin].uuid, ic_part.pads[pin].number.clone());
        let nets: Vec<i32> = cap.pads.iter().map(|pad| pad.net).collect();
        let name = format!("{}.{number}", ic_part.reference());
        let target = pcb_place_near::target(board, &json!(name))?;
        let turns = !cap.is_flipped() && target.turns(board, &nets);
        let from = cap.pos;
        taken.insert(pad_uuid);
        settle(commit, id, &target, turns.then_some(set_orientation as Turn))?;
        let cap = footprint_of(commit, id)?;
        let pin_at = footprint_of(commit, ic)?.pads[pin].pos;
        let reach = cap.pads.iter().filter(|pad| pad.net == net).map(|pad| i64::from((pad.pos - pin_at).euclidean_norm())).min().unwrap_or(0);
        if cap.pos != from {
            placed.push(json!({ "ref": reference, "pin": name, "from_mm": at_mm(from), "to_mm": at_mm(cap.pos), "dist_mm": mm(reach), "orientation": cap.orient.degrees() }));
        } else {
            kept.push(json!({ "ref": reference, "pin": name, "dist_mm": mm(reach), "why": "already at the nearest free spot beside the pin" }));
        }
        if reach > i64::from(limit) {
            left.push(json!({ "what": format!("{reference} beside {name}"), "why": format!("the nearest free spot is {} mm from the pin, farther than max_dist_mm", mm(reach)), "at": at_mm(cap.pos), "fix": "free room beside the pin, or raise max_dist_mm" }));
        }
    }
    let mut output = json!({ "ic": args.text("ic"), "placed": placed });
    if !kept.is_empty() {
        output["kept"] = json!(kept);
    }
    if !left.is_empty() {
        output["left"] = json!(left);
    }
    commit.output(output);
    Ok(())
}
pub(in crate::core) mod pattern;
