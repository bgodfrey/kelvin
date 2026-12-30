// Port of KiCad 10.0.8 qa/tests/common/text_eval/test_text_eval_parser_vcs.cpp (suite TextEvalParserVcs). The
// fixture's change of working directory is the evaluator's VCS context here, because the tests of one binary share
// the process. VcsContextPathSetByLoadProject tests SETTINGS_MANAGER::LoadProject, which has no port.
use std::path::{Path, PathBuf};
use std::process::Command;

use kelvin_engine::text_eval::ExpressionEvaluator;

const TEST_AUTHOR_NAME: &str = "Test Author";
const TEST_AUTHOR_EMAIL: &str = "test@kicad.example";

struct Fixture {
    dir: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Fixture {
        let dir = std::env::temp_dir().join(format!("kelvin_vcs_test_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let git = |args: &[&str]| assert!(Command::new("git").arg("-C").arg(&dir).args(args).output().unwrap().status.success());
        git(&["init", "-q"]);
        git(&["config", "user.name", TEST_AUTHOR_NAME]);
        git(&["config", "user.email", TEST_AUTHOR_EMAIL]);
        std::fs::write(dir.join("test.txt"), "test content\n").unwrap();
        git(&["add", "test.txt"]);
        git(&["commit", "-q", "-m", "Initial test commit"]);
        Fixture { dir }
    }

    fn evaluator(&self) -> ExpressionEvaluator<'static> {
        let mut evaluator = ExpressionEvaluator::new();
        evaluator.set_vcs_context(&self.dir);
        evaluator
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn is_hex(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

fn matches_date(text: &str, separator: u8, year_first: bool) -> bool {
    let bytes = text.as_bytes();
    let (a, b) = if year_first { (4, 7) } else { (2, 5) };
    bytes.len() == 10 && bytes[a] == separator && bytes[b] == separator && text.bytes().filter(u8::is_ascii_digit).count() == 8
}

#[test]
fn text_eval_parser_vcs() {
    let fixture = Fixture::new("suite");
    vcs_identifier_formatting(&fixture);
    vcs_branch_and_author_info(&fixture);
    vcs_labels_and_distance(&fixture);
    vcs_commit_date(&fixture);
    vcs_context_path_override(&fixture);
}

fn vcs_identifier_formatting(fixture: &Fixture) {
    let mut evaluator = fixture.evaluator();
    let cases = [
        ("@{vcsidentifier()}", 40),
        ("@{vcsidentifier(40)}", 40),
        ("@{vcsidentifier(7)}", 7),
        ("@{vcsidentifier(8)}", 8),
        ("@{vcsidentifier(12)}", 12),
        ("@{vcsidentifier(4)}", 4),
        ("@{vcsfileidentifier(\".\")}", 40),
        ("@{vcsfileidentifier(\".\", 8)}", 8),
    ];
    for (expression, length) in cases {
        let result = evaluator.evaluate(expression);
        assert!(!evaluator.has_errors(), "{expression}: {}", evaluator.error_summary());
        assert_eq!(result.len(), length, "{expression}: {result}");
        assert!(is_hex(&result), "{result}");
    }
}

fn vcs_branch_and_author_info(fixture: &Fixture) {
    let mut evaluator = fixture.evaluator();
    let cases = [
        ("@{vcsauthoremail()}", TEST_AUTHOR_EMAIL),
        ("@{vcscommitteremail()}", TEST_AUTHOR_EMAIL),
        ("@{vcsauthor()}", TEST_AUTHOR_NAME),
        ("@{vcscommitter()}", TEST_AUTHOR_NAME),
        ("@{vcsfileauthoremail(\".\")}", TEST_AUTHOR_EMAIL),
        ("@{vcsfilecommitteremail(\".\")}", TEST_AUTHOR_EMAIL),
    ];
    assert!(!evaluator.evaluate("@{vcsbranch()}").is_empty());
    assert!(!evaluator.has_errors());
    for (expression, expected) in cases {
        assert_eq!(evaluator.evaluate(expression), expected, "{expression}");
        assert!(!evaluator.has_errors());
    }
}

fn vcs_labels_and_distance(fixture: &Fixture) {
    let mut evaluator = fixture.evaluator();
    for expression in [
        "@{vcsnearestlabel()}",
        "@{vcsnearestlabel(\"\")}",
        "@{vcsnearestlabel(\"v*\")}",
        "@{vcsnearestlabel(\"\", 0)}",
        "@{vcsnearestlabel(\"\", 1)}",
        "@{vcslabeldistance()}",
        "@{vcslabeldistance(\"v*\")}",
        "@{vcslabeldistance(\"\", 1)}",
    ] {
        let result = evaluator.evaluate(expression);
        assert!(!evaluator.has_errors());
        if !result.is_empty() && expression.contains("distance") {
            assert!(result.chars().all(|c| c.is_ascii_digit()), "{result}");
        }
    }
}

fn vcs_commit_date(fixture: &Fixture) {
    let mut evaluator = fixture.evaluator();
    let cases = [
        ("@{vcscommitdate()}", b'-', true),
        ("@{vcscommitdate(\"ISO\")}", b'-', true),
        ("@{vcscommitdate(\"US\")}", b'/', false),
        ("@{vcscommitdate(\"EU\")}", b'/', false),
        ("@{vcsfilecommitdate(\".\")}", b'-', true),
    ];
    for (expression, separator, year_first) in cases {
        let result = evaluator.evaluate(expression);
        assert!(!evaluator.has_errors(), "{expression}");
        assert!(matches_date(&result, separator, year_first), "{expression}: {result}");
    }
}

fn vcs_context_path_override(fixture: &Fixture) {
    let scratch = std::env::temp_dir().join(format!("kelvin_vcs_cli_{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let mut evaluator = ExpressionEvaluator::new();
    evaluator.set_vcs_context(&scratch);
    assert_eq!(evaluator.evaluate("@{vcsidentifier(7)}"), "<unknown>");
    evaluator.set_vcs_context(&fixture.dir);
    let hash = evaluator.evaluate("@{vcsidentifier(7)}");
    assert!(!evaluator.has_errors());
    assert_eq!(hash.len(), 7);
    assert!(is_hex(&hash));
    let branch = evaluator.evaluate("@{vcsbranch()}");
    assert!(!evaluator.has_errors());
    assert!(!branch.is_empty() && branch != "<unknown>");
    assert_eq!(evaluator.evaluate("@{vcsauthor()}"), TEST_AUTHOR_NAME);
    evaluator.set_vcs_context(&scratch);
    assert_eq!(evaluator.evaluate("@{vcsidentifier(7)}"), "<unknown>");
    let _ = std::fs::remove_dir_all(Path::new(&scratch));
}
