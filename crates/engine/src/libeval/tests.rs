use super::compiler::Compiler;
use super::numeric::NumericEvaluator;
use super::units::{EdaUnits, PcbUnitResolver};
use super::value::Value;
use super::vm::{Context, NullResolver, Ucode};

fn eval(expr: &str) -> Result<Value, String> {
    let mut compiler: Compiler<()> = Compiler::new(Box::new(PcbUnitResolver));
    let mut ucode = Ucode::new(Box::new(NullResolver));
    let mut preflight = Context::new(());
    if !compiler.compile(expr, &mut ucode, &mut preflight) {
        return Err(compiler.error().message.clone());
    }
    let mut ctx = Context::new(());
    let result = ucode.run(&mut ctx);
    let mut out = Value::undefined();
    out.set_from(&result);
    Ok(out)
}

#[test]
fn simple_expressions() {
    let cases: &[(&str, bool, f64)] = &[
        ("10mm + 20 mm", false, 30e6),
        ("3*(7+8)", false, 3.0 * (7.0 + 8.0)),
        ("3*7+8", false, 3.0 * 7.0 + 8.0),
        ("(3*7)+8", false, 3.0 * 7.0 + 8.0),
        ("10mm + 20)", true, 0.0),
        ("1", false, 1.0),
        ("1.5", false, 1.5),
        ("1,5", false, 1.5),
        ("1mm", false, 1e6),
        ("   1 +     2    ", false, 3.0),
        ("1.5 + 0.2 + 0.1", false, 1.8),
        ("3 - 10", false, -7.0),
        ("1 + 2 + 10 + 1000.05", false, 1013.05),
        ("1 + 2 - 4 * 20 / 2", false, -37.0),
        ("(1)", false, 1.0),
        ("-(1 + (2 - 4)) * 20.8 / 2", false, 10.4),
        ("+2 - 1", false, 1.0),
        ("(2 || 0) == 1", false, 1.0),
        ("(7 || 0) + 5", false, 6.0),
    ];
    for (expr, expect_error, expected) in cases {
        match eval(expr) {
            Err(message) => assert!(*expect_error, "{expr}: unexpected error {message}"),
            Ok(value) => {
                assert!(!*expect_error, "{expr}: expected an error");
                assert_eq!(value.as_double(), *expected, "{expr}");
            }
        }
    }
}

fn numeric_results() -> Vec<(&'static str, &'static str)> {
    vec![
        ("", "0"),
        ("1", "1"),
        ("1.5", "1.5"),
        ("1,5", "1.5"),
        ("1;", "NaN"),
        ("1mm", "1"),
        ("1in", "25.4"),
        ("1 in", "25.4"),
        ("1+2", "3"),
        ("1 + 10mm + 1\" + 1.5in + 500mil", "87.2"),
        ("   1 +     2    ", "3"),
        ("1.5 + 0.2 + .1", "1.8"),
        ("3 - 10", "-7"),
        ("1 + 2 + 10 + 1000.05", "1013.05"),
        ("1 + 2 - 4 * 20 / 2", "-37"),
        ("(1)", "1"),
        ("-(1 + (2 - 4)) * 20.8 / 2", "10.4"),
        ("+2 - 1", "1"),
        ("x = 1; 1 + x", "2"),
        ("x = 1; y = 2; 10 + x - y", "9"),
    ]
}

#[test]
fn numeric_evaluator_results() {
    let mut eval = NumericEvaluator::new(EdaUnits::Mm);
    for (input, expected) in numeric_results() {
        eval.clear();
        assert!(eval.process(input), "{input}");
        assert!(eval.is_valid(), "{input}");
        assert_eq!(eval.result(), expected, "{input}");
        assert_eq!(eval.original_text(), input);
    }
}

#[test]
fn numeric_evaluator_invalid() {
    let mut eval = NumericEvaluator::new(EdaUnits::Mm);
    for input in ["1+", "*2 + 1", "1 2", "(1)(2)", "1 $ 2", "(1 + 2", "1 + 2)", "sdfsdf sdfsd", "1 / 0", "1 + unknown", ";", ";1", ";1;"] {
        eval.clear();
        eval.process(input);
        assert!(!eval.is_valid(), "{input}");
        assert_eq!(eval.original_text(), input);
    }
}

#[test]
fn or_binds_tighter_than_and() {
    assert_eq!(eval("1 || 0 && 0").unwrap().as_double(), 0.0);
    assert_eq!(eval("0 && 1 || 1").unwrap().as_double(), 0.0);
    assert_eq!(eval("!0 + 1").unwrap().as_double(), 0.0);
}
