// Port of KiCad 10.0.8 qa/tests/common/text_eval/test_text_eval_numeric_compat.cpp (suite TextEvalNumericCompat).
use kelvin_engine::libeval::units::EdaUnits;
use kelvin_engine::text_eval::ExpressionEvaluator;

fn close(text: &str, expected: f64, percent: f64) {
    let actual: f64 = text.parse().unwrap_or(0.0);
    let diff = (actual - expected).abs();
    assert!(diff <= percent / 100.0 * actual.abs() && diff <= percent / 100.0 * expected.abs(), "{text} is not close to {expected}");
}

#[test]
fn text_eval_unit_cases() {
    let mut evaluator = ExpressionEvaluator::with_units(EdaUnits::Mm);
    evaluator.set_variable("width", 10.0);
    let cases = [
        ("@{1mm}", "1"),
        ("@{1in}", "25.4"),
        ("@{1mil}", "0.0254"),
        ("@{2.54cm}", "25.4"),
        ("@{1um}", "0.001"),
        ("@{1\"}", "25.4"),
        ("@{1 in}", "25.4"),
        ("@{10mm + 0.5in + 500mil}", "35.4"),
        ("@{${width}mm + 1in}", "35.4"),
    ];
    for (input, expected) in cases {
        assert_eq!(evaluator.evaluate(input), expected, "{input}");
    }
    for (input, expected) in [("@{100thou}", 2.54), ("@{40m}", 0.04), ("@{1k}", 1000.0)] {
        close(&evaluator.evaluate(input), expected, 0.01);
    }
}

#[test]
fn rkm_component_values() {
    let cases = [("@{330R/2}", 165.0), ("@{3k3/2}", 1650.0), ("@{3M3}", 3.3e6), ("@{4F7}", 4.7), ("@{3E3}", 3000.0), ("@{1E+sqrt(4)}", 1e18)];
    for (input, expected) in cases {
        let mut evaluator = ExpressionEvaluator::new();
        let result = evaluator.evaluate(input);
        assert!(!evaluator.has_errors(), "{input}");
        close(&result, expected, 0.01);
    }
    let mut evaluator = ExpressionEvaluator::new();
    evaluator.evaluate("@{1Rin}");
    assert!(evaluator.has_errors());
}
