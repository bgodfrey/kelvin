use std::sync::Arc;

use super::drc_rule::{DrcConstraintType, ExprHost, Reporter, Severity};
use super::drc_rules_parser::DrcRulesParser;
use super::value::{Value, VarType};
use super::vm::{Context, FuncCall, Resolver, VarRef};

struct Var(VarType);

impl VarRef<()> for Var {
    fn var_type(&self) -> VarType {
        self.0
    }

    fn get_value(&self, _ctx: &mut Context<'_, ()>) -> Value {
        Value::undefined()
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

const FUNCTIONS: &[(&str, usize)] = &[
    ("existsonlayer", 1),
    ("isplated", 0),
    ("insidecourtyard", 1),
    ("insidefrontcourtyard", 1),
    ("insidebackcourtyard", 1),
    ("intersectscourtyard", 1),
    ("intersectsfrontcourtyard", 1),
    ("intersectsbackcourtyard", 1),
    ("insidearea", 1),
    ("intersectsarea", 1),
    ("intersectskeepout", 1),
    ("enclosedbyarea", 1),
    ("ismicrovia", 0),
    ("isblindvia", 0),
    ("isburiedvia", 0),
    ("isblindburiedvia", 0),
    ("memberof", 1),
    ("memberofgroup", 1),
    ("memberoffootprint", 1),
    ("memberofsheet", 1),
    ("memberofsheetorchildren", 1),
    ("fromto", 2),
    ("iscoupleddiffpair", 0),
    ("indiffpair", 1),
    ("getfield", 1),
    ("hasnetclass", 1),
    ("hasexactnetclass", 1),
    ("hascomponentclass", 1),
];

struct Permissive;

impl Resolver<()> for Permissive {
    fn create_var_ref(&mut self, var: &str, field: &str) -> Option<Box<dyn VarRef<()>>> {
        if var.eq_ignore_ascii_case("null") {
            return Some(Box::new(Var(VarType::Null)));
        }
        let item_only = ["netclass", "componentclass", "netname", "type"].contains(&field.to_lowercase().as_str());
        if item_only {
            return matches!(var, "A" | "B").then(|| Box::new(Var(VarType::String)) as Box<dyn VarRef<()>>);
        }
        matches!(var, "A" | "AB" | "B" | "L").then(|| Box::new(Var(VarType::Numeric)) as Box<dyn VarRef<()>>)
    }

    fn create_func_call(&mut self, name: &str) -> Option<FuncCall<()>> {
        let (_, arity) = *FUNCTIONS.iter().find(|(n, _)| *n == name.to_lowercase())?;
        Some(Arc::new(move |ctx: &mut Context<'_, ()>, _| {
            for _ in 0..arity {
                ctx.pop();
            }
            ctx.push(Arc::new(Value::from_f64(0.0)));
        }))
    }
}

struct Host;

impl ExprHost<()> for Host {
    fn resolver(&self) -> Box<dyn Resolver<()>> {
        Box::new(Permissive)
    }

    fn preflight_env(&self) {}
}

fn reporter_errors(source: &str) -> Vec<String> {
    let reporter = Reporter::default();
    DrcRulesParser::new(source, "test", &Host).parse(Some(&reporter)).expect("reporter mode never fails");
    reporter.messages().into_iter().filter(|(s, _)| *s == Severity::Error).map(|(_, m)| m).collect()
}

#[test]
fn a_hole_aspect_ratio_keeps_three_decimals_and_a_stack_depth_is_a_count() {
    let source = "(version 1)\n(rule R\n   (constraint hole_aspect_ratio (max \"2 * 1.5 + 0.125\"))\n   (constraint microvia_stack_depth (max 2)))\n";
    let parsed = DrcRulesParser::new(source, "test", &Host).parse(None);
    if !crate::backplane::compatible() {
        assert!(parsed.is_err());
        return;
    }
    let rules = parsed.expect("both constraints are known");
    let max = |ty| rules[0].find_constraint(ty).map(|constraint| constraint.value.max());
    assert_eq!((max(DrcConstraintType::HoleAspectRatio), max(DrcConstraintType::MicroviaStackDepth)), (Some(3125), Some(2)));
}

#[test]
fn reports_errors_with_positions() {
    let errors = reporter_errors("(version 1)\n(rule x\n  (constraint clearance (min 1mm) (bogus))\n)\n");
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].starts_with("ERROR: <a href='3:"), "{errors:?}");
    assert!(errors[0].contains("Unrecognized item 'bogus'.</a> Expected min, max, opt, or within_diff_pairs."), "{errors:?}");

    let thrown = DrcRulesParser::new("(version 1)\n(rule x (condition \"A.Type ==\"))\n", "test", &Host).parse(None).err().expect("a thrown error");
    assert_eq!(thrown.message, "ERROR: Could not parse expression 'A.Type =='.");
    assert_eq!(thrown.line_number, 2);
}

#[test]
fn reports_compile_errors_inside_conditions() {
    let errors = reporter_errors("(version 1)\n(rule x\n  (condition \"A.Type == 'Pad' && B.foo(\")\n)\n");
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(errors[0].contains("Syntax error"), "{errors:?}");
    assert!(errors[1].contains("Could not parse expression"), "{errors:?}");
}

impl Permissive {
}
