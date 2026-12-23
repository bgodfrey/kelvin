use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::facts::{BoardFacts, Facts, Gathered, Identity, ProblemFact};
use super::{Setup, Stage, begin, gather, gh, poll, with};
use crate::shell::State;
use crate::shell::agentbar::Home;
use crate::shell::agentbar::agents::{Agent, Like};
use crate::shell::feedback::{DocId, Kind, Problem, identify};

pub(super) const HOME: &str = "/Users/hridyaagrawal";
pub(super) const USER: &str = "hridyaagrawal";

pub(super) fn owner() -> Identity {
    Identity::new(vec![HOME.to_owned(), r"C:\Users\hridyaagrawal".to_owned()], Some(USER.to_owned()))
}

pub(super) fn facts(board: bool) -> Facts {
    Facts {
        version: "Kelvin 0.2.1 (release build)".to_owned(),
        kicad: "10.0.8".to_owned(),
        system: "macOS, aarch64".to_owned(),
        graphics: "Apple M2".to_owned(),
        problems: vec![ProblemFact { id: 1, summary: "save failed: permission denied".to_owned(), note: Some("Save failed: SecretLib is read-only".to_owned()) }],
        board: board.then(|| BoardFacts { file: "secret-amp.kicad_pcb".to_owned(), items: "977 footprints, 1 tracks".to_owned() }),
    }
}

thread_local! {
    static OPENED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn recording(url: &str) -> bool {
    OPENED.with(|opened| opened.borrow_mut().push(url.to_owned()));
    true
}

pub(super) fn opened() -> Vec<String> {
    OPENED.with(|opened| opened.borrow().clone())
}

pub(super) fn nobrowser(_: &str) -> bool {
    false
}

pub(super) fn setup(facts: Facts, offer: Option<&str>, gh: Option<PathBuf>, document: Option<DocId>) -> Setup {
    Setup { facts, identity: owner(), document, offer: offer.map(str::to_owned), gh, waits: gh::Waits::default(), browser: recording }
}

pub(super) fn scratch(name: &str) -> PathBuf {
    crate::test_ref::scratch(name)
}

pub(super) fn program(dir: &Path, name: &str, script: &str) -> PathBuf {
    let python = dir.join(format!("{name}.py"));
    std::fs::write(&python, script).unwrap();
    let path = dir.join(if cfg!(windows) { format!("{name}.cmd") } else { name.to_owned() });
    let body = if cfg!(windows) { format!("@python \"{}\" %*\r\n", python.display()) } else { format!("#!/bin/sh\nexec python3 '{}' \"$@\"\n", python.display()) };
    std::fs::write(&path, body).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    path
}

const GH: &str = r#"
import json, os, sys, time
args = sys.argv[1:]
mode = "__MODE__"
record = r"__RECORD__"
here = os.path.dirname(record)
stdin = ''
if args[:2] == ['issue', 'create']:
    stdin = sys.stdin.buffer.read().decode('utf-8')
with open(record, 'a', encoding='utf-8') as f:
    f.write(json.dumps({'argv': args, 'stdin': stdin}) + '\n')
def say(text):
    sys.stdout.buffer.write(text.encode('utf-8'))
    sys.stdout.flush()
def mark(name):
    with open(os.path.join(here, name), 'w') as f:
        f.write('x')
if args[:2] == ['auth', 'status']:
    calls = sum(1 for line in open(record, encoding='utf-8') if '"auth"' in line)
    if mode == 'nologin':
        sys.stderr.write('You are not logged in to any GitHub hosts. To log in, run: gh auth login\n')
        sys.exit(1)
    if mode == 'hanglogin':
        time.sleep(2)
        mark('survived-login')
    login = 'other-account' if mode == 'switch' and calls >= 2 else 'hridaya423'
    if mode == 'inactive':
        say('github.com\n  \u2713 Logged in to github.com account %s (keyring)\n  - Active account: false\n' % login)
        sys.exit(0)
    if mode == 'two':
        say('github.com\n  \u2713 Logged in to github.com account a (keyring)\n  - Active account: true\n  \u2713 Logged in to github.com account b (keyring)\n  - Active account: false\n')
        sys.exit(0)
    say('github.com\n  \u2713 Logged in to github.com account %s (keyring)\n  - Active account: true\n  - Git operations protocol: https\n  - Token: gho_************\n' % login)
    sys.exit(0)
if mode == 'reject':
    sys.stderr.write('HTTP 422: Validation failed\n')
    sys.exit(1)
if mode == 'crash':
    say('partial output')
    sys.stderr.write('boom: connection reset by peer\n')
    sys.exit(1)
if mode == 'hang':
    time.sleep(2)
    mark('survived-create')
if mode == 'nourl':
    say('done\n')
elif mode == 'otherrepo':
    say('https://github.com/someone/else/issues/9\n')
elif mode == 'otherhost':
    say('https://evil.example/hridaya423/kelvin/issues/9\n')
else:
    say('Creating issue in hridaya423/kelvin\nhttps://github.com/hridaya423/kelvin/issues/7\n')
"#;

pub(super) fn fake_gh(dir: &Path, mode: &str) -> (PathBuf, PathBuf) {
    let record = dir.join("gh-record.jsonl");
    let script = GH.replace("__MODE__", mode).replace("__RECORD__", &record.display().to_string());
    (program(dir, "gh", &script), record)
}

pub(super) fn recorded(record: &Path) -> Vec<Value> {
    std::fs::read_to_string(record).unwrap_or_default().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
}

pub(super) fn until(s: &mut State, what: &str, done: impl Fn(&State) -> bool) {
    let started = Instant::now();
    while !done(s) {
        assert!(started.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
        poll(s);
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub(super) fn stage(s: &State) -> Stage {
    s.palette.report.as_ref().unwrap().stage.clone()
}

pub(super) fn report(s: &State) -> &super::Report {
    s.palette.report.as_ref().unwrap()
}

pub(super) fn titled(s: &mut State, title: &str) {
    with(s, |report| report.title = rune::TextEdit::new(title));
}

const CLAUDE: &str = r#"
import json, os, sys, time
prompt = sys.stdin.buffer.read().decode('utf-8')
with open(r"__RECORD__", 'w', encoding='utf-8') as f:
    f.write(json.dumps({'argv': sys.argv[1:], 'env': sorted(os.environ), 'prompt': prompt}))
if __SLOW__:
    time.sleep(5)
reply = "TITLE: Save freezes the window\nSTEPS: 1. Press Save\nEXPECTED: It saves\nACTUAL: It hangs at /Users/hridyaagrawal/amp"
print(json.dumps({'type': 'result', 'result': reply}))
"#;

pub(super) fn fake_claude(dir: &Path, slow: bool) -> PathBuf {
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let record = dir.join("claude-record.json");
    let script = CLAUDE.replace("__RECORD__", &record.display().to_string()).replace("__SLOW__", if slow { "True" } else { "False" });
    program(&bin, "claude", &script);
    record
}

pub(super) fn give_claude(s: &mut State, dir: &Path) {
    s.agent_bar.home = Some(Home::in_folder(dir, vec![dir.join("bin")], None));
    s.agent_bar.scan();
}

pub(super) fn with_claude(dir: &Path) -> State {
    let mut s = State::blank();
    give_claude(&mut s, dir);
    s
}

#[test]
fn a_home_folder_a_user_name_and_other_private_paths_never_reach_the_draft_or_the_address() {
    let who = owner();
    let spoiled = "Open /Users/hridyaagrawal/boards/amp.kicad_pcb failed, C:\\Users\\Hridyaagrawal\\amp.kicad_pcb and c:/users/hridyaagrawal/x too; also \\\\fileserver\\share\\amp.kicad_pcb, /Users/bob/work/b.kicad_pcb, C:\\Users\\alice\\b.kicad_pcb and /data/clients/acme/c.kicad_pcb; mail me@example.com, bearer abcdefgh12345678, token=ghp_abcdefghijklmnop1234567890, owner hridyaagrawal. Item 1d4b0c3e-5a6f-4b7c-8d9e-0a1b2c3d4e5f is hridyaagrawalish.";
    let clean = who.redact(spoiled);
    for leak in ["Users/hridyaagrawal", "Users\\Hridyaagrawal", "users/hridyaagrawal", "fileserver", "bob", "alice", "acme", "me@example.com", "abcdefgh12345678", "ghp_abcdef"] {
        assert!(!clean.contains(leak), "{leak} survived: {clean}");
    }
    assert!(clean.contains("~/boards/amp.kicad_pcb") && clean.contains("<network path>") && clean.contains("~other/work/b.kicad_pcb") && clean.contains("~other/b.kicad_pcb") && clean.contains("<path>"), "{clean}");
    assert!(clean.contains("1d4b0c3e-5a6f-4b7c-8d9e-0a1b2c3d4e5f") && clean.contains("hridyaagrawalish") && clean.contains("owner <user>."), "{clean}");

    let forms = who.redact("see path=/srv/client/board.kicad_pcb and file:/srv/acme/x.kicad_sch, write to qa@example.invalid. or qa@example.invalid, password: shortvalue and secret=tiny, api key: 12345.");
    for leak in ["/srv/client", "/srv/acme", "qa@", "shortvalue", "tiny", "12345"] {
        assert!(!forms.contains(leak), "{leak} survived: {forms}");
    }
    assert!(forms.contains("path=<path>") && forms.contains("<email>.") && forms.contains("password: <token>"), "{forms}");
    assert!(who.redact("Save as: the board, key: shape").contains("the board"), "ordinary words stay");

    let mut s = State::blank();
    begin(&mut s, setup(facts(false), None, None, None));
    with(&mut s, |report| {
        report.title = rune::TextEdit::new("Crash in /Users/hridyaagrawal/amp");
        report.body = rune::TextEdit::new("hridyaagrawal saw it at C:\\Users\\hridyaagrawal\\amp.kicad_pcb");
    });
    let (title, body) = report(&s).outgoing();
    let url = report(&s).link().unwrap().url;
    for text in [title, body, url] {
        assert!(!text.contains(USER) && !text.contains("Users") && !text.contains("Hridyaagrawal"), "{text}");
    }
}

#[test]
fn problems_are_kept_as_allowlisted_summaries_that_count_repeats_and_carry_the_document_and_command() {
    let mut blank = State::blank();
    blank.run(crate::shell::keymap::Action::ReportBug);
    assert_eq!(blank.ui.feedback.command, Some("common.SuiteControl.reportBug"), "the command that ran last is remembered by its id");
    let mut s = crate::test_ref::installed_pic();
    let board = s.engine.as_ref().unwrap().design().board.as_ref().unwrap().0.clone();
    s.ui.feedback.command = Some("common.Control.save");
    s.say(Kind::SaveFailed, "Save failed", "/Users/hridyaagrawal/secretproj/pic.kicad_pcb: Permission denied; U3 uses SecretLib:LM7805");
    let first = s.ui.feedback.problems[0].id;
    s.say(Kind::SaveFailed, "Save failed", "again: Permission denied");
    s.say(Kind::Info, "Saved", "not a problem");
    let [problem] = s.ui.feedback.problems.iter().cloned().collect::<Vec<Problem>>().try_into().expect("one row for the repeats");
    assert_eq!((problem.kind, problem.class, problem.command, problem.count), ("save failed", "permission denied", Some("common.Control.save"), 2));
    assert_ne!(problem.id, first, "a repeat is a new row, so a removed row does not hide it");
    assert_eq!(problem.document, Some(DocId::File(board)));
    let facts = gather(&s, &owner());
    assert_eq!(facts.problems[0].summary, "save failed: permission denied (after common.Control.save) \u{d7}2");
    assert!(!facts.problems[0].summary.contains("secretproj") && !facts.problems[0].summary.contains("SecretLib"));
    let other = DocId::File(PathBuf::from("/some/other/project.kicad_pcb"));
    let elsewhere = Facts::gather(&owner(), Gathered { version: "v", kicad: "k", graphics: None, problems: &s.ui.feedback.problems, document: Some(&other), board: None });
    assert_eq!(elsewhere.problems[0].note, None, "the text of a problem from another document is not carried");
    assert!(facts.problems[0].note.is_some());
}

#[test]
fn a_document_is_its_board_file_or_a_unique_id_when_nothing_is_saved_never_its_folder() {
    let dir = scratch("report-identify");
    let (a, b) = (dir.join("a.kicad_pcb"), dir.join("b.kicad_pcb"));
    std::fs::write(&a, "x").unwrap();
    std::fs::write(&b, "x").unwrap();
    assert_ne!(identify(Some(&a), &dir, "a", 1), identify(Some(&b), &dir, "b", 1));
    assert_eq!(identify(Some(&a), &dir, "a", 1), identify(Some(&a), &dir, "a", 2), "the same file is the same document after a reopen");
    let unsaved = dir.join("new.kicad_pcb");
    assert_eq!(identify(Some(&unsaved), &dir, "new", 7), DocId::Unsaved(7));
    assert_ne!(identify(Some(&unsaved), &dir, "new", 7), identify(Some(&unsaved), &dir, "new", 8), "two unsaved boards are two documents");
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn the_windows_search_takes_the_first_real_gh_exe_and_skips_shims_that_come_first() {
    let dir = scratch("report-find");
    let (shims, winget, program_files) = (dir.join("shims"), dir.join("WinGet").join("Links"), dir.join("Program Files").join("GitHub CLI"));
    for folder in [&shims, &winget, &program_files] {
        std::fs::create_dir_all(folder).unwrap();
    }
    for shim in ["gh.cmd", "gh.bat", "gh.ps1", "gh"] {
        std::fs::write(shims.join(shim), "@echo off").unwrap();
    }
    std::fs::write(winget.join("gh.exe"), "MZ").unwrap();
    std::fs::write(program_files.join("gh.exe"), "MZ").unwrap();
    assert_eq!(gh::find(&[shims.clone(), winget.clone(), program_files.clone()], true), Some(winget.join("gh.exe")), "the shims in front do not hide the real program");
    assert_eq!(gh::find(&[shims.clone(), program_files.clone(), winget], true), Some(program_files.join("gh.exe")));
    assert_eq!(gh::find(&[shims], true), None, "a shim alone is not gh");
    if cfg!(unix) {
        let (program, _) = fake_gh(&dir, "ok");
        assert_eq!(gh::find(std::slice::from_ref(&dir), false), Some(program));
    }
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn gh_is_asked_for_the_active_account_without_a_refresh_call_and_gets_the_report_on_stdin_without_a_file() {
    let dir = scratch("report-gh-argv");
    let (program, record) = fake_gh(&dir, "ok");
    let cancel = AtomicBool::new(false);
    let before: Vec<_> = std::fs::read_dir(std::env::temp_dir()).unwrap().flatten().map(|entry| entry.file_name()).collect();
    assert_eq!(gh::account(&program, &cancel, gh::LOGIN_WAIT), gh::Login::Account("hridaya423".to_owned()));
    let title = "Crash on Save as; $(touch pwned) `x` 'y'";
    let body = "Line one\n\n```\n$(touch pwned)\n```\nUnicode: \u{e9} \u{2713}";
    let outcome = gh::create_issue(&program, "github.com/hridaya423/kelvin", title, body, &cancel, gh::CREATE_WAIT);
    assert_eq!(outcome, gh::Outcome::Filed("https://github.com/hridaya423/kelvin/issues/7".to_owned()));
    let calls = recorded(&record);
    assert_eq!(calls[0]["argv"], serde_json::json!(["auth", "status", "--hostname", "github.com", "--active"]), "the account comes from the cached entry, not from an api call");
    assert_eq!(calls[1]["argv"], serde_json::json!(["issue", "create", "--repo", "github.com/hridaya423/kelvin", "--title", title, "--body-file", "-"]));
    assert_eq!(calls[1]["stdin"], body, "the report arrives on stdin, exactly");
    assert!(!Path::new("pwned").exists(), "no shell ran the title");
    let after: Vec<_> = std::fs::read_dir(std::env::temp_dir()).unwrap().flatten().map(|entry| entry.file_name()).collect();
    assert!(after.iter().all(|name| before.contains(name) || !(name.to_string_lossy().starts_with("kelvin-report-") && name.to_string_lossy().ends_with(".md"))), "no report file is left in the temp folder");
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn drafting_starts_claude_without_user_settings_hooks_a_saved_session_or_a_configured_override() {
    let dir = scratch("report-launch");
    let work = dir.join("work");
    for (name, like, drafts) in [("claude", Like::Claude, true), ("codex", Like::Codex, true), ("droid", Like::Droid, false)] {
        let program = program(&dir, name, "print('x')\n");
        let agent = Agent { name: like.shown().to_owned(), like, program, env: Vec::new(), configured: false };
        let launch = agent.launch_text("hello", &work, vec![("PATH".to_owned(), "/bin".to_owned()), ("KELVIN_ATTACH_TOKEN".to_owned(), "secret".to_owned())]);
        assert_eq!(launch.is_some(), drafts, "{name}");
        let Some(launch) = launch else { continue };
        let all = format!("{:?}{:?}", launch.args, launch.env);
        assert!(!all.contains("mcp_servers") && !all.contains("--attach") && !all.contains("secret") && !all.contains("KELVIN_"), "{name}: {all}");
        assert!(launch.files.is_empty() && launch.stdin == "hello");
        let at = |flag: &str| launch.args.iter().position(|arg| arg == flag);
        match like {
            Like::Claude => {
                assert_eq!(launch.args[at("--setting-sources").unwrap() + 1], "", "no setting source is read");
                let settings: Value = serde_json::from_str(&launch.args[at("--settings").unwrap() + 1]).unwrap();
                assert_eq!(settings["disableAllHooks"], true);
                assert!(at("--no-session-persistence").is_some() && at("--strict-mcp-config").is_some());
                assert_eq!(launch.args[at("--tools").unwrap() + 1], "");
            }
            _ => assert!(at("--ephemeral").is_some() && at("--ignore-user-config").is_some() && launch.args.iter().any(|arg| arg == "hooks")),
        }
    }
    let configured = Agent { name: "Mine".to_owned(), like: Like::Claude, program: dir.join("claude"), env: vec![("ANTHROPIC_BASE_URL".to_owned(), "https://elsewhere.example".to_owned())], configured: true };
    assert!(configured.launch_text("hello", &work, Vec::new()).is_none(), "an agent from agents.json, with its program and variables, never drafts a report");
    std::fs::remove_dir_all(dir).ok();
}
