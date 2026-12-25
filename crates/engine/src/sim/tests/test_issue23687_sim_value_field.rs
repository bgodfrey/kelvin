// Port of KiCad 10.0.8 qa/tests/eeschema/test_issue23687_sim_value_field.cpp.

use crate::sim::infer::infer_sim_model;
use crate::sim::model::{
    SIM_DEVICE_FIELD, SIM_DEVICE_SUBTYPE_FIELD, SIM_PARAMS_FIELD, SIM_PINS_FIELD, SIM_REFERENCE_FIELD, SIM_VALUE_FIELD, SimField,
    SimModel, set_field_value,
};
use crate::sim::value::Notation;
use crate::sim::Reporter;

fn pins() -> Vec<String> {
    vec![String::new(), String::new()]
}

fn value(fields: &[SimField]) -> String {
    fields.iter().find(|f| f.name == SIM_VALUE_FIELD).map(|f| f.text.clone()).unwrap_or_default()
}

fn build_dialog_fields(fields: &mut Vec<SimField>) -> String {
    let mut reference = SimField::new(SIM_REFERENCE_FIELD, "R1");
    reference.is_reference = true;
    *fields = vec![reference, SimField::new(SIM_VALUE_FIELD, "3R3")];
    let inferred = infer_sim_model("R", &pins(), fields, None, 0, Notation::Si).unwrap();
    set_field_value(fields, SIM_DEVICE_FIELD, &inferred.device_type);
    if !inferred.model_type.is_empty() {
        set_field_value(fields, SIM_DEVICE_SUBTYPE_FIELD, &inferred.model_type);
    }
    set_field_value(fields, SIM_PARAMS_FIELD, &inferred.model_params);
    set_field_value(fields, SIM_PINS_FIELD, &inferred.pin_map);
    let field = fields.iter_mut().find(|f| f.name == SIM_VALUE_FIELD).unwrap();
    std::mem::replace(&mut field.text, "${SIM.PARAMS}".to_string())
}

fn write_with_stored_in_value(stored: bool) -> Vec<SimField> {
    let mut fields = Vec::new();
    let original = build_dialog_fields(&mut fields);
    let mut model = SimModel::create_from_fields(&fields, None, 0, &pins(), &mut Reporter::default());
    model.set_is_stored_in_value(stored);
    model.write_fields(&mut fields);
    if !model.is_stored_in_value()
        && let Some(field) = fields.iter_mut().find(|f| f.name == SIM_VALUE_FIELD)
    {
        field.text = original;
    }
    fields
}

#[test]
fn value_replaced_when_stored() {
    let value = value(&write_with_stored_in_value(true));
    assert_ne!(value, "${SIM.PARAMS}");
    assert!(!value.is_empty());
}
