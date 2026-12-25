use serde_json::{Value, json};

use crate::sch::screen::SchItem;

use super::sheet_fixture_tests::{FONT, open_sheet};
use super::{Call, Engine};

pub(super) const ROOT: &str = "dddddddd-0000-4000-8000-0000000000ff";
pub(super) const R1: &str = "dddddddd-0000-4000-8000-000000000001";
const Q1: &str = "dddddddd-0000-4000-8000-000000000002";

pub(super) fn lib_symbol(name: &str, prefix: &str, pins: usize) -> String {
    let pins: String = [(0.0, 3.81, 270), (0.0, -3.81, 90), (2.54, 0.0, 180)][..pins]
        .iter()
        .enumerate()
        .map(|(i, (x, y, angle))| format!("(pin passive line (at {x} {y} {angle}) (length 1.27) (name \"P{}\" {FONT}) (number \"{}\" {FONT}))", i + 1, i + 1))
        .collect();
    format!(
        "(symbol \"Lib:{name}\" (exclude_from_sim no) (in_bom yes) (on_board yes) \
         (property \"Reference\" \"{prefix}\" (at 2.032 0 90) {FONT}) (property \"Value\" \"{name}\" (at 0 0 90) {FONT}) \
         (symbol \"{name}_1_1\" {pins}))"
    )
}

pub(super) fn symbol(lib: &str, id: &str, reference: &str, value: &str, x: f64, sim: &[(&str, &str)]) -> String {
    let sim: String = sim.iter().map(|(name, text)| format!("(property \"{name}\" \"{text}\" (at {x} 25.4 0) (hide yes) {FONT})")).collect();
    format!(
        "(symbol (lib_id \"Lib:{lib}\") (at {x} 25.4 0) (unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) \
         (uuid \"{id}\") (property \"Reference\" \"{reference}\" (at {x} 25.4 0) {FONT}) \
         (property \"Value\" \"{value}\" (at {x} 25.4 0) {FONT}) {sim} \
         (instances (project \"t\" (path \"/{ROOT}\" (reference \"{reference}\") (unit 1)))))"
    )
}

fn engine(name: &str) -> (Engine, std::path::PathBuf) {
    engine_with_value(name, "1k")
}

fn engine_with_value(name: &str, r_value: &str) -> (Engine, std::path::PathBuf) {
    let dir = crate::test_ref::scratch(&format!("sim-model-editor-{name}"));
    let items = [symbol("R", R1, "R1", r_value, 25.4, &[]), symbol("Q", Q1, "Q1", "Q", 50.8, &[])];
    let libs = [lib_symbol("R", "R", 2), lib_symbol("Q", "Q", 3)];
    (open_sheet(&dir.join("t.kicad_sch"), ROOT, &libs.join(" "), &items.join(" ")), dir)
}

fn edit(engine: &Engine, id: &str, session: &Value, edit: Value) -> Value {
    let args = json!({ "id": id, "session": session, "edit": edit });
    engine.query("sim.model_editor", &args).unwrap()
}

fn open(engine: &Engine, id: &str) -> Value {
    engine.query("sim.model_editor", &json!({ "id": id })).unwrap()
}

fn field(session: &Value, name: &str) -> Option<String> {
    session["fields"].as_array().unwrap().iter().find(|field| field["name"] == name).map(|field| field["text"].as_str().unwrap().to_string())
}

pub(super) fn symbol_fields(engine: &Engine, id: &str) -> Vec<(String, String, bool)> {
    let design = engine.design();
    let doc = design.documents()[0];
    design
        .screen(doc)
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) if symbol.uuid.to_string() == id => {
                Some(symbol.fields.iter().map(|field| (field.name.clone(), field.text.text.clone(), field.text.visible)).collect())
            }
            _ => None,
        })
        .unwrap()
}

fn group_param(view: &Value, name: &str) -> Value {
    view["groups"].as_array().unwrap().iter().flat_map(|group| group["params"].as_array().unwrap().iter()).find(|param| param["name"] == name).cloned().unwrap_or(Value::Null)
}

#[test]
fn a_passive_symbol_opens_as_the_model_that_its_value_infers() {
    let (engine, _) = engine("open");
    let opened = open(&engine, R1);
    let view = &opened["view"];
    assert_eq!(view["source"], "builtin");
    assert_eq!(view["stored_in_value"], true);
    assert_eq!(view["store_enabled"], true);
    let selected: Vec<&str> = view["devices"].as_array().unwrap().iter().filter(|device| device["selected"] == true).map(|device| device["device"].as_str().unwrap()).collect();
    assert_eq!(selected, ["R"]);
    assert_eq!(group_param(view, "r")["value"], "1k");
    assert_eq!(view["pins"].as_array().unwrap().len(), 2);
    assert_eq!(view["pins"][0]["label"], "1 (\"P1\")");
    assert_eq!(view["devices"][0]["description"], "None");
    assert_eq!(view["pins"][0]["model_pin"], 0);
    assert_eq!(view["model_pins"], json!(["1 (\"+\")", "2 (\"-\")"]));
    assert!(view["code"].as_str().unwrap().contains("1k"), "{}", view["code"]);
    assert_eq!(field(&opened["session"], "Value").as_deref(), Some("1k"));
}

#[test]
fn an_edit_changes_the_working_state_and_ok_writes_it_into_the_symbol() {
    let (mut engine, _) = engine("apply");
    let opened = open(&engine, R1);
    let changed = edit(&engine, R1, &opened["session"], json!({ "op": "set_param", "name": "r", "value": "4.7k" }));
    assert_eq!(group_param(&changed["view"], "r")["value"], "4.7k");
    let unstored = edit(&engine, R1, &changed["session"], json!({ "op": "set_stored_in_value", "on": false }));
    assert_eq!(unstored["view"]["stored_in_value"], false);
    assert_eq!(field(&unstored["session"], "Sim.Params").as_deref(), Some("r=4.7k"));
    let call = Call { command: "sim.set_model".to_string(), args: json!({ "id": R1, "session": unstored["session"] }) };
    engine.apply_batch(&[call]).unwrap();
    let fields = symbol_fields(&engine, R1);
    let text = |name: &str| fields.iter().find(|(field, _, _)| field == name).map(|(_, text, visible)| (text.clone(), *visible));
    assert_eq!(text("Sim.Params"), Some(("r=4.7k".to_string(), false)));
    assert_eq!(text("Sim.Device"), Some(("R".to_string(), false)));
    assert_eq!(text("Value"), Some(("1k".to_string(), true)));
    engine.undo().unwrap();
    assert!(symbol_fields(&engine, R1).iter().all(|(name, _, _)| name != "Sim.Params"));
}

#[test]
fn a_device_and_a_type_pick_a_new_model_and_a_pin_moves_to_another_model_pin() {
    let (engine, _) = engine("device");
    let opened = open(&engine, Q1);
    let device = edit(&engine, Q1, &opened["session"], json!({ "op": "choose_device", "device": "NPN" }));
    assert_eq!(device["view"]["source"], "builtin");
    assert_eq!(field(&device["session"], "Sim.Device").as_deref(), Some("NPN"));
    let types: Vec<&str> = device["view"]["types"].as_array().unwrap().iter().map(|model| model["description"].as_str().unwrap()).collect();
    assert!(types.contains(&"Gummel-Poon") && types.contains(&"VBIC"), "{types:?}");
    let vbic = device["view"]["types"].as_array().unwrap().iter().find(|model| model["description"] == "VBIC").unwrap()["index"].clone();
    let picked = edit(&engine, Q1, &device["session"], json!({ "op": "choose_type", "type": vbic }));
    assert_eq!(field(&picked["session"], "Sim.Type").as_deref(), Some("VBIC"));
    assert!(picked["view"]["model_pins"].as_array().unwrap().len() >= 3);
    let swapped = edit(&engine, Q1, &picked["session"], json!({ "op": "set_pin", "pin": "1", "model_pin": 1 }));
    assert_eq!(swapped["view"]["pins"][0]["model_pin"], 1);
    assert_eq!(swapped["view"]["pins"][1]["model_pin"], Value::Null);
    let pins = field(&swapped["session"], "Sim.Pins").unwrap();
    assert!(pins.starts_with("1="), "{pins}");
    let unassigned = edit(&engine, Q1, &swapped["session"], json!({ "op": "set_pin", "pin": "1", "model_pin": null }));
    assert_eq!(unassigned["view"]["pins"][0]["model_pin"], Value::Null);
}

#[test]
fn a_library_gives_its_models_and_a_chosen_model_fills_the_name_and_the_library_fields() {
    let (engine, dir) = engine("library");
    let library = dir.join("diodes.lib");
    std::fs::write(&library, ".model DMOD D(Is=1e-14 Rs=2)\n.model DFAST D(Is=2e-14)\n").unwrap();
    let path = library.to_string_lossy().replace('\\', "/");
    let opened = open(&engine, R1);
    let source = edit(&engine, R1, &opened["session"], json!({ "op": "set_source", "source": "library" }));
    assert_eq!(source["view"]["source"], "library");
    let loaded = edit(&engine, R1, &source["session"], json!({ "op": "set_library", "path": path }));
    assert_eq!(loaded["view"]["library"]["models"], json!(["DMOD", "DFAST"]));
    let chosen = edit(&engine, R1, &loaded["session"], json!({ "op": "choose_model", "name": "DFAST" }));
    assert_eq!(field(&chosen["session"], "Sim.Name").as_deref(), Some("DFAST"));
    assert_eq!(field(&chosen["session"], "Sim.Library").as_deref(), Some(path.as_str()));
    assert_eq!(field(&chosen["session"], "Sim.Device").as_deref(), Some("D"));
    assert_eq!(chosen["view"]["library"]["model"], "DFAST");
    assert_eq!(chosen["view"]["message"], "");
}

fn ibis_engine(name: &str, diff_pin: bool) -> (Engine, String) {
    let reference = std::path::PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF names the reference directory"));
    let source = reference.join("kicad/demos/simulation/ibis");
    let dir = crate::test_ref::scratch(&format!("sim-model-ibis-{name}"));
    for file in ["ibis.kicad_pro", "ibis.kicad_sch"] {
        std::fs::copy(source.join(file), dir.join(file)).unwrap();
    }
    let library = std::fs::read_to_string(source.join("ibis_v1_1.ibs")).unwrap();
    let library = if diff_pin { library.replace("[Model]         Input", "[Diff Pin]  inv_pin  vdiff  tdelay_typ  tdelay_min  tdelay_max\n  3  4  -1.0V  NA  NA  NA\n\n[Model]         Input") } else { library };
    std::fs::write(dir.join("ibis_v1_1.ibs"), library).unwrap();
    let engine = Engine::open(&dir.join("ibis.kicad_sch")).unwrap();
    let design = engine.design();
    let id = design
        .screen(design.documents()[0])
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) if symbol.fields.iter().any(|field| field.name == "Sim.Ibis.Pin") => Some(symbol.uuid.to_string()),
            _ => None,
        })
        .expect("the demo places a symbol with an IBIS model");
    (engine, id)
}

#[test]
fn an_ibis_pin_lists_its_models_a_waveform_keeps_the_values_and_ok_writes_the_ibis_fields() {
    let (mut engine, id) = ibis_engine("edit", false);
    let opened = open(&engine, &id);
    let pin = edit(&engine, &id, &opened["session"], json!({ "op": "set_ibis_pin", "pin": "3" }));
    assert_eq!(pin["view"]["ibis"]["models"], json!(["Input"]));
    assert_eq!(pin["view"]["ibis"]["model"], "Input", "a pin with one model takes it");
    assert_eq!(field(&pin["session"], "Sim.Ibis.Pin").as_deref(), Some("3"));
    let two = edit(&engine, &id, &pin["session"], json!({ "op": "set_ibis_pin", "pin": "1" }));
    assert_eq!(two["view"]["ibis"]["models"], json!([]), "the file defines no model POWER");
    assert_eq!(two["view"]["ibis"]["model"], "");
    assert!(engine.query("sim.model_editor", &json!({ "id": id, "session": pin["session"], "edit": { "op": "set_ibis_model", "name": "Output" } })).is_err(), "pin 3 has no model Output");
    let dc_index = pin["view"]["ibis"]["waveforms"].as_array().unwrap().iter().find(|waveform| waveform["description"].as_str().unwrap().to_lowercase().contains("dc")).map(|waveform| waveform["index"].clone()).expect("a DC driver waveform");
    let dc = edit(&engine, &id, &pin["session"], json!({ "op": "choose_waveform", "type": dc_index }));
    assert_eq!(group_param(&dc["view"], "dc")["value"], "hi-Z");
    assert_eq!(group_param(&dc["view"], "ton"), Value::Null);
    assert_eq!(field(&dc["session"], "Sim.Ibis.Pin").as_deref(), Some("3"), "the IBIS fields stay when the waveform changes");
    engine.apply_batch(&[Call { command: "sim.set_model".to_string(), args: json!({ "id": id, "session": dc["session"] }) }]).unwrap();
    let fields = symbol_fields(&engine, &id);
    let text = |name: &str| fields.iter().find(|(field, _, _)| field == name).map(|(_, text, _)| text.clone());
    assert_eq!(text("Sim.Ibis.Pin").as_deref(), Some("3"));
    assert_eq!(text("Sim.Ibis.Model").as_deref(), Some("Input"));
    assert_eq!(text("Sim.Type").as_deref(), Some("DCDRIVER"));
}

#[test]
fn a_differential_pin_offers_the_differential_choice_and_it_adds_the_third_model_pin() {
    let (engine, id) = ibis_engine("diff", true);
    let opened = open(&engine, &id);
    let plain = edit(&engine, &id, &opened["session"], json!({ "op": "set_ibis_pin", "pin": "4" }));
    assert_eq!(plain["view"]["ibis"]["can_diff"], true);
    assert_eq!(plain["view"]["ibis"]["diff"], false);
    assert_eq!(plain["view"]["model_pins"].as_array().unwrap().len(), 2);
    let diff = edit(&engine, &id, &plain["session"], json!({ "op": "set_ibis_diff", "on": true }));
    assert_eq!(diff["view"]["ibis"]["diff"], true);
    assert_eq!(field(&diff["session"], "Sim.Ibis.Diff").as_deref(), Some("1"));
    assert_eq!(diff["view"]["model_pins"].as_array().unwrap().len(), 3);
    let single = edit(&engine, &id, &diff["session"], json!({ "op": "set_ibis_pin", "pin": "1" }));
    assert_eq!(single["view"]["ibis"]["can_diff"], false);
    assert_eq!(field(&single["session"], "Sim.Ibis.Diff").as_deref(), Some(""));
}

#[test]
fn an_embedded_library_is_read_from_the_session_and_ok_stores_it_in_the_schematic_and_it_resolves_afterwards() {
    let (mut engine, dir) = engine("embed");
    let library = dir.join("diodes.lib");
    std::fs::write(&library, ".model DMOD D(Is=1e-14 Rs=2)\n.model DFAST D(Is=2e-14)\n").unwrap();
    let path = library.to_string_lossy().replace('\\', "/");
    let opened = open(&engine, R1);
    let source = edit(&engine, R1, &opened["session"], json!({ "op": "set_source", "source": "library" }));
    let embedded = edit(&engine, R1, &source["session"], json!({ "op": "set_library", "path": path, "embed": true }));
    assert_eq!(embedded["view"]["library"]["path"], "kicad-embed://diodes.lib");
    assert_eq!(embedded["view"]["library"]["models"], json!(["DMOD", "DFAST"]));
    std::fs::remove_file(&library).unwrap();
    let chosen = edit(&engine, R1, &embedded["session"], json!({ "op": "choose_model", "name": "DFAST" }));
    assert_eq!(field(&chosen["session"], "Sim.Library").as_deref(), Some("kicad-embed://diodes.lib"));
    assert_eq!(chosen["session"]["embedded"].as_array().unwrap().len(), 1);
    engine.apply_batch(&[Call { command: "sim.set_model".to_string(), args: json!({ "id": R1, "session": chosen["session"] }) }]).unwrap();
    assert!(engine.design().schematic().embedded_files.contains_key("diodes.lib"), "OK embeds the file in the schematic");
    let reopened = open(&engine, R1);
    assert_eq!(reopened["view"]["library"]["models"], json!(["DMOD", "DFAST"]), "the embedded copy resolves without the file");
    assert_eq!(reopened["view"]["library"]["model"], "DFAST");
    engine.undo().unwrap();
    assert!(engine.design().schematic().embedded_files.is_empty());
}

#[test]
fn sim_editor_type_memory() {
    let cases: &[(&str, fn())] = &[
        ("a_type_keeps_its_parameters_while_another_type_is_chosen_and_a_device_returns_to_its_last_type", || {
    let (engine, _) = engine("memory");
    let opened = open(&engine, Q1);
    let device = edit(&engine, Q1, &opened["session"], json!({ "op": "choose_device", "device": "NPN" }));
    let index_of = |view: &Value, description: &str| view["types"].as_array().unwrap().iter().find(|model| model["description"] == description).unwrap()["index"].clone();
    let gummel = index_of(&device["view"], "Gummel-Poon");
    let vbic = index_of(&device["view"], "VBIC");
    let first = edit(&engine, Q1, &device["session"], json!({ "op": "choose_type", "type": gummel }));
    let names: Vec<String> = first["view"]["groups"].as_array().unwrap().iter().flat_map(|group| group["params"].as_array().unwrap().iter()).map(|param| param["name"].as_str().unwrap().to_string()).collect();
    assert!(names.iter().any(|name| name == "bf"), "{names:?}");
    let changed = edit(&engine, Q1, &first["session"], json!({ "op": "set_param", "name": "bf", "value": "150" }));
    assert_eq!(group_param(&changed["view"], "bf")["value"], "150");
    let other = edit(&engine, Q1, &changed["session"], json!({ "op": "choose_type", "type": vbic }));
    assert_eq!(field(&other["session"], "Sim.Type").as_deref(), Some("VBIC"));
    let back = edit(&engine, Q1, &other["session"], json!({ "op": "choose_type", "type": gummel }));
    assert_eq!(group_param(&back["view"], "bf")["value"], "150");
    let away = edit(&engine, Q1, &back["session"], json!({ "op": "choose_device", "device": "R" }));
    let again = edit(&engine, Q1, &away["session"], json!({ "op": "choose_device", "device": "NPN" }));
    assert_eq!(field(&again["session"], "Sim.Type").as_deref(), Some("GUMMELPOON"));
    assert_eq!(group_param(&again["view"], "bf")["value"], "150");
}),
        ("evaluating_the_parameters_replaces_an_expression_by_its_value_and_keeps_a_typed_value", || {
    let (engine, _) = engine("evaluate");
    let opened = open(&engine, Q1);
    let device = edit(&engine, Q1, &opened["session"], json!({ "op": "choose_device", "device": "NPN" }));
    let vbic = device["view"]["types"].as_array().unwrap().iter().find(|model| model["description"] == "Gummel-Poon").unwrap()["index"].clone();
    let picked = edit(&engine, Q1, &device["session"], json!({ "op": "choose_type", "type": vbic }));
    let expression = edit(&engine, Q1, &picked["session"], json!({ "op": "set_param", "name": "bf", "value": "100+50" }));
    let typed = edit(&engine, Q1, &expression["session"], json!({ "op": "set_param", "name": "vaf", "value": "75.0" }));
    assert_eq!(group_param(&typed["view"], "bf")["value"], "100+50");
    let evaluated = edit(&engine, Q1, &typed["session"], json!({ "op": "evaluate_params" }));
    assert_eq!(group_param(&evaluated["view"], "bf")["value"], "150");
    assert_eq!(group_param(&evaluated["view"], "vaf")["value"], "75.0");
}),
        ("an_expression_typed_in_the_value_of_a_passive_keeps_its_type_until_it_is_evaluated", || {
    let (engine, _) = engine("expression");
    let opened = open(&engine, R1);
    let typed = edit(&engine, R1, &opened["session"], json!({ "op": "set_param", "name": "r", "value": "2200+500" }));
    let selected: Vec<&str> = typed["view"]["types"].as_array().unwrap().iter().filter(|model| model["selected"] == true).map(|model| model["description"].as_str().unwrap()).collect();
    assert_eq!(selected, ["Ideal"]);
    let evaluated = edit(&engine, R1, &typed["session"], json!({ "op": "evaluate_params" }));
    assert_eq!(field(&evaluated["session"], "Value").as_deref(), Some("2.7k"));
    assert_eq!(group_param(&evaluated["view"], "r")["value"], "2.7k");
}),
    ];
    crate::test_ref::run_cases(cases);
}

#[test]
fn turning_off_the_value_storage_of_an_inferred_passive_restores_its_value_text_as_it_was_and_keeping_it_writes_the_edited_value() {
    let value_after = |edit_param: bool, stored: bool| {
        let (mut engine, _) = engine_with_value("restore", "4.7K");
        let opened = open(&engine, R1);
        assert_eq!(opened["view"]["stored_in_value"], true);
        let mut session = opened["session"].clone();
        if edit_param {
            session = edit(&engine, R1, &session, json!({ "op": "set_param", "name": "r", "value": "2.2k" }))["session"].clone();
        }
        if !stored {
            session = edit(&engine, R1, &session, json!({ "op": "set_stored_in_value", "on": false }))["session"].clone();
        }
        engine.apply_batch(&[Call { command: "sim.set_model".to_string(), args: json!({ "id": R1, "session": session }) }]).unwrap();
        symbol_fields(&engine, R1).into_iter().find(|(name, _, _)| name == "Value").map(|(_, text, _)| text)
    };
    assert_eq!(value_after(false, false).as_deref(), Some("4.7K"), "cleared at once");
    assert_eq!(value_after(true, false).as_deref(), Some("4.7K"), "cleared after an edit of the parameter");
    assert_eq!(value_after(true, true).as_deref(), Some("2.2k"), "kept: the edited value");
}
