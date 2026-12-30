use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use kelvin_ax::ax::Out;
use kelvin_engine::ax::{AxError, Fault};
use kelvin_engine::core::{Applied, Author, Diff, DocId, Engine, Parked};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::footprint::Footprint;
use serde_json::{Value, json};

use super::super::attach::Pending;
use super::super::attach::owner::Answer;
use super::super::engine_away::{Preview, Returned};
use super::super::model::Proposal;
use super::super::sheets::sheets_holding;
use super::super::{BoardChange, State, View};
use crate::shell::feedback::Kind;

const RESULT_LINES: usize = 4;
const LINE_LIMIT: usize = 72;

pub struct ParkedChange {
    pub parked: Parked,
    pub board: Option<Arc<Board>>,
    pub on_board: Vec<Kiid>,
    pub label: String,
    pub author: Author,
    pub report: Value,
}

pub struct Seen {
    board: Option<Arc<Board>>,
    on_board: Vec<Kiid>,
    lit: HashSet<Kiid>,
    holding: Vec<usize>,
    summary: String,
    ghost: Option<crate::shell::ghost_diff::Ghost>,
}

pub(in crate::shell) fn inspect(engine: &mut Engine, parked: &mut Parked) -> Option<Seen> {
    let board_name = engine.design().board.as_ref().map(|_| engine.design().name(DocId::Board));
    let before = engine.design().board.as_ref().map(|(_, board)| placements(board)).unwrap_or_default();
    let revision = engine.revision();
    let seen = engine
        .inspect_parked(parked, |design, diff| {
            let on_board = |document: &str| board_name.as_deref() == Some(document);
            let touched = diff.added.iter().chain(&diff.modified).chain(&diff.removed).any(|change| on_board(&change.document));
            let board = touched.then(|| design.board_snapshot()).flatten();
            let after = board.as_ref().map(|board| placements(board)).unwrap_or_default();
            let mut lit = HashSet::new();
            let mut pours = HashSet::new();
            let mut unmoved = HashSet::new();
            for change in diff.added.iter().chain(&diff.modified) {
                let Some(id) = Kiid::parse(&change.id) else { continue };
                match change.kind {
                    "footprint" if before.get(&id).is_some_and(|was| after.get(&id) == Some(was)) => {
                        unmoved.insert(id);
                    }
                    "zone" => {
                        pours.insert(id);
                    }
                    _ => {
                        lit.insert(id);
                    }
                }
            }
            if lit.is_empty() {
                lit = pours;
            }
            let on_board: Vec<Kiid> = diff.added.iter().chain(&diff.modified).chain(&diff.removed).filter(|change| on_board(&change.document)).filter_map(|change| Kiid::parse(&change.id)).collect();
            let holding = design.schematic.as_ref().map(|schematic| sheets_holding(schematic, &lit)).unwrap_or_default();
            let ids: HashSet<Kiid> = diff.added.iter().chain(&diff.modified).filter_map(|change| Kiid::parse(&change.id)).collect();
            let after = design.board.as_ref().map(|(_, board)| crate::shell::ghost_diff::pieces(board, &ids)).unwrap_or_default();
            (Seen { board, on_board, lit, holding, summary: counts(diff, &unmoved), ghost: None }, diff.clone(), after)
        })
        .ok()?;
    let (mut seen, diff, after) = seen;
    if let (Some(name), Some((_, board))) = (board_name, engine.design().board.as_ref()) {
        let gone: HashSet<Kiid> = diff.removed.iter().chain(&diff.modified).filter_map(|change| Kiid::parse(&change.id)).collect();
        let before = crate::shell::ghost_diff::pieces(board, &gone);
        seen.ghost = Some(crate::shell::ghost_diff::compose(&diff, &name, &before, &after, revision)).filter(|ghost| !ghost.is_empty());
    }
    Some(seen)
}

pub struct Settled {
    applied: Result<Applied, String>,
    label: String,
    report: Value,
    reply: Option<Answer>,
    named: Option<Out>,
    session: u64,
    author_name: String,
    auto: bool,
}

impl Settled {
    pub(in crate::shell) fn diff(&self) -> Option<&Diff> {
        self.applied.as_ref().ok().map(|applied| &applied.diff)
    }
}

pub enum Change {
    Calls(Vec<kelvin_engine::core::Call>),
    Parked(Box<ParkedChange>),
    File(String, Value),
    Write,
}

fn placement(footprint: &Footprint) -> impl PartialEq + use<> {
    (footprint.pos, footprint.orient.degrees().to_bits(), footprint.layer, footprint.reference().to_string())
}

fn placements(board: &Board) -> HashMap<Kiid, impl PartialEq + use<>> {
    board.footprints.iter().map(|footprint| (footprint.uuid, placement(footprint))).collect()
}

fn noun(kind: &str, count: usize) -> String {
    let one = match kind {
        "segment" | "arc" => "track",
        "gr_line" => "line",
        "gr_text" => "text",
        "gr_rect" => "rectangle",
        "gr_circle" => "circle",
        "gr_poly" => "polygon",
        other => other,
    };
    let mut word = one.replace('_', " ");
    if count != 1 {
        match word.strip_suffix('y') {
            Some(stem) => word = format!("{stem}ies"),
            None if word.ends_with('s') => word.push_str("es"),
            None => word.push('s'),
        }
    }
    format!("{count} {word}")
}

fn counts(diff: &Diff, unmoved: &HashSet<Kiid>) -> String {
    let said: Vec<String> = [("Adds", &diff.added), ("Changes", &diff.modified), ("Removes", &diff.removed)]
        .into_iter()
        .filter_map(|(verb, changes)| {
            let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
            for change in changes {
                if !Kiid::parse(&change.id).is_some_and(|id| unmoved.contains(&id)) {
                    *kinds.entry(change.kind).or_default() += 1;
                }
            }
            let listed: Vec<String> = kinds.into_iter().map(|(kind, count)| noun(kind, count)).collect();
            (!listed.is_empty()).then(|| format!("{verb} {}.", listed.join(", ")))
        })
        .collect();
    said.join(" ")
}

fn short(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(list) if list.is_empty() => "none".to_string(),
        Value::Array(list) => match list.iter().map(|item| item.as_str().or_else(|| item["reference"].as_str())).collect::<Option<Vec<_>>>() {
            Some(names) if !names.is_empty() => names.join(", "),
            _ => format!("{} items", list.len()),
        },
        Value::Object(map) => map.iter().map(|(key, value)| format!("{} {}", key.replace('_', " "), short(value))).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}

pub(super) fn result_lines(report: &Value) -> Vec<String> {
    let mut lines: Vec<String> = match &report["result"] {
        Value::Null => report["logs"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect(),
        Value::Object(map) => map.iter().map(|(key, value)| format!("{}: {}", key.replace('_', " "), short(value))).collect(),
        other => vec![short(other)],
    };
    lines.extend(report["writes"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|path| format!("writes {path}")));
    let more = lines.len().saturating_sub(RESULT_LINES);
    lines.truncate(RESULT_LINES);
    for line in &mut lines {
        if let Some((at, _)) = line.char_indices().nth(LINE_LIMIT) {
            line.truncate(at);
            line.push('\u{2026}');
        }
    }
    if more > 0 {
        lines.push(format!("and {more} more"));
    }
    lines
}

impl State {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::shell) fn propose_parked(&mut self, mut parked: Parked, seen: Option<Seen>, label: String, author: Author, session: u64, reply: Option<Answer>, named: Option<Out>, lines: Vec<String>, report: Value) {
        let seen = match seen {
            Some(seen) => Some(seen),
            None => self.engine.as_mut().and_then(|engine| inspect(engine, &mut parked)),
        };
        let Some(Seen { board, on_board, lit, holding, summary, ghost }) = seen else {
            if let Some(reply) = reply {
                let error = AxError::new(Fault::Refused, Some(&label), "the proposal could not be inspected on the current design", "re-read the design with summary or check and retry");
                let _ = reply.send(Err(named.map_or_else(|| error.cause.clone(), |out| out.error(&error))));
            }
            return;
        };
        self.agents.ghost = ghost;
        self.agents.sheet_ghost = Default::default();
        let sheet = self.sheets.as_ref().and_then(|sheets| sheets.first_of(&holding));
        let name = match &author {
            Author::Agent { name } => name.clone(),
            Author::Human => "a plugin".to_string(),
        };
        self.doc.agent.proposal = Some(Proposal { title: label.clone(), author: name.clone(), summary, commands: lines, files: parked.file_writes() });
        let shows_board = board.is_some();
        let change = Change::Parked(Box::new(ParkedChange { parked, board, on_board: on_board.clone(), label, author, report }));
        let revision = self.engine.as_ref().map_or(0, |engine| engine.revision());
        self.agents.pending = Some(Pending { project: self.project_key(), session, asked: Vec::new(), author: name, revision, change, changed: lit, bounds: None, was: Some(None), named, reply });
        if shows_board {
            if self.ui.view != View::Board {
                self.set_view(View::Board);
            }
            self.rebuild_board(BoardChange::Items(on_board));
        } else {
            self.set_view(View::Schematic);
            if let Some(sheet) = sheet.filter(|&k| self.sheets.as_ref().is_some_and(|s| s.current != k)) {
                self.go_to_sheet(sheet);
            } else {
                self.rebuild_sheet();
            }
        }
    }

    pub(in crate::shell) fn ghost_board(&self) -> Option<Arc<Board>> {
        match &self.agents.pending.as_ref()?.change {
            Change::Parked(change) => change.board.clone(),
            Change::Calls(_) | Change::File(..) | Change::Write => None,
        }
    }

    pub(in crate::shell) fn ghost_lit(&self) -> Option<&HashSet<Kiid>> {
        let pending = self.agents.pending.as_ref()?;
        match &pending.change {
            Change::Parked(change) if change.board.is_some() => Some(&pending.changed),
            _ => None,
        }
    }

    pub(in crate::shell) fn settle_parked(&mut self, change: ParkedChange, reply: Option<Answer>, named: Option<Out>, accept: bool, session: u64) {
        let ParkedChange { parked, on_board, label, author, report, .. } = change;
        if !accept {
            if session == 0 {
                self.settle_preview(false);
            }
            self.agent_bar.finish_task_review(session, self.engine.as_ref().map(|engine| engine.revision()), Some(false));
            let refusal = AxError::new(Fault::Refused, Some(&label), "the user rejected the proposal; nothing changed", "ask the user what to change, or propose something else");
            if let Some(reply) = &reply {
                let _ = reply.send(Err(named.map_or_else(|| refusal.cause.clone(), |out| out.error(&refusal))));
            }
            if !crate::shell::bots::accept::showing(self, session) {
                self.say(Kind::Info, "Proposal rejected", label);
            }
            if on_board.is_empty() {
                self.rebuild_sheet();
            } else {
                self.rebuild_board(BoardChange::Items(on_board));
            }
            return;
        }
        self.commit_parked(parked, label, author, session, false, reply, named, report);
    }

    pub(super) fn commit_parked(&mut self, parked: Parked, label: String, author: Author, session: u64, auto: bool, reply: Option<Answer>, named: Option<Out>, report: Value) {
        let author_name = match &author {
            Author::Agent { name } => name.clone(),
            Author::Human => String::new(),
        };
        if auto {
            self.start_run_step(session);
        } else if let Some(engine) = self.engine.as_mut() {
            engine.set_agent_run(Some(session * 2));
        }
        let untouched = self.engine.as_ref().is_some_and(|engine| !engine.is_current(&parked) && engine.untouched_since(&parked));
        let commit = move |engine: &mut kelvin_engine::core::Engine| {
            let applied = engine.commit_parked(parked, &label, author.clone()).map_err(|cause| if untouched { format!("{cause}; {}", kelvin_ax::attach::UNTOUCHED) } else { cause });
            (applied, label)
        };
        if self.may_go_away() {
            self.send_away(Preview::None, None, move |engine| {
                let (applied, label) = commit(engine);
                Returned::Settled(Box::new(Settled { applied, label, report, reply, named, session, author_name, auto }))
            });
            return;
        }
        let Some(engine) = self.engine.as_mut() else { return };
        let (applied, label) = commit(engine);
        self.settled(Settled { applied, label, report, reply, named, session, author_name, auto });
    }

    pub(in crate::shell) fn settled(&mut self, settled: Settled) {
        let Settled { applied, label, mut report, reply, named, session, author_name, auto } = settled;
        if session == 0 {
            self.settle_preview(applied.is_ok());
        }
        self.agent_bar.finish_task_review(session, None, applied.is_ok().then_some(true));
        let answer = |value: Result<Value, String>| {
            if let Some(reply) = &reply {
                let _ = reply.send(value);
            }
        };
        match applied {
            Ok(applied) => {
                report["applied"] = json!(true);
                report["revision"] = json!(applied.revision);
                answer(Ok(match named {
                    Some(out) => super::agent::text(out.text(&report, &[])),
                    None => report,
                }));
                if reply.is_some() {
                    crate::ledger::record(crate::ledger::Event::Agent { stage: "first_accepted".into() });
                    crate::shell::agentbar::script_applied(self, session);
                }
                let changes = crate::shell::agent::changed(&applied.diff);
                if let Some(shown) = &mut self.doc.agent.session
                    && shown.name == author_name && shown.activity == "Working" && !changes.is_empty()
                {
                    shown.activity.clone_from(&changes);
                }
                if auto {
                    self.record_run_step(session, &author_name, &changes, &applied.diff);
                } else {
                    if !author_name.is_empty() {
                        crate::usage::settled(self, author_name, true);
                    }
                    if !crate::shell::bots::accept::showing(self, session) {
                        self.say(Kind::HiddenEdit { undo: true }, "Proposal accepted", format!("{label}. Undo takes it back."));
                    }
                }
                if reply.is_some() {
                    self.agent_touched(session, &applied.diff);
                }
                self.refresh_after(&applied.diff);
            }
            Err(cause) => {
                answer(Err(cause.clone()));
                self.say(Kind::Refusal { near: None }, "Not applied", cause);
                self.refresh(BoardChange::Whole);
            }
        }
    }

    pub(super) fn drop_stale_proposal(&mut self) -> bool {
        let (Some(engine), Some(Pending { change: Change::Parked(change), .. })) = (&self.engine, &self.agents.pending) else { return false };
        if engine.is_current(&change.parked) {
            return false;
        }
        let untouched = engine.untouched_since(&change.parked);
        let Some(Pending { change: Change::Parked(change), reply, session, .. }) = self.agents.pending.take() else { return false };
        let private = self.agent_bar.reviewing();
        self.agent_bar.finish_task_review(session, None, None);
        self.doc.agent.proposal = None;
        if let Some(reply) = reply {
            let rerun = if untouched { format!("; {}", kelvin_ax::attach::UNTOUCHED) } else { String::new() };
            let _ = reply.send(Err(format!("the user changed the design, so the proposal was dropped; run it again{rerun}")));
        }
        if private {
            self.say(Kind::Info, "The design changed", "Review the task again to see the latest edits.");
        } else {
            self.say(Kind::Info, "Proposal dropped", format!("The design changed. Run {} again.", change.label));
        }
        self.refresh(BoardChange::Whole);
        true
    }
}
