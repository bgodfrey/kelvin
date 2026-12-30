use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use kelvin_engine::core::Engine;
use kelvin_engine::geom::V2;
use kelvin_plugins::preview::{Preview, Severity, Shape as Drawn, Tone};
use kelvin_plugins::{Caller, Failure, Plugin, Progress, Runner, Scope};
use rune::{Color, Cursor, El, LineCap, Shape, canvas, col, el, row, text};
use serde_json::{Map, Value};

use super::super::tools::{self, editor, screen};
use super::super::work::Work;
use super::super::{State, View};
use crate::theme::{Colors, radius, space, text as ty};

const SETTLE: f64 = 0.15;
const GRACE: f64 = 0.2;
const SLICE: Duration = Duration::from_millis(20);
const STACK: usize = 8 << 20;
const PROBLEMS: usize = 4;

#[derive(Default)]
pub struct Looking {
    seen: Option<Inputs>,
    asked: Option<Asked>,
    since: f64,
    pending: bool,
    job: Option<Job>,
    answered: Option<Asked>,
    pub shown: Option<Result<Preview, Failure>>,
    #[cfg(test)]
    asks: u32,
}

#[derive(Clone, Copy, PartialEq)]
struct Inputs {
    project: u64,
    revision: u64,
    fields: u64,
    selection: u64,
}

#[derive(Clone, PartialEq)]
struct Asked {
    project: u64,
    revision: u64,
    fields: u64,
    selection: Vec<String>,
}

struct Job {
    asked: Asked,
    since: f64,
    stop: Stop,
    run: Work<Option<Result<Preview, Failure>>>,
}

struct Stop(Arc<AtomicBool>);

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

impl State {
    pub(super) fn step_preview(&mut self) -> bool {
        if self.native.running() || self.agents.pending.is_some() || tools::any_active(self) || self.edit_tail_pending() {
            return false;
        }
        let Some(inputs) = self.preview_inputs() else { return false };
        self.ask_preview(inputs);
        let now = self.ui.now;
        let Some(looking) = self.native.panel.as_ref().map(|panel| &panel.looking) else { return false };
        if !looking.pending {
            return false;
        }
        if looking.job.is_none() && now - looking.since >= SETTLE {
            self.send_preview();
        }
        if self.take_preview(rune::is_headless()) {
            return true;
        }
        let Some(looking) = self.native.panel.as_mut().map(|panel| &mut panel.looking) else { return false };
        let Looking { job, shown, answered, asked, .. } = looking;
        let outdated = shown.is_some() && answered != asked;
        let late = job.as_ref().is_some_and(|job| now - job.since >= GRACE);
        if outdated && late {
            *shown = None;
            return true;
        }
        if job.is_some() && !outdated {
            return false;
        }
        if let Some(wake) = &self.waker {
            wake();
        }
        true
    }

    fn preview_inputs(&self) -> Option<Inputs> {
        let panel = self.native.panel.as_ref()?;
        let plugin = self.native.plugin(&panel.id)?;
        plugin.preview.as_ref()?;
        if plugin.scope == Scope::Project && !panel.started {
            return None;
        }
        let revision = self.engine.as_ref()?.revision();
        let selection = self.selected.iter().fold(self.selected.len() as u64, |all, id| all.wrapping_add(BuildHasherDefault::<DefaultHasher>::default().hash_one(id)));
        Some(Inputs { project: self.engine_nonce, revision, fields: panel.fingerprint(), selection })
    }

    pub(super) fn settle_preview(&mut self, applied: bool) {
        let Some(inputs) = self.preview_inputs() else { return };
        let Some(panel) = self.native.panel.as_mut().filter(|panel| panel.said.is_some()) else { return };
        if applied {
            panel.looking = Looking { seen: Some(inputs), ..Looking::default() };
        } else {
            panel.said = None;
        }
    }

    fn ask_preview(&mut self, inputs: Inputs) {
        if self.native.panel.as_ref().is_none_or(|panel| panel.looking.seen == Some(inputs)) {
            return;
        }
        let asked = Asked { project: inputs.project, revision: inputs.revision, fields: inputs.fields, selection: self.panel_selection() };
        let now = self.ui.now;
        let Some(panel) = self.native.panel.as_mut() else { return };
        let looking = &mut panel.looking;
        if looking.seen.is_some_and(|last| last.project != inputs.project || last.revision != inputs.revision || last.selection != inputs.selection) {
            panel.said = None;
        }
        looking.seen = Some(inputs);
        #[cfg(test)]
        {
            looking.asks += 1;
        }
        if looking.asked.as_ref() != Some(&asked) {
            looking.asked = Some(asked);
            looking.since = now;
            looking.pending = true;
            looking.job = None;
        }
    }

    fn send_preview(&mut self) {
        let Some(panel) = &self.native.panel else { return };
        let Some(asked) = panel.looking.asked.clone() else { return };
        let Some(plugin) = self.native.plugin(&panel.id).cloned() else { return };
        let values = self.plugin_values(panel);
        let Some(engine) = self.engine.as_ref() else { return };
        let mut aside = engine.aside();
        let stop = Stop(Arc::new(AtomicBool::new(false)));
        let (stopped, waker, selection) = (stop.0.clone(), self.waker.clone(), asked.selection.clone());
        let run = Work::start(std::thread::Builder::new().name("kelvin-preview".into()).stack_size(STACK), waker, move || look(&mut aside, &plugin, &values, &selection, &stopped))
            .expect("the preview thread starts");
        let since = self.ui.now;
        if let Some(panel) = self.native.panel.as_mut() {
            panel.looking.job = Some(Job { asked, since, stop, run });
        }
    }

    fn take_preview(&mut self, wait: bool) -> bool {
        let Some(panel) = self.native.panel.as_mut() else { return false };
        let looking = &mut panel.looking;
        if !looking.job.as_ref().is_some_and(|job| wait || job.run.is_finished()) {
            return false;
        }
        let Job { asked, run, stop: _stop, .. } = looking.job.take().expect("checked above");
        let found = run.join().unwrap_or_else(|_| Some(Err(Failure::new("the preview stopped", &panel.id, "the preview thread panicked", ""))));
        if looking.asked.as_ref() != Some(&asked) {
            return false;
        }
        let Some(found) = found else { return false };
        looking.pending = false;
        looking.answered = Some(asked);
        looking.shown = Some(found);
        true
    }

    pub(super) fn preview_now(&mut self) {
        let Some(inputs) = self.preview_inputs() else { return };
        self.ask_preview(inputs);
        self.send_preview();
        self.take_preview(true);
    }

    fn shown_preview(&self) -> Option<&Preview> {
        if self.agents.pending.is_some() {
            return None;
        }
        self.native.panel.as_ref()?.looking.shown.as_ref()?.as_ref().ok()
    }

    pub(super) fn show_whole_preview(&mut self) {
        let Some([left, top, right, bottom]) = self.shown_preview().and_then(Preview::bounds) else { return };
        let narrow = |value: i64| value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        self.set_view(View::Board);
        self.zoom_to_area(V2::new(narrow(left), narrow(top)), V2::new(narrow(right), narrow(bottom)));
    }
}

fn look(engine: &mut Engine, plugin: &Plugin, values: &Map<String, Value>, selection: &[String], stop: &AtomicBool) -> Option<Result<Preview, Failure>> {
    let mut session = match Runner::new(Caller::User).start_preview(engine, plugin, values, selection) {
        Ok(session) => session,
        Err(failure) => return Some(Err(failure)),
    };
    while session.step(engine, SLICE, true) != Progress::Done {
        if stop.load(Ordering::Relaxed) {
            session.cancel(engine);
            return None;
        }
    }
    let ran = session.finish(engine);
    Some(kelvin_plugins::preview::of(&plugin.manifest.id, &ran))
}

struct Ink {
    line: Color,
    fill: Color,
    width: f32,
}

fn ink(tone: Tone, c: &Colors) -> Ink {
    match tone {
        Tone::Add => Ink { line: c.accent, fill: c.accent.alpha(0.85), width: 1.0 },
        Tone::Halo => Ink { line: c.accent.alpha(0.35), fill: c.accent.alpha(0.08), width: 1.0 },
        Tone::Blocked => Ink { line: c.error, fill: c.error.alpha(0.25), width: 1.25 },
        Tone::Outline => Ink { line: c.accent.alpha(0.55), fill: c.accent.alpha(0.06), width: 1.0 },
        Tone::Cut => Ink { line: c.accent, fill: c.accent.alpha(0.1), width: 1.5 },
        Tone::Tab => Ink { line: c.warning, fill: c.warning.alpha(0.35), width: 1.0 },
        Tone::Drill => Ink { line: c.warning, fill: c.ground, width: 1.0 },
        Tone::Mark => Ink { line: c.guide, fill: c.guide.alpha(0.8), width: 1.25 },
    }
}

pub(in crate::shell) fn overlay(s: &State) -> Vec<El> {
    if s.ui.view != View::Board {
        return Vec::new();
    }
    let Some(preview) = s.shown_preview() else { return Vec::new() };
    let c = &s.theme.c;
    let place = |[x, y]: [i64; 2]| {
        let narrow = |value: i64| value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        screen(s, editor(s).mirror(s, V2::new(narrow(x), narrow(y))))
    };
    let mut shape = Shape::new();
    let mut labels = Vec::new();
    for drawn in &preview.shapes {
        match drawn {
            Drawn::Circle { at, radius, tone, fill } => {
                let [centre_x, centre_y] = place(*at);
                let [edge_x, edge_y] = place([at[0] + radius, at[1]]);
                let reach = (edge_x - centre_x).hypot(edge_y - centre_y).max(1.0);
                let sides = (reach as usize).clamp(8, 48);
                let ring: Vec<[f32; 2]> = (0..sides)
                    .map(|side| {
                        let angle = side as f32 / sides as f32 * std::f32::consts::TAU;
                        [centre_x + reach * angle.cos(), centre_y + reach * angle.sin()]
                    })
                    .collect();
                let ink = ink(*tone, c);
                if *fill {
                    shape = shape.fill(ring.clone(), ink.fill);
                }
                shape = shape.stroke_with(ring, true, ink.width, LineCap::Round, ink.line);
            }
            Drawn::Path { points, tone, closed, fill, width } => {
                let line: Vec<[f32; 2]> = points.iter().map(|&point| place(point)).collect();
                let ink = ink(*tone, c);
                if *fill {
                    shape = shape.fill(line.clone(), ink.fill);
                }
                let thick = points.first().map_or(0.0, |&[x, y]| {
                    let (a, b) = (place([x, y]), place([x + width, y]));
                    (b[0] - a[0]).hypot(b[1] - a[1])
                });
                shape = shape.stroke_with(line, *closed, thick.max(ink.width), LineCap::Round, ink.line);
            }
            Drawn::Label { at, text: words, tone } => {
                let [x, y] = place(*at);
                let ink = ink(*tone, c);
                labels.push(
                    row()
                        .key(format!("preview-label{}", labels.len()))
                        .pin(Some(x - 20.0), Some(y - 9.0), None, None)
                        .w(40.0)
                        .h(18.0)
                        .justify_center()
                        .items_center()
                        .radius(radius::TIP)
                        .fill(c.panel.alpha(0.85))
                        .child(text(words).font(ty::FIGURE).color(ink.line.alpha(1.0))),
                );
            }
        }
    }
    let mut layers = vec![canvas(shape).key("plugin-preview").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))];
    layers.push(el().key("plugin-preview-labels").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).children(labels));
    layers
}

fn line(words: String, ink: Color, font: rune::TextStyle) -> El {
    row().child(text(words).font(font).color(ink).wrap().grow(1.0).min_w(0.0))
}

pub(super) fn block(s: &State, c: &Colors) -> Option<El> {
    let panel = s.native.panel.as_ref()?;
    s.native.plugin(&panel.id)?.preview.as_ref()?;
    if s.agents.pending.is_some() {
        return None;
    }
    let block = col().key("plugin-preview-block").px(12.0).py(8.0).gap(4.0).border_sides([0.5, 0.0, 0.0, 0.0], c.rule);
    let preview = match &panel.looking.shown {
        None => return Some(block.child(line("Reading the board…".into(), c.ink_muted, ty::LABEL))),
        Some(Err(failure)) => {
            return Some(block.role("alert").child(line("No preview".into(), c.error, ty::LABEL_STRONG)).child(line(failure.cause.split("\n  at line:").next().unwrap_or_default().to_string(), c.ink, ty::LABEL)));
        }
        Some(Ok(preview)) => preview,
    };
    let facts = preview.facts.iter().enumerate().map(|(index, fact)| line(fact.clone(), if index == 0 { c.ink } else { c.ink_muted }, ty::LABEL));
    let problems = preview.problems.iter().take(PROBLEMS).map(|problem| {
        let (mark, ink) = if problem.level == Severity::Error { ("Fails", c.error) } else { ("Check", c.warning) };
        row()
            .gap(8.0)
            .items_start()
            .child(text(mark).font(ty::LABEL_STRONG).color(ink).w(34.0))
            .child(text(&problem.text).font(ty::LABEL).color(c.ink).wrap().grow(1.0).min_w(0.0))
    });
    let more = preview.problems.len().saturating_sub(PROBLEMS);
    let show = (!preview.shapes.is_empty()).then(|| {
        row().pt(4.0).child(
            row()
                .key("plugin-preview-show")
                .h(space::ROW_H)
                .px(space::ROW_PAD)
                .items_center()
                .radius(radius::ROW)
                .cursor(Cursor::Pointer)
                .hover(c.hover)
                .press(c.pressed)
                .focusable(true)
                .role("button")
                .on_press(|s: &mut State| s.show_whole_preview())
                .child(text("Show all on the board").font(ty::LABEL).color(c.accent)),
        )
    });
    Some(block.children(facts).children(problems).children((more > 0).then(|| line(format!("and {more} more"), c.ink_muted, ty::LABEL))).children(show))
}

#[cfg(test)]
#[path = "preview_tests.rs"]
mod tests;
