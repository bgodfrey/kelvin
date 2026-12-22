use kelvin_engine::ax::{AxError, CheckArgs, DEFAULT_RADIUS_MM, Inspected, Place, Query, ReviewArgs, facade_lengths};
use kelvin_engine::core::Engine;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Failure, detail_of};
use crate::policy::{Permission, Permissions};

mod connections;
pub(crate) use connections::trace;

pub(crate) fn failed(target: &str, error: AxError) -> Failure {
    let detail = detail_of(&error, target);
    let fault = serde_json::to_value(error.error).ok().and_then(|value| value.as_str().map(|name| name.replace('_', " "))).unwrap_or_default();
    let target = match error.target {
        Some(own) => format!("{target} {own}"),
        None => target.to_string(),
    };
    let hint = if error.choices.is_empty() { error.hint } else { format!("{}; choices: {}", error.hint, error.choices.join(", ")) };
    Failure::new(&fault, target, error.cause, hint).with(detail)
}

fn plain<T: Serialize>(value: T) -> Value {
    let mut value = serde_json::to_value(value).expect("facade replies serialize");
    if let Some(map) = value.as_object_mut() {
        map.remove("next");
    }
    value
}

fn parse<T: serde::de::DeserializeOwned>(target: &str, args: Value) -> Result<T, Failure> {
    serde_json::from_value(args).map_err(|error| crate::host::unreadable(target, crate::reference::signature_of(target), &error))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SummaryOf {
    #[serde(default)]
    of: Option<String>,
}

pub(crate) fn summary(engine: &Engine, permissions: &Permissions, app: Option<&Value>, args: SummaryOf) -> Result<Value, Failure> {
    let ax = engine.ax();
    let Some(name) = args.of else {
        let mut whole = plain(ax.summary());
        if let Some(parts) = whole.as_object_mut() {
            for (part, needed) in [("board", Permission::BoardRead), ("schematic", Permission::SchematicRead)] {
                if !permissions.has(needed) {
                    parts.remove(part);
                }
            }
            parts.extend(app.map(|app| ("app".to_owned(), app.clone())));
        }
        return Ok(whole);
    };
    let (facts, _) = ax.inspect(&name).map_err(|error| failed("kelvin.summary", error))?;
    let needed = if matches!(facts, Inspected::Symbol(_)) { Permission::SchematicRead } else { Permission::BoardRead };
    permissions.require(needed, "kelvin.summary")?;
    let mut value = plain(facts);
    if !permissions.has(Permission::SchematicRead)
        && let Some(part) = value.as_object_mut()
    {
        part.remove("sheet");
    }
    Ok(value)
}

pub(crate) fn lengths(target: &str, args: Value) -> Result<Value, Failure> {
    facade_lengths(args).map_err(|error| failed(target, error))
}

pub(crate) fn find_needs(args: &Value) -> Permission {
    let schematic = args["kind"].as_str().is_some_and(|kind| crate::reads::SCHEMATIC_ONLY.contains(&kind));
    if schematic { Permission::SchematicRead } else { Permission::BoardRead }
}

pub(crate) fn find(engine: &Engine, args: Value) -> Result<Value, Failure> {
    let mut query: Query = parse("kelvin.find", args)?;
    query.limit.get_or_insert(usize::MAX);
    engine.ax().find(&query).map(plain).map_err(|error| failed("kelvin.find", error))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ItemOf {
    id: String,
}

pub(crate) fn item(engine: &Engine, permissions: &Permissions, args: ItemOf) -> Result<Value, Failure> {
    let ax = engine.ax();
    let uuid = ax.id_named(&args.id).map_err(|error| failed("kelvin.item", error))?;
    permissions.require(crate::reads::document_of(engine, &uuid.to_string()), "kelvin.item")?;
    if let Some((kind, row)) = ax.row_of(uuid).map_err(|error| failed("kelvin.item", error))? {
        let mut value = plain(row);
        value["kind"] = Value::from(kind.singular());
        value["id"] = Value::from(uuid.to_string());
        return Ok(value);
    }
    let id = uuid.to_string();
    let mut value = serde_json::json!({ "id": id, "properties_nm": crate::reads::properties(engine, &id)? });
    if let Some(kind) = engine.query("item", &serde_json::json!({ "id": id })).ok().and_then(|found| found["kind"].as_str().map(str::to_owned)) {
        value["kind"] = Value::from(kind);
    }
    Ok(value)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NearOf {
    place: Place,
    #[serde(default)]
    radius: Option<f64>,
    #[serde(default)]
    limit: Option<usize>,
}

pub(crate) fn near(engine: &Engine, args: NearOf) -> Result<Value, Failure> {
    engine.ax().near(&args.place, args.radius.unwrap_or(DEFAULT_RADIUS_MM), args.limit.unwrap_or(usize::MAX)).map(plain).map_err(|error| failed("kelvin.near", error))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MeasureOf {
    a: Place,
    b: Place,
    #[serde(default)]
    layer: Option<String>,
}

pub(crate) fn measure(engine: &Engine, args: MeasureOf) -> Result<Value, Failure> {
    engine.ax().measure(&args.a, &args.b, args.layer.as_deref()).map(plain).map_err(|error| failed("kelvin.measure", error))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NeckOf {
    net: String,
    #[serde(default)]
    layer: Option<String>,
}

pub(crate) fn neck(engine: &Engine, args: NeckOf) -> Result<Value, Failure> {
    engine.ax().neck(&args.net, args.layer.as_deref()).map(plain).map_err(|error| failed("kelvin.measure.neck", error))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CoverageOf {
    #[serde(default)]
    net: Option<String>,
    layer: String,
    #[serde(default, rename = "box")]
    area: Option<[f64; 4]>,
    #[serde(default)]
    zone: Option<String>,
}

pub(crate) fn coverage(engine: &Engine, args: CoverageOf) -> Result<Value, Failure> {
    engine.ax().coverage(args.net.as_deref(), &args.layer, args.area, args.zone.as_deref()).map(plain).map_err(|error| failed("kelvin.measure.coverage", error))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LibFindOf {
    text: String,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    from: Option<usize>,
    #[serde(default)]
    limit: Option<usize>,
    #[serde(default, rename = "for")]
    for_symbol: Option<String>,
    #[serde(default)]
    library: Option<String>,
}

pub(crate) fn lib_find(engine: &Engine, args: LibFindOf) -> Result<Value, Failure> {
    if args.limit == Some(0) {
        return Err(Failure::example("bad arguments", "kelvin.lib.find limit", "the limit is 1 or more", "leave it out for 5", "kelvin.lib.find(\"resistor\", {kind: \"symbol\"})"));
    }
    let kind = args.kind.as_deref().unwrap_or("symbol");
    kelvin_engine::ax::find_cards_in(engine.libraries(), kind, &args.text, args.from.unwrap_or(0), args.limit.unwrap_or(5).min(10), args.for_symbol.as_deref(), args.library.as_deref())
        .map(plain)
        .map_err(|error| failed("kelvin.lib.find", error))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LibSymbolOf {
    id: String,
    #[serde(default)]
    pins: Option<String>,
}

pub(crate) fn lib_symbol(engine: &Engine, args: LibSymbolOf) -> Result<Value, Failure> {
    kelvin_engine::ax::symbol_card(engine.libraries(), &args.id, args.pins.as_deref()).map(plain).map_err(|error| failed("kelvin.lib.symbol", error))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LibFootprintOf {
    id: String,
}

pub(crate) fn lib_footprint(engine: &Engine, args: LibFootprintOf) -> Result<Value, Failure> {
    kelvin_engine::ax::footprint_card(engine.libraries(), &args.id).map(plain).map_err(|error| failed("kelvin.lib.footprint", error))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LibPickOf {
    need: String,
}

pub(crate) fn lib_pick(engine: &Engine, args: LibPickOf) -> Result<Value, Failure> {
    kelvin_engine::ax::pick(engine.libraries(), &args.need).map(plain).map_err(|error| failed("kelvin.lib.pick", error))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LibLibrariesOf {
    #[serde(default, rename = "match")]
    needle: Option<String>,
    #[serde(default)]
    kind: Option<String>,
    from: Option<usize>,
    limit: Option<usize>,
    counts: Option<bool>,
}

pub(crate) fn lib_libraries(engine: &Engine, args: LibLibrariesOf) -> Result<Value, Failure> {
    let (manager, kind, needle) = (engine.libraries(), args.kind.as_deref(), args.needle.as_deref());
    let page = match (args.from, args.limit, args.counts) {
        (None, None, None) => kelvin_engine::ax::libraries_list(manager, kind, needle),
        (from, limit, counts) => kelvin_engine::ax::libraries_page(manager, kind, needle, from.unwrap_or(0), limit.unwrap_or(40), counts.unwrap_or(true)),
    };
    page.map(plain).map_err(|error| failed("kelvin.lib.libraries", error))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RulesOf {}

pub(crate) fn rules(engine: &Engine, _args: RulesOf) -> Result<Value, Failure> {
    crate::reads::rules(engine)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReviewOf {
    #[serde(default)]
    checks: Option<Vec<String>>,
    #[serde(default, rename = "box")]
    area: Option<[f64; 4]>,
    #[serde(default)]
    from: Option<usize>,
    limit: Option<usize>,
}

pub(crate) fn review(engine: &Engine, args: ReviewOf) -> Result<Value, Failure> {
    if args.limit.is_some_and(|n| !(1..=64).contains(&n)) {
        return Err(Failure::new("bad arguments", "kelvin.review", "limit must be 1 to 64", "Omit limit for a short page or use the returned next_from as from."));
    }
    let from = args.from.unwrap_or(0);
    let review = engine
        .ax()
        .review(&ReviewArgs { checks: args.checks, per_rule: None, pin: None, area: args.area, from: Some(from) })
        .map_err(|error| failed("kelvin.review", error))?;
    let start = from.min(review.all.len());
    let count = args.limit.unwrap_or(review.findings.len()).min(review.all.len() - start);
    let end = start + count;
    let left_undone = review.all.len() - end;
    let mut value = serde_json::json!({ "rubric": review.rubric, "findings": &review.all[start..end], "left_undone": left_undone, "total": review.all.len() });
    if left_undone > 0 {
        value["next_from"] = serde_json::json!(end);
    }
    Ok(value)
}

pub(crate) fn drc_local(engine: &Engine, mut args: CheckArgs) -> Result<Value, Failure> {
    args.per_rule.get_or_insert(usize::MAX);
    engine.ax().check(&args).map(|job| plain(job.run_aside())).map_err(|error| failed("kelvin.drc.local", error))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::Mode;
    use crate::tests::{engine, error, go, value};

    #[test]
    fn measure_through_the_facade_returns_the_gap_in_millimetres() {
        let mut engine = engine("measure");
        let gap = value(go(&mut engine, "const r = kelvin.footprint('R1'); const g = kelvin.measure([toMm(r.x), toMm(r.y)], 'outline'); return [g.gap_mm, g.layer, g.a.text, g.b.text]", Mode::Apply));
        assert_eq!(gap[0], json!(10.08), "{gap}");
        assert_eq!(gap[1], json!("F.Cu"), "{gap}");
        assert_eq!(gap[2], json!("point"), "{gap}");
        assert_eq!(gap[3], json!("outline"), "{gap}");
        let coverage = value(go(&mut engine, "return kelvin.measure.coverage({layer: 'F.Cu', box: [0, 0, 10, 10]})", Mode::Apply));
        assert_eq!(coverage["coverage"].as_f64(), Some(0.0), "{coverage}");
        let nanometres = error(go(&mut engine, "const r = kelvin.footprint('R1'); return kelvin.measure([r.x, r.y], 'outline')", Mode::Apply));
        assert!(nanometres.contains("nanometres"), "{nanometres}");
        let refused = error(go(&mut engine, "return kelvin.measure('no such net', 'R1')", Mode::Apply));
        assert!(refused.contains("kelvin.measure"), "{refused}");
    }

    #[test]
    fn lib_ops_return_cards_picks_and_libraries() {
        let mut engine = engine("measure");
        let card = value(go(&mut engine, "return kelvin.lib.symbol('Device:R')", Mode::Apply));
        let end = value(go(&mut engine, "return kelvin.lib.symbol('Device:R').pins[0].at_mm", Mode::Apply));
        assert_eq!(end.as_array().map(|at| at.iter().filter_map(serde_json::Value::as_f64).collect::<Vec<_>>()), Some(vec![0.0, 3.81]), "{end}");
        assert_eq!(card["pins"].as_array().map(Vec::len), Some(2), "{card}");
        assert_eq!(card["pins"][0]["n"], json!("1"), "{card}");
        let picked = value(go(&mut engine, "return kelvin.lib.pick('cap 100nF 0603')", Mode::Apply));
        assert_eq!(picked["symbol"], json!("Device:C"), "{picked}");
        assert_eq!(picked["footprint"], json!("Capacitor_SMD:C_0603_1608Metric"), "{picked}");
        let footprint = value(go(&mut engine, "return kelvin.lib.footprint('Capacitor_SMD:C_0603_1608Metric')", Mode::Apply));
        assert!(footprint["pads"].as_array().is_some_and(|pads| pads.len() >= 2), "{footprint}");
        let found = value(go(&mut engine, "return kelvin.lib.find('resistor', {kind: 'symbol'})", Mode::Apply));
        assert!(found["total"].as_u64().unwrap_or(0) >= 1, "{found}");
        let libraries = value(go(&mut engine, "return kelvin.lib.libraries({match: 'device'})", Mode::Apply));
        assert!(libraries["libraries"].as_array().is_some_and(|rows| rows.iter().any(|row| row["name"] == "Device")), "{libraries}");
        let refused = error(go(&mut engine, "return kelvin.lib.pick('flux')", Mode::Apply));
        assert!(refused.contains("kelvin.lib.find"), "{refused}");
    }

    #[test]
    fn rules_returns_the_board_minima_and_net_classes() {
        let source = std::path::PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF is set")).join("kicad/demos/pic_programmer");
        let dir = crate::testing::scratch("rules-demo");
        for entry in std::fs::read_dir(&source).unwrap().flatten().filter(|entry| entry.path().is_file()) {
            std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
        }
        let mut engine = kelvin_engine::core::Engine::open(&dir.join("pic_programmer.kicad_pro")).unwrap();
        let rules = value(go(&mut engine, "return kelvin.rules()", Mode::Apply));
        for (key, in_file) in [("min_track_mm", 0.25), ("min_clearance_mm", 0.0), ("min_via_diameter_mm", 0.9), ("min_hole_to_hole_mm", 0.25), ("min_copper_edge_mm", 0.01)] {
            assert_eq!(rules[key].as_f64(), Some(in_file), "{key}: {rules}");
        }
        let classes: Vec<_> = rules["classes"].as_array().into_iter().flatten().map(|class| (class["name"].as_str(), class["clearance_mm"].as_f64(), class["track_mm"].as_f64())).collect();
        assert_eq!(classes, [(Some("Default"), Some(0.25), Some(0.5)), (Some("POWER"), Some(0.28), Some(0.8))], "{rules}");
        assert!(rules["layers"].as_u64().unwrap_or(0) >= 1, "{rules}");
        assert!(rules["stackup"].as_array().is_some_and(|items| !items.is_empty()), "{rules}");
    }

    #[test]
    fn review_through_the_facade_returns_the_rubric_and_findings() {
        let mut engine = engine("measure");
        let review = value(go(&mut engine, "return kelvin.review()", Mode::Apply));
        let rubric = review["rubric"].as_array().expect("the rubric");
        assert_eq!(rubric.len(), 12, "{review}");
        assert!(rubric.iter().any(|row| row["area"] == json!("impedance") && row["state"] == json!("not checked")), "{review}");
        assert!(review["findings"].is_array(), "{review}");
        let left = review["left_undone"].as_u64().expect("left_undone counts the findings past the page");
        assert_eq!(review.get("next_from").is_some(), left > 0, "{review}");
        let refused = error(go(&mut engine, "return kelvin.review({checks: ['nope']})", Mode::Apply));
        assert!(refused.contains("kelvin.review"), "{refused}");
    }
}
