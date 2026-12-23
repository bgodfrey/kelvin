use kelvin_engine::ax::{Effects, Reason};

use crate::tests_agent::{engine, go};

const THREE_FLAWS: &str = "kelvin.apply([{command: 'item.move', args: {ids: ['R1'], dx: true, bogus: 1}}, {command: 'item.move', args: {ids: ['R1'], dy: false}}])";

#[test]
fn an_uncaught_error_keeps_its_problems_through_the_script_boundary() {
    let mut engine = engine("uncaught-problems");
    let outcome = go(&mut engine, &format!("kelvin.apply('item.move', {{ids: ['R1'], dx: mm(1)}});\n{THREE_FLAWS}"));
    assert!(outcome.diff.is_empty(), "{:?}", outcome.diff);
    let failure = outcome.result.expect_err("the script fails");
    let detail = failure.detail.expect("structured detail");
    assert_eq!((detail.reason, detail.effects, detail.total), (Reason::BadArgument, Effects::UNTOUCHED, Some(3)));
    assert_eq!(detail.problems.iter().map(|problem| problem.path.as_str()).collect::<Vec<_>>(), ["calls[0].args.bogus", "calls[0].args.dx", "calls[1].args.dy"]);
}

#[test]
fn a_script_cannot_claim_effects_for_a_failed_run() {
    let mut engine = engine("forged-effects");
    let outcome = go(&mut engine, "throw new KelvinError({error: 'bad arguments', cause: 'x', reason: 'bad_argument', effects: {memory: 'written', disk: 'written', exports: 'written'}})");
    let detail = outcome.result.expect_err("the script fails").detail.expect("structured detail");
    assert_eq!(detail.effects, Effects::UNTOUCHED);
}

#[test]
fn a_type_error_in_a_read_does_not_repeat_the_value() {
    let mut engine = engine("secret-limit");
    let failure = go(&mut engine, "return kelvin.find({limit: 'sk-live-0123456789'})").result.expect_err("a string is not a limit");
    let wire = serde_json::to_string(&failure).unwrap();
    assert!(wire.contains("bad_argument"), "{wire}");
    let cause = failure.cause.split("\n  at line:").next().unwrap_or_default();
    assert!(!cause.contains("sk-live") && !failure.hint.contains("sk-live"), "{wire}");
}
