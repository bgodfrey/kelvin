use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::fab::stitch::{self, Along, Request, Setting};
use crate::pcb::board::Board;
use crate::kiid::Kiid;
use crate::pcb::layer::Lset;
use crate::pcb::track::{BoardTrack, Via};

use super::args::{ArgDef, ArgKind, Args};
use super::commands::{CommandDef, merge_filled};
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_item::BoardItem;
use super::pcb_route_tune::open_edges;
use super::CommandError;

pub(super) const STITCH_VIAS: CommandDef = CommandDef {
    name: "board.stitch_vias",
    effects: &[],
    title: "Add stitching vias",
    description: "Places free through vias for a net at an even spacing on both sides of a trace, along the board edge, along a copper zone's \
                  outline or in a grid over its filled copper, in one undo step. A via is placed only where the net has zone copper outline on two or more \
                  layers; with along area, only where its pad lies whole in the zone's filled copper on each layer, so never in a void or on a thermal spoke. Places that would break a clearance, hole, keepout or edge rule are skipped: the board is \
                  checked with the full DRC and refilled zones, and a via behind a new violation is taken out again. \
                  Zones are refilled. The output counts the places tried, skipped and filled, the violations \
                  before and after (equal or fewer: no placed via broke a rule), how many placed vias the filled zones \
                  of the net reach on each layer (connected), and the vias reached on fewer than two layers (isolated). opens counts the connections of the net that are still open afterwards, such as copper islands that no via joins. removed_for counts, by DRC rule, the violations that took vias out. After 8 rounds that still find a new violation, nothing is placed and gave_up is true.",
    args: &[
        ArgDef::new("net", ArgKind::Text, "The net name. Required when along is edge, trace, vias or tracks. When along is zone or area, it narrows the zones to choose from and may be left out if zone names one or the board has one copper zone."),
        ArgDef::new("along", ArgKind::Text, "Where the vias go: two rows beside a trace, a row along the board edge, a row along the outline of a zone, a grid over the filled copper of a zone (area), one beside each via of the nets in signals that has none near it (vias), or a row on both sides of their tracks on the outer layers (tracks).").values(&["edge", "zone", "area", "vias", "tracks", "trace"]).default("\"edge\""),
        ArgDef::new("signals", ArgKind::Texts, "The nets or net classes whose vias or tracks get vias of net beside them, such as [\"CLK\", \"RF50\"]. Required when along is vias or tracks."),
        ArgDef::new("make_room", ArgKind::Bool, "Only with along vias: where a signal via has no room for a via of net beside it, move up to two other nets out of the way. Their tracks there are taken off and routed again. A move stays only if no connection is left open, no rule is broken more often and the signals do not run further over missing plane copper. Locked tracks and pads never move. made_room in the output names the vias and the moved nets, and counts the vias that were not tried because time ran short: call again for those. false when not given."),
        ArgDef::new("follow", ArgKind::Bool, "Keep generated vias in sync with the board in Kelvin. Defaults to true for trace fences. Not with along vias or tracks."),
        ArgDef::new("trace", ArgKind::Id, "Trace segment UUID for along trace. Offset is measured from its centre line."),
        ArgDef::new("zone", ArgKind::Id, "The copper zone to follow or fill when along is zone or area. Left out, the only copper zone (of net, if given); several are refused."),
        ArgDef::new("spacing", ArgKind::Integer, "The distance from one via to the next in nanometres, 2000000 when not given."),
        ArgDef::new("offset", ArgKind::Integer, "How far inside the edge, the zone outline or, for area, the filled copper the via centres lie, in nanometres. When not given: the copper to edge clearance (along the edge only) plus half the via plus 0.25 mm. For area, never less than half the via. For vias, the most room between the edges of the two vias, 1 mm when not given; for tracks, the room between the track and the vias, 0.2 mm when not given; where a place is blocked, up to 0.8 mm more."),
        ArgDef::new("diameter", ArgKind::Integer, "The via diameter in nanometres, given with drill. When not given: the via size of the net's class if it meets the board's minimum via diameter, annular width and drill, else the first predefined via size that does, else the class size raised to them."),
        ArgDef::new("drill", ArgKind::Integer, "The drill diameter in nanometres, given with diameter. Left out with diameter, the via size is chosen as diameter describes."),
        ArgDef::new("fill_gaps", ArgKind::Bool, "Where a place is blocked, try spots up to 1 mm nearer to or further from the edge and between the places (for area, spots between the grid points), keeping 0.8 of the spacing, so that no gap that has room is left. Left out, false."),
        ArgDef::new("keep_away", ArgKind::Json, "Nets that the vias stay further from than the design rules ask, such as [{\"net\":\"RF_ANT\",\"distance\":560000}]. distance is in nanometres, from the edge of the via to the copper of that net on any layer: tracks, pads, vias, filled zones and copper shapes. Left out, only the design rules count."),
    ],
    kicad_actions: &[],
    run: stitch_vias,
};

fn length(args: &Args, name: &str) -> Result<Option<i32>, CommandError> {
    args.opt_int(name)
        .map(|value| i32::try_from(value).ok().filter(|value| *value >= 0).ok_or_else(|| CommandError::argument(name, format!("{value} is out of range"))))
        .transpose()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeepAway {
    net: String,
    distance: i32,
}

fn keep_away(board: &Board, args: &Args, own: i32) -> Result<Vec<(i32, i32)>, CommandError> {
    let invalid = |message: String| CommandError::argument("keep_away", message);
    let Some(given) = args.opt_json("keep_away").filter(|given| !given.is_null()) else { return Ok(Vec::new()) };
    let rows: Vec<KeepAway> = serde_json::from_value(given.clone()).map_err(|error| invalid(error.to_string()))?;
    rows.into_iter()
        .map(|KeepAway { net: name, distance }| {
            let net = stitch::net_code(board, &name).map_err(|error| invalid(error.to_string()))?;
            if net == own {
                return Err(invalid(format!("{name:?} is the net of the vias")));
            }
            if distance < 0 {
                return Err(invalid(format!("the distance to {name:?} is below zero")));
            }
            Ok((net, distance))
        })
        .collect()
}

fn connections(board: &Board, net: i32, vias: &[Via]) -> (Value, Value) {
    let zones: Vec<_> = board.zones.iter().filter(|zone| !zone.is_rule_area && zone.net == net).collect();
    let mut counted: BTreeMap<String, usize> = BTreeMap::new();
    let mut reached = vec![0usize; vias.len()];
    for layer in zones.iter().fold(Lset::EMPTY, |all, zone| all.or(zone.layers)).copper_only().seq() {
        let count = counted.entry(layer.standard_name()).or_default();
        for (via, layers) in vias.iter().zip(&mut reached) {
            if zones.iter().any(|zone| zone.layers.contains(layer) && zone.hit_test_filled_area(layer, via.pos, 0)) {
                *count += 1;
                *layers += 1;
            }
        }
    }
    let alone: Vec<[f64; 2]> = vias.iter().zip(&reached).filter(|(_, layers)| **layers < 2).take(10).map(|(via, _)| [f64::from(via.pos.x) / 1e6, f64::from(via.pos.y) / 1e6]).collect();
    (json!(counted), json!(alone))
}

fn request(commit: &Commit, board: &Board, args: &Args) -> Result<Request, CommandError> {
    let size = match (length(args, "diameter")?, length(args, "drill")?) {
        (Some(diameter), Some(drill)) => Some((diameter, drill)),
        (None, None) => None,
        (Some(_), None) => return Err(CommandError::bad_argument("drill", "give the drill with the diameter")),
        (None, Some(_)) => return Err(CommandError::bad_argument("diameter", "give the diameter with the drill")),
    };
    let spacing = length(args, "spacing")?.unwrap_or(stitch::DEFAULT_SPACING);
    let offset = length(args, "offset")?;
    let refused = |error: crate::fab::FabError| CommandError::Refused(error.to_string());
    let (net, along) = match args.text("along") {
        row @ ("edge" | "trace" | "vias" | "tracks") => {
            let name = args.opt_text("net").ok_or_else(|| CommandError::bad_argument("net", "name the net of the vias"))?;
            let along = match row {
                "vias" => Along::Vias,
                "tracks" => Along::Tracks,
                "trace" => Along::Trace(args.opt_id("trace").ok_or_else(|| CommandError::bad_argument("trace", "select a trace"))?),
                _ => Along::Edge,
            };
            (stitch::net_code(board, name).map_err(refused)?, along)
        }
        followed => {
            let (net, zone) = stitch::zone_for(board, args.opt_text("net"), args.opt_id("zone")).map_err(refused)?;
            (net, if followed == "area" { Along::Area(zone) } else { Along::Zone(zone) })
        }
    };
    let keep_away = keep_away(board, args, net)?;
    let beside = matches!(along, Along::Vias | Along::Tracks);
    let signals = match args.opt_texts("signals") {
        Some(names) if beside => setting(commit, |setting| stitch::signal_nets(board, setting, names))?.map_err(refused)?,
        None if beside => return Err(CommandError::bad_argument("signals", "name the nets or net classes that get vias beside them")),
        _ => Vec::new(),
    };
    if signals.contains(&net) {
        return Err(CommandError::argument("signals", format!("{:?} is the net of the vias", board.net_name(net))));
    }
    if beside && args.opt_bool("follow") == Some(true) {
        return Err(CommandError::bad_argument("follow", "vias beside signals are placed once"));
    }
    Ok(Request { net, along, spacing, offset, size, fill_gaps: args.opt_bool("fill_gaps").unwrap_or(false), keep_away, signals })
}

fn setting<T>(commit: &Commit, use_it: impl FnOnce(&Setting) -> T) -> Result<T, CommandError> {
    let design = commit.design();
    let Some((path, _)) = &design.board else {
        return Err(CommandError::Refused("the project has no board".into()));
    };
    let rules_file = design.drc_rules_file().map(|file| file.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(use_it(&Setting { path, project: commit.project_file().ok(), rules: design.drc_rules.as_deref(), rules_file: &rules_file, teardrops: !design.keep_nets_on_commit }))
}

fn generate(commit: &Commit, board: &Board, request: &Request) -> Result<stitch::Stitched, CommandError> {
    setting(commit, |setting| stitch::stitch(board, setting, request))?.map_err(|error| CommandError::Refused(error.to_string()))
}

const PREFIX: &str = "Kelvin.Stitch.";

fn via_id(key: &str, via: &Via) -> Kiid {
    Kiid::from_name(&format!("{key}/{}/{}", via.pos.x, via.pos.y))
}

pub(super) fn rename_nets(commit: &mut Commit, before: &[String], after: &[String]) -> Result<(), CommandError> {
    let changes: BTreeMap<_, _> = before.iter().zip(after).filter(|(old, new)| old != new).map(|(old, new)| (old.as_str(), new)).collect();
    commit.edit_board_settings(|settings| {
        for (key, value) in &mut settings.properties {
            if key.strip_prefix(PREFIX).and_then(Kiid::parse).is_none() {
                continue;
            }
            let Ok(mut recipe) = serde_json::from_str::<Value>(value) else { continue };
            let rename = |row: &mut Value| {
                let Some(Value::String(name)) = row.get_mut("net") else { return false };
                let Some(new) = changes.get(name.as_str()) else { return false };
                name.clone_from(*new);
                true
            };
            let mut changed = rename(&mut recipe);
            if let Some(rows) = recipe.get_mut("keep_away").and_then(Value::as_array_mut) {
                for row in rows {
                    changed |= rename(row);
                }
            }
            if changed {
                *value = recipe.to_string();
            }
        }
        Ok(())
    })
}

pub(super) fn refresh(commit: &mut Commit) -> Result<(), CommandError> {
    if !commit.changes_teardrop_inputs() {
        return Ok(());
    }
    let Some((_, board)) = &commit.design().board else { return Ok(()) };
    let jobs: Vec<_> = board.properties.iter().filter(|(key, _)| key.strip_prefix(PREFIX).and_then(Kiid::parse).is_some()).map(|(key, value)| (key.clone(), value.clone())).collect();
    let origin = board.kicad11.clone();
    for (key, value) in jobs {
        if origin.iter().flat_map(|o| &o.stitches).any(|a| a.locked && key == format!("{PREFIX}{}", a.id)) { continue }
        let Ok(json) = serde_json::from_str::<Value>(&value) else { continue };
        let Ok(args) = Args::parse(STITCH_VIAS.args, &json) else { continue };
        super::board_required::command(commit.design(), STITCH_VIAS.name, &json)?;
        let board = commit.design().pcb();
        let deleted = args.opt_id("trace").is_some_and(|id| !board.tracks.iter().any(|t| t.uuid() == id))
            || args.opt_id("zone").is_some_and(|id| !board.zones.iter().any(|z| z.uuid == id));
        if deleted {
            let locked = board.group_locked_items();
            let ids: Vec<_> = board.tracks.iter().filter_map(|t| match t {
                BoardTrack::Via(v) if v.is_free && !v.locked && !locked.contains(&v.uuid) && v.uuid == via_id(&key, v) => Some(v.uuid),
                _ => None,
            }).collect();
            for id in ids { commit.remove(DocId::Board, id)?; }
            commit.edit_board_settings(|settings| { settings.properties.remove(&key); Ok(()) })?;
            refill(commit)?;
            continue;
        }
        let req = request(commit, board, &args)?;
        update(commit, req, |v| v.uuid == via_id(&key, v), |v| via_id(&key, v))?;
    }
    for area in origin.iter().flat_map(|o| &o.stitches).filter(|area| !area.locked && !area.linked) {
        super::board_required::command(commit.design(), STITCH_VIAS.name, &Value::Null)?;
        let board = commit.design().pcb();
        let net = stitch::net_code(board, &area.net).map_err(|e| CommandError::Refused(e.to_string()))?;
        let size = board.tracks.iter().find_map(|t| match t {
            BoardTrack::Via(v) if area.members.contains_key(&v.uuid) => Some((v.padstack.copper_layer(crate::pcb::layer::F_CU).shape.size.x, v.padstack.drill.size.x)),
            _ => None,
        });
        let req = Request { along: Along::Native(area.id), net, spacing: area.pitch, size: area.size.or(size), offset: None, fill_gaps: false, keep_away: Vec::new(), signals: Vec::new() };
        let original: BTreeMap<_,_> = area.members.iter().map(|(&id,&p)| (p,id)).collect();
        let identity = |v: &Via| original.get(&v.pos).copied().unwrap_or_else(|| area.via_id(v.pos));
        update(commit, req, |v| v.uuid == identity(v), identity)?;
    }
    Ok(())
}

fn refill(commit: &mut Commit) -> Result<(), CommandError> {
    super::zone_merge::fill_zones(commit, crate::progress_reporter::ProgressReporter::new(1))?;
    let _ = commit.take_output();
    Ok(())
}

fn update(commit: &mut Commit, req: Request, owned: impl Fn(&Via) -> bool, identity: impl Fn(&Via) -> Kiid) -> Result<(), CommandError> {
    let mut base = commit.design().pcb().clone();
    let mut old = std::collections::BTreeSet::new();
    let locked = base.group_locked_items();
    base.tracks.retain(|item| {
        if let BoardTrack::Via(via) = item {
            if via.is_free && !via.locked && !locked.contains(&via.uuid) && via.net == req.net && owned(via) {
                old.insert(via.uuid);
                return false;
            }
        }
        true
    });
    let mut result = generate(commit, &base, &req)?;
    if result.counts.gave_up {
        return Err(CommandError::Refused("could not refresh stitching safely".into()));
    }
    let reserved: std::collections::HashSet<_> = base.tracks.iter().map(BoardTrack::uuid).collect();
    let mut add = Vec::new();
    for mut via in result.vias.drain(..) {
        via.uuid = identity(&via);
        if !reserved.contains(&via.uuid) && !old.remove(&via.uuid) {
            add.push(via);
        }
    }
    if old.is_empty() && add.is_empty() {
        return Ok(());
    }
    for id in old {
        commit.remove(DocId::Board, id)?;
    }
    for via in add {
        commit.add(DocId::Board, Item::Board(BoardItem::Track(BoardTrack::Via(via))))?;
    }
    refill(commit)
}

fn stitch_vias(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let Some((_, board)) = &commit.design().board else { return Err(CommandError::Refused("the project has no board".into())) };
    let req = request(commit, board, args)?;
    let Request { net, along, spacing, .. } = req;
    let beside = matches!(along, Along::Vias | Along::Tracks);
    let make_room = args.opt_bool("make_room").unwrap_or(false);
    if make_room && along != Along::Vias {
        return Err(CommandError::bad_argument("make_room", "make_room needs along vias"));
    }
    let mut stitched = generate(commit, board, &req)?;
    let left_out = if beside && crate::backplane::compatible() { setting(commit, |setting| super::stitch_room::keep_returns(board, setting, &req.signals, &mut stitched))? } else { 0 };
    let room = if make_room {
        let filled = stitched.filled.take();
        Some(setting(commit, |setting| {
            let start = filled.unwrap_or_else(|| stitch::with_vias(board, &[], setting));
            super::stitch_room::make(commit, setting, &req, (stitched.diameter, stitched.drill), start)
        })??)
    } else {
        None
    };
    let follow = args.opt_bool("follow").unwrap_or(matches!(along, Along::Trace(_)));
    let recipe = if follow && !stitched.counts.gave_up {
        let key = format!("{PREFIX}{}", Kiid::random());
        for via in &mut stitched.vias {
            via.uuid = via_id(&key, via);
        }
        let mut value = json!({"net":board.net_name(net), "along":args.text("along"), "spacing":spacing, "diameter":stitched.diameter, "drill":stitched.drill, "fill_gaps":req.fill_gaps});
        if let Some(offset) = req.offset { value["offset"] = json!(offset); }
        if let Some(away) = args.opt_json("keep_away") { value["keep_away"] = away.clone(); }
        match along {
            Along::Trace(id) => value["trace"] = json!(id.to_string()),
            Along::Area(id) | Along::Zone(id) => value["zone"] = json!(id.to_string()),
            Along::Native(_) | Along::Edge | Along::Vias | Along::Tracks => {}
        }
        Some((key, value.to_string()))
    } else {
        None
    };
    let mut report = json!({
        "net": board.net_name(net),
        "diameter": stitched.diameter,
        "drill": stitched.drill,
        "spacing": spacing,
        "offset": stitched.offset,
        "places_tried": stitched.counts.candidates,
        "skipped_without_room": stitched.counts.no_room,
        "removed_by_drc": stitched.counts.removed_by_drc,
        "placed": stitched.vias.len(),
        "drc_rounds": stitched.counts.rounds,
        "gave_up": stitched.counts.gave_up,
        "violations_before": stitched.counts.violations_before,
        "violations_after": stitched.counts.violations_after,
    });
    if left_out > 0 {
        report["left_out_for_return_paths"] = json!(left_out);
    }
    if matches!(along, Along::Trace(_)) {
        report["blocked"] = stitched.blocked.iter().map(|(at, reason)| json!({"at": [at.x, at.y], "reason": reason})).collect();
    }
    if !stitched.counts.removed_for.is_empty() {
        report["removed_for"] = json!(stitched.counts.removed_for);
    }
    if !stitched.refused.is_empty() {
        report["warnings"] = stitched.refused.iter().map(|&zone| crate::pcb::zone_fill::refused_zone_warning(zone)).collect::<Vec<_>>().into();
    }
    if let Some(room) = room {
        report["made_room"] = room.report;
        report["violations_after"] = json!(room.violations);
        let placed: Vec<Via> = stitched.vias.into_iter().chain(room.vias).collect();
        report["placed"] = json!(placed.len());
        if !placed.is_empty() {
            let (connected, isolated) = connections(&room.board, net, &placed);
            report["connected"] = connected;
            report["isolated"] = isolated;
            super::stitch_room::land(commit, room.board)?;
        }
        commit.output(report);
        return Ok(());
    }
    if stitched.vias.is_empty() {
        let counts = &stitched.counts;
        let why = if counts.gave_up {
            format!("gave up after {} rounds: a new violation kept taking vias out", counts.rounds)
        } else if !counts.removed_for.is_empty() {
            format!("every candidate via was taken out by DRC ({})", counts.removed_for.keys().copied().collect::<Vec<_>>().join(", "))
        } else if counts.candidates == 0 && beside {
            format!("nothing to add: every place beside these signals has a via of {} already, or they have no such copper", board.net_name(net))
        } else if counts.candidates == 0 {
            "no place along the edge or zone outline, or in the filled copper, had room for a via".to_string()
        } else {
            format!("no via fit: {} places tried, {} without room, {} removed by DRC", counts.candidates, counts.no_room, counts.removed_by_drc)
        };
        report["left"] = json!([{ "what": format!("stitching vias on {}", board.net_name(net)), "why": why, "fix": "try fill_gaps: true or a larger spacing" }]);
    }
    if let Some(filled) = &stitched.filled {
        let (connected, isolated) = connections(filled, net, &stitched.vias);
        report["connected"] = connected;
        report["isolated"] = isolated;
        merge_filled(commit, filled)?;
        for via in stitched.vias {
            commit.add(DocId::Board, Item::Board(BoardItem::Track(BoardTrack::Via(via))))?;
        }
    }
    report["opens"] = json!(open_edges(commit.design().pcb(), net));
    if let Some((key, value)) = recipe {
        report["association"] = json!(key);
        commit.edit_board_settings(|settings| {
            settings.properties.insert(key, value);
            Ok(())
        })?;
    }
    commit.output(report);
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::geom::V2;
    use crate::pcb::layer::{B_CU, F_CU};
    use crate::pcb::track::{BoardTrack, Via};

    use super::super::pcb_tests::{PAD, board, call, footprint};
    use super::super::{DocId, Engine};

    fn stitched_board() -> Engine {
        let mut engine = board("stitch", "");
        let zone = "(zone (net \"GND\") (layers \"F.Cu\" \"B.Cu\") (uuid \"dddddddd-0000-4000-8000-000000000001\") (hatch edge 0.5) \
                    (connect_pads (clearance 0.2)) (min_thickness 0.2) (filled_areas_thickness no) (fill (thermal_gap 0.3) (thermal_bridge_width 0.3)) \
                    (polygon (pts (xy 0 0) (xy 20 0) (xy 20 10) (xy 0 10))))";
        let edge = "(gr_rect (start 0 0) (end 20 10) (stroke (width 0.1) (type default)) (fill no) (layer \"Edge.Cuts\") (uuid \"dddddddd-0000-4000-8000-000000000002\"))";
        let track = "(segment (start 1 1.1) (end 19 1.1) (width 0.2) (layer \"F.Cu\") (net \"SIG\") (uuid \"dddddddd-0000-4000-8000-000000000003\"))";
        let calls: Vec<_> = [edge, zone, track].iter().map(|text| call("item.add", json!({ "document": "b.kicad_pcb", "text": text }))).collect();
        engine.apply_batch(&calls).unwrap();
        engine
    }

    fn vias(engine: &Engine) -> Vec<Via> {
        engine.design().pcb().tracks.iter().filter_map(|item| match item {
            BoardTrack::Via(via) => Some(via.clone()),
            BoardTrack::Track(_) => None,
        }).collect()
    }

    #[test]
    fn stitching_keeps_clear_of_other_nets_and_undoes_in_one_step() {
        let mut engine = stitched_board();
        let before = engine.design().render(DocId::Board);
        let applied = engine.apply_batch(&[call("board.stitch_vias", json!({ "net": "GND" }))]).unwrap();
        let report = &applied.output[0];
        let vias = vias(&engine);
        assert!(vias.len() > 10, "{report}");
        assert_eq!(report["placed"], vias.len(), "{report}");
        assert!(vias.iter().all(|via| via.is_free && engine.design().pcb().net_name(via.net) == "GND"));
        let radius = report["diameter"].as_i64().unwrap() as i32 / 2;
        assert!(vias.iter().all(|via| (via.pos.y - 1_100_000).abs() >= radius + 100_000 + 200_000 || via.pos.x < 1_000_000 || via.pos.x > 19_000_000), "{report}");
        assert_eq!(report["violations_after"], report["violations_before"], "{report}");
        engine.undo().unwrap();
        assert_eq!(engine.design().render(DocId::Board), before);

        let trace = "dddddddd-0000-4000-8000-000000000003";
        let fence = json!({"net":"GND", "along":"trace", "trace":trace, "offset":1000000, "keep_away":[{"net":"SIG","distance":200000}]});
        let applied = engine.apply_batch(&[call("board.stitch_vias", fence)]).unwrap();
        let key = applied.output[0]["association"].as_str().unwrap();
        let original = engine.design().pcb().properties[key].clone();
        engine.apply_batch(&[call("board.rename_nets", json!({"names":{"GND":"SIG","SIG":"GND"}}))]).unwrap();
        let recipe: Value = serde_json::from_str(&engine.design().pcb().properties[key]).unwrap();
        assert_eq!(recipe["net"], "SIG");
        assert_eq!(recipe["keep_away"][0]["net"], "GND");
        engine.undo().unwrap();
        assert_eq!(engine.design().pcb().properties[key], original);
        let fence = self::vias(&engine);
        assert!(fence.len() > 2);
        let ids = [fence[0].uuid.to_string(), fence[1].uuid.to_string()];
        engine.apply_batch(&[call("board_item.lock", json!({"ids":[ids[0]], "mode":"lock"}))]).unwrap();
        engine.apply_batch(&[call("board_item.group", json!({"ids":ids}))]).unwrap();
        assert!(engine.design().pcb().group_locked_items().contains(&fence[1].uuid));
        assert!(!self::vias(&engine).iter().find(|v| v.uuid == fence[1].uuid).unwrap().locked);
        engine.apply_batch(&[call("item.delete", json!({"ids":[trace]}))]).unwrap();
        assert_eq!(self::vias(&engine).iter().map(|v| v.uuid.to_string()).collect::<Vec<_>>(), ids);
        assert!(!engine.design().pcb().properties.contains_key(key));
    }

    #[test]
    fn an_area_grid_puts_every_via_pad_whole_into_filled_copper_on_every_layer_and_off_the_thermal_spokes() {
        for on_the_pad in [true, false] {
            let mut engine = stitched_board();
            let own = if on_the_pad { "(thermal_bridge_width 1.5) (thermal_gap 2)" } else { "" };
            let pad = footprint(&format!("(pad \"1\" smd rect (at 0 -4.5) (size 2 2) (layers \"F.Cu\") (net \"GND\") {own} (uuid \"{PAD}\"))"));
            engine.apply_batch(&[call("item.add", json!({ "document": "b.kicad_pcb", "text": pad }))]).unwrap();
            if !on_the_pad {
                let zone = engine.design().pcb().zones[0].uuid.to_string();
                engine.apply_batch(&[call("board.edit_zone", json!({ "selection": [zone], "thermal_gap": 2_000_000, "spoke_width": 1_500_000 }))]).unwrap();
            }
            let applied = engine.apply_batch(&[call("board.stitch_vias", json!({ "along": "area", "spacing": 1_000_000, "offset": if on_the_pad { json!(null) } else { json!(0) } }))]).unwrap();
            let report = &applied.output[0];
            let (placed, board) = (vias(&engine), engine.design().pcb());
            assert!(placed.len() > 60, "{report}");
            assert_eq!(report["isolated"], json!([]), "{report}");
            assert!(report["violations_after"].as_u64() <= report["violations_before"].as_u64(), "{report}");
            let radius = report["diameter"].as_f64().unwrap() / 2.0 - f64::from(board.design.max_error);
            assert!([F_CU, B_CU].iter().all(|&layer| board.zones[0].hit_test_filled_area(layer, V2::new(8_000_000, 5_500_000), 0)), "the test board has no spoke for a via to land on");
            for via in &placed {
                let rim = (0..16).map(|step| f64::from(step) * std::f64::consts::PI / 8.0).map(|angle| V2::new(via.pos.x + (radius * angle.cos()) as i32, via.pos.y + (radius * angle.sin()) as i32));
                for at in rim {
                    assert!([F_CU, B_CU].iter().all(|&layer| board.zones[0].hit_test_filled_area(layer, at, 0)), "{:?} reaches out of the copper at {at:?}", via.pos);
                }
                let to_pad = f64::from(((via.pos.x - 10_000_000).abs() - 1_000_000).max(0)).hypot(f64::from(((via.pos.y - 5_500_000).abs() - 1_000_000).max(0)));
                assert!(to_pad >= 2_000_000.0, "{:?} is on the thermal relief", via.pos);
            }
        }
    }

    #[test]
    fn an_area_takes_no_via_over_a_void_on_another_layer_of_its_zone_or_of_a_second_zone() {
        let zone = |id: usize, keepout: &str, corners: &str| format!("(zone (net \"{}\") (layer \"B.Cu\") (uuid \"dddddddd-0000-4000-8000-00000000001{id}\") (hatch edge 0.5) (connect_pads (clearance 0.2)) (min_thickness 0.2) {keepout} (fill (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts {corners})))", if keepout.is_empty() { "GND" } else { "" });
        let bottom = zone(1, "", "(xy 0 0) (xy 20 0) (xy 20 10) (xy 0 10)");
        let void = zone(2, "(keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour not_allowed) (footprints allowed))", "(xy 4 3) (xy 16 3) (xy 16 7) (xy 4 7)");
        for (second, offset) in [(true, json!(null)), (true, json!(0)), (false, json!(null))] {
            let mut engine = stitched_board();
            let top = engine.design().pcb().zones[0].uuid.to_string();
            engine.apply_batch(&[call("item.add", json!({ "document": "b.kicad_pcb", "text": void }))]).unwrap();
            if second {
                engine.apply_batch(&[call("board.edit_zone", json!({ "selection": [top], "layers": ["F.Cu"] })), call("item.add", json!({ "document": "b.kicad_pcb", "text": bottom }))]).unwrap();
                let several = engine.apply_batch(&[call("board.stitch_vias", json!({ "net": "GND", "along": "area" }))]).unwrap_err();
                assert!(several.error.to_string().contains("several zones match"), "{}", several.error);
            }
            let applied = engine.apply_batch(&[call("board.stitch_vias", json!({ "along": "area", "zone": top, "spacing": 1_000_000, "offset": offset }))]).unwrap();
            let report = &applied.output[0];
            assert_eq!((&report["isolated"], &report["skipped_without_room"], &report["removed_by_drc"]), (&json!([]), &json!(0), &json!(0)), "{report}");
            let placed = vias(&engine);
            assert!(placed.len() > 50, "{report}");
            assert!(placed.iter().all(|via| (via.pos.x - 10_000_000).abs() >= 6_300_000 || (via.pos.y - 5_000_000).abs() >= 2_300_000), "{report}");
        }
    }

    #[test]
    fn keep_away_measures_from_the_via_edge_to_the_track_the_pad_and_the_filled_zone_of_the_net_on_every_layer() {
        let track = "(segment (start 10 0.9) (end 10 9.1) (width 0.4) (layer \"B.Cu\") (net \"RF\") (uuid \"dddddddd-0000-4000-8000-000000000004\"))";
        let zone = "(zone (net \"RF\") (layer \"F.Cu\") (uuid \"dddddddd-0000-4000-8000-000000000005\") (hatch edge 0.5) (priority 1) (connect_pads (clearance 0.2)) (min_thickness 0.2) \
                    (fill (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts (xy 15 6) (xy 18 6) (xy 18 9.5) (xy 15 9.5))))";
        let pad = footprint(&format!("(pad \"1\" smd circle (at -7 -2) (size 1 1) (layers \"F.Cu\") (net \"RF\") (uuid \"{PAD}\")) \
                    (pad \"2\" smd circle (at 6.5 -2.25) (size 1 1) (layers \"F.Cu\") (net \"RF\") (uuid \"dddddddd-0000-4000-8000-000000000006\"))"));
        let distance = 1_500_000;
        for (along, offset, spacing) in [("edge", 1_500_000, 1_000_000), ("zone", 1_500_000, 1_000_000), ("area", 300_000, 600_000)] {
            let nearest = |keep_away: Value| {
                let mut engine = stitched_board();
                let calls: Vec<_> = [track, zone, &pad].iter().map(|text| call("item.add", json!({ "document": "b.kicad_pcb", "text": text }))).collect();
                engine.apply_batch(&calls).unwrap();
                let applied = engine.apply_batch(&[call("board.stitch_vias", json!({ "net": "GND", "along": along, "offset": offset, "spacing": spacing, "keep_away": keep_away }))]).unwrap();
                let report = &applied.output[0];
                assert!(report["violations_after"].as_u64() <= report["violations_before"].as_u64(), "{report}");
                let radius = report["diameter"].as_f64().unwrap() / 2.0;
                let board = engine.design().pcb();
                let fill = board.zones.iter().find(|zone| board.net_name(zone.net) == "RF").unwrap().fill_poly_set(F_CU);
                assert!(fill.outline_count() > 0, "the RF zone is not filled: {report}");
                let mut nearest = [f64::MAX; 3];
                for via in vias(&engine) {
                    let to_track = f64::from((via.pos.x - 10_000_000).abs()) - 200_000.0;
                    let to_pad = f64::from(via.pos.x - 3_000_000).hypot(f64::from(via.pos.y - 8_000_000)) - 500_000.0;
                    let to_fill = (fill.squared_distance(via.pos, false) as f64).sqrt();
                    for (least, found) in nearest.iter_mut().zip([to_track, to_pad, to_fill]) {
                        *least = least.min(found - radius);
                    }
                }
                nearest
            };
            let (free, kept) = (nearest(json!(null)), nearest(json!([{ "net": "RF", "distance": distance }])));
            let distance = f64::from(distance);
            assert!(free.iter().all(|&found| found < 0.8 * distance), "{along}: {free:?}");
            assert!(kept.iter().all(|&found| found >= distance - 2.0 && found < 2.0 * distance), "{along}: {kept:?}");
        }
    }

    #[test]
    fn signals_get_a_ground_via_beside_each_of_their_vias_and_rows_beside_their_tracks() {
        let mut engine = stitched_board();
        let lone = "(via (at 10 5) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net \"SIG\") (uuid \"dddddddd-0000-4000-8000-000000000004\"))";
        engine.apply_batch(&[call("item.add", json!({ "document": "b.kicad_pcb", "text": lone }))]).unwrap();
        let ground = |engine: &Engine| vias(engine).into_iter().filter(|via| engine.design().pcb().net_name(via.net) == "GND").map(|via| via.pos).collect::<Vec<_>>();
        let beside = |along: &str, signals: Value| call("board.stitch_vias", json!({ "net": "GND", "along": along, "signals": signals, "spacing": 1_000_000, "diameter": 600_000, "drill": 300_000 }));
        let unknown = engine.apply_batch(&[beside("vias", json!(["CLOCK"]))]).unwrap_err();
        assert!(unknown.error.to_string().contains("CLOCK"), "{}", unknown.error);
        let report = engine.apply_batch(&[beside("vias", json!(["SIG"]))]).unwrap().output[0].clone();
        let placed = ground(&engine);
        assert_eq!((placed.len(), &report["violations_after"]), (1, &report["violations_before"]), "{report}");
        let apart = f64::from(placed[0].x - 10_000_000).hypot(f64::from(placed[0].y - 5_000_000));
        assert!((800_000.0..=1_600_000.0).contains(&apart), "{apart}");
        let again = engine.apply_batch(&[beside("vias", json!(["SIG"]))]).unwrap().output[0].clone();
        assert_eq!((&again["places_tried"], ground(&engine).len()), (&json!(0), 1), "{again}");
        let report = engine.apply_batch(&[beside("tracks", json!(["SIG"]))]).unwrap().output[0].clone();
        let row: Vec<V2> = ground(&engine).into_iter().filter(|at| *at != placed[0]).collect();
        assert!(row.len() >= 15, "{report}");
        assert!(row.iter().all(|at| (1_699_000..=1_951_000).contains(&at.y)), "{row:?}");
        assert_eq!(report["violations_after"], report["violations_before"], "{report}");
    }

    #[test]
    fn a_row_beside_a_track_moves_out_where_another_net_blocks_it() {
        let mut engine = stitched_board();
        let other = "(segment (start 1 1.7) (end 19 1.7) (width 0.2) (layer \"B.Cu\") (net \"OTHER\") (uuid \"dddddddd-0000-4000-8000-000000000005\"))";
        engine.apply_batch(&[call("item.add", json!({ "document": "b.kicad_pcb", "text": other }))]).unwrap();
        let row = call("board.stitch_vias", json!({ "net": "GND", "along": "tracks", "signals": ["SIG"], "spacing": 1_000_000, "diameter": 600_000, "drill": 300_000 }));
        let report = engine.apply_batch(&[row]).unwrap().output[0].clone();
        let row: Vec<i32> = vias(&engine).iter().map(|via| via.pos.y).collect();
        assert!(row.len() >= 15 && row.iter().all(|y| (2_300_000..=2_500_000).contains(y)), "{row:?} {report}");
        assert_eq!(report["violations_after"], report["violations_before"], "{report}");
    }

    #[test]
    fn a_ground_via_that_cuts_the_copper_under_a_signal_is_left_out_and_a_harmless_one_stays() {
        use super::{Setting, stitch};
        use crate::core::route_tests::{SMD_FRONT, THT, footprint};
        let ground = SMD_FRONT.replace("\"N1\"", "\"GND\"").replace("0201", "0209");
        let strip = "(zone (net \"N1\") (layers \"B.Cu\") (uuid \"dddddddd-0000-4000-8000-0000000000a1\") (hatch edge 0.5) (connect_pads yes (clearance 0.2)) (min_thickness 0.2) \
                     (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts (xy 1 4) (xy 19 4) (xy 19 5.2) (xy 1 5.2))))";
        let signal = "(segment (start 6 4.6) (end 18 4.6) (width 0.2) (layer \"F.Cu\") (net \"SIG\") (uuid \"dddddddd-0000-4000-8000-0000000000a2\"))";
        let edge = "(gr_rect (start 0 0) (end 20 10) (stroke (width 0.1) (type default)) (fill no) (layer \"Edge.Cuts\") (uuid \"dddddddd-0000-4000-8000-0000000000a3\"))";
        let mut engine = board("stitch-strip", &format!("{} {} {edge}", footprint(1, (2.0, 4.6), THT), footprint(2, (2.0, 8.0), &ground)));
        let calls: Vec<_> = [strip, signal].iter().map(|text| call("item.add", json!({ "document": "b.kicad_pcb", "text": text }))).collect();
        engine.apply_batch(&calls).unwrap();
        let board = engine.design().pcb();
        let setting = Setting { path: std::path::Path::new("b.kicad_pcb"), project: None, rules: None, rules_file: "", teardrops: false };
        let [ground, signal] = ["GND", "SIG"].map(|net| board.find_net_by_name(net).unwrap());
        let vias: Vec<Via> = [(5_000_000, 4_600_000), (6_000_000, 6_000_000)].map(|(x, y)| stitch::through_via(V2::new(x, y), ground, 600_000, 300_000)).to_vec();
        let filled = Some(stitch::with_vias(board, &vias, &setting));
        let mut stitched = stitch::Stitched { blocked: Vec::new(), vias, filled, counts: Default::default(), diameter: 600_000, drill: 300_000, offset: 0, refused: Vec::new() };
        assert_eq!(super::super::stitch_room::keep_returns(board, &setting, &[signal], &mut stitched), 1);
        assert_eq!(stitched.vias.iter().map(|via| via.pos).collect::<Vec<_>>(), [V2::new(6_000_000, 6_000_000)]);
    }

    #[test]
    fn nets_that_fence_in_a_signal_via_move_over_for_the_ground_via_unless_they_are_locked() {
        for locked in [false, true] {
            let mut engine = stitched_board();
            let lock = if locked { "(locked yes)" } else { "" };
            let mut texts = vec![
                "(via (at 10 5) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net \"SIG\") (uuid \"dddddddd-0000-4000-8000-000000000004\"))".to_string(),
                footprint(&[("1", -8.0, -5.0, "OVER"), ("2", 8.0, -5.0, "OVER"), ("3", -7.0, -4.2, "UNDER"), ("4", 7.0, -4.2, "UNDER")].map(|(name, x, y, net)| {
                    format!("(pad \"{name}\" smd circle (at {x} {y}) (size 0.5 0.5) (layers \"F.Cu\") (net \"{net}\") (uuid \"dddddddd-0000-4000-8000-00000000002{name}\"))")
                }).join(" ")),
            ];
            let over = [(2.0, 5.0), (9.2, 5.0), (9.2, 4.2), (10.8, 4.2), (10.8, 5.0), (18.0, 5.0)];
            let legs = over.windows(2).map(|leg| (leg[0], leg[1], "OVER")).chain([((3.0, 5.8), (17.0, 5.8), "UNDER")]);
            texts.extend(legs.enumerate().map(|(index, ((ax, ay), (bx, by), net))| {
                format!("(segment (start {ax} {ay}) (end {bx} {by}) (width 0.2) {lock} (layer \"F.Cu\") (net \"{net}\") (uuid \"dddddddd-0000-4000-8000-00000000003{index}\"))")
            }));
            let calls: Vec<_> = texts.iter().map(|text| call("item.add", json!({ "document": "b.kicad_pcb", "text": text }))).collect();
            engine.apply_batch(&calls).unwrap();
            let before = engine.design().render(DocId::Board);
            let opens = |engine: &Engine| crate::pcb::connectivity::ConnectivityData::build(&mut engine.design().pcb().clone()).unconnected_edges().len();
            let open = opens(&engine);
            let ask = |make_room: bool| call("board.stitch_vias", json!({ "net": "GND", "along": "vias", "signals": ["SIG"], "offset": 200_000, "diameter": 600_000, "drill": 300_000, "make_room": make_room }));
            let report = engine.apply_batch(&[ask(false)]).unwrap().output[0].clone();
            assert_eq!((&report["placed"], &report["skipped_without_room"]), (&json!(0), &json!(1)), "{report}");
            let report = engine.apply_batch(&[ask(true)]).unwrap().output[0].clone();
            let ground: Vec<V2> = vias(&engine).into_iter().filter(|via| engine.design().pcb().net_name(via.net) == "GND").map(|via| via.pos).collect();
            if locked {
                assert_eq!((&report["made_room"]["still_without"], ground.len()), (&json!([[10.0, 5.0]]), 0), "{report}");
                assert_eq!(engine.design().render(DocId::Board), before);
                continue;
            }
            assert_eq!((&report["placed"], ground.len(), opens(&engine)), (&json!(1), 1, open), "{report}");
            assert!(f64::from(ground[0].x - 10_000_000).hypot(f64::from(ground[0].y - 5_000_000)) <= 801_000.0, "{ground:?}");
            assert!(!report["made_room"]["beside"][0]["moved"].as_array().unwrap().is_empty(), "{report}");
            assert!(report["violations_after"].as_u64() <= report["violations_before"].as_u64(), "{report}");
            engine.undo().unwrap();
            assert_eq!(engine.design().render(DocId::Board), before);
        }
    }

    #[test]
    fn a_signal_does_not_move_over_for_a_ground_via_if_that_takes_vias_of_its_own() {
        use super::stitch;
        let engine = stitched_board();
        let board = engine.design().pcb();
        let [ground, signal] = ["GND", "SIG"].map(|net| board.find_net_by_name(net).unwrap());
        let mut moved = board.clone();
        moved.tracks.push(BoardTrack::Via(stitch::through_via(V2::new(5_000_000, 5_000_000), signal, 600_000, 300_000)));
        let may_move = |signals: &[i32]| super::super::stitch_room::may_move(board, &moved, signals);
        assert_eq!((may_move(&[ground]), may_move(&[signal])), (true, !crate::backplane::compatible()));
    }
}
