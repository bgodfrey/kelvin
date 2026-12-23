use kelvin_engine::ax::{AxError, Checked, Effects, Reason};
use kelvin_engine::core::{Author, Engine};
use serde_json::{Map, json};

use crate::error::Failure;
use crate::host::{Host, HostState};
use crate::invoke;
use crate::logs::LogSink;
use crate::manifest::Manifest;
use crate::outputs::Outputs;
use crate::run::{Mode, Script};
use crate::tests_agent::{engine, go};

enum Saw {
    Failure(Failure),
    Ax(AxError),
}

impl Saw {
    fn seen(&self) -> (&str, &str) {
        match self {
            Saw::Failure(failure) => (&failure.cause, &failure.hint),
            Saw::Ax(error) => (&error.cause, &error.hint),
        }
    }
}

type Bad = (&'static str, bool, bool, Box<dyn Fn(&mut Engine) -> Saw>);

const DO_KEYS: [&str; 8] = ["code", "plan", "plugin", "undo", "preview", "verify", "save", "accept"];

fn by_script(label: &'static str, source: &'static str, example: bool, empty_ok: bool) -> Bad {
    (
        label,
        example,
        empty_ok,
        Box::new(move |engine| match go(engine, source).result {
            Err(failure) => Saw::Failure(failure),
            Ok(value) => panic!("{label}: the bad call succeeded with {value:?}"),
        }),
    )
}

fn kelvin_names(hint: &str) -> Vec<String> {
    let mut names = Vec::new();
    for (at, _) in hint.match_indices("kelvin.") {
        let name: String = hint[at..].chars().take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_' || *ch == '.').collect();
        let name = name.trim_end_matches('.');
        if name != "kelvin.d.ts" && !names.iter().any(|known: &String| known == name) {
            names.push(name.to_string());
        }
    }
    names
}

fn do_keys(hint: &str) -> Vec<String> {
    let mut keys = Vec::new();
    for (at, _) in hint.match_indices("do {") {
        let mut depth = 0i32;
        let mut word = String::new();
        for ch in hint[at + 3..].chars() {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                ':' if depth == 1 && !word.is_empty() => keys.push(std::mem::take(&mut word)),
                ch if depth == 1 && (ch.is_ascii_alphanumeric() || ch == '_') => word.push(ch),
                _ => word.clear(),
            }
        }
    }
    keys
}

fn run_candidate(candidate: &str) -> bool {
    if !candidate.starts_with("kelvin.") {
        return false;
    }
    let mut engine = engine("example");
    go(&mut engine, &format!("return {candidate}")).result.is_ok()
}

fn example_runs(hint: &str) -> bool {
    if let Some(at) = hint.rfind("Example: ") {
        let candidate = hint[at + "Example: ".len()..].trim().trim_end_matches(['.', ';', ' ']);
        return run_candidate(candidate);
    }
    for (at, _) in hint.match_indices("kelvin.") {
        let rest = &hint[at..];
        let Some(open) = rest.find('(') else { continue };
        let mut depth = 0i32;
        let mut end = None;
        for (index, ch) in rest[open..].char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(open + index + ch.len_utf8());
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(end) = end else { continue };
        if run_candidate(&rest[..end]) {
            return true;
        }
    }
    false
}

fn teaches(label: &str, saw: &Saw, example: bool, empty_ok: bool, declared: &[String]) {
    let (cause, hint) = saw.seen();
    if hint.is_empty() {
        assert!(empty_ok, "{label}: the hint is empty after the cause: {cause}");
        let allow = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../xtask/checks/empty-hint.txt")).expect("the empty-hint allow list");
        assert!(allow.lines().any(|line| line.starts_with("crates/plugins/src/host.rs\t")), "{label}: an empty hint outside the allow list");
        return;
    }
    assert_ne!(hint, cause, "{label}: the hint repeats the cause");
    for name in kelvin_names(hint) {
        assert!(declared.iter().any(|known| known == &name), "{label}: {name} is not a call of the typed API: {hint}");
    }
    for key in do_keys(hint) {
        assert!(DO_KEYS.contains(&key.as_str()), "{label}: do has no argument {key}: {hint}");
    }
    if example {
        assert!(example_runs(hint), "{label}: no example in the hint runs: {hint}");
    }
}

#[test]
fn thirty_bad_calls_each_teach_and_the_example_runs() {
    let table: Vec<Bad> = vec![
        by_script("a pad is written REF.PAD", "kelvin.apply('board.route', {from: 'R1', to: 'R1.2', net: 'VCC'})", false, false),
        by_script("no pad 9 lists the pads of R1", "kelvin.apply('board.route', {from: 'R1.9', to: 'R1.2', net: 'VCC'})", false, false),
        by_script("no such layer lists the copper layers", "kelvin.apply('board.add_track', {layer: 'X.Cu', start: [109000000, 110000000], end: [109000000, 105000000], net: 'VCC'})", false, false),
        by_script("unknown command names the nearest command", "kelvin.apply('item.mve', {ids: ['R1']})", false, false),
        by_script("an ambiguous handle lists the longer handles", "return kelvin.item('#5555')", false, false),
        by_script("no item id starts with those digits", "return kelvin.item('#9999')", false, false),
        (
            "an unknown find field lists the fields",
            false,
            false,
            Box::new(|engine| {
                let query: kelvin_engine::ax::Query = serde_json::from_value(json!({ "fields": ["bogus"] })).expect("the query shape");
                match engine.ax().find(&query) {
                    Err(error) => Saw::Ax(error),
                    Ok(_) => panic!("an unknown find field: the bad call succeeded"),
                }
            }),
        ),
        by_script("a net does not apply to a symbol", "return kelvin.find({kind: 'symbol', net: 'VCC'})", false, false),
        by_script("a limit of zero leaves it out", "return kelvin.find({limit: 0})", false, false),
        by_script("a part sits on F.Cu or B.Cu", "return kelvin.find({kind: 'part', layer: 'Edge.Cuts'})", false, false),
        (
            "no violation 999 in a run of kelvin.drc()",
            true,
            false,
            Box::new(|engine| match engine.ax().violation(999, Checked::Drc) {
                Err(error) => Saw::Ax(error),
                Ok(violation) => panic!("violation 999: the bad call succeeded with {}", violation.said),
            }),
        ),
        by_script("a length that is not a length", "kelvin.apply('item.move', {ids: ['R1'], dx: 'wide'})", false, false),
        by_script("a whole number is not a length", "kelvin.apply('board_item.create_array', {ids: ['R1'], nx: '1.5mm'})", false, false),
        by_script("a fraction of a nanometre names mm", "kelvin.apply('item.move', {ids: ['R1'], dx: 117.5})", false, false),
        (
            "nothing to take back on the do surface",
            false,
            false,
            Box::new(|engine| match kelvin_engine::ax::undo(engine, false, None, false) {
                Err(error) => Saw::Ax(error),
                Ok(_) => panic!("nothing to take back: the bad call succeeded"),
            }),
        ),
        (
            "the last change is not this agent's",
            false,
            false,
            Box::new(|engine| {
                let moved = go(engine, "kelvin.apply('item.move', {ids: ['R1'], dx: mm(1)})");
                assert!(moved.result.is_ok(), "the move before the undo: {:?}", moved.result.err());
                match kelvin_engine::ax::undo(engine, false, Some(&Author::Agent { name: "Other".to_string() }), false) {
                    Err(error) => Saw::Ax(error),
                    Ok(_) => panic!("not this agent's change: the bad call succeeded"),
                }
            }),
        ),
        by_script("a refused query in a script", "return kelvin.query('vcs.repository', {})", false, true),
        by_script("a refused vcs command in a script", "kelvin.apply('vcs.add', {})", false, true),
        by_script("a refused file command in a script", "kelvin.apply('part.import', {number: 'LCSC1'})", false, true),
        by_script("nothing to apply passes at least one call", "kelvin.apply([])", true, false),
        by_script("a bad argument shows the signature", "return kelvin.board.stitchPlan({net: 123})", false, false),
        (
            "an unknown operation lists the operations",
            false,
            false,
            Box::new(|engine| {
                let script = Script::agent("", crate::Caller::User);
                let logs = LogSink::new(script.limits.log_bytes);
                let mut state = HostState::new(engine, &script, Mode::Apply, logs, std::sync::Arc::new(crate::clock::Clock::start(script.limits))).expect("the host state");
                match (Host { engine, state: &mut state }).call("frobnicate", json!({})) {
                    Err(failure) => Saw::Failure(failure),
                    Ok(value) => panic!("an unknown operation: the bad call succeeded with {value}"),
                }
            }),
        ),
        by_script("a bad output path stays in the project", "return kelvin.export.fab({folder: '../outside'})", false, false),
        (
            "a file that cannot be replaced names the fix",
            false,
            false,
            Box::new(|_| match Outputs::default().provisional("kelvin.export.fab", &crate::testing::scratch("provisional")) {
                Err(failure) => Saw::Failure(failure),
                Ok(()) => panic!("a directory as a file: the bad call succeeded"),
            }),
        ),
        by_script("stitchPlan without a net lists the nets", "return kelvin.board.stitchPlan({})", false, false),
        (
            "a missing plugin parameter names its type",
            false,
            false,
            Box::new(|engine| {
                let manifest = Manifest::parse("id = \"probe\"\nname = \"Probe\"\nversion = \"0.1.0\"\nruntime = \"js\"\nentry = \"index.js\"\n\n[[params]]\nname = \"net\"\nkind = \"net\"\n").expect("the probe manifest");
                match invoke::params(engine, &manifest, &Map::new(), &[]) {
                    Err(failure) => Saw::Failure(failure),
                    Ok(value) => panic!("a missing parameter: the bad call succeeded with {value}"),
                }
            }),
        ),
    ];
    let declared: Vec<String> = crate::reference::docs().into_iter().map(|doc| doc.name).collect();
    for (label, example, empty_ok, call) in &table {
        let mut engine = engine("bad-call");
        teaches(label, &call(&mut engine), *example, *empty_ok, &declared);
    }
}

#[test]
fn choices_name_at_most_eight_names() {
    let names = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"];
    let failure = Failure::choices("no such net", "kelvin.board.pours", "no net", "name a net of the board", &names);
    assert_eq!(failure.hint, "name a net of the board; choices: a, b, c, d, e, f, g, h");
    let bare = Failure::choices("no such net", "kelvin.board.pours", "no net", "name a net of the board", &[] as &[&str]);
    assert_eq!(bare.hint, "name a net of the board");
}

#[test]
fn the_refusal_in_a_script_names_the_plan_route() {
    let mut engine = crate::tests::engine("plan-hint");
    let refused = crate::tests::error(crate::tests::go(&mut engine, "kelvin.apply('board.import_netlist', {netlist: 'x.net'})", Mode::Apply));
    assert!(refused.contains("not allowed in a script"), "{refused}");
    assert!(refused.contains("run it as a plan step: do {plan: [{command: \"board.import_netlist\", args: {netlist: ...}}]}"), "{refused}");
    let refused = crate::tests::error(crate::tests::go(&mut engine, "kelvin.apply('vcs.commit', {})", Mode::Apply));
    assert!(refused.contains("run it as a plan step: do {plan: [{command: \"vcs.commit\", args: {message: ...}}]}"), "{refused}");
    let refused = crate::tests::error(crate::tests::go(&mut engine, "kelvin.query('vcs.diff', {})", Mode::Apply));
    assert!(refused.contains("run it as a plan step: do {plan: [{command: \"vcs.diff\", args: {...}}]}"), "{refused}");
    let refused = crate::tests::error(crate::tests::go(&mut engine, "kelvin.query('sch.bom_generator', {path: 'x.csv'})", Mode::Apply));
    assert!(refused.contains("do {plan: [{command: \"sch.bom_generator\", args: {path: ...}}]}"), "{refused}");
}

const THREE_FLAWS: &str = "kelvin.apply([{command: 'item.move', args: {ids: ['R1'], dx: true, bogus: 1}}, {command: 'item.move', args: {ids: ['R1'], dy: false}}])";

#[test]
fn a_caught_error_carries_every_problem_of_every_call() {
    let mut engine = engine("caught-problems");
    let source = format!("try {{ {THREE_FLAWS} }} catch (e) {{ return [e.error, e.reason, e.effects.memory, e.total, e.problems.map(p => p.path), e.next] }}");
    let caught = go(&mut engine, &source).result.expect("the error is caught").expect("a value");
    assert_eq!(
        caught,
        json!(["command failed", "bad_argument", "unchanged", 3, ["calls[0].args.bogus", "calls[0].args.dx", "calls[1].args.dy"], "kelvin.help(\"item.move\")"])
    );
}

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
