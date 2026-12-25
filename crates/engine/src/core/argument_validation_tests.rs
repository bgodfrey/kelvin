use serde_json::{Value, json};

use crate::ax::{AxError, Detail, Fault};
use crate::core::{ArgDef, ArgKind, Args, CommandError, Engine, ProblemKind};
use crate::core::pcb_tests::{FOOTPRINT, PAD, board, board_with_project, call, footprint, track};
use crate::core::sheet_fixture_tests::open_sheet;

const HUGE: i64 = 4_294_967_297;
const VIA: &str = "eeeeeeee-0000-4000-8000-000000000061";
const TRACK_ID: &str = "eeeeeeee-0000-4000-8000-000000000010";
const ZONE: &str = "eeeeeeee-0000-4000-8000-000000000070";
const SYMBOL: &str = "eeeeeeee-0000-4000-8000-000000000071";

fn via_text() -> String {
    format!("(via (at 5 5) (size 0.8) (drill 0.4) (layers \"F.Cu\" \"B.Cu\") (net \"N1\") (uuid \"{VIA}\"))")
}

fn zone_text() -> String {
    format!(
        "(zone (net \"GND\") (layer \"F.Cu\") (uuid \"{ZONE}\") (hatch edge 0.5) (connect_pads (clearance 0.5)) \
         (min_thickness 0.25) (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5)) \
         (polygon (pts (xy 0 0) (xy 10 0) (xy 10 10) (xy 0 10))))"
    )
}

fn board_engine(name: &str) -> Engine {
    let pad = format!("(pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\") (net \"N1\") (uuid \"{PAD}\"))");
    let mut engine = board(name, &format!("{}{}{}", footprint(&pad), track(), via_text()));
    engine.apply_batch(&[call("item.add", json!({ "document": "b.kicad_pcb", "text": zone_text() }))]).unwrap();
    engine
}

fn schematic_engine(name: &str) -> Engine {
    let dir = crate::test_ref::scratch(&format!("argument-validation-{name}"));
    let font = "(effects (font (size 1.27 1.27)))";
    let lib = format!(
        "(symbol \"Device:R\" (pin_names (offset 0)) (exclude_from_sim no) (in_bom yes) (on_board yes) \
         (property \"Reference\" \"R\" (at 2.032 0 90) {font}) (property \"Value\" \"R\" (at 0 0 90) {font}) \
         (symbol \"R_1_1\" (pin passive line (at 0 3.81 270) (length 1.27) (name \"~\" {font}) (number \"1\" {font})) \
         (pin passive line (at 0 -3.81 90) (length 1.27) (name \"~\" {font}) (number \"2\" {font}))))"
    );
    let symbol = format!(
        "(symbol (lib_id \"Device:R\") (at 50.8 50.8 0) (unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) \
         (uuid \"{SYMBOL}\") (property \"Reference\" \"R1\" (at 53.34 50.8 90) {font}) \
         (property \"Value\" \"10k\" (at 50.8 50.8 90) {font}) (pin \"1\" (uuid \"eeeeeeee-0000-4000-8000-000000000072\")) \
         (pin \"2\" (uuid \"eeeeeeee-0000-4000-8000-000000000073\")) \
         (instances (project \"t\" (path \"/eeeeeeee-0000-4000-8000-0000000000ff\" (reference \"R1\") (unit 1)))))"
    );
    open_sheet(&dir.join("t.kicad_sch"), "eeeeeeee-0000-4000-8000-0000000000ff", &lib, &symbol)
}

fn refused_command(engine: &mut Engine, command: &str, args: Value, argument: &str) {
    let depth = engine.undo_depth();
    let refusal = engine.apply_batch(&[call(command, args)]).unwrap_err();
    assert!(
        matches!(refusal.error, CommandError::Argument { ref name, .. } if name == argument),
        "{command} {argument}: {refusal:?}"
    );
    assert_eq!(engine.undo_depth(), depth, "{command} {argument}");
}

fn refused_query(engine: &Engine, command: &str, args: Value, argument: &str) {
    let refusal = engine.query(command, &args).unwrap_err();
    assert!(
        matches!(refusal, CommandError::Argument { ref name, .. } if name == argument),
        "{command} {argument}: {refusal:?}"
    );
}

#[test]
fn a_length_of_two_to_the_32_plus_1_is_an_error_for_every_converted_argument() {
    let board_rows: [(&str, Value, &str); 9] = [
        ("board_item.set_track_via_properties", json!({ "selection": [VIA], "diameter": HUGE }), "diameter"),
        ("board_item.set_track_via_properties", json!({ "selection": [TRACK_ID], "width": HUGE }), "width"),
        ("board_item.set_track_via_properties", json!({ "selection": [VIA], "drill": HUGE }), "drill"),
        ("board.edit_tracks_and_vias", json!({ "track_width": HUGE }), "track_width"),
        ("board.edit_tracks_and_vias", json!({ "filter_via_diameter": HUGE }), "filter_via_diameter"),
        ("board.autoroute_selected", json!({ "items": [PAD], "at": [HUGE, 0] }), "at"),
        (
            "board.set_pad_properties",
            json!({ "selection": [PAD], "shape": "custom_circle", "size_x": 1_000_000, "primitives": [{ "type": "segment", "start": [HUGE, 0], "end": [1000, 1000], "width": 100000 }] }),
            "primitives",
        ),
        ("board.set_pad_properties", json!({ "selection": [PAD], "size_x": HUGE }), "size_x"),
        ("mask_paste.set", json!({ "solder_mask_expansion": HUGE }), "solder_mask_expansion"),
    ];
    for (index, (command, args, argument)) in board_rows.into_iter().enumerate() {
        let mut engine = board_engine(&format!("length-{index}"));
        refused_command(&mut engine, command, args, argument);
    }
    let mut projected = board_with_project("length-teardrops", &footprint(""));
    refused_command(&mut projected, "teardrops.set", json!({ "round": { "max_length": HUGE } }), "round");

    let schematic = schematic_engine("length");
    refused_query(&schematic, "sheet.drop_target", json!({ "ids": [SYMBOL], "dx": 0, "dy": 0, "x": HUGE, "y": 0 }), "x");
    refused_query(&schematic, "schematic.connection_at", json!({ "sheet": 0, "at": [0, 0], "slop": HUGE }), "slop");
    refused_query(&schematic, "schematic.connection_at", json!({ "sheet": 0, "at": [0, 0], "slop": -1 }), "slop");
    refused_query(&schematic, "grid.snap", json!({ "at": [0, 0], "grid_current": HUGE }), "grid_current");

    let board_query = board_engine("length-query");
    refused_query(&board_query, "pcb.courtyard_conflicts", json!({ "items": [FOOTPRINT], "offset": [HUGE, 0] }), "offset");
    refused_query(&board_query, "board.search", json!({ "origin": [HUGE, 0] }), "origin");
}

fn zone_values(engine: &Engine) -> (i32, i32, i32, i32, f64) {
    let zone = engine.design().pcb().zones.iter().find(|zone| zone.uuid.to_string() == ZONE).expect("the zone");
    (zone.hatch_thickness, zone.hatch_gap, zone.thermal_gap, zone.hatch_smoothing_level, zone.hatch_smoothing_value)
}

#[test]
fn zone_edit_refuses_hatch_and_thermal_values_it_cannot_store() {
    let mut engine = board_engine("zone-edit");
    let held = zone_values(&engine);
    let cases: [(Value, &str); 8] = [
        (json!({ "hatch_width": HUGE }), "hatch_width"),
        (json!({ "hatch_gap": HUGE }), "hatch_gap"),
        (json!({ "thermal_gap": HUGE }), "thermal_gap"),
        (json!({ "thermal_gap": -1 }), "thermal_gap"),
        (json!({ "smoothing_level": 9 }), "smoothing_level"),
        (json!({ "smoothing_level": HUGE }), "smoothing_level"),
        (json!({ "smoothing_value": 1.5 }), "smoothing_value"),
        (json!({ "smoothing_value": -0.5 }), "smoothing_value"),
    ];
    for (given, argument) in cases {
        let mut args = given;
        args["selection"] = json!([ZONE]);
        refused_command(&mut engine, "board.edit_zone", args, argument);
        assert_eq!(zone_values(&engine), held, "{argument}");
    }
    engine
        .apply_batch(&[call(
            "board.edit_zone",
            json!({ "selection": [ZONE], "hatch_width": 300_000, "thermal_gap": 200_000, "smoothing_level": 2, "smoothing_value": 0.5 }),
        )])
        .unwrap();
    assert_eq!(zone_values(&engine), (300_000, held.1, 200_000, 2, 0.5));
}

#[test]
fn a_zone_of_collinear_corners_is_refused() {
    let mut engine = board("collinear", &footprint(""));
    let collinear = json!([[0, 0], [1_000_000, 0], [2_000_000, 0]]);
    let doubled = json!([[0, 0], [1_000_000, 0], [1_000_000, 0]]);
    for (command, layer) in [("board.add_zone", "F.Cu"), ("board.add_polygon", "F.SilkS"), ("board.add_rule_area", "F.Cu")] {
        for points in [collinear.clone(), doubled.clone()] {
            let zones = engine.design().pcb().zones.len();
            let drawings = engine.design().pcb().drawings.len();
            refused_command(&mut engine, command, json!({ "layer": layer, "points": points }), "points");
            assert_eq!(engine.design().pcb().zones.len(), zones, "{command}");
            assert_eq!(engine.design().pcb().drawings.len(), drawings, "{command}");
        }
    }
    engine
        .apply_batch(&[call("board.add_zone", json!({ "layer": "F.Cu", "points": [[0, 0], [5_000_000, 0], [0, 5_000_000]] }))])
        .unwrap();
    let zone = engine.design().pcb().zones.last().expect("the valid zone");
    assert_eq!(zone.priority, 0, "the refused outlines took no priority");
    assert_eq!(zone.outline[0].point_count(), 3);
}

#[test]
fn board_add_zone_with_settings_as_text_is_refused() {
    let mut engine = board("settings-kind", &footprint(""));
    let square = json!([[0, 0], [5_000_000, 0], [5_000_000, 5_000_000], [0, 5_000_000]]);
    for settings in [json!("{\"clearance\": 300000}"), json!([1, 2])] {
        refused_command(&mut engine, "board.add_zone", json!({ "layer": "F.Cu", "points": square, "settings": settings }), "settings");
        assert!(engine.design().pcb().zones.is_empty());
    }
    engine
        .apply_batch(&[call("board.add_zone", json!({ "layer": "F.Cu", "points": square, "settings": { "clearance": 300_000 } }))])
        .unwrap();
    assert_eq!(engine.design().pcb().zones.len(), 1);
    assert_eq!(engine.design().pcb().zones[0].clearance, 300_000);
}

static REPORTED: &[ArgDef] = &[
    ArgDef::new("edits", ArgKind::FieldEdits, "Edits."),
    ArgDef::new("shown", ArgKind::Bool, "Shown.").required(),
    ArgDef::new("at", ArgKind::Point, "A point."),
    ArgDef::new("ids", ArgKind::Ids, "Items."),
];

#[test]
fn every_independent_problem_is_reported_once_with_its_path() {
    let given = json!({ "edits": [{ "reference": "R1", "value": 3, "extra": 1 }], "at": [1, "x"], "bogus": true });
    let error = Args::parse(REPORTED, &given).unwrap_err();
    let problems = error.problems();
    let paths: Vec<(&str, ProblemKind)> = problems.iter().map(|problem| (problem.path.as_str(), problem.reason)).collect();
    assert_eq!(
        paths,
        [
            ("bogus", ProblemKind::UnknownKey),
            ("edits[0].extra", ProblemKind::UnknownKey),
            ("edits[0].field", ProblemKind::Missing),
            ("edits[0].value", ProblemKind::WrongType),
            ("shown", ProblemKind::Missing),
            ("at[1]", ProblemKind::WrongType),
        ]
    );
    assert!(error.to_string().contains("'edits[0].field'") && error.to_string().contains("'at[1]'"), "{error}");

    let parents = Args::parse(REPORTED, &json!({ "edits": "no", "shown": 1 })).unwrap_err().problems();
    assert_eq!(parents.iter().map(|problem| problem.path.as_str()).collect::<Vec<_>>(), ["edits", "shown"]);
}

#[test]
fn a_refused_value_is_named_by_its_type_and_not_echoed() {
    let secret = "sk-live-0123456789abcdefghijklmnopqrstuvwxyz0123456789";
    let given = json!({ "shown": secret, "at": secret, "ids": [secret], "edits": { "token": secret } });
    let error = Args::parse(REPORTED, &given).unwrap_err();
    let wire = format!("{error} {}", serde_json::to_string(&error.problems()).unwrap());
    assert_eq!(error.problems().len(), 4, "{wire}");
    assert!(!wire.contains("sk-live"), "{wire}");
}

#[test]
fn inline_problems_stop_at_eight_and_keep_the_total() {
    let given: serde_json::Map<String, Value> = (0..11).map(|index| (format!("key{index:02}"), json!(1))).chain([("shown".to_string(), json!(true))]).collect();
    let error = Args::parse(REPORTED, &Value::Object(given)).unwrap_err();
    let detail = Detail::command(&error, "item.example");
    assert_eq!((detail.problems.len(), detail.total), (8, Some(11)));
    assert!(error.to_string().contains("3 more argument problems"), "{error}");

    let reply = serde_json::to_value(AxError::arguments("items", error.problems(), "search lists the arguments")).unwrap();
    assert_eq!(reply["error"], json!(Fault::BadArgument));
    assert_eq!((reply["target"].as_str(), reply["total"].as_u64(), reply["effects"]["disk"].as_str()), (Some("key00"), Some(11), Some("unchanged")));
}

fn said(engine: &mut Engine, command: &str, args: Value) -> String {
    let depth = engine.undo_depth();
    let refusal = engine.apply_batch(&[call(command, args)]).unwrap_err();
    assert_eq!(engine.undo_depth(), depth, "{command}");
    refusal.error.to_string()
}

#[test]
fn a_wrong_argument_name_says_the_right_one_at_both_levels_and_edits_nothing() {
    let mut board = board_with_project("argument-names", &track());
    board.apply_batch(&[call("board.set_title_block", json!({ "title": "Amp" }))]).unwrap();

    assert_eq!(
        said(&mut board, "board.set_title_block", json!({ "title": "Other", "rev": "B" })),
        "The argument 'rev': the command has no argument of this name (did you mean revision?); it takes title, date, revision, company, \
         comment1, comment2, comment3, comment4, comment5, comment6, comment7, comment8, comment9, replace."
    );
    assert_eq!(board.query("setup", &json!({ "page": "title_block" })).unwrap()["title"], json!("Amp"));

    let text = said(&mut board, "board.add_text", json!({ "layer": "F.SilkS", "position": [0, 0], "text": "5V" }));
    assert!(text.contains("'position': the command has no argument of this name (did you mean at?); it takes "), "{text}");
    let zone = said(&mut board, "board.edit_zone", json!({ "selection": [TRACK_ID], "thermal_spoke_width": 300_000 }));
    assert!(zone.contains("(did you mean spoke_width?)"), "{zone}");
    let strange = said(&mut board, "board.set_title_block", json!({ "title": "Other", "bogus": 1 }));
    assert!(strange.contains("no argument of this name; it takes title") && !strange.contains("did you mean"), "{strange}");

    let via = said(&mut board, "predefined_sizes.set", json!({ "via_dimensions": [{ "diameter": 800_000, "dril": 400_000 }] }));
    assert!(via.contains("'via_dimensions[0].dril'") && via.contains("(did you mean drill?); its fields are diameter, drill"), "{via}");

    let mut schematic = schematic_engine("field-edit-member");
    let fields = said(&mut schematic, "symbol.set_fields", json!({ "edits": [{ "reference": "R1", "field": "Value", "text": "22k" }] }));
    assert!(fields.contains("'edits[0].text': a field edit has no member \"text\" (did you mean value?); it takes reference, field, value."), "{fields}");
    assert!(fields.contains("'edits[0].value': a field edit needs the string \"value\"."), "{fields}");
    let rows = schematic.query("symbol.fields", &json!({})).unwrap();
    assert!(rows.to_string().contains("\"10k\"") && !rows.to_string().contains("22k"), "{rows}");
}

#[test]
fn an_undo_or_a_board_read_sent_as_a_command_names_the_call_that_works() {
    let mut engine = board("not-a-command", &track());
    engine.apply_batch(&[call("board.add_text", json!({ "layer": "F.SilkS", "at": [0, 0], "text": "5V OUT" }))]).unwrap();

    let undo = said(&mut engine, "undo", json!({}));
    assert!(undo.ends_with("It is not a command: send do {undo: \"undo\"} by itself, outside a script or plan."), "{undo}");
    let redo = said(&mut engine, "history.redo", json!({}));
    assert!(redo.contains("send do {undo: \"redo\"}"), "{redo}");

    let texts = engine.query("board.texts", &json!({})).unwrap_err().to_string();
    assert!(texts.ends_with("Read them with the items query, kind \"gr_text\"; in a script, kelvin.items({kind: \"gr_text\"})."), "{texts}");
    let listed = engine.query("items", &json!({ "kind": "gr_text" })).unwrap();
    assert_eq!((&listed["total"], &listed["items"][0]["kind"]), (&json!(1), &json!("gr_text")), "{listed}");
    assert!(listed["items"][0]["label"].as_str().is_some_and(|label| label.contains("5V OUT")), "{listed}");
    let labels = engine.query("schematic.labels", &json!({})).unwrap_err().to_string();
    assert!(labels.contains("kind \"label\""), "{labels}");
    let unrelated = engine.query("board.colour", &json!({})).unwrap_err().to_string();
    assert_eq!(unrelated, "There is no command or query named 'board.colour'.");

    let batch = engine.apply_batch(&[call("undo", json!({}))]).unwrap_err();
    let reply = crate::ax::batch_error(batch);
    assert_eq!(reply.hint, "nothing changed; send what the cause names instead");
    assert!(reply.next.is_empty(), "{:?}", reply.next);
}
