use super::*;
use crate::core::design::Item;
use crate::core::pcb_item::{BoardItem, BoardRef, position};
use crate::core::{pcb_align, pcb_route::RouterInputs, pcb_route_guard::Guard, sch_annotate};
use crate::pcb::item::Drawing;
use crate::pcb::layer::{B_CU, B_MASK, F_CU, F_MASK};
use crate::pcb::shape::ShapeType;
use crate::pcb::track::BoardTrack;

pub(in crate::core) const PLACE_PATTERN: CommandDef = CommandDef {
    name: "board.place_pattern",
    effects: &[],
    title: "Place parts by number or schematic",
    description: "Sort references by prefix and number. The first part starts at at_mm, except on a clockwise circle where at_mm is the centre. Schematic mode copies one sheet's relative positions. Connected trace ends follow. Unsafe moves cancel the whole placement.",
    args: &[
        ArgDef::new("parts", ArgKind::Texts, "References to place.").required(),
        ArgDef::new("pattern", ArgKind::Text, "Placement shape.")
            .values(&["line", "circle", "grid", "schematic"])
            .required(),
        ArgDef::new("at_mm", ArgKind::Json, "Origin [x,y] in mm.").required(),
        ArgDef::new("pitch_mm", ArgKind::Number, "Centre spacing for a line or square grid, radius for a circle."),
        ArgDef::new("columns", ArgKind::Integer, "Parts per grid row."),
        ArgDef::new("scale", ArgKind::Number, "Board distance divided by schematic distance.").default("1"),
    ],
    kicad_actions: &[],
    run: place,
};

pub(in crate::core) const STRETCH: CommandDef = CommandDef {
    name: "board.stretch",
    effects: &[],
    title: "Stretch across a line",
    description: "Move the side containing side_mm. Extend crossing traces and straight outline edges. Items on the line stay put.",
    args: &[
        ArgDef::new("start_mm", ArgKind::Json, "Line start [x,y] in mm.").required(),
        ArgDef::new("end_mm", ArgKind::Json, "Line end [x,y] in mm.").required(),
        ArgDef::new("side_mm", ArgKind::Json, "A point [x,y] on the moving side.").required(),
        ArgDef::new("by_mm", ArgKind::Json, "Translation [dx,dy] in mm.").required(),
    ],
    kicad_actions: &[],
    run: stretch,
};

pub(in crate::core) const TEST_POINTS: CommandDef = CommandDef {
    name: "board.test_points",
    effects: &[],
    title: "Find test points",
    description: "Suggest an exposed pad or a new round contact on an outer trace. A trace suggestion needs copper and a mask opening at the reported location. No board changes.",
    args: &[
        ArgDef::new("nets", ArgKind::Texts, "Net names to probe.").required(),
        ArgDef::new("diameter_mm", ArgKind::Number, "Required exposed diameter in mm.").default("0.6"),
    ],
    kicad_actions: &[],
    run: probe,
};

fn positive(value: f64, key: &str) -> Result<f64, CommandError> {
    if value > 0.0 {
        Ok(value)
    } else {
        Err(CommandError::bad_argument(key, "expected a positive number"))
    }
}

fn place(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().pcb();
    let ids = parts_named(board, "parts", args.texts("parts"))?;
    unlocked(board, "parts", &ids)?;
    let origin = point_mm("at_mm", args.json("at_mm"))?;
    let mut parts = Vec::new();
    for id in ids {
        let fp = footprint_of(commit, id)?;
        let name = fp.reference();
        let prefix = name.trim_end_matches(|c: char| c.is_ascii_digit());
        parts.push((prefix, name[prefix.len()..].parse::<u64>().unwrap_or(0), name, fp));
    }
    parts.sort_by_key(|&(prefix, n, name, _)| (prefix, n, name));
    let kind = args.text("pattern");
    let mut slots = Vec::new();
    if kind == "schematic" {
        let symbols = sch_annotate::all_references(commit.design().loaded_schematic()?);
        let scale = positive(args.number("scale"), "scale")? / 10000.0;
        let mut first = None;
        for &(_, _, name, _) in &parts {
            let s = symbols
                .iter()
                .filter(|s| s.reference == name)
                .min_by_key(|s| s.unit)
                .ok_or_else(|| CommandError::argument("parts", format!("No schematic symbol for {name}")))?;
            let base = *first.get_or_insert(s);
            if s.sheet_path != base.sheet_path {
                return Err(CommandError::bad_argument("parts", "choose symbols on one sheet"));
            }
            slots.push((
                (s.position.x as f64 - base.position.x as f64) * scale,
                (s.position.y as f64 - base.position.y as f64) * scale,
            ));
        }
    } else {
        let pitch = positive(args.opt_number("pitch_mm").unwrap_or_default(), "pitch_mm")?;
        let cols = if kind == "grid" {
            args.opt_int("columns")
                .filter(|&c| c > 0)
                .ok_or_else(|| CommandError::bad_argument("columns", "give a positive grid width"))? as usize
        } else {
            parts.len()
        };
        for i in 0..parts.len() {
            let angle = std::f64::consts::TAU * i as f64 / parts.len() as f64;
            slots.push(if kind == "circle" {
                (pitch * angle.cos(), pitch * angle.sin())
            } else {
                ((i % cols) as f64 * pitch, (i / cols) as f64 * pitch)
            });
        }
    }
    let mut moves = Vec::new();
    let mut placed = Vec::new();
    let mut pads = std::collections::HashMap::new();
    for ((_, _, name, fp), (x, y)) in parts.into_iter().zip(slots) {
        let by = V2::new(
            nanometres("at_mm", x + (origin.x as f64 - fp.pos.x as f64) / 1e6)?,
            nanometres("at_mm", y + (origin.y as f64 - fp.pos.y as f64) / 1e6)?,
        );
        let to = translate(fp.pos, by)?;
        placed.push(json!({"ref":name,"from_mm":at_mm(fp.pos),"to_mm":at_mm(to)}));
        moves.push((fp.uuid, by));
        for pad in &fp.pads {
            pads.insert((pad.net, pad.pos.x, pad.pos.y), by);
        }
    }
    apply(
        commit,
        moves,
        Vec::new(),
        |net, p| pads.get(&(net, p.x, p.y)).copied().unwrap_or_default(),
        json!({"placed":placed}),
    )
}

fn translate(p: V2, d: V2) -> Result<V2, CommandError> {
    let add = |a: i32, b: i32| {
        a.checked_add(b)
            .ok_or_else(|| CommandError::Refused("Position outside the board coordinate range".into()))
    };
    Ok(V2::new(add(p.x, d.x)?, add(p.y, d.y)?))
}

fn stretch(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let point = |key| point_mm(key, args.json(key));
    let a = point("start_mm")?;
    let b = point("end_mm")?;
    let by = point("by_mm")?;
    let cross = |p: V2| (b.x as i128 - a.x as i128) * (p.y as i128 - a.y as i128) - (b.y as i128 - a.y as i128) * (p.x as i128 - a.x as i128);
    let side = cross(point("side_mm")?).signum();
    if side == 0 {
        return Err(CommandError::bad_argument("side_mm", "choose a point off the line"));
    }
    let delta = |p| if cross(p).signum() == side { by } else { V2::ZERO };
    let board = commit.design().pcb();
    for fp in &board.footprints {
        let d = delta(fp.pos);
        translate(fp.pos, d)?;
        if let Some(bounds) = footprint_bbox(board, fp, true) {
            translate(V2::new(bounds.left(), bounds.top()), d)?;
            translate(V2::new(bounds.right(), bounds.bottom()), d)?;
        }
    }
    let mut moves = Vec::new();
    let mut edges = Vec::new();
    for (_, item) in commit.design().board_items() {
        match item {
            BoardRef::Track(BoardTrack::Track(_)) => continue,
            BoardRef::Drawing(Drawing::Shape(shape)) if matches!(shape.base.shape, ShapeType::Segment | ShapeType::Rectangle) => {
                let mut base = shape.base.clone();
                base.start = translate(base.start, delta(base.start))?;
                base.end = translate(base.end, delta(base.end))?;
                if base != shape.base {
                    let mut copy = shape.clone();
                    copy.base = base;
                    edges.push((item.uuid(), BoardItem::Drawing(Drawing::Shape(copy))));
                }
            }
            BoardRef::Zone(zone) => {
                let mut outline = zone.outline.clone();
                for chain in &mut outline {
                    if chain.arcs.is_empty() {
                        for p in &mut chain.points {
                            *p = translate(*p, delta(*p))?;
                        }
                    } else if let Some(&first) = chain.points.first() {
                        let d = delta(first);
                        for &p in &chain.points {
                            if delta(p) != d {
                                return Err(CommandError::Refused("The line crosses a curved zone. Move the entire curve together.".into()));
                            }
                            translate(p, d)?;
                        }
                        chain.translate(d);
                    }
                }
                if outline != zone.outline {
                    let mut copy = zone.clone();
                    copy.outline = outline;
                    edges.push((item.uuid(), BoardItem::Zone(copy)));
                }
            }
            _ => {
                if let Some(p) = position(item) {
                    if let BoardRef::Drawing(drawing) = item
                        && let Some(bounds) = crate::pcb::item_bbox::drawing_bbox(board, None, drawing)
                    {
                        for x in [bounds.left(), bounds.right()] {
                            for y in [bounds.top(), bounds.bottom()] {
                                let corner = V2::new(x, y);
                                if matches!(drawing, Drawing::Shape(_)) && delta(corner) != delta(p) {
                                    return Err(CommandError::Refused("The line crosses a shaped drawing. Move it as a whole.".into()));
                                }
                                translate(corner, delta(p))?;
                            }
                        }
                    }
                    translate(p, delta(p))?;
                    moves.push((item.uuid(), delta(p)));
                }
            }
        }
    }

    apply(commit, moves, edges, |_, p| delta(p), Value::Null)
}

fn apply(
    commit: &mut Commit,
    mut moves: Vec<(Kiid, V2)>,
    mut edits: Vec<(Kiid, BoardItem)>,
    shift: impl Fn(i32, V2) -> V2,
    output: Value,
) -> Result<(), CommandError> {
    let board = commit.design().pcb();
    moves.retain(|(_, by)| *by != V2::ZERO);
    for track in &board.tracks {
        let BoardTrack::Track(t) = track else { continue };
        let mut next = t.clone();
        next.start = translate(t.start, shift(t.net, t.start))?;
        next.end = translate(t.end, shift(t.net, t.end))?;
        if let Some(mid) = t.mid {
            if shift(t.net, t.start) != shift(t.net, mid) || shift(t.net, t.end) != shift(t.net, mid) {
                return Err(CommandError::Refused(
                    "The move would deform a copper arc. Move the entire arc together.".into(),
                ));
            }
            next.mid = Some(translate(mid, shift(t.net, mid))?);
        }
        if next.start == next.end && t.start != t.end {
            return Err(CommandError::Refused("The move would collapse a trace.".into()));
        }
        if next != *t {
            edits.push((t.uuid, BoardItem::Track(BoardTrack::Track(next))));
        }
    }
    let ids: Vec<_> = moves.iter().map(|m| m.0).chain(edits.iter().map(|e| e.0)).collect();
    let changed: BTreeSet<_> = ids.iter().copied().collect();
    if board.groups.iter().any(|g| g.members.iter().any(|id| changed.contains(id)))
        || board
            .generators
            .iter()
            .any(|g| changed.contains(&g.uuid) || g.members.iter().any(|id| changed.contains(id)))
    {
        return Err(CommandError::Refused(
            "The move touches grouped or generated items. Ungroup them or move the line.".into(),
        ));
    }
    pcb_align::refuse_locked(commit, &ids)?;
    let job = commit.run_job_arc();
    let inputs = RouterInputs::of(commit.design(), commit.project(), None, None);
    let guard = Guard::new(inputs.board_file(), &inputs, board, &job).ok_or_else(|| CommandError::Refused("Could not check the original board".into()))?;
    for (id, by) in moves {
        commit.modify(DocId::Board, id, |item| item.move_by(by))?;
    }
    for (id, item) in edits {
        commit.replace(DocId::Board, id, Item::Board(item))?;
    }
    let mut filled = commit.design().pcb().clone();
    crate::core::pcb_route_auto::planes::refill(&mut filled, &inputs, &job, false).map_err(CommandError::Refused)?;
    let joins = crate::core::pcb_route_check::Joins::new(&filled);
    if !guard.harms_poured(&filled, &joins, &job).is_some_and(|harms| harms.is_empty()) {
        return Err(CommandError::Refused(
            "Could not verify that all connections survive without new board errors. Try more space or a smaller move.".into(),
        ));
    }
    if !filled.zones.is_empty() {
        crate::core::zone_merge::merge_filled(commit, &filled)?;
    }
    commit.output(if output.is_null() { json!({"moved":ids.len()}) } else { output });
    Ok(())
}

fn probe(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let board = commit.design().pcb();
    let diameter = nanometres("diameter_mm", positive(args.number("diameter_mm"), "diameter_mm")?)?;
    let mut guard = None;
    let mut contacts = None;
    let job = commit.run_job_arc();
    let inputs = RouterInputs::of(commit.design(), commit.project(), None, None);
    let radius = diameter / 2 + diameter % 2;
    let bodies: Vec<_> = board
        .footprints
        .iter()
        .filter(|fp| fp.attributes & crate::pcb::footprint::FP_DNP == 0)
        .filter_map(|fp| Some((fp.uuid, fp.layer, footprint_bbox(board, fp, false)?)))
        .collect();
    let clear = |at, layer, own| {
        !bodies
            .iter()
            .any(|&(id, side, bounds)| Some(id) != own && side == layer && bounds.intersects_circle(at, radius))
    };
    let mut suggestions = Vec::new();
    let mut report = Vec::new();
    let mut missing = Vec::new();
    for name in args.texts("nets").iter().collect::<BTreeSet<_>>() {
        let mut best = None;
        for fp in &board.footprints {
            for pad in &fp.pads {
                if !matches!(pad.attribute, crate::pcb::pad::PadAttrib::Smd | crate::pcb::pad::PadAttrib::Conn)
                    || pad.net <= 0
                    || board.net_name(pad.net) != name
                {
                    continue;
                }
                for (cu, mask, side) in [(F_CU, F_MASK, "front"), (B_CU, B_MASK, "back")] {
                    if !pad.padstack.layer_set.contains(cu) || !pad.padstack.layer_set.contains(mask) {
                        continue;
                    }
                    use crate::pcb::padstack::PadShape;
                    if !matches!(pad.shape(cu), PadShape::Circle | PadShape::Oval | PadShape::Rectangle | PadShape::RoundRect) {
                        continue;
                    }
                    let size = pad.size(cu);
                    let width = size.x.min(size.y) + 2 * pad.solder_mask_expansion(board, Some(fp), mask).min(0);
                    let rank = (pad.property == crate::pcb::pad::PadProp::Testpoint || fp.reference().starts_with("TP"), width);
                    let at = pad.shape_pos(cu);
                    let bare =
                        rank.0 || fp.attributes & crate::pcb::footprint::FP_DNP != 0 || (fp.pads.len() == 1 && fp.models.is_empty() && fp.drawings.is_empty());
                    if !bare && fp.layer == cu || !clear(at, cu, Some(fp.uuid)) {
                        continue;
                    }
                    if width >= diameter && best.as_ref().is_none_or(|(old, _, _)| rank > *old) {
                        best = Some((
                            rank,
                            json!({"net":name,"ref":fp.reference(),"pad":pad.number,"side":side,"at_mm":at_mm(at)}),
                            json!({"at":[at.x,at.y],"items":[pad.uuid.to_string()],"message":format!("{name} · {} pad {} · {side}",fp.reference(),pad.number)}),
                        ));
                    }
                }
            }
        }
        if let Some((_, point, row)) = best {
            suggestions.push(point);
            report.push(row);
            continue;
        }
        let mut found = false;
        'tracks: for item in &board.tracks {
            let BoardTrack::Track(track) = item else { continue };
            if track.net <= 0 || board.net_name(track.net) != name || track.mid.is_some() || track.locked || !matches!(track.layer, F_CU | B_CU) {
                continue;
            }
            let side = if track.layer == F_CU { "front" } else { "back" };
            let step = |a: i32, b: i32, i: i64| (a as i64 + (b as i64 - a as i64) * i / 8) as i32;
            for i in [4, 2, 6, 1, 3, 5, 7] {
                let at = V2::new(step(track.start.x, track.end.x, i), step(track.start.y, track.end.y, i));
                if !clear(at, track.layer, None)
                    || board
                        .tracks
                        .iter()
                        .any(|other| matches!(other, BoardTrack::Via(_)) && crate::pcb::item_bbox::track_bbox(board, other).intersects_circle(at, radius))
                {
                    continue;
                }
                let check = guard.get_or_insert_with(|| Guard::new(inputs.board_file(), &inputs, board, &job));
                let Some(check) = check else {
                    return Err(CommandError::Refused("Could not verify probe clearance".into()));
                };
                let candidate = contacts.get_or_insert_with(|| board.clone());
                let mut contact = track.clone();
                contact.uuid = Kiid::random();
                contact.start = at;
                contact.end = translate(at, V2::new(1, 0))?;
                contact.width = diameter;
                contact.has_solder_mask = true;
                contact.local_solder_mask_margin = Some(0);
                candidate.tracks.push(BoardTrack::Track(contact));
                if !check.passes(candidate, &job) {
                    candidate.tracks.pop();
                    continue;
                }
                suggestions.push(json!({"net":name,"trace":track.uuid.to_string(),"at_mm":at_mm(at),"side":side,"diameter_mm":args.number("diameter_mm")}));
                report.push(json!({"at":[at.x,at.y],"items":[track.uuid.to_string()],"message":format!("{name} · New {side} contact at {:.3}, {:.3} mm",at.x as f64/1e6,at.y as f64/1e6)}));
                found = true;
                break 'tracks;
            }
        }
        if !found {
            missing.push(name);
            report.push(json!({"severity":"warning","message":format!("{name} · No suitable pad")}))
        }
    }
    commit.output(json!({"report":report,"suggestions":suggestions,"missing":missing}));
    Ok(())
}
