use crate::shell::chrome::Cut;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use kelvin_engine::background_jobs::BackgroundJob;
use kelvin_engine::library::search::SearchHit;
use kelvin_engine::parts::{
    Fetcher, ImportOptions, ImportReport, PartData, PartError, PartLibrary, PartNumber, Prepared, SearchResult, commit_import, prepare_import, search,
};
use rune::{Cursor, El, col, el, icon, row, text};
use rune_kit::glyphs;

use super::chooser::{self, Chooser};
use super::palette::{Group, Hit, Target};
use super::{State, icons};
use crate::theme::{Colors, motion, radius, space, text as ty};

const RESULTS: usize = 5;
const SHORTEST_SEARCH: usize = 3;

#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    Import(PartNumber),
    Search(String),
}

#[derive(Default)]
pub enum Online {
    #[default]
    Hidden,
    Shown {
        filter: String,
        stage: Stage,
    },
}

pub enum Stage {
    Offered(Request),
    Waiting(Request),
    Found(SearchResult),
    Failed(Request, String),
    Imported(String),
}

pub struct PartsJob {
    reply: Receiver<Reply>,
    job: Arc<BackgroundJob>,
}

pub enum Reply {
    Searched(Request, Result<SearchResult, PartError>),
    Fetched(Request, Result<Box<Prepared>, PartError>),
}

impl Online {
    fn stage(&self) -> Option<&Stage> {
        match self {
            Online::Hidden => None,
            Online::Shown { stage, .. } => Some(stage),
        }
    }

    pub fn rows(&self) -> usize {
        match self.stage() {
            None | Some(Stage::Imported(_)) => 0,
            Some(Stage::Found(result)) => result.parts.len().clamp(1, RESULTS),
            Some(_) => 1,
        }
    }
}

pub fn action(chooser: &Chooser) -> Option<(&'static str, bool)> {
    let at = selected(chooser)?;
    Some(match chooser.online.stage()? {
        Stage::Offered(Request::Search(_)) => ("Search", true),
        Stage::Offered(Request::Import(_)) => ("Import", true),
        Stage::Waiting(Request::Search(_)) => ("Search", false),
        Stage::Waiting(Request::Import(_)) => ("Import", false),
        Stage::Found(found) => ("Import", at < found.parts.len()),
        Stage::Failed(..) => ("Try again", true),
        Stage::Imported(_) => return None,
    })
}

fn is_the_part(hit: &SearchHit, number: &PartNumber) -> bool {
    hit.keywords.split_whitespace().chain(hit.description.split_whitespace()).any(|word| word == number.as_str())
}

fn request_for(chooser: &Chooser) -> Option<Request> {
    if chooser.searching() || chooser.blocks.is_some() || chooser.unfold.is_some() || chooser.power {
        return None;
    }
    let filter = chooser.filter.text.trim();
    match PartNumber::parse(filter) {
        Ok(number) if filter.len() > 2 => (!chooser.hits.iter().any(|hit| is_the_part(hit, &number))).then_some(Request::Import(number)),
        _ => (filter.chars().count() >= SHORTEST_SEARCH).then(|| Request::Search(filter.to_owned())),
    }
}

pub fn selected(chooser: &Chooser) -> Option<usize> {
    if matches!(chooser.online.stage(), Some(Stage::Offered(_))) && !chooser.explicit_selection() {
        return None;
    }
    chooser.cursor.checked_sub(chooser.hits.len()).filter(|&at| at < chooser.online.rows())
}

pub fn follow_filter(s: &mut State) {
    let Some(chooser) = s.chooser.as_mut() else { return };
    let filter = chooser.filter.text.trim().to_owned();
    let request = request_for(chooser);
    let kept = matches!(&chooser.online, Online::Shown { filter: asked, stage } if *asked == filter && (!matches!(stage, Stage::Offered(_)) || request.is_some()));
    if !kept {
        chooser.online = match request {
            Some(request) => Online::Shown { filter, stage: Stage::Offered(request) },
            None => Online::Hidden,
        };
        drop_job(s);
    }
    let Some(chooser) = s.chooser.as_mut() else { return };
    if matches!(chooser.online.stage(), Some(Stage::Waiting(_) | Stage::Failed(..) | Stage::Found(_))) {
        chooser.cursor = chooser.hits.len();
    }
}

pub fn drop_job(s: &mut State) {
    if let Some(running) = s.parts_job.take() {
        s.background_jobs.remove(&running.job);
    }
}

pub fn cancel(s: &mut State) -> bool {
    let Some(Online::Shown { stage, .. }) = s.chooser.as_mut().map(|chooser| &mut chooser.online) else { return false };
    let Stage::Waiting(request) = stage else { return false };
    *stage = Stage::Offered(request.clone());
    drop_job(s);
    true
}

pub fn activate(s: &mut State, at: usize) {
    let Some(chooser) = s.chooser.as_mut() else { return };
    chooser.highlight(chooser.hits.len() + at);
    let request = match chooser.online.stage() {
        Some(Stage::Offered(request) | Stage::Failed(request, _)) => request.clone(),
        Some(Stage::Found(result)) => match result.parts.get(at).and_then(|part| PartNumber::parse(&part.number).ok()) {
            Some(number) => Request::Import(number),
            None => return,
        },
        _ => return,
    };
    start(s, request);
}

fn project_library(s: &State) -> Result<PartLibrary, String> {
    let engine = s.engine.as_ref().ok_or("Open a project first.")?;
    if engine.parts_library_has_unsaved_edits() {
        return Err("The kelvin-parts library has unsaved edits. Save it in the symbol editor, then import again.".to_owned());
    }
    PartLibrary::open(&engine.design().dir).map_err(|error| error.to_string())
}

fn set_stage(s: &mut State, stage: Stage) {
    let Some(chooser) = s.chooser.as_mut() else { return };
    if let Online::Shown { stage: shown, .. } = &mut chooser.online {
        *shown = stage;
        chooser.cursor = chooser.hits.len();
    }
}

fn work(fetcher: &Fetcher, request: Request) -> Reply {
    match &request {
        Request::Import(number) => {
            let prepared = prepare_import(fetcher, number).map(Box::new);
            Reply::Fetched(request, prepared)
        }
        Request::Search(query) => {
            let found = search(fetcher, query, RESULTS);
            Reply::Searched(request, found)
        }
    }
}

fn start(s: &mut State, request: Request) {
    if matches!(request, Request::Import(_))
        && let Err(message) = project_library(s)
    {
        set_stage(s, Stage::Failed(request, message));
        return;
    }
    drop_job(s);
    set_stage(s, Stage::Waiting(request.clone()));
    let fetcher = Fetcher::for_user();
    let Some(waker) = s.waker.clone() else {
        let reply = work(&fetcher, request);
        apply(s, reply);
        return;
    };
    let job = s.background_jobs.create(&match &request {
        Request::Import(number) => format!("Importing {number}"),
        Request::Search(_) => "Searching LCSC".to_owned(),
    });
    let (send, reply) = channel();
    std::thread::Builder::new()
        .name("kelvin-parts".into())
        .spawn(move || {
            if send.send(work(&fetcher, request)).is_ok() {
                waker();
            }
        })
        .expect("the part fetch thread starts");
    s.parts_job = Some(PartsJob { reply, job });
}

impl State {
    pub(super) fn take_part(&mut self) -> bool {
        let Some(running) = &self.parts_job else { return false };
        let received = if rune::is_headless() { running.reply.recv().map_err(|_| TryRecvError::Disconnected) } else { running.reply.try_recv() };
        if matches!(received, Err(TryRecvError::Empty)) {
            return false;
        }
        drop_job(self);
        let wanted = self.chooser.as_ref().is_some_and(|chooser| matches!(chooser.online.stage(), Some(Stage::Waiting(_))));
        if let Ok(reply) = received
            && wanted
        {
            apply(self, reply);
        }
        true
    }
}

fn apply(s: &mut State, reply: Reply) {
    match reply {
        Reply::Searched(_, Ok(found)) => set_stage(s, Stage::Found(found)),
        Reply::Searched(request, Err(error)) | Reply::Fetched(request, Err(error)) => set_stage(s, Stage::Failed(request, sentence(&error.to_string()))),
        Reply::Fetched(request, Ok(prepared)) => {
            let written = project_library(s).and_then(|library| commit_import(&library, *prepared, ImportOptions::default()).map_err(|error| error.to_string()));
            match written {
                Ok(report) => show_imported(s, &report),
                Err(message) => set_stage(s, Stage::Failed(request, sentence(&message))),
            }
        }
    }
}

fn sentence(message: &str) -> String {
    let mut letters = message.chars();
    let first: String = letters.next().map(|first| first.to_uppercase().collect()).unwrap_or_default();
    format!("{first}{}.", letters.as_str().trim_end_matches('.'))
}

fn show_imported(s: &mut State, report: &ImportReport) {
    let Some(engine) = s.engine.as_mut() else { return };
    engine.reread_parts_library();
    let Some(chooser) = s.chooser.as_mut() else { return };
    let wanted = if chooser.footprints { report.footprint_id.clone() } else { report.symbol_id.clone() };
    chooser.online = Online::Hidden;
    chooser::search_again(s);
    if !s.chooser.as_ref().is_some_and(|chooser| chooser.hits.iter().any(|hit| hit.lib_id == wanted)) {
        let name = wanted.split_once(':').map_or(wanted.as_str(), |(_, name)| name).to_owned();
        if let Some(chooser) = s.chooser.as_mut() {
            chooser.filter = rune::TextEdit::new(&name);
        }
        chooser::search_again(s);
    }
    let mut summary = format!("Imported {} as {} into the project library kelvin-parts.", report.number, report.mpn);
    if let Some(found) = &report.supply {
        summary.push_str(&format!(" {} on {}.", supply(found.stock, found.price), found.read_on));
    }
    if report.verification.clean() {
        summary.push_str(&format!(" Part check passed: {} pins, {} pads.", report.verification.pins, report.verification.pads));
    } else {
        summary.push_str(" The part check reports problems; open it in the editors before use.");
    }
    for note in &report.notes {
        summary.push_str(&format!(" {}", sentence(note)));
    }
    if let Some(chooser) = s.chooser.as_mut() {
        chooser.online = Online::Shown { filter: chooser.filter.text.trim().to_owned(), stage: Stage::Imported(summary) };
    }
    chooser::select(s, &wanted);
}

fn grouped(value: u64) -> String {
    let digits = value.to_string();
    let parts: Vec<&str> = digits.as_bytes().rchunks(3).rev().map(|group| std::str::from_utf8(group).unwrap_or_default()).collect();
    parts.join(",")
}

fn supply(stock: u64, price: Option<f64>) -> String {
    let price = price.map(|price| format!(", ${price}")).unwrap_or_default();
    format!("{} in stock{price}", grouped(stock))
}

fn line(s: &State, chooser: &Chooser, at: usize) -> El {
    let c = &s.theme.c;
    let lit = selected(chooser) == Some(at);
    row()
        .key(format!("chooser-online-{at}"))
        .min_h(space::ROW_H)
        .px(space::ROW_PAD)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .motion(motion::FAST)
        .cursor(Cursor::Pointer)
        .role("button")
        .fill(if lit { c.accent_wash } else { rune::Color::TRANSPARENT })
        .on_press(move |s: &mut State| activate(s, at))
}

fn words(value: String, color: rune::Color) -> El {
    el().grow(1.0).min_w(0.0).child(Cut::Middle.text(value).font(ty::LABEL).color(color))
}

fn offer(c: &Colors, base: El, label: String, hint: &str) -> El {
    base.label(label.clone())
        .child(icon(&icons::PACKAGE, 14.0).color(c.ink_muted))
        .child(el().grow(1.0).min_w(0.0).child(Cut::Middle.text(label).font(ty::LABEL_STRONG).color(c.ink)))
        .child(text(hint).font(ty::LABEL).color(c.ink_muted))
}

fn result_line(c: &Colors, base: El, part: &PartData) -> El {
    let stock = format!("{} in stock", grouped(part.stock));
    let name = row().items_center().gap(8.0)
        .child(words(part.mpn.clone(), c.ink))
        .child(text(part.number.clone()).font(ty::FIGURE).color(c.ink_muted));
    let details = row().items_center().gap(8.0)
        .child(words(part.package.clone(), c.ink_muted))
        .child(text(stock.clone()).font(ty::FIGURE).color(if part.stock == 0 { c.warning } else { c.ink_muted }));
    base.label(format!("Import {} {}, {}, {stock}", part.number, part.mpn, part.package))
        .py(4.0).child(col().min_w(0.0).grow(1.0).child(name).child(details))
}

pub fn section(s: &State, chooser: &Chooser) -> Option<El> {
    let c = &s.theme.c;
    let stage = chooser.online.stage()?;
    let hint = if selected(chooser) == Some(0) { "Enter" } else if chooser.hits.is_empty() { "↓" } else { "" };
    let rows: Vec<El> = match stage {
        Stage::Offered(Request::Import(number)) => vec![offer(c, line(s, chooser, 0), format!("Import {number} from LCSC"), hint)],
        Stage::Offered(Request::Search(query)) => vec![offer(c, line(s, chooser, 0), format!("Search LCSC for \u{201c}{query}\u{201d}"), hint)],
        Stage::Waiting(Request::Import(number)) => vec![offer(c, line(s, chooser, 0), format!("Importing {number} from LCSC\u{2026}"), "Esc cancels")],
        Stage::Waiting(Request::Search(_)) => vec![offer(c, line(s, chooser, 0), "Searching LCSC\u{2026}".to_owned(), "Esc cancels")],
        Stage::Found(found) if found.parts.is_empty() => vec![col().key("chooser-online-none").px(space::ROW_PAD).child(text("No LCSC match. Try the manufacturer part number.").font(ty::LABEL).color(c.ink_muted).wrap())],
        Stage::Found(found) => found.parts.iter().take(RESULTS).enumerate().map(|(at, part)| result_line(c, line(s, chooser, at), part)).collect(),
        Stage::Failed(_, message) => vec![
            line(s, chooser, 0)
                .label(format!("Try again. {message}"))
                .py(6.0)
                .items_start()
                .child(icon(&glyphs::CIRCLE_X, 14.0).color(c.error))
                .child(col().grow(1.0).min_w(0.0).child(text(message).font(ty::LABEL).color(c.ink).wrap())),
        ],
        Stage::Imported(summary) => vec![
            row()
                .key("chooser-online-imported")
                .min_h(space::ROW_H)
                .px(space::ROW_PAD)
                .py(6.0)
                .gap(8.0)
                .items_start()
                .role("status")
                .label(summary)
                .child(icon(&icons::CHECKS, 14.0).color(c.accent))
                .child(col().grow(1.0).min_w(0.0).child(text(summary).font(ty::LABEL).color(c.ink_muted).wrap())),
        ],
    };
    let heading = match stage {
        Stage::Found(found) if !found.parts.is_empty() => {
            let shown = found.parts.len().min(RESULTS);
            let mut title = "LCSC parts".to_owned();
            if found.total > shown as u64 {
                title.push_str(&format!(", {shown} of {}", grouped(found.total)));
            }
            if found.stale {
                title.push_str(", from an old cached reply");
            }
            Some(row().h(space::ROW_H).px(space::ROW_PAD).items_center().child(text(title).font(ty::LABEL_STRONG).color(c.ink_muted)))
        }
        _ => None,
    };
    let divider = (!chooser.hits.is_empty()).then(|| el().h(0.5).w_full().fill(c.rule));
    Some(col().key("chooser-online").gap(2.0).pt(4.0).children(divider).children(heading).children(rows))
}

pub fn preview(s: &State, chooser: &Chooser, width: f32, height: f32) -> Option<El> {
    let c = &s.theme.c;
    let at = selected(chooser)?;
    let stage = chooser.online.stage()?;
    let part = match stage {
        Stage::Found(found) => found.parts.get(at),
        _ => None,
    };
    let note = match stage {
        Stage::Found(_) if part.is_some() => "Not checked yet. Import the part to check its pads and see its symbol, footprint and 3D model.",
        Stage::Failed(..) => "Nothing was written to the project.",
        _ => "An import adds the symbol, footprint and 3D model to the project library kelvin-parts.",
    };
    let well = col().key("chooser-online-well").w(width).h(height).px(24.0).radius(radius::ROW).fill(c.well).justify_center().child(text(note).font(ty::LABEL).color(c.ink_muted).wrap());
    let fact = |label: &'static str, value: String| col().gap(1.0).child(text(label).font(ty::LABEL).color(c.ink_muted)).child(text(value).font(ty::LABEL).color(c.ink).wrap());
    let mut details = col().key("chooser-online-detail").gap(8.0).w(width).child(well);
    if let Some(part) = part {
        details = details.child(col().gap(1.0).child(text(part.mpn.clone()).font(ty::LABEL_STRONG).color(c.ink).wrap()).child(text(format!("{} · {}", part.number, part.package)).font(ty::LABEL).color(c.ink_muted).wrap()));
        for (label, value) in [("Manufacturer", part.manufacturer.clone()), ("Description", part.description.clone())] {
            if !value.is_empty() {
                details = details.child(fact(label, value));
            }
        }
        details = details.child(fact("Supply", format!("{}, {} part", supply(part.stock, part.price), if part.basic { "basic" } else { "extended" })));
    }
    Some(details)
}

pub fn palette_group(s: &State, prefix: Option<char>, query: &str) -> Option<Group> {
    if s.doc.components.iter().any(|component| component.reference.eq_ignore_ascii_case(query)) {
        return None;
    }
    let number = PartNumber::parse(query).ok().filter(|_| prefix.is_none() && query.len() > 2 && s.tour.is_none() && s.engine.is_some())?;
    let label = format!("Add {number} from LCSC");
    let hit = Hit { target: Target::Lcsc(number.to_string()), label, matched: Vec::new(), meta: String::new(), score: 0, disabled: None };
    Some(Group { title: "Parts".to_owned(), hits: vec![hit] })
}

pub fn from_palette(s: &mut State, number: &str) {
    if s.ui.view == super::View::Board {
        chooser::open_footprints(s);
    } else {
        s.set_view(super::View::Schematic);
        chooser::open(s, false);
    }
    if let Some(chooser) = s.chooser.as_mut() {
        chooser.filter = rune::TextEdit::new(number);
    }
    chooser::search_again(s);
    if matches!(s.chooser.as_ref().and_then(|chooser| chooser.online.stage()), Some(Stage::Offered(Request::Import(_)))) {
        activate(s, 0);
    }
}

pub fn palette_scene(s: &mut State) {
    s.ui.palette_open = true;
    s.ui.query = rune::TextEdit::new("C900001");
}

pub fn waiting_scene(s: &mut State) {
    scene(s, "C25804", false, false);
    let number = PartNumber::parse("C25804").expect("the scene number is valid");
    set_stage(s, Stage::Waiting(Request::Import(number)));
}

pub fn scene(s: &mut State, text: &str, footprints: bool, run: bool) {
    if footprints {
        s.set_view(super::View::Board);
        chooser::open_footprints(s);
    } else {
        s.set_view(super::View::Schematic);
        chooser::open(s, false);
    }
    if let Some(chooser) = s.chooser.as_mut() {
        chooser.filter = rune::TextEdit::new(text);
    }
    chooser::search_again(s);
    if run {
        activate(s, 0);
        while s.parts_job.is_some() {
            s.take_part();
        }
    }
}
