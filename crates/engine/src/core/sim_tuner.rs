// Port of KiCad 10.0.8 eeschema/sim/simulator_frame_ui.cpp (SIMULATOR_FRAME_UI::UpdateTunerValue).

use crate::core::Effect;
use crate::geom::V2;
use crate::sch::common::{KiidPath, unescape_string};
use crate::sch::erc::describe::current_sheet;
use crate::sch::field::{Field, FieldId, next_field_ordinal};
use crate::sch::netlist::new_design;
use crate::sch::netlist::spice::symbol_model_input;
use crate::sch::screen::SchItem;
use crate::sch::symbol::Symbol;
use crate::sim::Reporter;
use crate::sim::lib_mgr::{SimLibMgr, sim_environment};
use crate::sim::model::SimField;
use crate::sim::value::Notation;

use super::sim_model_editor::{load_copy, loaded_instance, symbol_of};
use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, Item};
use super::{CommandError, variants};

pub(super) const SIM_UPDATE_TUNER_VALUE: CommandDef = CommandDef {
    name: "sim.update_tuner_value",
    effects: &[Effect::RunsSimulator],
    title: "Save tuned value",
    description: "Writes a tuned value into a symbol, as the Save button of the simulator's tuner does: the symbol's \
                  simulation model takes the value for its tuner parameter (the value of a resistor, capacitor, \
                  inductor, or V or I source; the position of a potentiometer), and the model writes its fields back \
                  (Sim.Device, Sim.Type, Sim.Pins, Sim.Params, and the Value of a model kept in the value).",
    args: &[
        ArgDef::new("id", ArgKind::Id, "The symbol.").required(),
        ArgDef::new("value", ArgKind::Text, "The tuned value, such as 4.7k.").required(),
        ArgDef::new("sheet_path", ArgKind::Text, "The sheet path of the instance, such as /uuid/uuid; the first path that shows the symbol's sheet by default."),
    ],
    kicad_actions: &[],
    run: update_tuner_value,
};

fn update_tuner_value(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let design = commit.design();
    let (doc, mut symbol) = symbol_of(design, id)?;
    if !design.schematic().variants.get_current_variant().is_empty() {
        return Err(CommandError::Refused("a tuned value for a design variant is not ported: the simulator reads no variant".to_string()));
    }
    let path = variants::instance_path(design, doc, args)?;
    let fields = tuned_fields(design, &path, &symbol, args.text("value"))?;
    write_fields(&mut symbol.fields, fields, |field| field.name.clone(), design.drawing.default_text_size);
    commit.modify(doc, id, |item| *item = Item::Sch(SchItem::Symbol(symbol)))
}

fn tuned_fields(design: &Design, path: &KiidPath, symbol: &Symbol, value: &str) -> Result<Vec<SimField>, CommandError> {
    let loaded = load_copy(design)?;
    let d = new_design(&loaded);
    let (sheet, screen, loaded_symbol) = loaded_instance(&loaded, &d, path, symbol.uuid);
    let current = current_sheet(&d);
    let reference = d.symbol_ref(screen, loaded_symbol, sheet, false);
    let project_dir = loaded.project.as_ref().map(|_| loaded.project_dir.clone());
    let text_variables = loaded.project.as_ref().map(|project| project.text_variables()).unwrap_or_default();
    let mut lib_mgr = SimLibMgr::new(project_dir.clone(), sim_environment(&text_variables, project_dir.as_deref()));
    let input = symbol_model_input(&d, screen, loaded_symbol, sheet, current);
    let resolve = |text: &str, depth: i32| d.symbol_text(screen, loaded_symbol, &unescape_string(text), current, depth);
    let not_applied = |reason: String| CommandError::Refused(format!("Could not apply tuned value(s): {reason}"));
    let mut model = lib_mgr.create_symbol_model(input, Some(&resolve), 0, &mut Reporter::default()).map_err(|error| not_applied(error.into()))?.model;
    let Some(param) = model.get_tuner_param() else {
        return Err(not_applied(format!("{reference} is not tunable")));
    };
    let name = param.info.name.clone();
    model.set_param_value_by_name(&name, value, Notation::Si).map_err(|error| not_applied(error.into()))?;
    let mut fields: Vec<SimField> = symbol.fields.iter().map(|field| SimField::new(&field.name, &field.text.text)).collect();
    model.write_fields(&mut fields);
    Ok(fields)
}

pub(super) fn write_fields(fields: &mut Vec<Field>, model_fields: Vec<SimField>, name_of: impl Fn(&Field) -> String, text_size: i32) {
    let mut old = std::mem::take(fields);
    for written in model_fields {
        match old.iter().position(|field| name_of(field) == written.name) {
            Some(at) => {
                let mut field = old.remove(at);
                field.set_text(&written.text);
                fields.push(field);
            }
            None => {
                let ordinal = next_field_ordinal(fields).max(next_field_ordinal(&old));
                let mut field = Field::new(FieldId::User, &written.name, ordinal);
                field.text.size = V2::new(text_size, text_size);
                field.text.text = written.text;
                field.text.visible = false;
                fields.push(field);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::sheet_fixture_tests::open_sheet;
    use super::super::sim_model_editor_tests::{R1, ROOT, lib_symbol, symbol, symbol_fields};
    use super::super::{Call, Engine};

    const V1: &str = "dddddddd-0000-4000-8000-000000000002";
    const U1: &str = "dddddddd-0000-4000-8000-000000000003";
    const RV1: &str = "dddddddd-0000-4000-8000-000000000004";

    fn engine() -> Engine {
        let dir = crate::test_ref::scratch("sim-tuner");
            let items = [
            symbol("R", R1, "R1", "1k", 25.4, &[]),
            symbol("V", V1, "V1", "5", 50.8, &[("Sim.Device", "V"), ("Sim.Type", "DC")]),
            symbol("RV", RV1, "RV1", "10k", 63.5, &[("Sim.Device", "R"), ("Sim.Type", "POT"), ("Sim.Params", "r=10k pos=0.5")]),
            symbol("U", U1, "U1", "D", 76.2, &[("Sim.Device", "D")]),
        ];
        open_sheet(
            &dir.join("t.kicad_sch"),
            ROOT,
            &format!("{} {} {} {}", lib_symbol("R", "R", 2), lib_symbol("V", "V", 2), lib_symbol("RV", "RV", 3), lib_symbol("U", "U", 2)),
            &items.join(" "),
        )
    }

    fn tune(engine: &mut Engine, id: &str, value: &str) -> Result<(), String> {
        let call = Call { command: "sim.update_tuner_value".to_string(), args: json!({ "id": id, "value": value }) };
        engine.apply_batch(&[call]).map(|_| ()).map_err(|error| error.error.to_string())
    }

    fn field<'f>(fields: &'f [(String, String, bool)], name: &str) -> Option<&'f (String, String, bool)> {
        fields.iter().find(|(field, _, _)| field == name)
    }

    #[test]
    fn a_tuned_value_is_written_into_the_model_fields() {
        let mut engine = engine();
        tune(&mut engine, R1, "4.7k").unwrap();
        let resistor = symbol_fields(&engine, R1);
        assert_eq!(field(&resistor, "Value").map(|(_, text, _)| text.as_str()), Some("4.7k"));
        assert_eq!(field(&resistor, "Sim.Device"), Some(&("Sim.Device".to_string(), "R".to_string(), false)));
        assert_eq!(field(&resistor, "Sim.Pins").map(|(_, text, visible)| (text.as_str(), *visible)), Some(("1=+ 2=-", false)));
        assert!(field(&resistor, "Sim.Params").is_none(), "a model kept in the value writes no parameters");

        tune(&mut engine, V1, "3.3").unwrap();
        let dc = symbol_fields(&engine, V1);
        assert_eq!(field(&dc, "Value").map(|(_, text, _)| text.as_str()), Some("3.3"), "a DC source with a value is kept in the value");
        assert!(field(&dc, "Sim.Params").is_none(), "{dc:?}");

        tune(&mut engine, RV1, "0.3").unwrap();
        let pot = symbol_fields(&engine, RV1);
        assert_eq!(field(&pot, "Sim.Params").map(|(_, text, _)| text.as_str()), Some("r=10k pos=0.3"), "{pot:?}");
        assert_eq!(field(&pot, "Value").map(|(_, text, _)| text.as_str()), Some("10k"));

        assert_eq!(tune(&mut engine, U1, "1").unwrap_err(), "Could not apply tuned value(s): U1 is not tunable");
        engine.undo().unwrap();
        assert_eq!(field(&symbol_fields(&engine, RV1), "Sim.Params").map(|(_, text, _)| text.as_str()), Some("r=10k pos=0.5"));
    }
}
