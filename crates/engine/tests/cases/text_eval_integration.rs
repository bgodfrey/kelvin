// Port of KiCad 10.0.8 qa/tests/common/text_eval/test_text_eval_parser_integration.cpp (suite TextEvalParserIntegration).
use kelvin_engine::text_eval::ExpressionEvaluator;

fn leading_number(text: &str, chars: &str) -> f64 {
    let number: String = text.chars().skip_while(|c| !chars.contains(*c)).take_while(|c| chars.contains(*c)).collect();
    number.parse().unwrap()
}

fn check_close(actual: f64, expected: f64, percent: f64) {
    let diff = (actual - expected).abs();
    assert!(diff <= percent / 100.0 * actual.abs() && diff <= percent / 100.0 * expected.abs(), "{actual} is not close to {expected}");
}

#[test]
fn parsing_edge_cases() {
    let mut evaluator = ExpressionEvaluator::new();
    let exact = [
        ("@{ 2 + 3 }", "5"),
        ("@{\t2\t+\t3\t}", "5"),
        ("@{\n2\n+\n3\n}", "5"),
        ("@{\"Hello\\\"World\\\"\"}", "Hello\"World\""),
        ("@{\"Line1\\nLine2\"}", "Line1\nLine2"),
        ("A: @{1+1}, B: @{2*2}, C: @{3^2}", "A: 2, B: 4, C: 9"),
        ("@{((((2))))}", "2"),
        ("@{(2 + 3) * (4 + 5)}", "45"),
        ("No calculations here", "No calculations here"),
        ("", ""),
        ("@{0}", "0"),
        ("@{-0}", "0"),
    ];
    for (expression, expected) in exact {
        let result = evaluator.evaluate(expression);
        assert!(!evaluator.has_errors(), "{expression}: {}", evaluator.error_summary());
        assert_eq!(result, expected);
    }
    for (expression, expected) in [("@{0.1 + 0.2}", 0.3), ("@{1.0 / 3.0}", 0.333333), ("@{1000000 * 1000000}", 1e12)] {
        let result = evaluator.evaluate(expression);
        check_close(leading_number(&result, "0123456789.eE+-"), expected, 1.0);
    }
    assert_eq!(evaluator.evaluate("Good @{2+2} bad @{2+} good @{3+3}"), "Good 4 bad @{2+} good 6");
    assert!(evaluator.has_errors());
}
