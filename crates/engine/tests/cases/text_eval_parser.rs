// Port of KiCad 10.0.8 qa/tests/common/text_eval/test_text_eval_parser.cpp (suite TextEvalParser).
use kelvin_engine::text_eval::ExpressionEvaluator;

fn check_cases(evaluator: &mut ExpressionEvaluator, cases: &[(&str, &str, bool)]) {
    for (expression, expected, should_error) in cases {
        let result = evaluator.evaluate(expression);
        if *should_error {
            assert!(evaluator.has_errors(), "expected an error for {expression}");
        } else {
            assert!(!evaluator.has_errors(), "unexpected error for {expression}: {:?}", evaluator.errors());
            assert_eq!(result, *expected, "{expression}");
        }
    }
}

fn check_close(actual: f64, expected: f64, percent: f64) {
    let tolerance = percent / 100.0;
    let diff = (actual - expected).abs();
    assert!(diff <= tolerance * actual.abs() && diff <= tolerance * expected.abs(), "{actual} is not close to {expected}");
}

#[test]
fn basic_arithmetic() {
    let mut evaluator = ExpressionEvaluator::new();
    check_cases(
        &mut evaluator,
        &[
            ("Text @{2 + 3} more text", "Text 5 more text", false),
            ("@{10 - 4}", "6", false),
            ("@{7 * 8}", "56", false),
            ("@{15 / 3}", "5", false),
            ("@{17 % 5}", "2", false),
            ("@{2^3}", "8", false),
            ("@{2 + 3 * 4}", "14", false),
            ("@{(2 + 3) * 4}", "20", false),
            ("@{2^3^2}", "512", false),
            ("@{-5}", "-5", false),
            ("@{+5}", "5", false),
            ("@{3.14 + 1.86}", "5", false),
            ("@{10.5 / 2}", "5.25", false),
            ("@{3.5 * 2}", "7", false),
            ("@{1 / 0}", "Text @{1 / 0} more text", true),
            ("@{1 % 0}", "Text @{1 % 0} more text", true),
            ("@{2 + 2} and @{3 * 3}", "4 and 9", false),
        ],
    );
}

#[test]
fn variable_substitution() {
    let mut evaluator = ExpressionEvaluator::new();
    evaluator.set_variable("x", 10.0);
    evaluator.set_variable("y", 5.0);
    evaluator.set_variable("name", "KiCad");
    evaluator.set_variable("version", 8.0);
    check_cases(
        &mut evaluator,
        &[
            ("@{${x}}", "10", false),
            ("@{${y}}", "5", false),
            ("Hello ${name}!", "Hello KiCad!", false),
            ("@{${x} + ${y}}", "15", false),
            ("@{${x} * ${y}}", "50", false),
            ("@{${x} - ${y}}", "5", false),
            ("@{${x} / ${y}}", "2", false),
            ("Product: @{${x} * ${y}} units", "Product: 50 units", false),
            ("Version ${version}.0", "Version 8.0", false),
            ("@{${undefined}}", "@{${undefined}}", true),
            ("Welcome to ${name}", "Welcome to KiCad", false),
        ],
    );
}

#[test]
fn mathematical_functions() {
    let mut evaluator = ExpressionEvaluator::new();
    let cases = [
        ("@{abs(-5)}", "5", 0.001),
        ("@{abs(3.14)}", "3.14", 0.001),
        ("@{sqrt(16)}", "4", 0.001),
        ("@{sqrt(2)}", "1.414", 0.01),
        ("@{pow(2, 3)}", "8", 0.001),
        ("@{pow(3, 2)}", "9", 0.001),
        ("@{floor(3.7)}", "3", 0.001),
        ("@{ceil(3.2)}", "4", 0.001),
        ("@{round(3.7)}", "4", 0.001),
        ("@{round(3.2)}", "3", 0.001),
        ("@{round(3.14159, 2)}", "3.14", 0.001),
        ("@{min(5, 3, 8, 1)}", "1", 0.001),
        ("@{max(5, 3, 8, 1)}", "8", 0.001),
        ("@{min(3.5, 3.1)}", "3.1", 0.001),
        ("@{sum(1, 2, 3, 4)}", "10", 0.001),
        ("@{avg(2, 4, 6)}", "4", 0.001),
    ];
    for (expression, expected, tolerance) in cases {
        let result = evaluator.evaluate(expression);
        assert!(!evaluator.has_errors(), "{expression}");
        check_close(result.parse().unwrap(), expected.parse().unwrap(), tolerance * 100.0);
    }
    evaluator.evaluate("@{sqrt(-1)}");
    assert!(evaluator.has_errors());
}

#[test]
fn string_functions() {
    let mut evaluator = ExpressionEvaluator::new();
    evaluator.set_variable("text", "Hello World");
    check_cases(
        &mut evaluator,
        &[
            ("@{upper(\"hello world\")}", "HELLO WORLD", false),
            ("@{lower(\"HELLO WORLD\")}", "hello world", false),
            ("@{upper(${text})}", "HELLO WORLD", false),
            ("@{concat(\"Hello\", \" \", \"World\")}", "Hello World", false),
            ("@{concat(\"Count: \", 42, \" items\")}", "Count: 42 items", false),
            ("@{beforefirst(\"hello.world.txt\", \".\")}", "hello", false),
            ("@{beforelast(\"hello.world.txt\", \".\")}", "hello.world", false),
            ("@{afterfirst(\"hello.world.txt\", \".\")}", "world.txt", false),
            ("@{afterlast(\"hello.world.txt\", \".\")}", "txt", false),
            ("@{beforefirst(${text}, \" \")}", "Hello", false),
        ],
    );
}

#[test]
fn formatting_functions() {
    let mut evaluator = ExpressionEvaluator::new();
    check_cases(
        &mut evaluator,
        &[
            ("@{format(3.14159)}", "3.14", false),
            ("@{format(3.14159, 3)}", "3.142", false),
            ("@{format(1234.5)}", "1234.50", false),
            ("@{fixed(3.14159, 2)}", "3.14", false),
            ("@{currency(1234.56)}", "$1234.56", false),
            ("@{currency(999.99, \"€\")}", "€999.99", false),
        ],
    );
}

#[test]
fn conditional_functions() {
    let mut evaluator = ExpressionEvaluator::new();
    evaluator.set_variable("x", 10.0);
    evaluator.set_variable("y", 5.0);
    check_cases(
        &mut evaluator,
        &[
            ("@{if(1, \"true\", \"false\")}", "true", false),
            ("@{if(0, \"true\", \"false\")}", "false", false),
            ("@{if(${x} > ${y}, \"greater\", \"not greater\")}", "greater", false),
            ("@{if(${x} < ${y}, \"less\", \"not less\")}", "not less", false),
            ("@{if(1, 42, 24)}", "42", false),
            ("@{if(0, 42, 24)}", "24", false),
        ],
    );
}

#[test]
fn error_handling() {
    let mut evaluator = ExpressionEvaluator::new();
    let cases = [
        ("@{2 +}", true),
        ("@{(2 + 3", true),
        ("@{2 + 3)}", true),
        ("@{}", true),
        ("@{unknownfunc(1, 2)}", true),
        ("@{abs()}", true),
        ("@{abs(1, 2)}", true),
        ("@{sqrt()}", true),
        ("@{1 / 0}", true),
        ("@{sqrt(-1)}", true),
        ("Plain text", false),
        ("@{2 + 2}", false),
    ];
    for (expression, should_error) in cases {
        evaluator.evaluate(expression);
        assert_eq!(evaluator.has_errors(), should_error, "{expression}");
    }
}
