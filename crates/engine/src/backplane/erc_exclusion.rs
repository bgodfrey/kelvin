// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) eeschema/erc/erc_exclusion.cpp (to_json, from_json, FromLegacyStrings)
// and eeschema/sch_marker.cpp (ToProto, FromProto): the accepted violations of a project file.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::exclusion::{message_name, position, read_with, write_with};
use crate::kiid::Kiid;
use crate::project::project_file::ProjectFile;
use crate::sch::erc::item::ErcCode;

pub const PATH: &str = "erc.erc_exclusions";
const NM_PER_IU: i64 = 100;
const SHEETS: [&str; 3] = ["sheet_specific_path", "main_item_sheet_path", "aux_item_sheet_path"];

pub fn stored_as_messages(file: &ProjectFile) -> bool {
    file.get("erc.meta.version").and_then(Value::as_i64).is_some_and(|version| version > 0)
}

fn error_name(code: ErcCode) -> String {
    if code == ErcCode::HierachicalLabel { "ERCET_HIERARCHICAL_LABEL".to_owned() } else { message_name("ERCET", &format!("{code:?}")) }
}

fn text_of(entry: &Value) -> Option<String> {
    let marker = entry.get("marker")?;
    let error = marker.get("error_type")?.as_str()?;
    let code = ErcCode::ALL.iter().copied().find(|code| error_name(*code) == error)?;
    let at = |key: &str| marker["position"][key].as_str().and_then(|nm| nm.parse::<i64>().ok()).unwrap_or(0) / NM_PER_IU;
    let nil = Kiid::NIL.to_string();
    let item = |index: usize| marker["items"][index]["value"].as_str().unwrap_or(&nil);
    let second = marker["child"]["text_value"].as_str().unwrap_or_else(|| item(1));
    let sheet = |key: &str| -> String { marker[key]["path"].as_array().into_iter().flatten().filter_map(|step| step["value"].as_str()).map(|step| format!("/{step}")).collect() };
    let [specific, main, aux] = SHEETS.map(sheet);
    Some(format!("{}|{}|{}|{}|{second}|{specific}|{main}|{aux}", code.key(), at("x_nm"), at("y_nm"), item(0)))
}

pub fn read(entry: &Value) -> Option<(String, String)> {
    read_with(entry, text_of)
}

fn entry_of(text: &str) -> Vec<Value> {
    let parts: Vec<&str> = text.split('|').collect();
    let [key, x, y, main, second, sheets @ ..] = parts.as_slice() else { return Vec::new() };
    let nm = |iu: &str| iu.parse::<i64>().unwrap_or(0) * NM_PER_IU;
    let has_child = matches!(*key, "generic-warning" | "generic-error" | "unresolved_variable") && !second.is_empty() && *second != Kiid::NIL.to_string();
    let second_id = Kiid::parse(second).filter(|_| !has_child);
    let mut marker = json!({ "position": position(nm(x), nm(y)) });
    let items: Vec<Value> = [Kiid::parse(main), second_id].into_iter().flatten().filter(|id| *id != Kiid::NIL).map(|id| json!({ "value": id.to_string() })).collect();
    if !items.is_empty() {
        marker["items"] = Value::Array(items);
    }
    if has_child {
        marker["child"] = json!({ "text_value": second });
    }
    for (name, path) in SHEETS.into_iter().zip(sheets).filter(|(_, path)| !path.is_empty()) {
        marker[name] = json!({ "path": path.split('/').filter(|step| !step.is_empty()).map(|step| json!({ "value": step })).collect::<Vec<_>>() });
    }
    let with_code = |code: &ErcCode| {
        let mut marker = marker.clone();
        marker["error_type"] = json!(error_name(*code));
        json!({ "marker": marker })
    };
    ErcCode::ALL.iter().filter(|code| code.key() == *key).map(with_code).collect()
}

pub fn write(stored: Option<&Value>, wanted: &BTreeMap<String, String>) -> Value {
    write_with(stored, wanted, text_of, entry_of)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_accepted_violation_comes_back_with_its_sheets_and_its_text() {
        let id = |n: u32| format!("11111111-0000-4000-8000-00000000000{n}");
        let nil = Kiid::NIL;
        let texts = [
            format!("hier_label_mismatch|100|-200|{}|{}|/{}/{}|/{}|", id(1), id(2), id(3), id(4), id(3)),
            format!("unresolved_variable|0|5|{}|A5|/{}||", id(1), id(3)),
            format!("wire_dangling|1|2|{}|{nil}|||", id(5)),
        ];
        let wanted: BTreeMap<String, String> = texts.iter().map(|text| (text.clone(), "ok".to_owned())).collect();
        let written = write(None, &wanted);
        let back: BTreeMap<String, String> = written.as_array().unwrap().iter().filter_map(read).collect();
        assert_eq!(back, wanted);
        assert_eq!(written[0]["marker"]["error_type"], "ERCET_HIERARCHICAL_LABEL");
        assert_eq!(written[0]["marker"]["position"], json!({ "x_nm": "10000", "y_nm": "-20000" }));
        assert_eq!(write(Some(&written), &wanted), written);
    }

    #[test]
    fn a_pin_conflict_is_accepted_as_a_warning_and_as_an_error() {
        let text = format!("pin_to_pin|1|1|{}|{}|||", Kiid::NIL, Kiid::NIL);
        let wanted = BTreeMap::from([(text, String::new())]);
        let written = write(None, &wanted);
        let names: Vec<&str> = written.as_array().unwrap().iter().filter_map(|entry| entry["marker"]["error_type"].as_str()).collect();
        assert_eq!(names, ["ERCET_PIN_TO_PIN_WARNING", "ERCET_PIN_TO_PIN_ERROR"]);
        assert_eq!(write(Some(&written), &wanted), written);
    }
}
