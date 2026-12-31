// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/drc/drc_exclusion.cpp (to_json, from_json, FromLegacyStrings) and
// pcbnew/pcb_marker.cpp (ToProto, FromProto): the accepted violations of a project file, with the renamed key of pcbnew/drc/drc_item.cpp (Create).

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::drc::report::{MarkerLayer, MarkerType, Violation};
use crate::pcb::layer::{F_CU, PCB_LAYER_ID_COUNT, PcbLayerId};

pub const PATH: &str = "board.design_settings.drc_exclusions";

pub fn error_name(code: DrcCode) -> String {
    match code {
        DrcCode::TextThickness => "DRCET_LINE_WIDTH".to_owned(),
        DrcCode::NetChainStubLength => "DRCET_NET_CHAIN_STUB_TOO_LONG".to_owned(),
        DrcCode::NetChainReturnPath => "DRCET_NET_CHAIN_RETURN_PATH_BREAK".to_owned(),
        _ => message_name("DRCET", &format!("{code:?}")),
    }
}

pub fn renamed(text: &str) -> String {
    match text.strip_prefix("text_thickness|").filter(|_| crate::backplane::compatible()) {
        Some(rest) => format!("line_width|{rest}"),
        None => text.to_owned(),
    }
}

pub(super) fn message_name(prefix: &str, code: &str) -> String {
    let mut name = prefix.to_owned();
    for c in code.chars() {
        if c.is_ascii_uppercase() {
            name.push('_');
        }
        name.push(c.to_ascii_uppercase());
    }
    name
}

fn layer_name(layer: PcbLayerId) -> String {
    format!("BL_{}", layer.name().replace('.', "_"))
}

fn stores_layer(code: DrcCode) -> bool {
    use DrcCode::*;
    matches!(code, CopperSliver | GenericWarning | GenericError | UnconnectedItems | StarvedThermal)
}

fn text_of(entry: &Value) -> Option<String> {
    let marker = entry.get("marker")?;
    let error = marker.get("error_type")?.as_str()?;
    let code = DrcCode::all().iter().copied().find(|code| error_name(*code) == error)?;
    let at = |key: &str| marker["position"][key].as_str().and_then(|nm| nm.parse::<i32>().ok()).unwrap_or(0);
    let items = marker["items"].as_array().into_iter().flatten().filter_map(|item| Kiid::parse(item["value"].as_str()?)).collect();
    let layer = match marker["marker_type"].as_str() {
        Some("MT_DRAWING_SHEET") => MarkerLayer::DrawingSheet,
        _ => MarkerLayer::Board((0..PCB_LAYER_ID_COUNT).map(PcbLayerId).find(|layer| marker["layer"] == layer_name(*layer)).unwrap_or(F_CU)),
    };
    Some(Violation::new(code, items, V2::new(at("x_nm"), at("y_nm")), layer).serialize())
}

pub fn read(entry: &Value) -> Option<(String, String)> {
    read_with(entry, text_of)
}

pub(super) fn read_with(entry: &Value, text_of: fn(&Value) -> Option<String>) -> Option<(String, String)> {
    match entry {
        Value::Object(_) => Some((text_of(entry)?, entry["comment"].as_str().unwrap_or_default().to_owned())),
        Value::Array(pair) => Some((pair.first()?.as_str()?.to_owned(), pair.get(1).and_then(Value::as_str).unwrap_or_default().to_owned())),
        Value::String(text) => Some((text.clone(), String::new())),
        _ => None,
    }
}

pub(super) fn position(x_nm: i64, y_nm: i64) -> Value {
    [("x_nm", x_nm), ("y_nm", y_nm)].into_iter().filter(|(_, nm)| *nm != 0).map(|(key, nm)| (key.to_owned(), json!(nm.to_string()))).collect()
}

fn entry_of(text: &str) -> Vec<Value> {
    let Some(of) = Violation::deserialize(text) else { return Vec::new() };
    let kind = match of.marker_type() {
        MarkerType::Drc => "MT_DRC",
        MarkerType::DrawingSheet => "MT_DRAWING_SHEET",
        MarkerType::Ratsnest => "MT_RATSNEST",
        MarkerType::Parity => "MT_PARITY",
    };
    let mut marker = json!({ "error_type": error_name(of.code), "position": position(i64::from(of.position.x), i64::from(of.position.y)), "marker_type": kind });
    let items: Vec<Value> = of.items.iter().filter(|id| **id != Kiid::NIL).map(|id| json!({ "value": id.to_string() })).collect();
    if !items.is_empty() {
        marker["items"] = Value::Array(items);
    }
    if let (true, MarkerLayer::Board(layer)) = (stores_layer(of.code), of.layer) {
        marker["layer"] = json!(layer_name(layer));
    }
    vec![json!({ "marker": marker })]
}

fn with_comment(mut entry: Value, comment: &str) -> Value {
    if let Value::Object(members) = &mut entry {
        members.remove("comment");
        if !comment.is_empty() {
            members.insert("comment".to_owned(), json!(comment));
        }
    }
    entry
}

pub fn entries(stored: Option<&Value>) -> Vec<Value> {
    let stored = stored.and_then(Value::as_array).into_iter().flatten();
    let converted = |entry: &Value| match read(entry) {
        Some((text, comment)) if !entry.is_object() => entry_of(&renamed(&text)).into_iter().map(|new| with_comment(new, &comment)).collect(),
        _ => vec![entry.clone()],
    };
    stored.flat_map(converted).collect()
}

pub fn write(stored: Option<&Value>, wanted: &BTreeMap<String, String>) -> Value {
    write_with(stored, wanted, text_of, entry_of)
}

pub(super) fn write_with(stored: Option<&Value>, wanted: &BTreeMap<String, String>, text_of: fn(&Value) -> Option<String>, entry_of: fn(&str) -> Vec<Value>) -> Value {
    let mut left = wanted.clone();
    let mut out = Vec::new();
    for entry in stored.and_then(Value::as_array).into_iter().flatten().filter(|entry| entry.is_object()) {
        let Some(text) = text_of(entry) else {
            out.push(entry.clone());
            continue;
        };
        if let Some(comment) = wanted.get(&text) {
            out.push(with_comment(entry.clone(), comment));
            left.remove(&text);
        }
    }
    out.extend(left.iter().flat_map(|(text, comment)| entry_of(text).into_iter().map(|entry| with_comment(entry, comment))));
    Value::Array(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepting_one_more_violation_keeps_those_that_the_fork_stored() {
        let id = |n: u32| json!({ "value": format!("11111111-0000-4000-8000-00000000000{n}") });
        let stored = json!([
            { "comment": "ok", "marker": { "error_type": "DRCET_STARVED_THERMAL", "items": [id(6), id(7)], "layer": "BL_In1_Cu", "marker_type": "MT_DRC", "position": { "x_nm": "13000000", "y_nm": "20000000" } } },
            { "marker": { "error_type": "DRCET_NEWER_THAN_KELVIN", "marker_type": "MT_DRC" } },
        ]);
        let (thermal, comment) = read(&stored[0]).unwrap();
        assert_eq!(thermal, "starved_thermal|13000000|20000000|11111111-0000-4000-8000-000000000006|11111111-0000-4000-8000-000000000007|In1.Cu");
        let new = "clearance|5|0|11111111-0000-4000-8000-000000000001|11111111-0000-4000-8000-000000000002".to_owned();
        let written = write(Some(&stored), &BTreeMap::from([(thermal, comment), (new.clone(), String::new())]));
        assert_eq!((&written[0], &written[1]), (&stored[0], &stored[1]));
        assert_eq!(written[2], json!({ "marker": { "error_type": "DRCET_CLEARANCE", "items": [id(1), id(2)], "marker_type": "MT_DRC", "position": { "x_nm": "5" } } }));
        assert_eq!(read(&written[2]), Some((new, String::new())));
    }

    #[test]
    fn the_net_chain_checks_have_the_names_of_the_fork() {
        for (key, name) in [("net_chain_stub_length", "DRCET_NET_CHAIN_STUB_TOO_LONG"), ("net_chain_return_path", "DRCET_NET_CHAIN_RETURN_PATH_BREAK")] {
            let text = format!("{key}|5|0|11111111-0000-4000-8000-000000000001|11111111-0000-4000-8000-000000000002");
            let written = write(None, &BTreeMap::from([(text.clone(), "ok".to_owned())]));
            assert_eq!(written[0]["marker"]["error_type"], name);
            assert_eq!(read(&written[0]), Some((text, "ok".to_owned())));
        }
    }

    #[test]
    fn a_line_width_accepted_in_kicad_10_stays_accepted() {
        let text = "text_thickness|5|0|11111111-0000-4000-8000-000000000001|00000000-0000-0000-0000-000000000000";
        if !crate::backplane::compatible() {
            assert_eq!(renamed(text), text);
            return;
        }
        let stored = json!([[text, "ok"], text]);
        let kept = entries(Some(&stored));
        assert!(kept.len() == 2 && kept.iter().all(|entry| entry["marker"]["error_type"] == "DRCET_LINE_WIDTH"), "{kept:?}");
        assert_eq!(read(&kept[0]), Some((renamed(text), "ok".to_owned())));
    }
}
