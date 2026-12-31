use super::super::datasheet::Document;
use kelvin_engine::datasheet_check::{self, Listed, PROMPT, Places, Unchecked, sheets};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::settings::layer_ids::{LAYER_ERC_ERR, LAYER_ERC_WARN};
use kelvin_render::sch::{ErcMarker, ScreenMarker};
use rune::{Cursor, El, Key, KeyEvent, LiveRegion, TextEdit, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, TextInput};

use super::{panel_kit, severity_mark};
use super::super::agentbar::{self, store::Outcome};
use super::super::chrome::{Weight, scrolled};
use super::super::layers_panel::disclosure;
use super::super::keymap::Action;
use super::super::model::Severity;
use super::super::{State, View};
use crate::theme::{Colors, radius, step, text as ty};

pub(in crate::shell) const ASKED: &str = "Check this design against its datasheets";

#[derive(Default)]
pub struct Datasheets {
    pub open: bool,
    listed: Vec<Listed>,
    unchecked: Option<Vec<Unchecked>>,
    unchecked_open: bool,
    unchecked_selected: Option<usize>,
    selected: Option<u32>,
    dismissing: Option<TextEdit>,
    seen: Option<u64>,
    problem: Option<String>,
    incomplete: Option<String>,
    kept: Kept,
    chat_permission: std::cell::RefCell<Option<(std::path::PathBuf, bool)>>,
    board_marks: Vec<(kelvin_engine::geom::V2, Severity)>,
    sheet_marks: Vec<ScreenMarker>,
}

#[derive(Default, PartialEq)]
struct Kept {
    sites: Vec<String>,
    downloads_allowed: bool,
    bytes: u64,
}

impl Kept {
    fn of(project: &std::path::Path) -> Kept {
        Kept { sites: sheets::sites(project), downloads_allowed: sheets::downloads_allowed(project), bytes: sheets::size(project) }
    }
}

impl Datasheets {
    pub(in crate::shell) fn forget_downloads(&mut self) {
        *self.chat_permission.get_mut() = None;
    }

    pub(in crate::shell) fn downloads_allowed(&self, project: &std::path::Path) -> bool {
        let mut cached = self.chat_permission.borrow_mut();
        if let Some((dir, allowed)) = cached.as_ref() && dir == project {
            return *allowed;
        }
        let allowed = sheets::downloads_allowed(project);
        *cached = Some((project.to_owned(), allowed));
        allowed
    }

    pub(in crate::shell) fn board_marks(&self) -> Option<Vec<(kelvin_engine::geom::V2, Severity)>> {
        self.open.then(|| self.board_marks.clone())
    }

    pub(in crate::shell) fn sheet_marks(&self) -> Option<Vec<ScreenMarker>> {
        self.open.then(|| self.sheet_marks.clone())
    }
}

pub(in crate::shell) fn open(s: &mut State) {
    if !s.agent_bar.busy() {
        s.agent_bar.scan();
    }
    show(s);
}

pub(super) fn show(s: &mut State) {
    s.checks.datasheets.open = true;
    s.checks.datasheets.seen = None;
    poll(s, false);
}

pub(super) fn unfold(s: &mut State) {
    s.checks.datasheets.unchecked_open = true;
    select_unchecked(s, 0);
}

pub(super) fn choose(s: &mut State, index: usize) {
    if let Some(id) = s.checks.datasheets.listed.get(index).map(|entry| entry.id) {
        select(s, id);
    }
}

pub(in crate::shell) fn close(s: &mut State) {
    if std::mem::take(&mut s.checks.datasheets.open) {
        s.show_markers();
    }
}

pub(in crate::shell) fn poll(s: &mut State, stale: bool) -> bool {
    if !s.checks.datasheets.open {
        return false;
    }
    let Some(engine) = s.engine.as_ref() else { return false };
    let now = engine.revision();
    if !stale && s.checks.datasheets.seen == Some(now) {
        return false;
    }
    let (listed, unchecked, problem) = match datasheet_check::findings(engine).and_then(|listed| Ok((listed, datasheet_check::unchecked(engine)?))) {
        Ok((listed, unchecked)) => (listed, unchecked, None),
        Err(error) => (Vec::new(), None, Some(error.to_string())),
    };
    let mut board_marks = Vec::new();
    let mut sheet_marks = Vec::new();
    for entry in listed.iter().filter(|entry| !entry.dismissed) {
        let places = datasheet_check::places(engine, &entry.finding);
        let sure = entry.finding.unproven.is_none() && !entry.out_of_date;
        if let Some((at, _)) = places.board {
            board_marks.push((at, if sure { Severity::Error } else { Severity::Warning }));
        }
        if let Some((sheet, at, id)) = places.sheet
            && let Some(path) = engine.design().schematic.as_ref().and_then(|schematic| schematic.hierarchy.get(sheet))
        {
            let layer = if sure { LAYER_ERC_ERR } else { LAYER_ERC_WARN };
            sheet_marks.push(ScreenMarker { screen: path.screen, specific_sheet: Some(sheet), marker: ErcMarker { uuid: id, position: at, layer } });
        }
    }
    let page = &mut s.checks.datasheets;
    let incomplete = datasheet_check::incomplete(engine);
    let kept = Kept::of(&engine.design().dir);
    if page.seen == Some(now) && page.listed == listed && page.unchecked == unchecked && page.problem == problem && page.incomplete == incomplete && page.kept == kept {
        return false;
    }
    page.seen = Some(now);
    page.listed = listed;
    if page.unchecked != unchecked {
        page.unchecked = unchecked;
        page.unchecked_selected = None;
    }
    page.problem = problem;
    page.incomplete = incomplete;
    page.kept = kept;
    page.board_marks = board_marks;
    page.sheet_marks = sheet_marks;
    if page.selected.is_some_and(|id| !page.listed.iter().any(|entry| entry.id == id)) {
        page.selected = None;
        page.dismissing = None;
    }
    s.show_markers();
    true
}

pub(in crate::shell) fn start(s: &mut State) {
    if s.agent_bar.agent().is_none() {
        s.agent_bar.scan();
    }
    s.checks.datasheets.problem = None;
    if !agentbar::send(s, PROMPT, ASKED, agentbar::Sending::Check) {
        s.checks.datasheets.problem = s.agent_bar.problem.clone();
        return;
    }
    if let Some(engine) = s.engine.as_ref()
        && let Err(error) = datasheet_check::forget_unchecked(engine)
    {
        s.checks.datasheets.problem = Some(error.to_string());
    }
    s.checks.datasheets.seen = None;
    poll(s, false);
}

fn select(s: &mut State, id: u32) {
    let page = &mut s.checks.datasheets;
    page.dismissing = None;
    page.unchecked_selected = None;
    if page.selected == Some(id) {
        page.selected = None;
        return;
    }
    page.selected = Some(id);
    let Some(engine) = s.engine.as_ref() else { return };
    let Some(entry) = s.checks.datasheets.listed.iter().find(|entry| entry.id == id) else { return };
    let places = datasheet_check::places(engine, &entry.finding);
    reveal(s, &[places]);
}

fn select_unchecked(s: &mut State, index: usize) {
    let Some(engine) = s.engine.as_ref() else { return };
    let Some(item) = s.checks.datasheets.unchecked.as_ref().and_then(|items| items.get(index)) else { return };
    let places: Vec<Places> = item.parts.iter().map(|part| datasheet_check::part_places(engine, part, None)).collect();
    let page = &mut s.checks.datasheets;
    page.dismissing = None;
    page.selected = None;
    page.unchecked_selected = Some(index);
    reveal(s, &places);
}

fn reveal(s: &mut State, places: &[Places]) {
    let on_board = places.iter().any(|place| place.board.is_some());
    let sheet = places.iter().find_map(|place| place.sheet).filter(|_| s.ui.view == View::Schematic || !on_board);
    if let Some((sheet, _, _)) = sheet {
        s.set_view(View::Schematic);
        s.go_to_sheet(sheet);
    } else if on_board {
        s.set_view(View::Board);
    }
    let ids: std::collections::HashSet<Kiid> = places.iter().flat_map(|place| place.board.map(|(_, id)| id).into_iter().chain(place.sheet.map(|(_, _, id)| id))).collect();
    if !ids.is_empty() {
        s.set_selection(ids);
        s.focus_on_selection();
    }
}

fn dismiss(s: &mut State) {
    let page = &s.checks.datasheets;
    let (Some(id), Some(reason), Some(engine)) = (page.selected, page.dismissing.as_ref().map(|edit| edit.text.trim()), s.engine.as_ref()) else { return };
    if reason.is_empty() {
        return;
    }
    match datasheet_check::dismiss(engine, id, &reason) {
        Ok(()) => {
            s.checks.datasheets.dismissing = None;
            s.checks.datasheets.selected = None;
            s.checks.datasheets.seen = None;
            poll(s, false);
        }
        Err(error) => s.checks.datasheets.problem = Some(error.to_string()),
    }
}

fn allow(s: &mut State) {
    let Some(engine) = s.engine.as_ref() else { return };
    let done = sheets::allow_downloads(&engine.design().dir);
    s.checks.datasheets.forget_downloads();
    reread(s, done.err());
}

fn opened(project: &std::path::Path, name: &str, url: &str) -> Result<Document, String> {
    match sheets::locate(project, name) {
        Some(path) if sheets::starts_as_pdf(&path) => Ok(Document::File(path)),
        Some(_) => Err(format!("{name} is not a PDF, so Kelvin does not open it.")),
        None if sheets::public_address(url) => Ok(Document::Url(url.to_owned())),
        None if url.is_empty() => Err(format!("The datasheet file {name} is not in the project.")),
        None => Err("This finding's datasheet link is not a public web address, so Kelvin does not open it.".to_owned()),
    }
}

fn open_datasheet(s: &mut State, name: &str, url: &str) {
    let Some(engine) = s.engine.as_ref() else { return };
    match opened(&engine.design().dir, name, url) {
        Ok(found) => s.launch_document(found),
        Err(problem) => s.checks.datasheets.problem = Some(problem),
    }
}

fn clear(s: &mut State) {
    let Some(engine) = s.engine.as_ref() else { return };
    let done = sheets::clear(&engine.design().dir);
    reread(s, done.err());
}

fn reread(s: &mut State, failed: Option<datasheet_check::CheckError>) {
    s.checks.datasheets.seen = None;
    poll(s, false);
    if let Some(error) = failed {
        s.checks.datasheets.problem = Some(error.to_string());
    }
}

fn line(c: &Colors, key: &str, words: impl Into<String>, muted: bool) -> El {
    text(words.into()).key(key).font(ty::LABEL).color(if muted { c.ink_muted } else { c.ink }).wrap()
}

fn marks(entry: &Listed) -> Vec<&'static str> {
    [(entry.dismissed, "Dismissed"), (entry.finding.unproven.is_some(), "Not proven"), (entry.out_of_date, "Out of date"), (!entry.unfitted.is_empty(), "Part not fitted")].into_iter().filter_map(|(on, word)| on.then_some(word)).collect()
}

fn finding_row(s: &State, c: &Colors, entry: &Listed) -> El {
    let id = entry.id;
    let selected = s.checks.datasheets.selected == Some(id);
    let severity = if entry.dismissed { Severity::Exclusion } else if entry.finding.unproven.is_some() || entry.out_of_date { Severity::Warning } else { Severity::Error };
    let mut about = vec![if entry.finding.pins.is_empty() { entry.finding.parts.join(", ") } else { entry.finding.pins.join(", ") }];
    about.extend(marks(entry).into_iter().map(str::to_owned));
    let about = about.join(" \u{00b7} ");
    row().key(format!("datasheet-finding-{id}"))
        .px(step::S4)
        .py(step::S2)
        .gap(step::S2)
        .fill(if selected { c.active } else { rune::Color::TRANSPARENT })
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .role("button")
        .label(format!("{}. {about}", entry.finding.claim))
        .focusable(true)
        .on_press(move |s: &mut State| select(s, id))
        .child(el().size(step::S2H, step::S4).center().child(severity_mark(severity, c)))
        .child(
            col().gap(step::HALF).min_w(0.0).grow(1.0).shrink()
                .child(text(&entry.finding.claim).font(ty::LABEL).color(if entry.dismissed { c.ink_muted } else { c.ink }).wrap())
                .child(text(about).font(ty::MICRO).color(c.ink_muted).wrap()),
        )
}

fn actions(s: &State, k: &Kit, entry: &Listed) -> El {
    let button = |words: &str| Button::new(words).variant(ButtonVariant::Neutral).control_size(ControlSize::Regular);
    let mut buttons = row().gap(step::S1);
    if !entry.finding.datasheet.is_empty() {
        let (name, url) = (entry.finding.datasheet.clone(), entry.finding.url.clone());
        buttons = buttons.child(button("Open datasheet").on_press(move |s: &mut State| open_datasheet(s, &name, &url)).build(k).key("datasheet-open"));
    }
    if entry.dismissed {
        return buttons;
    }
    let Some(edit) = s.checks.datasheets.dismissing.as_ref() else {
        return buttons.child(button("Dismiss\u{2026}").on_press(|s: &mut State| s.checks.datasheets.dismissing = Some(TextEdit::new(""))).build(k).key("datasheet-dismiss"));
    };
    let field = TextInput::new(edit)
        .placeholder("Why is this not a problem?")
        .label("Reason for dismissing")
        .width(None)
        .on_edit(|s: &mut State| s.checks.datasheets.dismissing.as_mut().expect("the reason shows while it is in edit"))
        .on_submit(|s: &mut State, _| dismiss(s))
        .on_key(|s: &mut State, ev: &KeyEvent, _| {
            let cancel = ev.key == Key::Escape && s.checks.datasheets.dismissing.is_some();
            if cancel {
                s.checks.datasheets.dismissing = None;
            }
            cancel
        })
        .build(k)
        .key("datasheet-reason")
        .autofocus();
    let keep = Button::new("Dismiss").control_size(ControlSize::Regular).disabled(edit.text.trim().is_empty()).on_press(dismiss).build(k).key("datasheet-reason-keep");
    let cancel = Button::new("Cancel").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press(|s: &mut State| s.checks.datasheets.dismissing = None).build(k).key("datasheet-reason-cancel");
    col().gap(step::S1H).child(buttons).child(field).child(row().gap(step::S1).child(keep).child(cancel))
}

fn detail(s: &State, k: &Kit, c: &Colors, entry: &Listed) -> El {
    let finding = &entry.finding;
    let title = |words: &str| text(words).font(ty::LABEL_STRONG).color(c.ink);
    let section = |name: &str, words: &str| col().gap(step::HALF).child(title(name)).child(line(c, &format!("datasheet-{}", name.to_lowercase()), words, false));
    let mut block = col().key("datasheet-detail").pl(step::S4 + step::S4).pr(step::S4).pt(step::S1).pb(step::S3).gap(step::S2);
    if entry.out_of_date {
        block = block.child(line(c, "datasheet-stale", "The circuit around this changed after the check. Run the check again.", false));
    }
    if let Some(why) = &finding.unproven {
        block = block.child(line(c, "datasheet-unproven", format!("Not proven: {why}."), false));
    }
    block = block.child(section("Why", &finding.why)).child(section("Fix", &finding.fix));
    if !finding.datasheet.is_empty() {
        let place = match finding.page {
            Some(page) => format!("{}, page {page}", finding.datasheet),
            None => finding.datasheet.clone(),
        };
        let mut proof = col().gap(step::S1).child(title("Datasheet")).child(line(c, "datasheet-place", place, true));
        if !finding.quote.is_empty() {
            proof = proof.child(
                row().gap(step::S2)
                    .child(el().w(step::HALF).radius(radius::FULL).fill(c.rule))
                    .child(line(c, "datasheet-quote", format!("\u{201c}{}\u{201d}", finding.quote), false).min_w(0.0).shrink()),
            );
        }
        block = block.child(proof);
    }
    if let Some(reason) = finding.reason.as_ref().filter(|_| entry.dismissed) {
        block = block.child(line(c, "datasheet-reason-given", format!("Dismissed: {reason}"), true));
    }
    block.child(actions(s, k, entry))
}

pub(in crate::shell) fn chat_downloads(s: &State, project: &std::path::Path, reply: &str, failed: fn(&mut State, String)) -> Option<El> {
    let words = reply.to_ascii_lowercase();
    if !["allow downloads", "datasheet", "web search", "internet access"].iter().any(|term| words.contains(term)) || s.checks.datasheets.downloads_allowed(project) {
        return None;
    }
    let project = project.to_owned();
    let button = allow_button(&s.theme.kit, move |s| {
        if let Err(error) = sheets::allow_downloads(&project) {
            failed(s, error.to_string());
        } else {
            s.checks.datasheets.forget_downloads();
        }
    });
    Some(col().gap(step::S1H).min_w(0.0)
        .child(line(&s.theme.c, "chat-downloads", "Allow datasheet downloads and web search for this project? Searches send part numbers to a search engine.", true))
        .child(row().child(button.key("chat-allow-downloads"))))
}

fn allow_button(k: &Kit, allow: impl Fn(&mut State) + 'static) -> El {
    Button::new("Allow downloads").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press(allow).build(k)
}

fn downloads(s: &State, k: &Kit, c: &Colors) -> Option<El> {
    let Kept { sites: asked, downloads_allowed, .. } = &s.checks.datasheets.kept;
    let sites = asked.join(", ");
    if *downloads_allowed {
        let named = match asked.len() {
            0 => return None,
            1..=3 => sites,
            count => format!("{} and {} more sites", asked[..3].join(", "), count - 3),
        };
        return Some(line(c, "datasheet-sites", format!("Datasheets come from {named}."), true));
    }
    let words = if sites.is_empty() {
        "Kelvin downloads no datasheets for this project until you allow it.".to_owned()
    } else {
        format!("The agent wants datasheets from {sites}. Kelvin downloads nothing until you allow it for this project.")
    };
    let words = format!("{words} Allowing it also lets agents search the web, which sends part numbers to a search engine.");
    let button = allow_button(k, allow).key("datasheet-allow");
    Some(col().key("datasheet-downloads").gap(step::S1H).child(line(c, "datasheet-sites", words, true)).child(row().child(button)))
}

fn stored(s: &State, k: &Kit, c: &Colors) -> Option<El> {
    let bytes = s.checks.datasheets.kept.bytes;
    if bytes == 0 {
        return None;
    }
    let words = format!("Datasheets take {} MB here. Git and history skip them.", bytes.div_ceil(1_000_000));
    let button = Button::new("Clear datasheets")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .disabled(s.agent_bar.busy())
        .on_press(clear)
        .build(k)
        .key("datasheet-clear");
    Some(col().key("datasheet-stored").gap(step::S1H).child(line(c, "datasheet-size", words, true)).child(row().child(button)))
}

fn last_turn(s: &State) -> Option<(&Outcome, &str)> {
    let turn = s.agent_bar.history.active.turns.iter().rev().find(|turn| turn.prompt == ASKED)?;
    let ended = turn.outcome == Outcome::Running && !s.agent_bar.busy();
    Some((if ended { &Outcome::Stopped } else { &turn.outcome }, turn.reply.as_str()))
}

fn parts_unchecked(items: &[Unchecked]) -> usize {
    items.iter().flat_map(|item| &item.parts).collect::<std::collections::BTreeSet<_>>().len()
}

fn nothing_found(unchecked: Option<&[Unchecked]>, unread: bool) -> String {
    if unread {
        return "No mistakes were found in what Kelvin could read, so this is not an all-clear.".to_owned();
    }
    match unchecked.map(parts_unchecked) {
        None => "The agent reported no problems. That does not mean the board is correct.".to_owned(),
        Some(0) => "No mistakes were found, and no part was listed as not checked. The check can still miss problems.".to_owned(),
        Some(1) => "No mistakes were found. 1 part was not checked, so this is not an all-clear.".to_owned(),
        Some(parts) => format!("No mistakes were found. {parts} parts were not checked, so this is not an all-clear."),
    }
}

fn run_state(s: &State, c: &Colors) -> Option<El> {
    let unchecked = s.checks.datasheets.unchecked.as_deref();
    let (outcome, _) = last_turn(s).or_else(|| unchecked.map(|_| (&Outcome::Answered, "")))?;
    let count = s.checks.datasheets.listed.iter().filter(|entry| !entry.dismissed).count();
    let words = match outcome {
        Outcome::Running => format!("Checking\u{2026} {count} {} so far.", if count == 1 { "finding" } else { "findings" }),
        Outcome::Stopped => "Stopped. The check is not complete.".to_owned(),
        Outcome::Failed(why) => format!("The check failed: {why}"),
        Outcome::Answered if count == 0 => nothing_found(unchecked, s.checks.datasheets.incomplete.is_some()),
        Outcome::Answered => "The check finished. It can miss problems.".to_owned(),
    };
    Some(col().key("datasheet-run-state").px(step::S4).py(step::S2).role("status").live_region(LiveRegion::Polite).child(line(c, "datasheet-run-words", words, false)))
}

fn unlisted_reply(s: &State, c: &Colors) -> Option<El> {
    let (outcome, reply) = last_turn(s)?;
    let wanted = *outcome == Outcome::Answered && s.checks.datasheets.unchecked.is_none() && !reply.trim().is_empty();
    wanted.then(|| line(c, "datasheet-reply", reply.trim(), true).px(step::S4).py(step::S2))
}

fn footer(s: &State, k: &Kit, c: &Colors) -> El {
    let block = col().key("datasheet-footer").px(step::S3).py(step::S3).gap(step::S2).border_sides([0.5, 0.0, 0.0, 0.0], c.rule).children(downloads(s, k, c)).children(stored(s, k, c));
    let running = last_turn(s).is_some_and(|(outcome, _)| *outcome == Outcome::Running);
    if running {
        let stop = Button::new("Stop").variant(ButtonVariant::Submit).control_size(ControlSize::Regular).on_press(|s: &mut State| s.run(Action::StopAgent)).build(k).key("datasheet-stop");
        return block.child(row().child(stop));
    }
    if s.agent_bar.agent().is_none() {
        let connect = Button::new("Connect\u{2026}").variant(Weight::Primary.variant()).control_size(ControlSize::Regular).on_press(|s: &mut State| s.run(Action::ConnectAgentOutside)).build(k).key("datasheet-connect");
        let look = Button::new("Look again").variant(ButtonVariant::Ghost).control_size(ControlSize::Regular).on_press(|s: &mut State| s.agent_bar.scan()).build(k).key("datasheet-look-again");
        return block.child(line(c, "datasheet-no-agent", "No AI agent is connected, and this check needs one.", false)).child(row().gap(step::S1).child(connect).child(look));
    }
    let why = if s.engine.is_none() {
        Some("Open a project first.")
    } else if s.agent_bar.busy() {
        Some("The agent is busy with something else. Stop it or wait.")
    } else {
        None
    };
    let check = Button::new("Check datasheets")
        .variant(Weight::Primary.variant())
        .control_size(ControlSize::Regular)
        .disabled(why.is_some())
        .help(why.unwrap_or("Ask your agent to compare the chips with their datasheets"))
        .on_press(start)
        .build(k)
        .key("datasheet-run");
    let first_time = last_turn(s).is_none() && s.checks.datasheets.unchecked.is_none() && s.checks.datasheets.listed.is_empty();
    let before = first_time.then(|| line(c, "datasheet-before", "Your AI agent reads the design and its datasheets. It takes a few minutes. In tests it found about 6 in 10 of the mistakes board makers later fixed, so an empty list is not an all-clear.", true));
    block.children(before).child(row().child(check))
}

fn unchecked_rows(s: &State, c: &Colors) -> Option<El> {
    let page = &s.checks.datasheets;
    let items = page.unchecked.as_deref().filter(|items| !items.is_empty())?;
    let open = page.unchecked_open;
    let parts = parts_unchecked(items);
    let head = disclosure(s, "datasheet-unchecked", "Not checked", Some(parts), open, |s| s.checks.datasheets.unchecked_open = !s.checks.datasheets.unchecked_open)
        .role("button")
        .expanded(open)
        .label(format!("Not checked, {parts}"))
        .focusable(true)
        .focus_ring(crate::theme::stroke::RING, 1.0, c.focus_ring);
    let mut block = col().key("datasheet-not-checked").pt(step::S2).child(col().px(step::S2).child(head));
    for (index, item) in items.iter().enumerate().filter(|_| open) {
        let refs = item.parts.join(", ");
        block = block.child(
            col().key(format!("datasheet-unchecked-{index}"))
                .px(step::S4)
                .py(step::S2)
                .gap(step::HALF)
                .fill(if page.unchecked_selected == Some(index) { c.active } else { rune::Color::TRANSPARENT })
                .hover(c.hover)
                .press(c.pressed)
                .cursor(Cursor::Pointer)
                .role("button")
                .label(format!("{refs}. {}", item.why))
                .focusable(true)
                .on_press(move |s: &mut State| select_unchecked(s, index))
                .child(text(refs).font(ty::LABEL).color(c.ink).wrap())
                .child(text(&item.why).font(ty::MICRO).color(c.ink_muted).wrap()),
        );
    }
    Some(block)
}

pub(super) fn page(s: &State, c: &Colors, segments: Option<El>) -> El {
    let k = panel_kit(c);
    let page = &s.checks.datasheets;
    let mut list = col().key("datasheet-list").pb(step::S2);
    for entry in page.listed.iter().filter(|entry| !entry.dismissed).chain(page.listed.iter().filter(|entry| entry.dismissed)) {
        list = list.child(finding_row(s, c, entry));
        if page.selected == Some(entry.id) {
            list = list.child(detail(s, &k, c, entry));
        }
    }
    list = list.children(unchecked_rows(s, c)).children(unlisted_reply(s, c));
    col().key("datasheet-page")
        .grow(1.0)
        .min_h(0.0)
        .child(col().px(step::S3).pt(step::S3).pb(step::S2).children(segments))
        .children(page.problem.clone().map(|why| line(c, "datasheet-problem", why, false).px(step::S4).py(step::S1).role("alert")))
        .children(run_state(s, c))
        .children(page.incomplete.clone().map(|why| line(c, "datasheet-incomplete", why, false).px(step::S4).py(step::S1).role("alert")))
        .child(scrolled(list.shrink().min_h(0.0).grow(1.0)))
        .child(footer(s, &k, c))
}

#[cfg(test)]
#[path = "datasheets_tests.rs"]
mod tests;
