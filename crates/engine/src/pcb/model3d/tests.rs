use serde_json::{json, Value};

use crate::core::{Call, Engine};

fn board_engine() -> Engine {
    let dir = crate::test_ref::scratch("model3d");
    let file = dir.join("b.kicad_pcb");
    std::fs::write(&file, crate::pcb::write_board(&crate::pcb::board::Board::default())).unwrap();
    let mut engine = Engine::open(&file).unwrap();
    let outline = "(gr_rect (start 0 0) (end 20 10) (stroke (width 0.05) (type default)) (fill no) (layer \"Edge.Cuts\") \
                   (uuid \"cccccccc-0000-4000-8000-000000000001\"))";
    let footprint = "(footprint \"R\" (layer \"F.Cu\") (uuid \"cccccccc-0000-4000-8000-000000000002\") (at 10 5 90) \
                     (attr smd) \
                     (pad \"1\" smd rect (at 0 0 90) (size 1 1) (layers \"F.Cu\" \"F.Mask\" \"F.Paste\") \
                     (uuid \"cccccccc-0000-4000-8000-000000000003\")) \
                     (model \"r.wrl\" (offset (xyz 1 2 3)) (scale (xyz 1 1 1)) (rotate (xyz 0 0 0))))";
    let add = |text: &str| Call { command: "item.add".into(), args: json!({ "document": "b.kicad_pcb", "text": text }) };
    engine.apply_batch(&[add(outline), add(footprint)]).unwrap();
    engine
}

fn assert_extent(shape: &Value, axis: usize, expected: (f64, f64)) {
    let values: Vec<f64> = shape["coords"].as_array().unwrap().iter().map(|p| p[axis].as_f64().unwrap()).collect();
    let actual = (values.iter().copied().fold(f64::MAX, f64::min), values.iter().copied().fold(f64::MIN, f64::max));
    assert!((actual.0 - expected.0).abs() < 1e-9 && (actual.1 - expected.1).abs() < 1e-9, "axis {axis}: {actual:?}");
}

#[test]
fn the_board_scene_is_in_mm_centred_with_one_shape_set_per_layer() {
    let scene = board_engine().query("board.model3d", &json!({ "detail": true })).unwrap();
    assert_eq!(scene["units"], "mm");
    let layers: Vec<&str> = scene["layers"].as_array().unwrap().iter().map(|l| l["layer"].as_str().unwrap()).collect();
    assert_eq!(layers, ["Board", "TopCopper", "TopPaste", "TopSolderMask", "BottomSolderMask"]);
    let layer = |name: &str| scene["layers"].as_array().unwrap().iter().find(|l| l["layer"] == name).unwrap()["shapes"].clone();
    let body = &layer("Board")[0];
    assert_extent(body, 0, (-10.0, 10.0));
    assert_extent(body, 1, (-5.0, 5.0));
    let copper = &layer("TopCopper")[0];
    assert_extent(copper, 0, (-0.5, 0.5));
    assert_extent(copper, 1, (-0.5, 0.5));
    assert_extent(copper, 2, (0.8, 0.8));
    assert_eq!(copper["triangles"].as_array().unwrap().len(), 6);
    assert_eq!(copper["normals"][0], json!([0.0, 0.0, 1.0]));

    let model = &scene["models"][0];
    assert_eq!((model["filename"].as_str(), model["unspecified"].as_bool(), model["dnp"].as_bool()), (Some("r.wrl"), Some(false), Some(false)));
    let numbers = |value: &Value| -> Vec<f64> { value.as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect() };
    let near = |actual: &[f64], expected: &[f64]| actual.iter().zip(expected).all(|(a, e)| (a - e).abs() < 1e-6);
    assert!(near(&numbers(&model["translation"]), &[-2.0, 1.0, 3.8]), "{}", model["translation"]);
    assert!(near(&numbers(&model["rotation_axis"]), &[0.0, 0.0, 1.0]), "{}", model["rotation_axis"]);
    assert!((model["rotation_angle"].as_f64().unwrap() - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
}

#[test]
fn the_default_scene_summarizes_each_layer_and_detail_returns_only_the_named_layers() {
    let engine = board_engine();
    let summary = engine.query("board.model3d", &json!({ "layers": ["TopCopper"] })).unwrap();
    assert_eq!(summary["layers"].as_array().unwrap().len(), 1);
    let copper = &summary["layers"][0];
    assert_eq!((copper["layer"].as_str(), copper["shapes"].as_u64(), copper["triangles"].as_u64()), (Some("TopCopper"), Some(1), Some(2)));
    assert_eq!(copper["bbox"], json!([[-0.5, -0.5, 0.8], [0.5, 0.5, 0.8]]));
    assert_eq!(summary["models_total"], 1);
    assert_eq!((summary["model_files"][0]["filename"].as_str(), summary["model_files"][0]["count"].as_u64()), (Some("r.wrl"), Some(1)));

    let detail = engine.query("board.model3d", &json!({ "detail": true, "layers": ["TopCopper"] })).unwrap();
    assert_eq!(detail["layers"].as_array().unwrap().len(), 1);
    assert_eq!(detail["layers"][0]["shapes"][0]["triangles"].as_array().unwrap().len(), 6);
    assert!(engine.query("board.model3d", &json!({ "layers": ["F.Cu"] })).is_err());
}

#[test]
fn the_default_scene_stays_under_the_script_reply_cap_on_a_board_with_many_model_files() {
    let mut engine = board_engine();
    let calls: Vec<Call> = (0..150)
        .map(|at| {
            let text = format!(
                "(footprint \"R\" (layer \"F.Cu\") (uuid \"cccccccc-0000-4000-9000-{at:012}\") (at 10 5) \
                 (model \"${{KICAD10_3DMODEL_DIR}}/Resistor_SMD.3dshapes/R_long_model_name_{at}.step\" (offset (xyz 0 0 0)) (scale (xyz 1 1 1)) (rotate (xyz 0 0 0))))"
            );
            Call { command: "item.add".into(), args: json!({ "document": "b.kicad_pcb", "text": text }) }
        })
        .collect();
    engine.apply_batch(&calls).unwrap();
    let summary = engine.query("board.model3d", &json!({})).unwrap();
    assert!(summary.to_string().len() < 6 * 1024, "{}", summary.to_string().len());
    let listed = summary["model_files"].as_array().unwrap().len() as u64;
    assert_eq!(summary["models_total"], 151);
    assert_eq!(listed + summary["model_files_omitted"].as_u64().unwrap(), 151);
}
