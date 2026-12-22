use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rune::{Key, KeyEvent, Mods, Runtime, TextEdit, Tx};

use super::tests::*;
use super::{Delivery, Stage, back_to_draft, begin, check_github, copy_report, discard, draft, draft_again, draft_with_agent, escape, file_now, gh, leave, open_browser, remove_problem, review_browser, review_file, scenes, toggle_board, toggle_problems, with};
use crate::shell::feedback::{DocId, Kind};
use crate::shell::keymap::Action;
use crate::shell::layout_tests::{rect_of, runtime, tab_and_return};
use crate::shell::{State, open};

fn press(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent { key, mods: Mods::default() });
    rt.frame(1.0 / 60.0);
}

fn click(rt: &mut Runtime<State>, key: &str) {
    let [x, y, w, h] = rect_of(rt, key);
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
}

fn wait(rt: &mut Runtime<State>, what: &str, done: impl Fn(&State) -> bool) {
    let started = Instant::now();
    while !done(&rt.state) {
        assert!(started.elapsed() < Duration::from_secs(30), "timed out waiting for {what}");
        rt.frame(1.0 / 60.0);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn has(rt: &Runtime<State>, key: &str) -> bool {
    rt.elements().iter().any(|element| element.key.as_deref() == Some(key))
}

fn focusable(rt: &Runtime<State>, key: &str) -> Option<bool> {
    rt.elements().iter().find(|element| element.key.as_deref() == Some(key)).map(|element| element.focusable)
}

fn reported(rt: &mut Runtime<State>, build: impl FnOnce(&mut State)) {
    rt.update(|s: &mut State, _| build(s));
    rt.frame(1.0 / 60.0);
}

fn install(s: &mut State, project: &Path) {
    s.install(open::open(project, s.look(), None).unwrap());
}

fn siblings() -> (PathBuf, PathBuf) {
    let project = Path::new(crate::test_ref::pic_project());
    let dir = scratch("report-siblings");
    crate::test_ref::copy_dir(project.parent().unwrap(), &dir);
    for stem in ["a", "b"] {
        for extension in ["kicad_pro", "kicad_pcb", "kicad_sch"] {
            std::fs::copy(dir.join(format!("pic_programmer.{extension}")), dir.join(format!("{stem}.{extension}"))).unwrap();
        }
    }
    (dir.join("a.kicad_pro"), dir.join("b.kicad_pro"))
}

fn shown(s: &State) -> String {
    report(s).facts.text(report(s).choice())
}

#[test]
fn two_boards_in_one_folder_keep_their_drafts_consent_and_notices_apart() {
    let (a, b) = siblings();
    let mut s = State::blank();
    install(&mut s, &a);
    s.say(Kind::SaveFailed, "Save failed", "board a: Permission denied; SecretA uses LibA");
    let id_a = s.document_id().unwrap();
    super::open(&mut s);
    titled(&mut s, "Draft A");
    toggle_board(&mut s);
    assert!(shown(&s).contains("SecretA"), "a's own notice joins a's report when its box is ticked");
    leave(&mut s);

    install(&mut s, &b);
    assert_ne!(s.document_id().unwrap(), id_a, "the board file is the identity, not the folder");
    s.say(Kind::SaveFailed, "Save failed", "board b: Permission denied; SecretB uses LibB");
    super::open(&mut s);
    assert_eq!(report(&s).title.text, "", "b does not get a's draft");
    toggle_board(&mut s);
    let text = shown(&s);
    assert!(text.contains("SecretB") && !text.contains("SecretA"), "a's notice never follows b: {text}");
    titled(&mut s, "Draft B");
    discard(&mut s);
    leave(&mut s);

    install(&mut s, &a);
    super::open(&mut s);
    assert_eq!((report(&s).title.text.as_str(), report(&s).board), ("Draft A", true), "discarding b's draft left a's alone, consent included");
    let text = shown(&s);
    assert!(text.contains("SecretA") && !text.contains("SecretB"), "{text}");
    leave(&mut s);
    std::fs::remove_dir_all(a.parent().unwrap()).ok();
}

#[test]
fn escape_goes_back_stops_or_closes_by_stage_through_the_real_key_handler() {
    let dir = scratch("report-escape");
    fake_claude(&dir, true);
    let mut rt = runtime(1440.0, 900.0);

    reported(&mut rt, scenes::confirm_browser);
    press(&mut rt, Key::Escape);
    assert_eq!(stage(&rt.state), Stage::Draft, "Escape on the review step goes back");

    reported(&mut rt, |s| {
        give_claude(s, &dir);
        s.run(Action::ReportBug);
        with(s, |report| report.line = TextEdit::new("It froze"));
    });
    draft_with_agent(&mut rt.state);
    assert_eq!(stage(&rt.state), Stage::Drafting);
    press(&mut rt, Key::Escape);
    assert_eq!((stage(&rt.state), report(&rt.state).run.is_none(), report(&rt.state).line.text.as_str()), (Stage::Ask, true, "It froze"), "Escape stops the agent");

    let (stalled, _) = fake_gh(&dir, "hanglogin");
    reported(&mut rt, |s| {
        begin(s, setup(facts(false), None, Some(stalled), None));
        titled(s, "t");
    });
    review_file(&mut rt.state);
    assert_eq!(stage(&rt.state), Stage::Checking);
    press(&mut rt, Key::Escape);
    wait(&mut rt, "the stop", |s| stage(s) != Stage::Checking);
    assert_eq!(stage(&rt.state), Stage::Draft);
    assert!(report(&rt.state).gh.is_none() && report(&rt.state).notice.as_deref().is_some_and(|notice| notice.contains("stopped waiting for gh")), "gh is not asked again while it still runs");

    let slow_dir = scratch("report-escape-slow");
    let (slow, slow_record) = fake_gh(&slow_dir, "hang");
    reported(&mut rt, |s| {
        begin(s, setup(facts(false), None, Some(slow), None));
        titled(s, "t");
    });
    review_file(&mut rt.state);
    wait(&mut rt, "the account", |s| stage(s) == Stage::Confirm);
    file_now(&mut rt.state);
    assert_eq!(stage(&rt.state), Stage::Filing);
    assert!(!leave(&mut rt.state), "Close does not drop a filing in progress");
    wait(&mut rt, "gh to be given the report", |_| recorded(&slow_record).iter().any(|call| call["argv"][0] == "issue"));
    press(&mut rt, Key::Escape);
    wait(&mut rt, "the detached filing", |s| matches!(stage(s), Stage::Unknown(_)));
    assert!(report(&rt.state).detached && !report(&rt.state).checked_github);

    reported(&mut rt, |s| {
        begin(s, setup(facts(false), None, None, None));
        titled(s, "t");
        with(s, |report| report.stage = Stage::Draft);
    });
    press(&mut rt, Key::Escape);
    assert!(rt.state.palette.report.is_none() && !rt.state.ui.palette_open, "Escape on the draft closes the report");
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn return_in_the_line_field_never_starts_the_agent_and_only_its_own_button_does() {
    let dir = scratch("report-return");
    let record = fake_claude(&dir, false);
    let mut rt = runtime(1440.0, 900.0);
    reported(&mut rt, |s| {
        give_claude(s, &dir);
        s.run(Action::ReportBug);
        with(s, |report| report.line = TextEdit::new("It froze"));
    });
    rt.frame(1.0 / 60.0);
    let [left, top, width, height] = rect_of(&rt, "report-line");
    assert!(rt.elements().iter().any(|element| element.focused && element.rect[0] >= left && element.rect[1] >= top && element.rect[0] + element.rect[2] <= left + width + 0.5 && element.rect[1] + element.rect[3] <= top + height + 0.5), "the line field has the focus");
    press(&mut rt, Key::Enter);
    press(&mut rt, Key::Enter);
    assert_eq!((stage(&rt.state), report(&rt.state).run.is_none()), (Stage::Ask, true), "Return in the field does nothing");
    assert!(!record.exists(), "no agent process was started");
    tab_and_return(&mut rt, "report-draft");
    wait(&mut rt, "the agent to start", |_| record.exists());
    wait(&mut rt, "the draft", |s| stage(s) != Stage::Drafting);
    std::fs::remove_file(&record).unwrap();

    reported(&mut rt, |s| {
        s.run(Action::ReportBug);
        discard_all(s);
        with(s, |report| report.line = TextEdit::new("It froze"));
    });
    click(&mut rt, "report-draft");
    wait(&mut rt, "the agent to start", |_| record.exists());
    std::fs::remove_dir_all(dir).ok();
}

fn discard_all(s: &mut State) {
    discard(s);
    with(s, |report| report.stage = Stage::Ask);
}

#[test]
fn at_960_by_640_the_provider_and_scope_sentence_sits_above_the_footer_beside_the_agent_button() {
    for (width, height) in [(960.0, 640.0), (1440.0, 900.0)] {
        let mut rt = runtime(width, height);
        reported(&mut rt, scenes::facts);
        let [_, top, _, tall] = rect_of(&rt, "report-disclosure");
        let [_, button_top, _, button_tall] = rect_of(&rt, "report-draft");
        assert!(top >= 0.0 && top + tall <= height, "the sentence is on screen at {width}x{height}");
        assert!(top + tall <= button_top + button_tall && button_top - (top + tall) < 90.0, "the sentence sits right above the button row: {top} {tall} {button_top}");
        let words = rt.elements().iter().find(|element| element.key.as_deref() == Some("report-disclosure")).and_then(|element| element.text.clone()).unwrap_or_default();
        assert_eq!(words, "Draft with Claude sends your description and the facts above to Claude. Nothing is posted to GitHub.");
    }
}

#[test]
fn consent_withdrawal_keeps_the_text_and_blocks_every_route_until_it_is_edited_or_drafted_again() {
    let dir = scratch("report-quarantine");
    fake_claude(&dir, false);
    let (program, record) = fake_gh(&dir, "ok");
    let mut s = with_claude(&dir);
    begin(&mut s, setup(facts(true), Some("Claude"), Some(program), None));
    with(&mut s, |report| report.line = TextEdit::new("It froze"));
    toggle_board(&mut s);
    draft_with_agent(&mut s);
    until(&mut s, "the draft", |s| stage(s) != Stage::Drafting);
    assert!(report(&s).agent_draft.as_ref().is_some_and(|made| made.board));
    let kept = (report(&s).title.text.clone(), report(&s).body.text.clone());
    toggle_board(&mut s);
    assert!(report(&s).quarantined());
    assert_eq!((report(&s).title.text.clone(), report(&s).body.text.clone()), kept, "the text stays");
    assert!(report(&s).link().is_none());
    review_browser(&mut s);
    review_file(&mut s);
    assert_eq!(stage(&s), Stage::Draft);
    assert!(recorded(&record).is_empty(), "gh was not asked");
    with(&mut s, |report| {
        report.stage = Stage::Confirm;
        report.delivery = Delivery::Browser;
        report.account = Some("hridaya423".to_owned());
    });
    open_browser(&mut s);
    assert!(opened().is_empty(), "the browser was not opened");
    copy_report(&mut s, &mut Tx::default());
    assert!(report(&s).notice.is_none(), "nothing was copied");
    with(&mut s, |report| report.delivery = Delivery::Gh);
    file_now(&mut s);
    assert_eq!(stage(&s), Stage::Confirm);
    assert!(recorded(&record).is_empty());
    with(&mut s, |report| report.stage = Stage::Draft);

    titled(&mut s, "Save freezes the window, edited");
    assert!(!report(&s).quarantined(), "an edit lifts the block");
    review_browser(&mut s);
    assert_eq!(stage(&s), Stage::Confirm);
    back_to_draft(&mut s);
    titled(&mut s, &kept.0);
    assert!(report(&s).quarantined());
    toggle_board(&mut s);
    assert!(!report(&s).quarantined() && report(&s).link().is_some(), "ticking the box again lifts the block");
    toggle_board(&mut s);
    assert!(report(&s).quarantined());
    draft_again(&mut s);
    assert_eq!(stage(&s), Stage::Ask);
    draft_with_agent(&mut s);
    until(&mut s, "the new draft", |s| stage(s) != Stage::Drafting);
    assert!(!report(&s).quarantined() && report(&s).agent_draft.as_ref().is_some_and(|made| !made.board), "a new draft without board details can be sent");
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn the_facts_sent_to_the_agent_are_frozen_for_the_whole_run() {
    let dir = scratch("report-frozen");
    let record = fake_claude(&dir, true);
    let mut s = with_claude(&dir);
    begin(&mut s, setup(facts(true), Some("Claude"), None, None));
    with(&mut s, |report| report.line = TextEdit::new("It froze"));
    draft_with_agent(&mut s);
    assert_eq!(stage(&s), Stage::Drafting);
    remove_problem(&mut s, 1);
    toggle_problems(&mut s);
    toggle_board(&mut s);
    assert!(report(&s).removed.is_empty() && report(&s).problems && !report(&s).board, "no change reaches the run while it works");
    let started = Instant::now();
    while !record.exists() && started.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let sent: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&record).unwrap()).unwrap();
    assert!(sent["prompt"].as_str().unwrap().contains("save failed: permission denied"));
    escape(&mut s);
    assert_eq!(stage(&s), Stage::Ask);
    remove_problem(&mut s, 1);
    assert!(report(&s).removed.contains(&1), "outside a run the row can be left out");
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_problem_is_left_out_by_its_own_id_and_the_whole_section_can_be_left_out() {
    let mut s = State::blank();
    let mut held = facts(false);
    let twin = super::facts::ProblemFact { id: 2, ..held.problems[0].clone() };
    held.problems.push(twin);
    begin(&mut s, setup(held, None, None, None));
    assert!(shown(&s).contains("Recent problems (2)"));
    remove_problem(&mut s, 2);
    assert_eq!(report(&s).facts.shown_problems(report(&s).choice()).iter().map(|(id, _)| *id).collect::<Vec<_>>(), [1], "the twin with the same words stays");
    toggle_problems(&mut s);
    let text = shown(&s);
    assert!(!text.contains("Recent problems") && !text.contains("permission denied"), "{text}");
}

#[test]
fn nothing_asks_gh_until_review_and_file_is_pressed_and_the_account_is_read_again_before_the_issue_is_made() {
    let dir = scratch("report-flow");
    let (program, record) = fake_gh(&dir, "ok");
    let mut s = State::blank();
    begin(&mut s, setup(facts(false), None, Some(program), None));
    titled(&mut s, "It froze at /Users/hridyaagrawal/amp");
    with(&mut s, |report| report.body = TextEdit::new("It froze."));
    assert!(recorded(&record).is_empty(), "opening the surface runs no gh");
    file_now(&mut s);
    assert_eq!(stage(&s), Stage::Draft, "the draft cannot file");
    review_file(&mut s);
    until(&mut s, "the account", |s| stage(s) == Stage::Confirm);
    assert_eq!((report(&s).account.as_deref(), report(&s).delivery), (Some("hridaya423"), Delivery::Gh));
    assert_eq!(recorded(&record).len(), 1, "only the account lookup ran");
    file_now(&mut s);
    until(&mut s, "the new issue", |s| matches!(stage(s), Stage::Filed(_)));
    assert_eq!(stage(&s), Stage::Filed("https://github.com/hridaya423/kelvin/issues/7".to_owned()));
    let calls = recorded(&record);
    assert_eq!(calls.iter().map(|call| call["argv"][0].as_str().unwrap()).collect::<Vec<_>>(), ["auth", "auth", "issue"], "the account is read again right before the issue is made");
    assert_eq!(calls[2]["argv"][3], "github.com/hridaya423/kelvin");
    assert_eq!(calls[2]["argv"][5], "It froze at ~/amp");
    assert!(calls[2]["stdin"].as_str().unwrap().starts_with("It froze.\n\n**Facts**\n- Version: Kelvin 0.2.1"));
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn an_account_that_changed_after_review_sends_the_person_back_to_confirm_with_the_new_login() {
    let dir = scratch("report-switch");
    let (program, record) = fake_gh(&dir, "switch");
    let mut s = State::blank();
    begin(&mut s, setup(facts(false), None, Some(program), None));
    titled(&mut s, "t");
    review_file(&mut s);
    until(&mut s, "the account", |s| stage(s) == Stage::Confirm);
    assert_eq!(report(&s).account.as_deref(), Some("hridaya423"));
    file_now(&mut s);
    until(&mut s, "the new account", |s| report(s).account.as_deref() == Some("other-account"));
    assert_eq!(stage(&s), Stage::Confirm);
    assert!(report(&s).notice.as_deref().is_some_and(|notice| notice.contains("other-account") && notice.contains("hridaya423") && notice.contains("Nothing was filed")));
    assert!(recorded(&record).iter().all(|call| call["argv"][0] != "issue"), "nothing was filed as the other account");
    file_now(&mut s);
    until(&mut s, "the new issue", |s| matches!(stage(s), Stage::Filed(_)));
    assert_eq!(recorded(&record).iter().filter(|call| call["argv"][0] == "issue").count(), 1);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_gh_that_cannot_name_an_account_leaves_browser_delivery_only() {
    let dir = scratch("report-nologin");
    let (program, record) = fake_gh(&dir, "nologin");
    let mut s = State::blank();
    begin(&mut s, setup(facts(false), None, Some(program), None));
    titled(&mut s, "t");
    review_file(&mut s);
    until(&mut s, "the answer", |s| stage(s) != Stage::Checking);
    assert_eq!(stage(&s), Stage::Draft);
    assert!(report(&s).gh.is_none() && report(&s).notice.as_deref().is_some_and(|notice| notice.contains("not logged in") && notice.contains("browser")));
    review_file(&mut s);
    assert_eq!(stage(&s), Stage::Draft, "no second try without gh");
    assert_eq!(recorded(&record).len(), 1);
    let mut rt = runtime(1440.0, 900.0);
    reported(&mut rt, |s| {
        begin(s, setup(facts(false), None, None, None));
        titled(s, "t");
    });
    assert!(has(&rt, "report-github") && !has(&rt, "report-file"));
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_filing_gh_does_not_answer_is_left_running_unknown_and_each_attempt_needs_its_own_look_at_the_list() {
    let dir = scratch("report-unknown");
    let (program, record) = fake_gh(&dir, "hang");
    let mut s = State::blank();
    let mut held = setup(facts(false), None, Some(program), None);
    held.waits = gh::Waits { login: Duration::from_secs(10), create: Duration::from_millis(300) };
    begin(&mut s, held);
    titled(&mut s, "t");
    review_file(&mut s);
    until(&mut s, "the account", |s| stage(s) == Stage::Confirm);
    file_now(&mut s);
    until(&mut s, "the unknown outcome", |s| matches!(stage(s), Stage::Unknown(_)));
    let Stage::Unknown(why) = stage(&s) else { unreachable!() };
    assert!(why.contains("still running") && report(&s).detached && !report(&s).checked_github, "{why}");
    assert!(survived(&dir, "survived-create"), "gh was not killed");

    with(&mut s, |report| report.browser = nobrowser);
    check_github(&mut s);
    assert!(!report(&s).checked_github, "an opener that failed does not unlock a retry");
    with(&mut s, |report| report.browser = recording);
    check_github(&mut s);
    assert!(report(&s).checked_github);
    assert_eq!(opened().last().map(String::as_str), Some("https://github.com/hridaya423/kelvin/issues"));
    back_to_draft(&mut s);
    review_file(&mut s);
    until(&mut s, "a fresh account lookup", |s| stage(s) == Stage::Confirm);
    file_now(&mut s);
    until(&mut s, "the second unknown outcome", |s| matches!(stage(s), Stage::Unknown(_)));
    assert!(!report(&s).checked_github, "the look at the list is asked again for the new attempt");
    assert_eq!(recorded(&record).iter().filter(|call| call["argv"][0] == "auth").count(), 4);
    assert!(survived(&dir, "survived-create"));

    let mut rt = runtime(1440.0, 900.0);
    reported(&mut rt, scenes::unknown);
    assert!(has(&rt, "report-github"), "Open on GitHub is offered while gh still runs");
    assert_eq!(focusable(&rt, "report-back"), Some(false), "Back to draft waits for the list");
    reported(&mut rt, |s| {
        scenes::unknown(s);
        with(s, |report| report.detached = false);
    });
    assert!(!has(&rt, "report-github"));
    click(&mut rt, "report-check");
    assert_eq!(focusable(&rt, "report-back"), Some(true));
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn escape_stops_a_drafting_agent_and_the_draft_survives_a_close_per_document_until_discarded_or_filed() {
    let one = Some(DocId::File(PathBuf::from("/boards/amp.kicad_pcb")));
    let two = Some(DocId::File(PathBuf::from("/boards/other.kicad_pcb")));
    let mut s = State::blank();
    begin(&mut s, setup(facts(false), None, None, one.clone()));
    titled(&mut s, "It froze");
    with(&mut s, |report| report.body = TextEdit::new("Steps follow"));
    leave(&mut s);
    begin(&mut s, setup(facts(false), None, None, one.clone()));
    assert_eq!((report(&s).title.text.as_str(), report(&s).body.text.as_str(), report(&s).stage.clone()), ("It froze", "Steps follow", Stage::Draft), "the draft came back");
    begin(&mut s, setup(facts(false), None, None, two));
    assert_eq!(report(&s).title.text, "", "another document has its own draft");
    begin(&mut s, setup(facts(false), None, None, one.clone()));
    discard(&mut s);
    assert!(!s.palette.report_drafts.contains_key(&one), "discard removes the kept draft at once");
    leave(&mut s);
    begin(&mut s, setup(facts(false), None, None, one.clone()));
    assert_eq!(report(&s).title.text, "", "a discarded draft stays gone");
    titled(&mut s, "Filed one");
    with(&mut s, |report| report.stage = Stage::Filed("https://github.com/hridaya423/kelvin/issues/1".to_owned()));
    leave(&mut s);
    begin(&mut s, setup(facts(false), None, None, one));
    assert_eq!(report(&s).title.text, "", "a filed report is not offered again");
}

#[test]
fn the_review_step_shows_the_exact_payload_the_browser_gets_and_only_copy_report_touches_the_clipboard() {
    let memory = rune::clipboard::memory();
    memory.set_text("before");
    let mut rt = runtime(1440.0, 900.0);
    rt.use_clipboard(&memory);
    let long: String = (0..900).map(|n| format!("step {n} of the long report\n")).collect();
    reported(&mut rt, |s| {
        begin(s, setup(facts(true), None, None, None));
        titled(s, &"T".repeat(300));
        with(s, |report| report.body = TextEdit::new(&long));
        review_browser(s);
    });
    let link = report(&rt.state).link().unwrap();
    assert!(link.cut && link.title.chars().count() == draft::TITLE_MAX);
    let texts: Vec<String> = rt.elements().iter().filter_map(|element| element.text.clone()).collect();
    assert!(texts.iter().any(|text| *text == link.body), "the preview is the text the address holds");
    assert!(texts.iter().any(|text| *text == link.title), "the title shown is the title that is sent");
    assert!(texts.iter().any(|text| text.contains("cut to fit the address")), "the cut is said");
    assert!(texts.iter().any(|text| text.contains("Copy report copies all of it")), "and where the rest is");
    click(&mut rt, "report-open");
    assert_eq!(opened(), [link.url.clone()], "the browser got the address that was shown");
    assert_eq!(memory.text().as_deref().map(String::as_str), Some("before"), "opening the browser leaves the clipboard alone");
    with(&mut rt.state, |report| report.browser = nobrowser);
    click(&mut rt, "report-open");
    assert!(report(&rt.state).notice.as_deref().is_some_and(|notice| notice.contains("could not open your browser") && notice.contains("Copy report")));
    assert_eq!(memory.text().as_deref().map(String::as_str), Some("before"));
    click(&mut rt, "report-copy");
    let copied = memory.text().unwrap();
    assert!(copied.contains("step 899 of the long report") && !copied.contains("cut to fit"), "Copy report copies all of it");
}

#[test]
fn with_ai_off_the_surface_opens_as_an_empty_form_with_no_agent_wording_even_when_an_agent_is_installed() {
    let dir = scratch("report-ai-off");
    fake_claude(&dir, false);
    let mut rt = runtime(1440.0, 900.0);
    reported(&mut rt, |s| {
        give_claude(s, &dir);
        s.ui.ai = false;
        s.run(Action::ReportBug);
    });
    let found = report(&rt.state);
    assert_eq!((found.stage.clone(), found.title.text.as_str(), found.body.text.as_str(), found.offer.clone()), (Stage::Draft, "", "", None));
    let elements = rt.elements();
    let [left, top, width, height] = elements.iter().find(|element| element.key.as_deref() == Some("report-dialog")).expect("the dialog is on screen").rect;
    let inside: Vec<_> = elements.iter().filter(|element| element.rect[0] >= left && element.rect[1] >= top && element.rect[0] + element.rect[2] <= left + width + 0.5 && element.rect[1] + element.rect[3] <= top + height + 0.5).collect();
    assert!(inside.len() > 5);
    for element in inside {
        for words in [element.text.as_deref(), element.label.as_deref()].into_iter().flatten() {
            let lower = words.to_lowercase();
            assert!(!lower.contains("agent") && !lower.contains("claude") && !lower.contains("codex") && !lower.contains("draft with"), "{words:?}");
        }
    }
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn the_drafting_agent_gets_only_the_text_that_was_ticked_and_its_answer_is_redacted() {
    let dir = scratch("report-agent");
    let record = fake_claude(&dir, false);
    for board in [false, true] {
        let mut s = with_claude(&dir);
        let offer = super::agent::offered(&mut s, false);
        assert_eq!(offer.as_deref(), Some("Claude"));
        begin(&mut s, setup(facts(true), offer.as_deref(), None, None));
        with(&mut s, |report| report.line = TextEdit::new("It froze for hridyaagrawal"));
        if board {
            toggle_board(&mut s);
        }
        draft_with_agent(&mut s);
        assert_eq!(stage(&s), Stage::Drafting);
        until(&mut s, "the draft", |s| stage(s) != Stage::Drafting);
        assert_eq!((stage(&s), report(&s).title.text.as_str()), (Stage::Draft, "Save freezes the window"));
        assert!(report(&s).body.text.contains("It hangs at ~/amp"), "{}", report(&s).body.text);
        let held: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&record).unwrap()).unwrap();
        let prompt = held["prompt"].as_str().unwrap();
        assert!(prompt.contains("User's line: It froze for <user>") && !prompt.contains(USER) && prompt.contains("You have no tools"), "{prompt}");
        assert_eq!(prompt.contains("secret-amp.kicad_pcb") && prompt.contains("SecretLib"), board, "{prompt}");
        let env: Vec<&str> = held["env"].as_array().unwrap().iter().filter_map(serde_json::Value::as_str).collect();
        assert!(!env.iter().any(|key| key.starts_with("KELVIN_")), "nothing of Kelvin's reaches the agent: {env:?}");
    }
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn a_real_failure_with_project_data_reaches_the_prompt_the_address_the_clipboard_and_gh_only_while_the_box_is_ticked() {
    let dir = scratch("report-consent");
    let record = fake_claude(&dir, false);
    let (program, gh_record) = fake_gh(&dir, "ok");
    let memory = rune::clipboard::memory();
    let mut rt = runtime(1440.0, 900.0);
    rt.use_clipboard(&memory);
    reported(&mut rt, |s| {
        install(s, Path::new(crate::test_ref::pic_project()));
        give_claude(s, &dir);
        s.ui.feedback.command = Some("common.Control.save");
        s.say(Kind::SaveFailed, "Save failed", "/Users/hridyaagrawal/secretproj/amp.kicad_pcb: Permission denied; U3 uses SecretLib:LM7805");
        super::open(s);
        with(s, |report| {
            report.gh = Some(program);
            report.browser = recording;
            report.line = TextEdit::new("It froze");
        });
    });
    let secrets = ["secretproj", "SecretLib", "LM7805", "pic_programmer.kicad_pcb"];
    let mut filed = 0;
    for (round, board) in [false, true, false].into_iter().enumerate() {
        if round > 0 {
            if report(&rt.state).board != board {
                toggle_board(&mut rt.state);
            }
            if board {
                draft_again(&mut rt.state);
                draft_with_agent(&mut rt.state);
                wait(&mut rt, "the draft", |s| stage(s) != Stage::Drafting);
            } else {
                assert!(report(&rt.state).quarantined(), "a draft written with board details is held back when the box goes off");
                assert!(report(&rt.state).link().is_none());
                review_browser(&mut rt.state);
                assert_eq!(stage(&rt.state), Stage::Draft, "no route is open");
                draft_again(&mut rt.state);
                draft_with_agent(&mut rt.state);
                wait(&mut rt, "the draft", |s| stage(s) != Stage::Drafting);
            }
        } else {
            draft_with_agent(&mut rt.state);
            wait(&mut rt, "the draft", |s| stage(s) != Stage::Drafting);
        }
        assert_eq!(stage(&rt.state), Stage::Draft);
        let sent: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&record).unwrap()).unwrap();
        let prompt = sent["prompt"].as_str().unwrap().to_owned();
        review_browser(&mut rt.state);
        open_browser(&mut rt.state);
        let url = opened().last().cloned().unwrap();
        rt.update(|s: &mut State, tx: &mut Tx| copy_report(s, tx));
        rt.frame(1.0 / 60.0);
        let clipboard = memory.text().unwrap().to_string();
        back_to_draft(&mut rt.state);
        review_file(&mut rt.state);
        until(&mut rt.state, "the account", |s| stage(s) == Stage::Confirm);
        file_now(&mut rt.state);
        until(&mut rt.state, "the issue", |s| matches!(stage(s), Stage::Filed(_)));
        filed += 1;
        let stdin = recorded(&gh_record).iter().filter(|call| call["argv"][0] == "issue").nth(filed - 1).unwrap()["stdin"].as_str().unwrap().to_owned();
        for (name, text) in [("prompt", &prompt), ("address", &url), ("clipboard", &clipboard), ("gh stdin", &stdin)] {
            for secret in secrets {
                assert_eq!(text.contains(secret), board, "round {round}, {name}, {secret}: {text}");
            }
            assert!(!text.contains(USER), "round {round}, {name}");
            if name != "prompt" {
                assert!(text.replace("%20", " ").contains("permission denied") && text.contains("common.Control.save"), "the allowlisted summary stays: {name}");
            }
        }
        with(&mut rt.state, |report| report.stage = Stage::Draft);
    }
    std::fs::remove_dir_all(dir).ok();
}

