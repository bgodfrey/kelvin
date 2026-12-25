// Port of KiCad 10.0.8 qa/tests/common/text_eval/test_text_eval_parser_core.cpp (suite TextEvalParserLowLevel).
// NodeCreation, ErrorHandling and TokenTypes test the C++ factories, ERROR_COLLECTOR and TOKEN_TYPE, which are a Rust
// enum, a Vec and an enum here.
use std::path::Path;

use kelvin_engine::text_eval::parser::Node;
use kelvin_engine::text_eval::value::{Op, Value};
use kelvin_engine::text_eval::visitor::EvalVisitor;

fn test_variables(name: &str) -> Result<Value, String> {
    match name {
        "x" => Ok(Value::Number(10.0)),
        "y" => Ok(Value::Number(5.0)),
        "name" => Ok(Value::Text("KiCad".to_string())),
        "pi" => Ok(Value::Number(3.14159)),
        _ => Err(format!("Variable not found: {name}")),
    }
}

fn number(value: Result<Value, String>) -> f64 {
    match value {
        Ok(Value::Number(number)) => number,
        other => panic!("not a number: {other:?}"),
    }
}

fn text(value: Result<Value, String>) -> String {
    match value {
        Ok(Value::Text(text)) => text,
        other => panic!("not a string: {other:?}"),
    }
}

#[test]
fn evaluation_visitor() {
    let visitor = EvalVisitor { callback: Some(&test_variables), vcs_context: Path::new(".") };
    assert_eq!(number(visitor.evaluate(&Node::Number(42.5))), 42.5);
    assert_eq!(text(visitor.evaluate(&Node::Str("Hello".to_string()))), "Hello");
    assert_eq!(number(visitor.evaluate(&Node::Var("x".to_string()))), 10.0);
    assert!(visitor.evaluate(&Node::Var("undefined".to_string())).is_err());
    let sum = Node::BinOp(Box::new(Node::Number(10.0)), Op::Add, Box::new(Node::Number(5.0)));
    assert_eq!(number(visitor.evaluate(&sum)), 15.0);
    let concat = Node::BinOp(Box::new(Node::Str("Hello ".to_string())), Op::Add, Box::new(Node::Str("World".to_string())));
    assert_eq!(text(visitor.evaluate(&concat)), "Hello World");
}
