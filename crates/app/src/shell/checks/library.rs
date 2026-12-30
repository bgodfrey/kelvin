use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use kelvin_engine::core::library_repair::{LibraryFault, LibrarySource, MappingPreview, MappingReceipt};
use kelvin_engine::library::LibraryKind;
use kelvin_engine::pcb::drc::code::DrcCode;
use kelvin_engine::sch::erc::item::ErcCode;
use rune::{El, FileDialogOptions, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit};

use super::run::{Checker, Row};
use super::super::feedback::Kind;
use super::super::model::{Severity, Violation};
use super::super::State;
use crate::theme::{Colors, step, text as ty};

const NAMES_SHOWN: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Change {
    Apply,
    Restore,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CauseKey {
    source: LibrarySource,
    fault: LibraryFault,
    severity: Severity,
    nickname: String,
}

pub struct Cause {
    key: CauseKey,
    pub ids: Vec<u32>,
    items: Vec<String>,
}

struct Pending {
    checker: Checker,
    change: Change,
    nickname: String,
    before: Vec<String>,
}

#[derive(Default)]
pub struct LibraryRepair {
    pub causes: Vec<Cause>,
    selected: Option<CauseKey>,
    expanded: bool,
    local: Option<PathBuf>,
    preview: Option<MappingPreview>,
    receipts: Vec<MappingReceipt>,
    pending: Option<Pending>,
    summary: Option<(Checker, String)>,
}

impl LibraryRepair {
    pub fn selected(&self) -> Option<usize> {
        self.selected.as_ref().and_then(|key| self.causes.iter().position(|cause| cause.key == *key))
    }

    pub fn expanded(&self, index: usize) -> bool {
        self.expanded && self.selected() == Some(index)
    }

    pub fn rechecking(&self) -> bool {
        self.pending.is_some()
    }

    pub fn reviewing(&self) -> bool {
        self.preview.is_some()
    }

    pub fn cancel_preview(&mut self) -> bool {
        self.preview.take().is_some()
    }

    pub fn deselect(&mut self) {
        self.selected = None;
        self.local = None;
        self.expanded = false;
        self.preview = None;
    }

    pub fn title(&self, index: usize) -> String {
        let key = &self.causes[index].key;
        let state = match key.fault {
            LibraryFault::Missing => "Missing",
            LibraryFault::Unreadable => "Unreadable",
            LibraryFault::Disabled => "Disabled",
        };
        let kind = key.source.kind().name();
        match key.severity {
            Severity::Exclusion => format!("{state} {kind} libraries, excluded"),
            Severity::Error => format!("{state} {kind} libraries, errors"),
            Severity::Warning => format!("{state} {kind} libraries"),
        }
    }

    pub fn nickname(&self, index: usize) -> &str {
        &self.causes[index].key.nickname
    }

    pub fn expanded_item(&self, id: u32) -> Option<&str> {
        if !self.expanded {
            return None;
        }
        let cause = &self.causes[self.selected()?];
        cause.ids.iter().position(|&link| link == id).map(|at| cause.items[at].as_str())
    }

    pub fn severity(&self, index: usize) -> Severity {
        self.causes[index].key.severity
    }

    pub fn rows(&self, ids: &[u32], violations: &[Violation]) -> Vec<Row> {
        if self.causes.is_empty() {
            return super::run::grouped(ids, violations);
        }
        let mut rows = Vec::new();
        let mut remaining: HashSet<u32> = ids.iter().copied().collect();
        let mut heading = None;
        let selected = self.selected().filter(|_| self.expanded);
        for (index, cause) in self.causes.iter().enumerate() {
            if !cause.ids.first().is_some_and(|id| remaining.contains(id)) {
                continue;
            }
            let group = (cause.key.source, cause.key.fault, cause.key.severity);
            let at = match heading {
                Some((previous, at)) if previous == group => at,
                _ => {
                    let at = rows.len();
                    rows.push(Row::CauseHeading { first: index, count: 0 });
                    heading = Some((group, at));
                    at
                }
            };
            if let Row::CauseHeading { count, .. } = &mut rows[at] {
                *count += cause.ids.len() as u32;
            }
            rows.push(Row::Cause(index));
            for &id in &cause.ids {
                remaining.remove(&id);
                if selected == Some(index) {
                    rows.push(Row::Marker(id));
                }
            }
        }
        if !remaining.is_empty() {
            let rest: Vec<_> = ids.iter().copied().filter(|id| remaining.contains(id)).collect();
            rows.extend(super::run::grouped(&rest, violations));
        }
        rows
    }
}

fn link_of(s: &State, v: &Violation) -> Option<LibrarySource> {
    let index = s.checks.index_of(s.checks.shown, v.id)?;
    match s.checks.shown {
        Checker::Electrical => match s.checks.erc.as_ref()?.markers.markers.get(index)?.code {
            ErcCode::FootprintLinkIssues => Some(LibrarySource::FootprintField),
            ErcCode::LibSymbolIssues => Some(LibrarySource::SymbolId),
            _ => None,
        },
        Checker::Design => (s.checks.drc.as_ref()?.markers.markers.get(index)?.code == DrcCode::LibFootprintIssues).then_some(LibrarySource::BoardFootprint),
    }
}

pub(super) fn collect(s: &State, violations: &[Violation]) -> Vec<Cause> {
    let Some(engine) = s.engine.as_ref() else { return Vec::new() };
    let mut found: Vec<(&Violation, LibrarySource)> = violations.iter().filter(|v| !v.ids.is_empty()).filter_map(|v| Some((v, link_of(s, v)?))).collect();
    found.sort_by(|(a, _), (b, _)| {
        kelvin_engine::sch::lib_symbol::str_num_cmp(a.items.first().map_or("", String::as_str), b.items.first().map_or("", String::as_str))
    });
    let links: Vec<_> = found.iter().map(|(v, source)| (*source, v.ids[0])).collect();
    let mut causes: Vec<Cause> = Vec::new();
    for ((v, source), used) in found.iter().zip(engine.library_uses(&links)) {
        let Some(used) = used else { continue };
        let key = CauseKey { source: *source, fault: used.fault, severity: v.severity, nickname: used.nickname };
        match causes.iter_mut().find(|cause| cause.key == key) {
            Some(cause) => {
                cause.ids.push(v.id);
                cause.items.push(used.item);
            }
            None => causes.push(Cause { key, ids: vec![v.id], items: vec![used.item] }),
        }
    }
    let group = |cause: &Cause| (cause.key.source, cause.key.fault, cause.key.severity as u8);
    causes.sort_by(|a, b| group(a).cmp(&group(b)).then(b.ids.len().cmp(&a.ids.len())).then_with(|| a.key.nickname.cmp(&b.key.nickname)));
    causes
}

fn choose(s: &mut State, index: usize) {
    let Some(cause) = s.checks.library.causes.get(index) else { return };
    let key = &cause.key;
    if s.checks.library.selected.as_ref() == Some(key) {
        return;
    }
    let local = s.engine.as_ref().and_then(|engine| engine.local_library(key.source.kind(), &key.nickname, &cause.items));
    s.checks.library.selected = Some(key.clone());
    s.checks.library.local = local;
    s.checks.library.expanded = false;
    s.checks.library.preview = None;
}

pub(super) fn library_only(s: &State) -> bool {
    !s.doc.violations.is_empty() && s.checks.library.causes.iter().map(|cause| cause.ids.len()).sum::<usize>() == s.doc.violations.len()
}

pub(super) fn compact(s: &State) -> bool {
    only_causes(&s.checks.rows)
}

pub(super) fn only_causes(rows: &[Row]) -> bool {
    !rows.is_empty() && rows.iter().all(|row| matches!(row, Row::CauseHeading { .. } | Row::Cause(_)))
}

pub(super) fn select_first(s: &mut State) {
    if s.ui.selected_violation.is_none() && s.checks.library.selected().is_none() && compact(s)
        && let Some(index) = s.checks.rows.iter().find_map(|row| if let Row::Cause(i) = row { Some(*i) } else { None })
    {
        choose(s, index);
    }
}

pub(super) fn select(s: &mut State, index: usize) {
    choose(s, index);
    s.ui.selected_violation = None;
    s.checks.picked.clear();
    s.update_check_rows();
}

pub(super) fn expand(s: &mut State, open: bool) {
    s.checks.library.expanded = open;
    s.update_check_rows();
}

pub(super) fn reveal(s: &mut State, id: u32) {
    let Some(index) = s.checks.library.causes.iter().position(|cause| cause.ids.contains(&id)) else { return };
    if !s.checks.library.expanded(index) {
        choose(s, index);
        expand(s, true);
    }
}

fn show_preview(s: &mut State, tx: &mut Tx, location: PathBuf) {
    let Some(index) = s.checks.library.selected() else { return };
    let cause = &s.checks.library.causes[index];
    let Some(engine) = s.engine.as_ref() else { return };
    match engine.preview_library_mapping(cause.key.source.kind(), &cause.key.nickname, &location, &cause.items) {
        Ok(preview) => {
            if s.checks.library.expanded(index) {
                expand(s, false);
            }
            s.checks.library.preview = Some(preview);
            tx.focus_when_shown("checks-library-cancel", tx.by_keys());
        }
        Err(error) => s.say_refusal("Library not mapped", "preview_library_mapping", &error),
    }
}

pub(super) fn review(s: &mut State, tx: &mut Tx) {
    if s.checks_out_of_date() || s.checks.running.is_some() {
        return s.say(Kind::Refusal { near: None }, "Run the check again", "The design changed since these findings.");
    }
    if s.checks.library.selected.as_ref().is_none_or(|key| key.fault == LibraryFault::Disabled) {
        return;
    }
    match s.checks.library.local.clone() {
        Some(location) => show_preview(s, tx, location),
        None => locate(s, tx),
    }
}

fn locate(s: &mut State, tx: &mut Tx) {
    let Some(index) = s.checks.library.selected() else { return };
    let key = s.checks.library.causes[index].key.clone();
    let kind = key.source.kind();
    let Some(engine) = s.engine.as_ref() else { return };
    let stamp = engine.stamp();
    let directory = Some(engine.design().dir.clone());
    let options = FileDialogOptions { title: format!("Locate {} library", kind.name()), directory, ..FileDialogOptions::default() };
    let chosen = move |s: &mut State, result: rune::FileDialogResult, tx: &mut Tx| match result {
        Ok(Some(path)) if s.engine.as_ref().is_some_and(|engine| engine.stamp() == stamp)
            && s.checks.library.selected.as_ref() == Some(&key) && s.checks.running.is_none() && !s.checks_out_of_date() => show_preview(s, tx, path),
        Ok(Some(_)) => s.say(Kind::Info, "Selection changed", "Select the library again to review its links."),
        Ok(None) => {}
        Err(_) => s.say(Kind::Refusal { near: None }, "Can\u{2019}t open the file picker", "Close other dialogs, then try again."),
    };
    match kind {
        LibraryKind::Footprint => tx.open_folder(options, chosen),
        LibraryKind::Symbol => tx.open_file(options.filter("Symbol libraries", &["kicad_sym"]), chosen),
    }
}

fn finding_keys(s: &State, checker: Checker) -> Vec<String> {
    match checker {
        Checker::Electrical => s.checks.erc.iter().flat_map(|f| &f.markers.markers).map(|m| m.node.key.clone()).collect(),
        Checker::Design => s.checks.drc.iter().flat_map(|f| &f.markers.markers).map(|m| m.node.key.clone()).collect(),
    }
}

fn library_write(s: &mut State, change: Change) -> Result<String, String> {
    let engine = s.engine.as_mut().ok_or("No project is open.")?;
    match change {
        Change::Apply => {
            let preview = s.checks.library.preview.as_ref().ok_or("Review the links again.")?;
            let receipt = engine.apply_library_mapping(preview).map_err(|error| error.to_string())?;
            let nickname = receipt.nickname.clone();
            s.checks.library.receipts.push(receipt);
            Ok(nickname)
        }
        Change::Restore => {
            let receipt = s.checks.library.receipts.last().ok_or("There is no mapping to restore.")?;
            engine.restore_library_mapping(receipt).map_err(|error| error.to_string())?;
            let nickname = receipt.nickname.clone();
            s.checks.library.receipts.pop();
            Ok(nickname)
        }
    }
}

pub(super) fn commit(s: &mut State, change: Change) {
    if s.refused_view_only("Library table unchanged") || s.checks.running.is_some() {
        return;
    }
    if change == Change::Apply && s.checks_out_of_date() {
        return s.say(Kind::Refusal { near: None }, "Run the check again", "The design changed since these findings.");
    }
    let checker = s.checks.shown;
    let before = finding_keys(s, checker);
    match library_write(s, change) {
        Ok(nickname) => {
            s.checks.library.deselect();
            s.checks.library.summary = None;
            s.checks.after_edit.forget();
            s.checks.library.pending = Some(Pending { checker, change, nickname, before });
            match checker {
                Checker::Electrical => s.run_erc(),
                Checker::Design => s.run_drc(),
            }
            if s.checks.running.is_none() {
                checked(s, checker, false);
            }
        }
        Err(error) => s.say(Kind::Refusal { near: None }, "Library table not changed", error),
    }
}

pub(super) fn checked(s: &mut State, checker: Checker, complete: bool) {
    let Some(pending) = s.checks.library.pending.take_if(|pending| pending.checker == checker) else { return };
    let done = match pending.change {
        Change::Apply => format!("Mapped {}.", pending.nickname),
        Change::Restore => format!("Restored the {} mapping.", pending.nickname),
    };
    if !complete {
        s.checks.library.summary = Some((checker, format!("{done} Run {} again to see what changed.", checker.short())));
        return;
    }
    let mut left: HashMap<String, usize> = HashMap::new();
    for key in pending.before {
        *left.entry(key).or_default() += 1;
    }
    let (mut remaining, mut new) = (0, 0);
    for key in finding_keys(s, checker) {
        match left.get_mut(&key).filter(|count| **count > 0) {
            Some(count) => {
                *count -= 1;
                remaining += 1;
            }
            None => new += 1,
        }
    }
    let resolved: usize = left.values().sum();
    let other = match checker {
        Checker::Electrical => s.checks.drc.is_some().then_some("DRC"),
        Checker::Design => s.checks.erc.is_some().then_some("ERC"),
    };
    let other = other.map_or_else(String::new, |name| format!("\nRun {name} again to update it."));
    s.checks.library.summary = Some((checker, format!("{done}\n{resolved} resolved · {remaining} remaining · {new} new{other}")));
}

fn button(k: &Kit, key: &str, label: impl Into<String>, variant: ButtonVariant, press: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    Button::new(label.into()).variant(variant).control_size(ControlSize::Regular).on_press_tx(press).build(k).key(key)
}

pub(super) fn summary(s: &State, k: &Kit, c: &Colors) -> Option<El> {
    let (checker, words) = s.checks.library.summary.as_ref()?;
    if *checker != s.checks.shown || s.checks.library.reviewing() {
        return None;
    }
    let restore = s.checks.library.receipts.last().map(|entry| row().child(button(k, "checks-library-restore", format!("Restore {}", entry.nickname), ButtonVariant::Ghost, |s, _| commit(s, Change::Restore)).disabled(s.view_only())));
    Some(
        col().key("checks-library-summary")
            .px(step::S4)
            .py(step::S1)
            .gap(step::S1)
            .role("status")
            .child(text(words.clone()).font(ty::LABEL).color(c.ink).wrap())
            .children(restore),
    )
}

fn links(source: LibrarySource, count: usize) -> String {
    let what = match source.kind() {
        LibraryKind::Footprint => "footprint",
        LibraryKind::Symbol => "symbol",
    };
    format!("{count} {what} {}", if count == 1 { "link" } else { "links" })
}

fn line(c: &Colors, words: impl Into<String>) -> El {
    text(words.into()).font(ty::LABEL).color(c.ink_muted).wrap()
}

fn preview_block(s: &State, cause: &Cause, preview: &MappingPreview, c: &Colors) -> Vec<El> {
    let file = preview.table.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let action = if preview.previous_uri.is_some() { format!("Replace path in {file}") } else { format!("Add to {file}") };
    let fixed = cause.items.iter().filter(|item| preview.resolved.contains(item)).count();
    let missing = (!preview.unresolved.is_empty()).then(|| {
        let more = preview.unresolved.len().saturating_sub(NAMES_SHOWN);
        let more = if more > 0 { format!(" and {more} more") } else { String::new() };
        line(c, format!("Not in this library: {}{more}", preview.unresolved[..preview.unresolved.len().min(NAMES_SHOWN)].join(", ")))
    });
    let mut out = vec![text(action).font(ty::LABEL_STRONG).color(c.ink).wrap()];
    if let Some(old) = &preview.previous_uri {
        out.push(text(format!("Current  {old}")).font(ty::MONO).color(c.ink).wrap_anywhere());
    }
    let path = preview.uri.replace('/', "/\u{200b}");
    out.extend([
        text(path).font(ty::MONO).color(c.ink).wrap_anywhere().label(preview.uri.clone()),
        text(format!("Resolves {fixed} of {}.", links(cause.key.source, cause.ids.len()))).font(ty::LABEL).color(c.ink).wrap(),
    ]);
    out.extend(missing);
    out.push(line(c, if s.view_only() { "Choose Edit to update the project table." } else { "Only this project\u{2019}s table changes." }));
    out
}

pub(super) fn detail(s: &State, index: usize, k: &Kit, c: &Colors) -> (El, Option<El>) {
    let repair = &s.checks.library;
    let cause = &repair.causes[index];
    let mut block = col().key("checks-library-cause")
        .gap(step::S2)
        .child(text(cause.key.nickname.clone()).font(ty::BODY_STRONG).color(c.ink).wrap_anywhere());
    let actions = row().px(step::S4).pb(step::S3).gap(step::S1).flex_wrap();
    if let Some(preview) = repair.preview.as_ref() {
        let apply = button(k, "checks-library-apply", "Apply to project", ButtonVariant::Submit, |s, _| commit(s, Change::Apply)).disabled(s.view_only());
        let cancel = button(k, "checks-library-cancel", "Cancel", ButtonVariant::Ghost, super::list::back);
        let details = block.children(preview_block(s, cause, preview, c));
        return (details, Some(actions.child(apply).child(cancel)));
    }
    let open = repair.expanded(index);
    let count = links(cause.key.source, cause.ids.len());
    let toggle = button(k, "checks-library-links", format!("{} {count}", if open { "Hide" } else { "Show" }), ButtonVariant::Ghost, move |s, _| expand(s, !open));
    block = block.child(row().child(toggle));
    if cause.key.fault == LibraryFault::Disabled {
        return (block.child(line(c, "This library is turned off. Turn it on in the library tables.")), None);
    }
    let found = repair.local.is_some();
    block = block.child(line(c, if found { "Found a local library with matching parts." } else { "No match in this project or your configured libraries." }));
    let primary = if found {
        button(k, "checks-library-review", format!("Review {} {}", cause.ids.len(), if cause.ids.len() == 1 { "link" } else { "links" }), ButtonVariant::Submit, review)
    } else {
        button(k, "checks-library-locate", "Locate library", ButtonVariant::Submit, review)
    };
    let another = found.then(|| button(k, "checks-library-other", "Locate library", ButtonVariant::Ghost, locate));
    (block, Some(actions.child(primary).children(another)))
}
