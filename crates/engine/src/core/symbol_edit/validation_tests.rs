use serde_json::{Value, json};

use crate::core::{Call, CommandError, Engine};

use super::tests::project;

fn run(engine: &mut Engine, command: &str, args: Value) -> Result<Value, CommandError> {
    engine.apply_batch(&[Call { command: command.to_string(), args }]).map(|applied| applied.output.into_iter().next().unwrap_or(Value::Null)).map_err(|refusal| refusal.error)
}

fn pin_units(engine: &Engine) -> Vec<i32> {
    let design = engine.design();
    design
        .lib(design.library("Lib").unwrap())
        .symbol("U")
        .unwrap()
        .items
        .iter()
        .filter_map(|item| match item {
            crate::sch::lib_symbol::LibItem::Pin(pin) => Some(pin.unit),
            _ => None,
        })
        .collect()
}

#[test]
fn symbol_paste_and_svg_refuse_a_unit_the_symbol_does_not_have() {
    let mut engine = Engine::open(&project("units")).unwrap();
    run(&mut engine, "lib_symbol.create", json!({ "library": "Lib", "name": "U", "unit_count": 1, "units_interchangeable": true })).unwrap();
    run(&mut engine, "lib_pin.add", json!({ "library": "Lib", "symbol": "U", "at": [0, 1270000], "number": "1", "name": "A", "orientation": "up", "type": "passive" })).unwrap();
    let listed = engine.query("lib_symbol.items", &json!({ "library": "Lib", "symbol": "U" })).unwrap();
    let pin_id = listed["items"][0]["id"].as_str().unwrap().to_string();
    let copied = engine.query("lib_item.copy", &json!({ "library": "Lib", "symbol": "U", "ids": [pin_id] })).unwrap();
    let text = copied["text"].as_str().unwrap().to_string();
    assert_eq!(pin_units(&engine), [1]);

    for (given, argument) in [
        (json!({ "unit": 7 }), "unit"),
        (json!({ "unit": -4 }), "unit"),
        (json!({ "unit": 4_294_967_297i64 }), "unit"),
        (json!({ "body_style": 9 }), "body_style"),
        (json!({ "body_style": 4_294_967_297i64 }), "body_style"),
    ] {
        let depth = engine.undo_depth();
        let mut args = json!({ "library": "Lib", "symbol": "U", "text": text });
        args.as_object_mut().unwrap().extend(given.as_object().unwrap().clone());
        let refusal = run(&mut engine, "lib_item.paste", args).unwrap_err();
        assert!(matches!(refusal, CommandError::Argument { ref name, .. } if name == argument), "{argument}: {refusal:?}");
        assert_eq!(engine.undo_depth(), depth, "{argument}");
        assert_eq!(pin_units(&engine), [1], "{argument}");
    }

    run(&mut engine, "lib_item.paste", json!({ "library": "Lib", "symbol": "U", "text": text, "unit": 1, "body_style": 1 })).unwrap();
    assert_eq!(pin_units(&engine), [1, 1]);

    for (given, argument) in [(json!({ "unit": 9 }), "unit"), (json!({ "unit": 0 }), "unit"), (json!({ "body_style": 9 }), "body_style")] {
        let depth = engine.undo_depth();
        let mut args = json!({ "library": "Lib", "symbol": "U", "file": "u.svg" });
        args.as_object_mut().unwrap().extend(given.as_object().unwrap().clone());
        let refusal = run(&mut engine, "lib_symbol.export_svg", args).unwrap_err();
        assert!(matches!(refusal, CommandError::Argument { ref name, .. } if name == argument), "{argument}: {refusal:?}");
        assert_eq!(engine.undo_depth(), depth, "{argument}");
    }
}
