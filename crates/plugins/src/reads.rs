use std::collections::{BTreeMap, HashMap, HashSet};

use kelvin_engine::ax::{CheckCoverage, Parity, library_line};
use kelvin_engine::core::{DocId, Engine};
use kelvin_engine::core::queries::items_reads;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::expr::item::ItemId;
use kelvin_engine::pcb::item_bbox::pad_bbox;
use kelvin_engine::pcb::layer::PcbLayerId;
use kelvin_engine::pcb::track::BoardTrack;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::error::Failure;
use crate::facade::failed;
use crate::policy::{Permission, Permissions};

fn query(engine: &Engine, name: &str, args: Value) -> Result<Value, Failure> {
    engine.query(name, &args).map_err(|error| Failure::new("query failed", name, error.to_string(), format!("kelvin.help({name:?}) lists the arguments")))
}

fn take_list(value: &mut Value, key: &str) -> Vec<Value> {
    match value[key].take() {
        Value::Array(list) => list,
        _ => Vec::new(),
    }
}

pub fn documents(engine: &Engine) -> Result<Vec<Value>, Failure> {
    Ok(take_list(&mut query(engine, "summary", json!({}))?, "documents"))
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemFilter {
    document: Option<String>,
    kind: Option<String>,
    r#box: Option<[i64; 4]>,
}

pub(crate) const SCHEMATIC_ONLY: &[&str] = &["symbol", "power", "pin", "sheet", "junction", "no_connect", "bus_entry", "wire", "bus", "label", "global_label", "hierarchical_label", "netclass_flag"];

pub fn item_documents(engine: &Engine, filter: &ItemFilter) -> Result<Vec<(String, String)>, Failure> {
    let all: Vec<(String, String)> = documents(engine)?
        .iter()
        .filter_map(|doc| Some((doc["document"].as_str()?.to_string(), doc["kind"].as_str()?.to_string())))
        .collect();
    let of_kind = |kind: &str| -> Vec<(String, String)> { all.iter().filter(|(_, own)| own == kind).cloned().collect() };
    let schematic_kind = filter.kind.as_deref().is_some_and(|kind| SCHEMATIC_ONLY.contains(&kind));
    Ok(match filter.document.as_deref() {
        Some(kind @ ("board" | "schematic")) => of_kind(kind),
        Some(name) => vec![all.iter().find(|(own, _)| own == name).cloned().unwrap_or_else(|| (name.to_string(), String::new()))],
        None if schematic_kind => of_kind("schematic"),
        None => Some(of_kind("board")).filter(|boards| !boards.is_empty()).unwrap_or_else(|| of_kind("schematic")),
    })
}

fn reading(kind: &str) -> Permission {
    if kind == "schematic" { Permission::SchematicRead } else { Permission::BoardRead }
}

pub fn document_of(engine: &Engine, id: &str) -> Permission {
    let holder = engine.query("item.properties", &json!({ "id": id })).ok().and_then(|found| found["document"].as_str().map(str::to_owned));
    let kind = holder.and_then(|name| documents(engine).ok()?.into_iter().find(|doc| doc["document"] == name.as_str()));
    reading(kind.as_ref().and_then(|doc| doc["kind"].as_str()).unwrap_or_default())
}

pub fn query_needs(engine: &Engine, name: &str, args: &Value) -> Result<Vec<Permission>, Failure> {
    Ok(match name {
        "items" => {
            let mut docs = items_reads(engine.design(), args);
            docs.sort_by_key(|doc| matches!(doc, DocId::Screen(_)));
            docs.into_iter().map(|doc| reading(if matches!(doc, DocId::Screen(_)) { "schematic" } else { "board" })).collect()
        }
        "item" | "item.properties" | "variant.item" => vec![document_of(engine, args["id"].as_str().unwrap_or_default())],
        _ => Vec::new(),
    })
}

pub fn within(permissions: &Permissions, name: &str, mut value: Value) -> Value {
    let board = permissions.has(Permission::BoardRead);
    let schematic = permissions.has(Permission::SchematicRead);
    match name {
        "components" => {
            if !board {
                value["footprints"] = json!([]);
            }
            if !schematic {
                value["symbols"] = json!([]);
            }
        }
        "summary" => {
            if let Some(documents) = value["documents"].as_array_mut() {
                documents.retain(|doc| match doc["kind"].as_str() {
                    Some("schematic") => schematic,
                    Some("drawing_sheet") => true,
                    _ => board,
                });
            }
            if !schematic {
                value["sheets"] = json!([]);
            }
        }
        _ => {}
    }
    value
}

pub fn items(engine: &Engine, filter: ItemFilter) -> Result<Vec<Value>, Failure> {
    let mut found = Vec::new();
    for (name, _) in item_documents(engine, &filter)? {
        let mut args = json!({ "document": name, "limit": i32::MAX });
        if let Some(kind) = &filter.kind {
            args["kind"] = json!(kind);
        }
        if let Some(area) = filter.r#box {
            args["box"] = json!(area);
        }
        for mut item in take_list(&mut query(engine, "items", args)?, "items") {
            item["document"] = json!(name);
            found.push(item);
        }
    }
    Ok(found)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartKind {
    Footprint,
    Symbol,
}

impl PartKind {
    fn name(self) -> &'static str {
        match self {
            PartKind::Footprint => "footprint",
            PartKind::Symbol => "symbol",
        }
    }
}

pub fn wanted(refs: &Value) -> Result<Vec<String>, Failure> {
    let split = |text: &str| text.split([',', ' ']).filter(|part| !part.is_empty()).map(str::to_string).collect::<Vec<_>>();
    match refs {
        Value::String(text) => Ok(split(text)),
        Value::Array(list) => list
            .iter()
            .map(|value| value.as_str().map(str::to_string).ok_or_else(|| Failure::example("bad arguments", "references", format!("expected a reference, found {value}"), "every item of the list is a reference", "kelvin.footprints([\"R1\", \"C3\"])")))
            .collect(),
        other => Err(Failure::example("bad arguments", "references", format!("expected \"R1\", \"R*,C3\" or a list, found {other}"), "pass one reference, a comma list, or a glob", "kelvin.footprints(\"R*\")")),
    }
}

pub fn matches(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().map(|c| c.to_ascii_uppercase()).collect();
    let text: Vec<char> = text.chars().map(|c| c.to_ascii_uppercase()).collect();
    let (mut p, mut t, mut star, mut resume) = (0, 0, None, 0);
    while t < text.len() {
        if p < pattern.len() && pattern[p] == '*' {
            star = Some(p);
            resume = t;
            p += 1;
        } else if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if let Some(at) = star {
            p = at + 1;
            resume += 1;
            t = resume;
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

pub fn parts(engine: &Engine, kind: PartKind, refs: Option<&[String]>) -> Result<Vec<Value>, Failure> {
    let mut listed = query(engine, "components", json!({}))?;
    let mut list = take_list(&mut listed, if kind == PartKind::Footprint { "footprints" } else { "symbols" });
    mark_shared(engine, kind, &mut list);
    let Some(refs) = refs else { return Ok(list) };
    let reference = |part: &Value| part["reference"].as_str().unwrap_or_default().to_string();
    let mut chosen = vec![false; list.len()];
    for given in refs {
        let pattern = unscoped(kind, given)?;
        let mut hit = false;
        for (index, part) in list.iter().enumerate() {
            if matches(pattern, &reference(part)) {
                chosen[index] = true;
                hit = true;
            }
        }
        if !hit && is_identity(pattern) {
            let uuid = engine.ax().id_named(pattern).map_err(|error| failed(&format!("kelvin.{}s", kind.name()), error))?.to_string();
            for (index, part) in list.iter().enumerate() {
                if part["id"].as_str() == Some(uuid.as_str()) {
                    chosen[index] = true;
                    hit = true;
                }
            }
        }
        if !hit && !pattern.contains(['*', '?']) {
            let prefix = pattern.trim_end_matches(|c: char| c.is_ascii_digit());
            let near: Vec<String> = list.iter().map(reference).filter(|other| other.trim_end_matches(|c: char| c.is_ascii_digit()).eq_ignore_ascii_case(prefix)).take(8).collect();
            let hint = match near.is_empty() {
                true => format!("kelvin.{}s() lists them", kind.name()),
                false => format!("similar references: {}", near.join(", ")),
            };
            return Err(Failure::new(&format!("no {} has this reference", kind.name()), pattern, format!("the design has {} {}s", list.len(), kind.name()), hint));
        }
    }
    Ok(list.into_iter().zip(chosen).filter_map(|(part, chosen)| chosen.then_some(part)).collect())
}

fn unscoped(kind: PartKind, pattern: &str) -> Result<&str, Failure> {
    let (own, other) = match kind {
        PartKind::Footprint => ("pcb:", "sch:"),
        PartKind::Symbol => ("sch:", "pcb:"),
    };
    if pattern.starts_with(other) {
        return Err(Failure::new("bad arguments", pattern, format!("{other} names the other editor, and kelvin.{}s reads {own} items", kind.name()), format!("write {own}REF, or call the read of the other editor")));
    }
    Ok(pattern.strip_prefix(own).unwrap_or(pattern))
}

fn is_identity(text: &str) -> bool {
    let handle = text.strip_prefix('#').is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_hexdigit()));
    handle || text.starts_with("id:") || text.len() == 36 && Kiid::parse(text).is_some()
}

fn mark_shared(engine: &Engine, kind: PartKind, list: &mut [Value]) {
    let ax = engine.ax();
    let names = ax.names();
    let shared: Vec<bool> = list
        .iter()
        .map(|part| {
            let reference = part["reference"].as_str().unwrap_or_default();
            match kind {
                PartKind::Footprint => names.is_duplicate(reference),
                PartKind::Symbol => names.is_doubled_symbol(reference),
            }
        })
        .collect();
    if !shared.contains(&true) {
        return;
    }
    let sheets: HashMap<String, &str> = match (&engine.design().board, kind) {
        (Some((_, board)), PartKind::Footprint) => board.footprints.iter().map(|footprint| (footprint.uuid.to_string(), footprint.sheetname.as_str())).collect(),
        _ => HashMap::new(),
    };
    for (part, shared) in list.iter_mut().zip(shared) {
        let id = part["id"].as_str().unwrap_or_default();
        let selector = if shared { json!(format!("id:{id}")) } else { Value::Null };
        if kind == PartKind::Footprint {
            part["sheet_name"] = json!(sheets.get(id).copied().unwrap_or_default());
        }
        part["selector"] = selector;
    }
}

pub fn properties(engine: &Engine, id: &str) -> Result<Value, Failure> {
    let mut listed = query(engine, "item.properties", json!({ "id": id }))?;
    let mut out = Map::new();
    for mut property in take_list(&mut listed, "properties") {
        let Some(name) = property["name"].as_str().map(str::to_string) else { continue };
        let mut value = property["value"].take();
        if let Some(choice) = value.as_object_mut().and_then(|object| object.remove("name")) {
            value = choice;
        }
        out.insert(name, value);
    }
    Ok(Value::Object(out))
}

pub fn zones_at(engine: &Engine, points: &[[i64; 2]]) -> Result<Value, Failure> {
    let Some((_, board)) = engine.design().board.as_ref() else {
        return Err(Failure::example("no board", "kelvin.board.zonesAt", "the open design has no board", "open a design with a board first; kelvin.summary() shows what is open", "kelvin.summary()"));
    };
    let coordinate = |value: i64| i32::try_from(value).map_err(|_| Failure::new("bad arguments", "kelvin.board.zonesAt", format!("{value} is out of range"), "lengths are in nanometres"));
    let zones: Vec<_> = board.zones.iter().filter(|zone| !zone.is_rule_area).map(|zone| (zone, zone.layers.copper_only().seq())).collect();
    points
        .iter()
        .map(|&[x, y]| {
            let at = V2::new(coordinate(x)?, coordinate(y)?);
            let mut covering = Vec::new();
            for (zone, layers) in &zones {
                for &layer in layers {
                    if zone.hit_test_filled_area(layer, at, 0) {
                        covering.push(json!({ "net": board.net_name(zone.net.max(0)), "layer": layer.standard_name() }));
                    }
                }
            }
            Ok(Value::Array(covering))
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Value::Array)
}

pub fn routing(engine: &Engine, samples: usize) -> Result<Value, Failure> {
    let (_, board) = engine.design().board.as_ref().ok_or_else(|| Failure::new("no board", "kelvin.inspect", "no routing to inspect", "open a board first"))?;
    #[derive(Default)]
    struct Net {
        length: f64,
        vias: usize,
        widths: Option<(i32, i32)>,
    }
    let mut nets = BTreeMap::<i32, Net>::new();
    let mut layers = BTreeMap::<String, f64>::new();
    let mut length = 0.0;
    let (mut arcs, mut off_angle, mut short, mut vias) = (0, 0, 0, 0);
    let mut examples = Vec::new();
    let mm = |nm: f64| nm.round() / 1e6;
    for item in &board.tracks {
        match item {
            BoardTrack::Via(via) => {
                vias += 1;
                nets.entry(via.net).or_default().vias += 1;
            }
            BoardTrack::Track(t) => {
                let nm = kelvin_engine::pcb::drc::describe::track_length(t);
                length += nm;
                let net = nets.entry(t.net).or_default();
                net.length += nm;
                let (min, max) = net.widths.get_or_insert((t.width, t.width));
                *min = (*min).min(t.width);
                *max = (*max).max(t.width);
                *layers.entry(t.layer.standard_name()).or_default() += nm;
                if t.mid.is_some() {
                    arcs += 1;
                    continue;
                }
                let dx = t.start.x.abs_diff(t.end.x);
                let dy = t.start.y.abs_diff(t.end.y);
                let skew = dx != 0 && dy != 0 && dx != dy;
                let stub = nm < f64::from(t.width);
                off_angle += usize::from(skew);
                short += usize::from(stub);
                if (skew || stub) && examples.len() < samples {
                    examples.push(json!({
                        "id": t.uuid.to_string(), "net": board.net_name(t.net), "layer": t.layer.standard_name(),
                        "at_mm": [mm(t.start.x.into()), mm(t.start.y.into())], "length_mm": mm(nm), "width_mm": mm(t.width.into()),
                        "off_45": skew, "shorter_than_width": stub
                    }));
                }
            }
        }
    }
    for nm in layers.values_mut() {
        *nm = mm(*nm);
    }
    let mut rows: Vec<_> = nets.into_iter().collect();
    rows.sort_by(|a, b| b.1.length.total_cmp(&a.1.length));
    let by_net: Vec<_> = rows.into_iter().map(|(code, net)| {
        let range = net.widths.map(|(min, max)| [mm(min.into()), mm(max.into())]);
        json!({"net":board.net_name(code), "length_mm":mm(net.length), "vias":net.vias, "width_mm":range})
    }).collect();
    Ok(json!({
        "length_mm": mm(length), "layers_mm": layers, "vias": vias, "arcs": arcs, "off_45": off_angle,
        "shorter_than_width": short, "examples": examples, "nets": by_net.len(), "by_net": by_net
    }))
}

const CELL: i32 = 2_000_000;

pub fn pads(engine: &Engine, refs: Option<&[String]>) -> Result<Vec<Value>, Failure> {
    let wanted = parts(engine, PartKind::Footprint, refs)?;
    let Some((_, board)) = engine.design().board.as_ref() else { return Ok(Vec::new()) };
    let mut ends: HashMap<(i32, i32), Vec<(V2, i32, Option<PcbLayerId>)>> = HashMap::new();
    let mut end = |at: V2, net: i32, layer: Option<PcbLayerId>| ends.entry((at.x.div_euclid(CELL), at.y.div_euclid(CELL))).or_default().push((at, net, layer));
    for track in &board.tracks {
        match track {
            BoardTrack::Track(track) => {
                end(track.start, track.net, Some(track.layer));
                end(track.end, track.net, Some(track.layer));
            }
            BoardTrack::Via(via) => end(via.pos, via.net, None),
        }
    }
    let ids: HashSet<&str> = wanted.iter().filter_map(|part| part["id"].as_str()).collect();
    let mut out = Vec::new();
    for footprint in board.footprints.iter().filter(|footprint| ids.contains(footprint.uuid.to_string().as_str())) {
        for pad in &footprint.pads {
            let area = pad_bbox(pad, board.design.max_error);
            let (low, high) = (area.origin(), area.end());
            let mut connected = 0;
            for x in low.x.div_euclid(CELL)..=high.x.div_euclid(CELL) {
                for y in low.y.div_euclid(CELL)..=high.y.div_euclid(CELL) {
                    for &(at, net, layer) in ends.get(&(x, y)).into_iter().flatten() {
                        let reaches = net == pad.net && layer.is_none_or(|layer| pad.padstack.layer_set.contains(layer));
                        if reaches && pad.hit_test(at, 0, board.design.max_error) {
                            connected += 1;
                        }
                    }
                }
            }
            let layers: Vec<String> = pad.padstack.layer_set.copper_only().seq().into_iter().map(|layer| layer.standard_name()).collect();
            out.push(json!({
                "id": pad.uuid.to_string(),
                "reference": footprint.reference(),
                "number": pad.number,
                "net": board.net_name(pad.net.max(0)),
                "x": pad.pos.x,
                "y": pad.pos.y,
                "layers": layers,
                "tracks": connected,
            }));
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Check {
    Drc,
    Erc,
}

pub fn report(engine: &Engine, check: Check, options: Value) -> Result<Value, Failure> {
    let name = match check {
        Check::Drc => "drc.markers",
        Check::Erc => "erc.markers",
    };
    let plain = options.is_null() || options.as_object().is_some_and(serde_json::Map::is_empty);
    let mut report = if plain {
        engine.ax().listed_check(matches!(check, Check::Erc)).map_err(|error| Failure::new("query failed", name, error.cause, format!("kelvin.help({name:?}) lists the arguments")))?
    } else {
        let mut coverage = asked_coverage(engine, check, &options);
        let mut listed = query(engine, name, options)?;
        if let Some(complete) = listed["zone_fill"]["complete"].as_bool() {
            coverage = coverage.refilled(complete);
        }
        listed["coverage"] = json!(coverage);
        listed
    };
    let units_per_mm = match check {
        Check::Drc => 1e6,
        Check::Erc => 1e4,
    };
    let mut pages = take_list(&mut report, "pages").into_iter().map(|mut page| {
        take_list(&mut page, "markers")
            .into_iter()
            .map(|mut marker| {
                let mut key = marker["key"].as_str().unwrap_or_default().split('|');
                let rule = key.next().unwrap_or_default().to_string();
                let mut coordinate = || key.next()?.parse::<i64>().ok().map(|iu| iu as f64 / units_per_mm);
                let at = coordinate().zip(coordinate());
                let mut items = marker["items"].take();
                if let (Check::Drc, Some(items)) = (check, items.as_array_mut()) {
                    items.iter_mut().for_each(|item| place(engine, item));
                }
                let mut violation = json!({ "rule": rule, "severity": marker["severity"].take(), "text": marker["text"].take(), "items": items });
                if let Some(n) = marker.get("n") {
                    violation["n"] = n.clone();
                }
                if let Some((x, y)) = at {
                    violation["at"] = json!([x, y]);
                }
                violation
            })
            .collect::<Vec<_>>()
    });
    let mut next = || pages.next().unwrap_or_default();
    let (violations, unconnected, parity) = (next(), next(), next());
    let zone_fill = report["zone_fill"].take();
    let mut reply = json!({
        "errors": report["errors"],
        "warnings": report["warnings"],
        "exclusions": report["exclusions"],
        "coverage": report["coverage"].take(),
        "library_checks": library_line(engine),
        "violations": violations,
        "unconnected": unconnected,
        "parity": parity,
    });
    for key in ["errors_overflowed", "warnings_overflowed"] {
        if report[key] == true {
            reply[key] = json!(true);
        }
    }
    if let Some(tests) = report["ignored"]["tests"].as_array().filter(|tests| !tests.is_empty()) {
        reply["ignored_rules"] = Value::Array(tests.iter().map(|test| test["code"].clone()).collect());
    }
    if !zone_fill.is_null() {
        reply["zone_fill"] = zone_fill;
    }
    Ok(reply)
}

fn asked_coverage(engine: &Engine, check: Check, options: &Value) -> CheckCoverage {
    if matches!(check, Check::Erc) {
        return CheckCoverage::erc();
    }
    let parity = match (options["parity"] == true, engine.design().schematic.is_some()) {
        (true, true) => Parity::Compared,
        (true, false) => Parity::ComparedToFile,
        (false, true) => Parity::Skipped,
        (false, false) => Parity::NoSchematic,
    };
    CheckCoverage::drc(parity, options["all_track_errors"] == true)
}

fn place(engine: &Engine, item: &mut Value) {
    let Some(uuid) = item["id"].as_str().and_then(Kiid::parse) else { return };
    let mm = |nm: i32| (f64::from(nm) / 1e3).round() / 1e3;
    let Some((_, board)) = engine.design().board.as_ref() else { return };
    let found = engine.board_item(&uuid);
    if let Some(id) = found {
        if let Some(net) = id.net(board).filter(|n| *n > 0) {
            item["net"] = json!(board.net_name(net));
        }
        let owner = match id {
            ItemId::Footprint(index) => Some(index as usize),
            _ => id.parent_footprint(),
        };
        if let Some(fp) = owner.and_then(|i| board.footprints.get(i)) {
            item["reference"] = json!(fp.reference());
            if let ItemId::Pad { pad, .. } = id {
                item["pad"] = json!(fp.pads[pad as usize].number);
            }
            if matches!(id, ItemId::Footprint(_)) {
                item["value"] = json!(fp.value());
                item["layer"] = json!(fp.layer.standard_name());
            }
        }
        if let ItemId::Track(index) = id
            && let Some(BoardTrack::Track(segment)) = board.tracks.get(index as usize)
        {
            item["layer"] = json!(segment.layer.standard_name());
            item["from"] = json!([mm(segment.start.x), mm(segment.start.y)]);
            item["to"] = json!([mm(segment.end.x), mm(segment.end.y)]);
            item["width"] = json!(mm(segment.width));
            return;
        }
    }
    if let Ok(listed) = properties(engine, &uuid.to_string()) {
        if let (Some(x), Some(y)) = (listed["Position X"].as_i64(), listed["Position Y"].as_i64()) {
            item["at"] = json!([mm(x as i32), mm(y as i32)]);
        }
    }
    if let Some(bbox) = found.and_then(|found| engine.ax().item_box(found)) {
        item["box"] = json!([mm(bbox.left()), mm(bbox.top()), mm(bbox.right()), mm(bbox.bottom())]);
    }
}

pub fn rules(engine: &Engine) -> Result<Value, Failure> {
    use kelvin_engine::pcb::board_stackup::board_stackup;
    use kelvin_engine::pcb::design_settings::BoardDesignSettings;
    use kelvin_engine::pcb::drc::code::DrcCode;
    use kelvin_engine::sch::connectivity::netclass::NetClasses;

    let exact = |nm: i32| f64::from(nm) / 1_000_000.0;
    let design = engine.design();
    let board = design.board.as_ref().map(|(_, board)| &**board).ok_or_else(|| Failure::example("no board", "kelvin.rules", "the open design has no board", "open a design with a board, then ask again", "kelvin.summary()"))?;
    let project = engine.project.as_ref().map(|project| &project.file);
    let settings = BoardDesignSettings::load(project, board);
    let defaults = BoardDesignSettings::load(None, board);
    let net_settings = project.map_or_default(|file| file.net_settings());
    let classes = NetClasses::new(&net_settings, std::collections::BTreeMap::new());
    let mut net_counts: HashMap<String, usize> = HashMap::new();
    for name in &board.nets {
        if !name.is_empty() {
            *net_counts.entry(classes.effective_name(name).to_owned()).or_default() += 1;
        }
    }
    let mut class_rows: Vec<Value> = net_settings
        .classes
        .iter()
        .map(|class| {
            let mut row = json!({
                "name": class.name,
                "track_mm": class.track_width,
                "clearance_mm": class.clearance,
                "via_mm": class.via_diameter,
                "via_drill_mm": class.via_drill,
                "nets": net_counts.get(&class.name).copied().unwrap_or(0),
            });
            if let Some(width) = class.diff_pair_width {
                row["diff_width_mm"] = json!(width);
            }
            if let Some(gap) = class.diff_pair_gap {
                row["diff_gap_mm"] = json!(gap);
            }
            row
        })
        .collect();
    if class_rows.is_empty() {
        let fallback = kelvin_engine::pcb::netclass::NetClass::new(kelvin_engine::pcb::netclass::DEFAULT, true);
        class_rows.push(json!({
            "name": fallback.name(),
            "track_mm": exact(fallback.track_width.get()),
            "clearance_mm": exact(fallback.clearance.get()),
            "via_mm": exact(fallback.via_diameter.get()),
            "via_drill_mm": exact(fallback.via_drill.get()),
            "nets": net_counts.get(kelvin_engine::pcb::netclass::DEFAULT).copied().unwrap_or(0),
        }));
    }
    let mut patterns: Vec<Value> = net_settings.netclass_patterns.iter().map(|pattern| json!({ "pattern": pattern.pattern, "class": pattern.netclass })).collect();
    let stackup: Vec<Value> = board_stackup(board)
        .items
        .iter()
        .map(|item| {
            let layer = if item.layer == kelvin_engine::pcb::layer::UNDEFINED_LAYER { item.type_name.clone() } else { board.layer_name(item.layer) };
            let kind = format!("{:?}", item.item_type).to_lowercase();
            let thickness: i32 = item.sublayers.iter().map(|sub| sub.thickness).sum();
            json!({ "layer": layer, "type": kind, "thickness_mm": exact(thickness) })
        })
        .collect();
    let custom = match &design.drc_rules {
        Some(text) => {
            let count = text.lines().filter(|line| line.trim_start().starts_with("(rule")).count();
            let file = design.drc_rules_file().and_then(|path| path.file_name().map(|name| name.to_string_lossy().into_owned())).unwrap_or_default();
            json!({ "file": file, "rules": count })
        }
        None => json!("none"),
    };
    let mut changed: Vec<Value> = DrcCode::with_severities()
        .iter()
        .filter(|code| settings.severity(**code) != defaults.severity(**code))
        .map(|code| json!(format!("{}: {:?} -> {:?}", code.settings_key(), defaults.severity(*code), settings.severity(*code)).to_lowercase()))
        .collect();
    changed.truncate(10);
    let mut card = json!({
        "min_track_mm": exact(settings.track_min_width),
        "min_clearance_mm": exact(settings.min_clearance),
        "min_via_diameter_mm": exact(settings.vias_min_size),
        "min_via_drill_mm": exact(settings.min_through_drill),
        "min_annular_mm": exact(settings.vias_min_annular_width),
        "min_hole_to_hole_mm": exact(settings.hole_to_hole_min),
        "min_copper_edge_mm": exact(settings.copper_edge_clearance),
        "min_silk_clearance_mm": exact(settings.silk_clearance),
        "classes": &class_rows,
        "patterns": &patterns,
        "layers": board.copper_layer_count,
        "stackup": stackup,
        "custom_rules": custom,
        "severities_changed": changed,
    });
    let totals = [("patterns_more", patterns.len()), ("classes_more", class_rows.len())];
    while card.to_string().len() > 1500 {
        if patterns.pop().is_some() {
            card["patterns"] = json!(patterns);
            card[totals[0].0] = json!(totals[0].1 - patterns.len());
        } else if class_rows.pop().is_some() {
            card["classes"] = json!(class_rows);
            card[totals[1].0] = json!(totals[1].1 - class_rows.len());
        } else {
            break;
        }
    }
    Ok(card)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::matches;

    #[test]
    fn a_script_check_says_what_it_did_not_compare() {
        let mut engine = crate::tests::engine("coverage");
        let ran = crate::tests::go(&mut engine, "return [kelvin.drc(), kelvin.drc({all_track_errors: true})].map((report) => report.coverage)", crate::Mode::Apply);
        let said = |tracks: &str| json!({ "input": "live", "parity": "no_schematic", "tracks": tracks, "zones": "as_filled" });
        assert_eq!(crate::tests::value(ran), json!([said("first_per_track"), said("all")]));
    }

    #[test]
    fn a_script_check_with_refill_says_it_refilled_and_what_the_fill_covers() {
        let mut engine = crate::tests::engine("refill-coverage");
        let ran = crate::tests::go(&mut engine, "const report = kelvin.drc({refill: true}); return [report.coverage.zones, report.zone_fill, 'zone_fill' in kelvin.drc()]", crate::Mode::Apply);
        let said = json!({ "refilled": true, "complete": true, "zones": 0, "filled": 0, "empty": [], "refused": [], "refill_converged": true, "footprint_zones_as_filled": 0 });
        assert_eq!(crate::tests::value(ran), json!(["refilled", said, false]));
    }

    #[test]
    fn globs_match_references() {
        for (pattern, reference, expected) in [("R1", "r1", true), ("R1", "R10", false), ("R*", "R10", true), ("*1", "C1", true), ("C?", "C12", false), ("U*A*", "U3A", true)] {
            assert_eq!(matches(pattern, reference), expected, "{pattern} {reference}");
        }
    }

    #[test]
    fn a_part_read_takes_board_selectors_and_handles_and_refuses_the_schematic_one() {
        let board = crate::tests::BOARD.trim_end().strip_suffix(')').unwrap();
        let second = r#"(footprint "R" (layer "F.Cu") (uuid "55555555-5555-4555-8555-555555555555") (at 120 110)
            (property "Reference" "R1" (at 0 0 0) (layer "F.SilkS") (uuid "66666666-6666-4666-8666-666666666666") (effects (font (size 1 1)))))"#;
        let file = crate::testing::scratch("selectors").join("t.kicad_pcb");
        std::fs::write(&file, format!("{board}{second}\n)\n")).unwrap();
        let engine = kelvin_engine::core::Engine::open(&file).unwrap();
        let read = |name: &str| super::parts(&engine, super::PartKind::Footprint, Some(&[name.to_owned()]));
        let selectors = |name: &str| read(name).unwrap().iter().map(|part| part["selector"].clone()).collect::<Vec<_>>();
        let (first, other) = (json!("id:22222222-2222-2222-2222-222222222222"), json!("id:55555555-5555-4555-8555-555555555555"));
        assert_eq!(selectors("pcb:R1"), [first, other.clone()]);
        assert_eq!(selectors("id:55555555-5555-4555-8555-555555555555"), [other.clone()]);
        assert_eq!(selectors("#555555"), [other]);
        assert!(read("sch:R1").unwrap_err().to_string().contains("other editor"));
    }

    #[test]
    fn rules_gives_a_stackup_thickness_to_the_nanometre() {
        let source = std::path::PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF is set")).join("kicad/demos/pic_programmer");
        let dir = crate::testing::scratch("rules-stackup");
        for entry in std::fs::read_dir(&source).unwrap().flatten().filter(|entry| entry.path().is_file()) {
            std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
        }
        let mut engine = kelvin_engine::core::Engine::open(&dir.join("pic_programmer.kicad_pro")).unwrap();
        let args = serde_json::json!({ "items": [{ "dielectric_id": 1, "sublayers": [{ "thickness": 1_510_049 }] }] });
        engine.apply_batch(&[kelvin_engine::core::Call { command: "board_stackup.set".to_string(), args }]).unwrap();
        let card = super::rules(&engine).unwrap();
        let core = card["stackup"].as_array().unwrap().iter().find(|row| row["type"] == "dielectric").unwrap();
        assert_eq!(core["thickness_mm"].as_f64(), Some(1.510_049));
    }
}

#[cfg(test)]
#[path = "reads_find_tests.rs"]
mod find_tests;
