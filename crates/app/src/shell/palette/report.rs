use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use rune::{TextEdit, Tx};

use super::super::State;
use super::super::agentbar::Home;
use super::super::feedback::DocId;
use super::super::web_help::TRACKER;
use agent::Done;
use draft::Link;
use facts::{Choice, Facts, Gathered, Identity};

mod agent;
mod draft;
mod facts;
mod gh;
pub mod scenes;
#[cfg(test)]
mod flow_tests;
#[cfg(test)]
mod tests;
mod view;

pub use view::view;

const ISSUES: &str = "https://github.com/hridaya423/kelvin/issues";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    Ask,
    Drafting,
    Draft,
    Checking,
    Confirm,
    Filing,
    Filed(String),
    Failed(String),
    Unknown(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    Browser,
    Gh,
}

struct Job<T> {
    receive: Receiver<T>,
    cancel: Arc<AtomicBool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Resume {
    Ask,
    Draft,
    Unknown(String, bool, bool),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct AgentDraft {
    board: bool,
    title: String,
    body: String,
}

pub struct Saved {
    line: String,
    title: String,
    body: String,
    board: bool,
    problems: bool,
    removed: BTreeSet<u64>,
    agent_draft: Option<AgentDraft>,
    resume: Resume,
}

pub struct Report {
    stage: Stage,
    delivery: Delivery,
    line: TextEdit,
    title: TextEdit,
    body: TextEdit,
    board: bool,
    problems: bool,
    removed: BTreeSet<u64>,
    facts: Facts,
    identity: Identity,
    document: Option<DocId>,
    gh: Option<std::path::PathBuf>,
    account: Option<String>,
    offer: Option<String>,
    run: Option<agent::Run>,
    run_board: bool,
    agent_draft: Option<AgentDraft>,
    login: Option<Job<gh::Login>>,
    filing: Option<Job<gh::Outcome>>,
    checked_github: bool,
    detached: bool,
    waits: gh::Waits,
    notice: Option<String>,
    browser: fn(&str) -> bool,
}

pub struct Setup {
    facts: Facts,
    identity: Identity,
    document: Option<DocId>,
    offer: Option<String>,
    gh: Option<std::path::PathBuf>,
    waits: gh::Waits,
    browser: fn(&str) -> bool,
}

fn launch_browser(url: &str) -> bool {
    if rune::is_headless() || cfg!(test) {
        return true;
    }
    crate::project_manager::files::open_in_system(url.as_ref())
}

impl Report {
    fn choice(&self) -> Choice<'_> {
        Choice { board: self.board, problems: self.problems, removed: &self.removed }
    }

    fn outgoing(&self) -> (String, String) {
        let title = self.identity.redact(self.title.text.trim());
        let body = draft::full_body(&self.identity.redact(&self.body.text), &self.facts.text(self.choice()));
        (title, body)
    }

    fn link(&self) -> Option<Link> {
        if self.quarantined() {
            return None;
        }
        let (title, body) = self.outgoing();
        draft::issue_link(TRACKER, &title, &body)
    }

    fn quarantined(&self) -> bool {
        self.agent_draft.as_ref().is_some_and(|made| made.board && !self.board && made.title == self.title.text && made.body == self.body.text)
    }

    fn can_send(&self) -> bool {
        self.titled() && !self.quarantined()
    }

    fn titled(&self) -> bool {
        !self.title.text.trim().is_empty()
    }

    fn has_content(&self) -> bool {
        !(self.line.text.trim().is_empty() && self.title.text.trim().is_empty() && self.body.text.trim().is_empty())
    }

    fn saved(&self) -> Option<Saved> {
        let resume = match &self.stage {
            Stage::Unknown(why) => Resume::Unknown(why.clone(), self.checked_github, self.detached),
            Stage::Ask | Stage::Drafting => Resume::Ask,
            _ => Resume::Draft,
        };
        (self.has_content() || matches!(resume, Resume::Unknown(..))).then(|| Saved {
            line: self.line.text.clone(),
            title: self.title.text.clone(),
            body: self.body.text.clone(),
            board: self.board,
            problems: self.problems,
            removed: self.removed.clone(),
            agent_draft: self.agent_draft.clone(),
            resume,
        })
    }
}

fn document_of(s: &State) -> Option<DocId> {
    s.document_id()
}

fn gather(s: &State, identity: &Identity) -> Facts {
    let version = format!("Kelvin {} ({} build)", env!("CARGO_PKG_VERSION"), if cfg!(debug_assertions) { "debug" } else { "release" });
    let document = document_of(s);
    let board = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()).map(|(path, board)| (path.as_path(), board.as_ref()));
    Facts::gather(identity, Gathered { version: &version, kicad: kelvin_engine::pcb::export::MAJOR_MINOR_PATCH_VERSION, graphics: s.ui.feedback.graphics.as_deref(), problems: &s.ui.feedback.problems, document: document.as_ref(), board })
}

pub fn open(s: &mut State) {
    let real = !rune::is_headless() && !cfg!(test);
    let identity = Identity::of_this_computer();
    let gh = if real { gh::find(&Home::of_this_computer().dirs, cfg!(windows)) } else { None };
    let setup = Setup { facts: gather(s, &identity), document: document_of(s), offer: agent::offered(s, real), gh, waits: gh::Waits::default(), browser: launch_browser, identity };
    begin(s, setup);
}

pub fn redacted(text: &str) -> String {
    Identity::of_this_computer().redact(text)
}

pub fn open_about(s: &mut State, title: &str, body: &str) {
    open(s);
    with(s, |report| {
        let body = report.identity.redact(body);
        if report.titled() || !report.body.text.trim().is_empty() {
            report.body = TextEdit::new(format!("{}\n\n{body}", report.body.text.trim_end()));
        } else {
            report.title = TextEdit::new(report.identity.redact(title));
            report.body = TextEdit::new(body);
        }
        if report.stage == Stage::Ask {
            report.stage = Stage::Draft;
        }
    });
}

fn begin(s: &mut State, setup: Setup) {
    s.ui.palette_open = true;
    s.palette.form = None;
    s.palette.hotkeys = None;
    s.palette.about = None;
    let saved = s.palette.report_drafts.get(&setup.document).map(|saved| (saved.line.clone(), saved.title.clone(), saved.body.clone(), saved.board, saved.problems, saved.removed.clone(), saved.agent_draft.clone(), saved.resume.clone()));
    let mut report = Report {
        stage: if setup.offer.is_some() { Stage::Ask } else { Stage::Draft },
        delivery: Delivery::Browser,
        line: TextEdit::new(""),
        title: TextEdit::new(""),
        body: TextEdit::new(""),
        board: false,
        problems: true,
        removed: BTreeSet::new(),
        facts: setup.facts,
        identity: setup.identity,
        document: setup.document,
        gh: setup.gh,
        account: None,
        offer: setup.offer,
        run: None,
        run_board: false,
        agent_draft: None,
        login: None,
        filing: None,
        checked_github: false,
        detached: false,
        waits: setup.waits,
        notice: None,
        browser: setup.browser,
    };
    if let Some((line, title, body, board, problems, removed, agent_draft, resume)) = saved {
        report.line = TextEdit::new(&line);
        report.title = TextEdit::new(&title);
        report.body = TextEdit::new(&body);
        report.board = board && report.facts.board.is_some();
        report.problems = problems;
        report.removed = removed;
        report.agent_draft = agent_draft;
        report.stage = match resume {
            Resume::Ask if report.offer.is_some() => Stage::Ask,
            Resume::Ask | Resume::Draft => Stage::Draft,
            Resume::Unknown(why, checked, detached) => {
                report.checked_github = checked;
                report.detached = detached;
                Stage::Unknown(why)
            }
        };
        report.notice = Some("Your earlier draft is back.".to_owned());
    }
    s.palette.report = Some(Box::new(report));
}

fn with(s: &mut State, change: impl FnOnce(&mut Report)) {
    if let Some(report) = s.palette.report.as_mut() {
        change(report);
    }
}

fn busy(report: &Report) -> bool {
    matches!(report.stage, Stage::Checking | Stage::Filing)
}

pub fn leave(s: &mut State) -> bool {
    if s.palette.report.as_ref().is_some_and(|report| busy(report)) {
        return false;
    }
    if let Some(mut report) = s.palette.report.take() {
        if let Some(run) = report.run.as_mut() {
            run.stop();
        }
        match report.stage {
            Stage::Filed(_) => {
                s.palette.report_drafts.remove(&report.document);
            }
            _ => match report.saved() {
                Some(saved) => {
                    s.palette.report_drafts.insert(report.document, saved);
                }
                None => {
                    s.palette.report_drafts.remove(&report.document);
                }
            },
        }
        s.ui.palette_open = false;
    }
    true
}

pub fn escape(s: &mut State) {
    let Some(stage) = s.palette.report.as_ref().map(|report| &report.stage) else { return };
    match stage {
        Stage::Drafting => stop_drafting(s),
        Stage::Checking | Stage::Filing => stop_job(s),
        Stage::Confirm | Stage::Failed(_) => back_to_draft(s),
        Stage::Ask | Stage::Draft | Stage::Filed(_) | Stage::Unknown(_) => {
            leave(s);
        }
    }
}

fn drafted(report: &mut Report, done: Done) {
    let name = report.run.take().map(|run| run.name).or_else(|| report.offer.clone()).unwrap_or_default();
    let unusable = match done {
        Done::Answer(text) => match draft::parse_reply(&text) {
            Some(reply) => {
                report.title = TextEdit::new(report.identity.redact(&reply.title));
                report.body = TextEdit::new(report.identity.redact(&reply.body));
                report.agent_draft = Some(AgentDraft { board: report.run_board, title: report.title.text.clone(), body: report.body.text.clone() });
                report.notice = None;
                None
            }
            None => Some(format!("{name}'s answer was not in the report format. Write the report here.")),
        },
        Done::Failed(cause) => Some(format!("{name} could not write it: {cause}. Write the report here.")),
    };
    if let Some(notice) = unusable {
        if report.title.text.trim().is_empty() && report.body.text.trim().is_empty() {
            report.title = TextEdit::new(report.identity.redact(report.line.text.trim()));
        }
        report.notice = Some(report.identity.redact(&notice));
    }
    report.stage = Stage::Draft;
}

pub fn poll(s: &mut State) -> bool {
    let now = s.ui.now;
    let Some(report) = s.palette.report.as_mut() else { return false };
    let mut changed = false;
    if let Some(done) = report.run.as_mut().and_then(|run| run.poll(now)) {
        drafted(report, done);
        changed = true;
    }
    let logged = report.login.as_ref().map(|job| job.receive.try_recv());
    match logged {
        Some(Ok(result)) => {
            report.login = None;
            match result {
                gh::Login::Account(login) => {
                    report.account = Some(login);
                    report.delivery = Delivery::Gh;
                    report.stage = Stage::Confirm;
                }
                gh::Login::Running => {
                    report.gh = None;
                    report.notice = Some("Kelvin stopped waiting for gh, which is still running, so it will not ask it again. You can open GitHub in your browser.".to_owned());
                    report.stage = Stage::Draft;
                }
                gh::Login::Failed(error) => {
                    report.gh = None;
                    report.notice = Some(report.identity.redact(&format!("Kelvin could not confirm a GitHub account through gh ({error}). You can still open GitHub in your browser.")));
                    report.stage = Stage::Draft;
                }
            }
            changed = true;
        }
        Some(Err(TryRecvError::Disconnected)) => {
            report.login = None;
            report.gh = None;
            report.notice = Some("gh stopped before it named an account. You can still open GitHub in your browser.".to_owned());
            report.stage = Stage::Draft;
            changed = true;
        }
        Some(Err(TryRecvError::Empty)) | None => {}
    }
    let filed = report.filing.as_ref().map(|job| job.receive.try_recv());
    match filed {
        Some(Ok(outcome)) => {
            report.filing = None;
            report.detached = matches!(outcome, gh::Outcome::Running(_));
            report.stage = match outcome {
                gh::Outcome::Filed(url) => Stage::Filed(url),
                gh::Outcome::Rejected(error) => Stage::Failed(report.identity.redact(&error)),
                gh::Outcome::Unknown(why) | gh::Outcome::Running(why) => Stage::Unknown(report.identity.redact(&why)),
                gh::Outcome::AccountChanged(login) => {
                    report.notice = Some(report.identity.redact(&format!("The account signed in to gh is now {login}, not {}. Nothing was filed. Check it and confirm again.", report.account.clone().unwrap_or_default())));
                    report.account = Some(login);
                    Stage::Confirm
                }
            };
            changed = true;
        }
        Some(Err(TryRecvError::Disconnected)) => {
            report.filing = None;
            report.stage = Stage::Unknown("gh stopped before it said whether the issue was filed".to_owned());
            changed = true;
        }
        Some(Err(TryRecvError::Empty)) | None => {}
    }
    changed
}

fn draft_with_agent(s: &mut State) {
    let Some(report) = s.palette.report.as_ref() else { return };
    let line = report.identity.redact(report.line.text.trim());
    if line.is_empty() || report.stage != Stage::Ask {
        return;
    }
    let (board, prompt) = (report.board, draft::prompt(&line, &report.facts.text(report.choice())));
    match agent::start(s, &prompt) {
        Ok(run) => with(s, |report| {
            report.run = Some(run);
            report.run_board = board;
            report.stage = Stage::Drafting;
            report.notice = None;
        }),
        Err(cause) => with(s, |report| {
            report.title = TextEdit::new(&line);
            report.notice = Some(report.identity.redact(&format!("{cause} Write the report here.")));
            report.stage = Stage::Draft;
        }),
    }
}

fn write_myself(s: &mut State) {
    with(s, |report| {
        report.title = TextEdit::new(report.identity.redact(report.line.text.trim()).as_str());
        report.stage = Stage::Draft;
    });
}

fn stop_drafting(s: &mut State) {
    with(s, |report| {
        if let Some(mut run) = report.run.take() {
            run.stop();
        }
        report.stage = Stage::Ask;
    });
}

fn stop_job(s: &mut State) {
    with(s, |report| {
        for cancel in [report.login.as_ref().map(|job| &job.cancel), report.filing.as_ref().map(|job| &job.cancel)].into_iter().flatten() {
            cancel.store(true, Ordering::SeqCst);
        }
    });
}

fn toggle_board(s: &mut State) {
    with(s, |report| {
        if report.stage != Stage::Drafting {
            report.board = !report.board;
        }
    });
}

fn toggle_problems(s: &mut State) {
    with(s, |report| {
        if report.stage != Stage::Drafting {
            report.problems = !report.problems;
        }
    });
}

fn remove_problem(s: &mut State, id: u64) {
    with(s, |report| {
        if report.stage != Stage::Drafting {
            report.removed.insert(id);
        }
    });
}

fn draft_again(s: &mut State) {
    with(s, |report| {
        if report.stage == Stage::Draft && report.offer.is_some() {
            report.notice = None;
            report.stage = Stage::Ask;
        }
    });
}

fn review_file(s: &mut State) {
    let waker = s.waker.clone();
    let Some(report) = s.palette.report.as_mut() else { return };
    let Some(program) = report.gh.clone().filter(|_| report.can_send() && report.stage == Stage::Draft) else { return };
    let wait = report.waits.login;
    let cancel = Arc::new(AtomicBool::new(false));
    let (send, receive) = channel();
    let flag = cancel.clone();
    let started = std::thread::Builder::new().name("kelvin-report-login".into()).spawn(move || {
        if send.send(gh::account(&program, &flag, wait)).is_ok()
            && let Some(wake) = &waker
        {
            wake();
        }
    });
    match started {
        Ok(_) => {
            report.login = Some(Job { receive, cancel });
            report.notice = None;
            report.stage = Stage::Checking;
        }
        Err(error) => report.notice = Some(format!("gh could not be started: {error}")),
    }
}

fn review_browser(s: &mut State) {
    with(s, |report| {
        if report.can_send() && report.stage == Stage::Draft {
            report.delivery = Delivery::Browser;
            report.notice = None;
            report.stage = Stage::Confirm;
        }
    });
}

fn open_browser(s: &mut State) {
    let Some(report) = s.palette.report.as_ref().filter(|report| report.stage == Stage::Confirm && report.delivery == Delivery::Browser) else { return };
    let Some(link) = report.link() else { return };
    let opened = (report.browser)(&link.url);
    with(s, |report| {
        report.notice = Some(if opened {
            "Opened github.com in your browser. Nothing is posted until you submit the issue there.".to_owned()
        } else {
            "Kelvin could not open your browser. Choose Copy report and paste it into a new issue at github.com/hridaya423/kelvin/issues/new.".to_owned()
        });
    });
}

fn copy_report(s: &mut State, tx: &mut Tx) {
    let Some(report) = s.palette.report.as_mut().filter(|report| report.can_send()) else { return };
    let (title, body) = report.outgoing();
    tx.copy(draft::copy_text(&title, &body));
    report.notice = Some("The report is on your clipboard.".to_owned());
}

fn back_to_draft(s: &mut State) {
    with(s, |report| {
        if !busy(report) {
            report.stage = Stage::Draft;
        }
    });
}

fn file_now(s: &mut State) {
    let waker = s.waker.clone();
    let Some(report) = s.palette.report.as_mut() else { return };
    let (Some(program), Some(repo)) = (report.gh.clone(), draft::repo_of(TRACKER)) else { return };
    let Some(account) = report.account.clone().filter(|_| report.stage == Stage::Confirm && report.delivery == Delivery::Gh && report.can_send()) else { return };
    report.checked_github = false;
    report.detached = false;
    let waits = report.waits;
    let (title, body) = report.outgoing();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let (send, receive) = channel();
    let started = std::thread::Builder::new().name("kelvin-report-file".into()).spawn(move || {
        if send.send(gh::file(&program, &repo, &account, &title, &body, &flag, waits)).is_ok()
            && let Some(wake) = &waker
        {
            wake();
        }
    });
    match started {
        Ok(_) => {
            report.filing = Some(Job { receive, cancel });
            report.stage = Stage::Filing;
        }
        Err(error) => report.stage = Stage::Failed(format!("gh could not be started: {error}")),
    }
}

fn open_issue(s: &mut State) {
    if let Some(Stage::Filed(url)) = s.palette.report.as_ref().map(|report| &report.stage) {
        launch_browser(&url);
    }
}

fn copy_link(s: &mut State, tx: &mut Tx) {
    if let Some(Stage::Filed(url)) = s.palette.report.as_ref().map(|report| &report.stage) {
        tx.copy(url);
    }
}

fn check_github(s: &mut State) {
    let Some(report) = s.palette.report.as_mut() else { return };
    let opened = (report.browser)(ISSUES);
    report.checked_github = opened;
    report.notice = Some(if opened { "Look for your report in the issue list, then come back.".to_owned() } else { "Kelvin could not open your browser. Open github.com/hridaya423/kelvin/issues yourself.".to_owned() });
}

fn discard(s: &mut State) {
    let document = s.palette.report.as_ref().map(|report| &report.document);
    if let Some(document) = document {
        s.palette.report_drafts.remove(&document);
    }
    with(s, |report| {
        report.line = TextEdit::new("");
        report.title = TextEdit::new("");
        report.body = TextEdit::new("");
        report.removed.clear();
        report.board = false;
        report.agent_draft = None;
        report.notice = Some("The draft was discarded.".to_owned());
        report.stage = if report.offer.is_some() { Stage::Ask } else { Stage::Draft };
    });
}
