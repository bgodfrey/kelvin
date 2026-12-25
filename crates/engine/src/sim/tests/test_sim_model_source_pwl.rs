// Port of KiCad 10.0.8 qa/tests/spice/test_sim_model_source_pwl.cpp.

use crate::sim::generator::{SpiceGenerator, SpiceItem};
use crate::sim::model::SimModel;
use crate::sim::types::Type;
use crate::sim::value::Notation;

fn generate_pwl_item_line(model_type: Type, pwl_value: &str) -> String {
    let mut model = SimModel::create_with_pins(model_type, &[]);
    model.set_param_value_by_name("pwl", pwl_value, Notation::Si).unwrap();
    let item = SpiceItem { ref_name: "1".to_string(), pin_net_names: vec!["a".to_string(), "b".to_string()], ..SpiceItem::default() };
    SpiceGenerator::new(&model).item_line(&item)
}

fn check(model_type: Type, pwl_value: &str, present: &[&str], absent: &[&str]) {
    let out = generate_pwl_item_line(model_type, pwl_value);
    for text in present {
        assert!(out.contains(text), "{text:?} not in {out:?}");
    }
    for text in absent {
        assert!(!out.contains(text), "{text:?} in {out:?}");
    }
}

#[test]
fn pwl_generation_cases() {
    let cases: [(&str, fn()); 12] = [
        ("pwl_plain_numbers", || {
            check(Type::VPwl, "0 0 1 1 2 0", &["PWL(", "0 0 1 1 2 0"], &[]);
        }),
        ("pwl_micro_prefix", || {
            check(Type::VPwl, "0 0 1u 0 2u 1", &["1u", "2u"], &["PWL( )"]);
        }),
        ("pwl_milli_prefix", || {
            check(Type::VPwl, "0 0 1m 1 2m 0", &["1m"], &["PWL( )"]);
        }),
        ("pwl_mega_prefix", || {
            check(Type::VPwl, "0 0 1M 1", &["1Meg"], &[]);
        }),
        ("pwl_parameter_reference", || {
            check(Type::VPwl, "0 0 {t_start} 1", &["{t_start}"], &["PWL( )"]);
        }),
        ("pwl_mixed_params_and_prefixes", || {
            check(Type::VPwl, "0 0 {t_rise} 1u {t_fall} 0", &["{t_rise}", "{t_fall}", "1u"], &[]);
        }),
        ("ipwl_prefixes_and_params", || {
            check(Type::IPwl, "0 0 1u 500m {t_end} 1", &["1u", "500m", "{t_end}"], &[]);
        }),
        ("pwl_brace_expression_with_spaces", || {
            check(Type::VPwl, "0 0 {t_start + 1u} 1", &["{t_start + 1u}"], &["PWL( )"]);
        }),
        ("pwl_nested_braces", || {
            check(Type::VPwl, "0 0 {max( {t_a}, {t_b} )} 1", &["{max( {t_a}, {t_b} )}"], &[]);
        }),
        ("pwl_brace_mega_prefix", || {
            check(Type::VPwl, "0 0 {t_start + 1M} 1", &["1Meg"], &["1M}"]);
        }),
        ("pwl_brace_preserves_identifiers_and_operators", || {
            check(Type::VPwl, "0 0 {t_start + 1u * scale} 1", &["{t_start + 1u * scale}"], &[]);
        }),
        ("pwl_brace_leaves_existing_meg_spelling", || {
            check(Type::VPwl, "0 0 {1Meg + t_start} 1", &["{1Meg + t_start}"], &[]);
        }),
    ];
    crate::test_ref::run_cases(&cases);
}

