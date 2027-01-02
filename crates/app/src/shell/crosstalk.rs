use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use kelvin_engine::pcb::crosstalk::{Crosstalk, Drive, SignalTrace, between};
use kelvin_engine::pcb::track::BoardTrack;
use rune::{El, LineCap, Shape, TextEdit, Tx, canvas, col, el, row, text};
use rune_kit::TextInput;

use super::chrome::{self, Weight};
use super::feedback::Kind;
use super::model::Units;
use super::net_name::display_net;
use super::xray::rounded;
use super::{State, View, parts, tools};
use crate::theme::{Colors, kit, motion, space, step, stroke, text as ty};

const MOST_SELECTED: usize = 400;
const FIELD_W: f32 = 112.0;
const OPEN_H: f32 = 600.0;
const CLOSED_H: f32 = 44.0;

type Found = Result<Arc<Crosstalk>, String>;
struct Reading {
    same_way: bool,
    trace: SignalTrace,
}

type Heard = Option<Result<Arc<Reading>, String>>;

type Input = (&'static str, &'static str, &'static str, fn(&mut Drive) -> &mut f64);

const INPUTS: [Input; 6] = [
    ("Voltage step", "V", "How far the switching trace moves.", |drive| &mut drive.volts),
    ("Rise time", "ns", "The 10 to 90 % time of its edge, from the driver's datasheet.", |drive| &mut drive.rise_ns),
    ("Driver", "\u{3a9}", "The output resistance that drives the switching trace.", |drive| &mut drive.driver_ohm),
    ("Quiet driver", "\u{3a9}", "The resistance that holds the quiet trace, such as a sensor's output.", |drive| &mut drive.victim_ohm),
    ("Load", "Ω", "The input resistance at each receiver, including parallel termination.", |drive| &mut drive.load_ohm),
    ("Input", "pF", "The input capacitance of the chip that each trace feeds.", |drive| &mut drive.load_pf),
];

#[derive(Default)]
pub struct CrosstalkState {
    open: bool,
    pair: Option<[i32; 2]>,
    swapped: bool,
    drive: Drive,
    fields: BTreeMap<&'static str, TextEdit>,
    found: Option<Found>,
    noise: Heard,
    baseline: Option<(Drive, Arc<Reading>)>,
    job: Option<Receiver<(Found, Heard)>>,
    seen: Option<u64>,
}

impl State {
    fn two_traces(&self) -> Option<[i32; 2]> {
        if self.ui.view != View::Board || !(2..=MOST_SELECTED).contains(&self.selected.len()) {
            return None;
        }
        let board = self.board()?;
        let nets: std::collections::HashMap<_, _> = board.tracks.iter().filter_map(|track| match track {
            BoardTrack::Track(track) if track.net > 0 && self.selected.contains(&track.uuid) => Some((track.uuid, track.net)),
            _ => None,
        }).collect();
        if nets.len() != self.selected.len() {
            return None;
        }
        let first = *nets.get(self.selection_order.first()?)?;
        let mut others = nets.values().copied().filter(|net| *net != first);
        let second = others.next()?;
        others.all(|net| net == second).then_some([first, second])
    }

    pub(super) fn crosstalk_refresh(&mut self) {
        let pair = self.two_traces();
        let seen = self.engine.as_ref().filter(|_| !self.rebuilding_board()).map(|engine| engine.revision());
        let state = &mut self.crosstalk;
        if pair == state.pair && seen == state.seen {
            return;
        }
        state.baseline = None;
        if pair != state.pair {
            (state.swapped, state.found, state.noise) = (false, None, None);
        }
        (state.pair, state.seen) = (pair, seen);
        self.crosstalk_estimate(None);
    }

    fn crosstalk_estimate(&mut self, known: Option<Arc<Crosstalk>>) {
        self.crosstalk.job = None;
        self.crosstalk.noise = None;
        if known.is_none() {
            self.crosstalk.found = None;
        }
        let Some(pair) = self.crosstalk.pair.filter(|_| self.crosstalk.open) else { return };
        let Some(board) = self.pcb.as_ref().map(|pcb| pcb.board().clone()) else { return };
        let [aggressor, victim] = if self.crosstalk.swapped { [pair[1], pair[0]] } else { pair };
        let (drive, waker) = (self.crosstalk.drive, self.waker.clone());
        let fixed = self.crosstalk.baseline.as_ref().map(|(_, baseline)| baseline.same_way);
        let (send, receive) = channel();
        kelvin_engine::threads::run_on_thread_or_here("kelvin-crosstalk", move || {
            let found = known.map_or_else(|| between(&board, aggressor, victim).map(Arc::new), Ok);
            let noise = found.as_ref().ok().map(|found| {
                let same_way = match fixed {
                    Some(held) => held,
                    None => found.noise(&drive)?.same_way,
                };
                let trace = found.signal_trace(&drive, same_way)?;
                Ok(Arc::new(Reading { same_way, trace }))
            });
            let _ = send.send((found, noise));
            if let Some(waker) = waker {
                waker();
            }
        });
        self.crosstalk.job = Some(receive);
    }

    pub(super) fn poll_crosstalk(&mut self) -> bool {
        if !self.crosstalk.open {
            return false;
        }
        let seen = self.engine.as_ref().map(|engine| engine.revision());
        if seen.is_some() && seen != self.crosstalk.seen && !tools::gesture_active(self) && !self.rebuilding_board() {
            self.crosstalk_refresh();
        }
        let answer = match self.crosstalk.job.as_ref().map(Receiver::try_recv) {
            None | Some(Err(TryRecvError::Empty)) => return false,
            Some(Ok(answer)) => answer,
            Some(Err(TryRecvError::Disconnected)) => (Err("the solver stopped without an answer".into()), None),
        };
        self.crosstalk.job = None;
        (self.crosstalk.found, self.crosstalk.noise) = (Some(answer.0), answer.1);
        true
    }

    fn crosstalk_drive(&mut self) {
        let mut drive = Drive::default();
        for (name, _, _, value) in INPUTS {
            let typed = self.crosstalk.fields.get(name).map(|field| field.text.trim()).filter(|text| !text.is_empty());
            if let Some(typed) = typed {
                match typed.replace(',', ".").parse() {
                    Ok(number) => *value(&mut drive) = number,
                    Err(_) => {
                        (self.crosstalk.job, self.crosstalk.noise) = (None, Some(Err(format!("{name} takes a number"))));
                        return;
                    }
                }
            }
        }
        self.crosstalk.drive = drive;
        let known = self.crosstalk.found.as_ref().and_then(|found| found.as_ref().ok().cloned());
        self.crosstalk_estimate(known);
    }

    pub(super) fn show_crosstalk(&mut self) {
        if self.two_traces().is_none() {
            self.say(Kind::Info, "Select one track on each of two nets", "Click the trace that switches, then Shift-click the quiet one.");
            return;
        }
        self.show_inspector();
        self.crosstalk.open = true;
        self.crosstalk_refresh();
        if self.crosstalk.job.is_none() {
            self.crosstalk_estimate(None);
        }
    }

    fn save_crosstalk_model(&mut self, tx: &mut Tx) {
        let (Some(Ok(found)), Some(board)) = (&self.crosstalk.found, self.board()) else { return };
        let model = found.subcircuit(board, &self.crosstalk.drive);
        let options = rune::FileDialogOptions {
            title: "Save SPICE Model".into(),
            directory: self.engine.as_ref().map(|engine| engine.design().dir.clone()),
            file_name: Some("crosstalk.lib".into()),
            ..rune::FileDialogOptions::default()
        }
        .filter("SPICE models", &["lib"]);
        tx.save_file(options, move |s: &mut State, result, _| {
            let Ok(Some(path)) = result else { return };
            match std::fs::write(&path, &model) {
                Ok(()) => s.say(Kind::Info, "Saved the SPICE model", path.display().to_string()),
                Err(_) => s.say(Kind::SaveFailed, "The SPICE model was not saved", format!("Kelvin cannot write {}. Try another folder.", path.display())),
            }
        });
    }
}

fn figure(label: &str, shown: String, c: &Colors) -> El {
    parts::field_row(text(label).font(ty::LABEL).color(c.ink_muted), text(shown).font(ty::FIGURE).color(c.ink), false).justify_between().min_h(space::FIELD_H)
}

fn field(s: &State, (name, unit, help, value): Input, c: &Colors) -> El {
    let empty = TextEdit::default();
    let edit = s.crosstalk.fields.get(name).unwrap_or(&empty);
    let input = TextInput::new(edit)
        .width(Some(FIELD_W))
        .height(space::FIELD_H)
        .label(format!("{name} in {unit}"))
        .placeholder(value(&mut Drive::default()).to_string())
        .text_style(ty::FIGURE)
        .trailing(text(unit).font(ty::LABEL).color(c.ink_muted))
        .on_edit(move |s: &mut State| s.crosstalk.fields.entry(name).or_default())
        .on_change(|s: &mut State, _| s.crosstalk_drive())
        .build(&kit(c))
        .key(format!("crosstalk-{name}"));
    parts::field_row(text(name).font(ty::LABEL).color(c.ink_muted).help(help), input, false).justify_between().min_h(space::ROW_H)
}

fn muted(said: &str, c: &Colors) -> El {
    text(said).font(ty::LABEL).color(c.ink_muted).wrap()
}

fn volts(volts: f64) -> String {
    let millivolts = volts.abs() * 1e3;
    if millivolts >= 1e3 { format!("{} V", rounded(millivolts / 1e3, 2)) } else { format!("{} mV", rounded(millivolts, if millivolts >= 10.0 { 0 } else { 1 })) }
}

fn length(mm: f64, units: Units) -> String {
    let (value, places) = match units {
        Units::Mm => (mm, 2),
        Units::Mil => (mm / 0.0254, 1),
        Units::Inch => (mm / 25.4, 3),
    };
    format!("{} {}", rounded(value, places), units.short_name())
}

fn waveform(trace: &SignalTrace, baseline: Option<&SignalTrace>, c: &Colors) -> El {
    let traces = baseline.into_iter().chain([trace]);
    let end = traces.clone().filter_map(|t| t.samples.last()).map(|row| row[0]).fold(0.0, f64::max);
    let (low, high) = traces.clone().flat_map(|t| &t.samples).flat_map(|row| &row[2..])
        .fold((0.0_f64, 1e-9_f64), |(low, high), &v| (low.min(v), high.max(v)));
    let y = |v: f64| 3.0 + (68.0 * (high - v) / (high - low)) as f32;
    let mut shape = Shape::new().line([0.0, y(0.0)], [196.0, y(0.0)], 1.0, LineCap::Round, c.ink_muted.alpha(0.4));
    for series in traces {
        let saved = !std::ptr::eq(series, trace);
        for (index, color) in [(2, c.accent), (3, c.ink_muted), (4, c.error)] {
            let mut points = Vec::new();
            for window in series.samples.chunks(series.samples.len().div_ceil(392)) {
                let mut low = &window[0];
                let mut high = low;
                for row in window {
                    if row[index] < low[index] { low = row; }
                    if row[index] > high[index] { high = row; }
                }
                if low[0] > high[0] { std::mem::swap(&mut low, &mut high); }
                points.push([(196.0 * low[0] / end) as f32, y(low[index])]);
                if low[0] != high[0] {
                    points.push([(196.0 * high[0] / end) as f32, y(high[index])]);
                }
            }
            shape = shape.stroke(points, if saved { 1.0 } else { 1.5 }, if saved { color.alpha(0.35) } else { color });
        }
    }
    let legend = row().gap(step::S2)
        .child(text("Receiver").font(ty::LABEL).color(c.accent))
        .child(text("Reflected").font(ty::LABEL).color(c.ink_muted))
        .child(text("Quiet").font(ty::LABEL).color(c.error));
    col().child(legend).child(canvas(shape).size(196.0, 74.0).role("img")
        .label("Receiver voltage, reflected wave at the source and quiet input voltage"))
        .child(muted(&format!("0 to {} ns · {} Ω reference", rounded(end, 2), rounded(trace.reference_ohm, 1)), c))
}

fn estimate(s: &State, c: &Colors) -> Vec<El> {
    let state = &s.crosstalk;
    let (Some(found), Some(board)) = (&state.found, s.board()) else { return vec![muted("Estimating\u{2026}", c)] };
    let found = match found {
        Ok(found) => found,
        Err(why) => return vec![muted(&format!("No estimate: {why}."), c)],
    };
    let name = |net: i32| display_net(board.net_name(net).trim_start_matches('/'));
    let (aggressor, victim) = (name(found.aggressor), name(found.victim));
    let totals = found.totals();
    let mut out = Vec::new();
    match &state.noise {
        Some(Ok(reading)) => {
            let trace = &reading.trace;
            out.push(text(format!("{aggressor} puts about {} on {victim}", volts(trace.quiet_peak_v))).font(ty::BODY_STRONG).color(c.ink).wrap());
            out.push(muted(&format!("{} % of the step, at the input that {victim} feeds.", rounded(100.0 * trace.quiet_peak_v.abs() / state.drive.volts, 1)), c));
        }
        Some(Err(why)) => out.push(text(format!("{why}.")).font(ty::LABEL).color(c.error).wrap().role("alert")),
        None => out.push(muted("Updating waveforms…", c)),
    }
    if let Some(Ok(reading)) = &state.noise {
        let trace = &reading.trace;
        let baseline = state.baseline.as_ref().map(|(_, r)| &r.trace);
        out.push(waveform(trace, baseline, c));
        let pair = |field: fn(&SignalTrace) -> f64| {
            let shown = |t: &SignalTrace| format!("{}{}", if field(t) < 0.0 { "−" } else { "" }, volts(field(t)));
            baseline.map_or_else(|| shown(trace), |before| format!("{} / {}", shown(before), shown(trace)))
        };
        if let Some((drive, _)) = &state.baseline {
            out.push(muted(&format!("Faint ({} Ω) / current ({} Ω)", rounded(drive.load_ohm, 2), rounded(state.drive.load_ohm, 2)), c));
        }
        out.push(figure("Receiver peak", pair(|t| t.receiver_peak_v), c));
        out.push(figure("Reflected", pair(|t| t.reflected_peak_v), c));
        out.push(figure("Quiet input", pair(|t| t.quiet_peak_v), c));
        let label = if baseline.is_some() { "Clear comparison" } else { "Keep for comparison" };
        out.push(chrome::button(&s.theme.kit, "crosstalk-baseline", label, Weight::Secondary)
            .help("Keep these waveforms and the receiver direction while changing the load or driver")
            .on_press(|s: &mut State| {
                let state = &mut s.crosstalk;
                if state.baseline.take().is_some() {
                    let known = state.found.as_ref().and_then(|found| found.as_ref().ok().cloned());
                    s.crosstalk_estimate(known);
                } else if let Some(Ok(reading)) = &state.noise {
                    state.baseline = Some((state.drive, reading.clone()));
                }
            }));
    }
    out.push(figure("Side by side", length(totals.length_mm, s.doc.cursor.units), c));
    out.push(figure("Closest gap", length(totals.least_gap_mm, s.doc.cursor.units), c));
    out.push(figure("Coupling", format!("{} pF, {} nH", rounded(totals.mutual_picofarad, 2), rounded(totals.mutual_nanohenry, 2)), c));
    out.push(muted("Grey values are guesses. Type the ones from your datasheets.", c).pt(step::S1));
    out.extend(INPUTS.map(|input| field(s, input, c)));
    out.extend(found.notes().iter().map(|note| {
        let mut letters = note.chars();
        let sentence: String = letters.next().into_iter().flat_map(char::to_uppercase).chain(letters).collect();
        muted(&format!("{sentence}."), c)
    }));
    if matches!(state.noise, Some(Ok(_))) {
        out.push(row().pt(step::S1).child(chrome::button(&s.theme.kit, "crosstalk-save", "Save SPICE Model\u{2026}", Weight::Secondary).help("Save the coupled traces as a subcircuit for ngspice").on_press_tx(|s: &mut State, tx| s.save_crosstalk_model(tx))));
    }
    out
}

pub(super) fn height(s: &State) -> f32 {
    match s.crosstalk.pair {
        Some(_) if s.crosstalk.open => OPEN_H,
        Some(_) => CLOSED_H,
        None => 0.0,
    }
}

pub(super) fn section(s: &State) -> Option<El> {
    s.crosstalk.pair?;
    let c = &s.theme.c;
    let frame = col().key("crosstalk").w_full().px(space::ROW_PAD).pb(step::S3).gap(step::S1);
    if !s.crosstalk.open {
        let ask = chrome::button(&s.theme.kit, "crosstalk-open", "Estimate Crosstalk", Weight::Secondary).help("Estimate the noise that one trace puts on the other");
        return Some(frame.child(ask.on_press(|s: &mut State| s.show_crosstalk())));
    }
    let close = chrome::icon_button(c, "crosstalk-close".into(), &rune_kit::glyphs::CLOSE, space::FIELD_H, false).label("Close Crosstalk").help("Close Crosstalk").on_press(|s: &mut State| s.crosstalk.open = false);
    let swap = chrome::button(&s.theme.kit, "crosstalk-swap", "Swap", Weight::Secondary).help("Estimate the noise in the other direction").on_press(|s: &mut State| {
        s.crosstalk.baseline = None;
        s.crosstalk.swapped = !s.crosstalk.swapped;
        s.crosstalk_estimate(None);
    });
    let head = row().items_center().gap(step::S1).child(parts::section_heading(c, "Crosstalk")).child(el().grow(1.0)).child(swap).child(close);
    Some(frame.child(head).children(estimate(s, c)))
}

pub(super) fn overlay(s: &State) -> Option<El> {
    if !s.crosstalk.open || s.ui.view != View::Board || s.crosstalk.pair.is_none() {
        return None;
    }
    let Some(Ok(found)) = &s.crosstalk.found else { return None };
    let c = &s.theme.c;
    let place = |at| tools::screen(s, tools::board::mirror(s, at));
    let shape = found.sections.iter().fold(Shape::new(), |shape, section| {
        let ([a, b], [d, e]) = (section.aggressor.map(place), section.victim.map(place));
        shape.fill(vec![a, b, e, d], c.accent.alpha(0.22)).line(a, b, stroke::RING, LineCap::Round, c.accent).line(d, e, stroke::RING, LineCap::Round, c.accent)
    });
    Some(canvas(shape).key("crosstalk-sections").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).transition(motion::at_once()))
}

pub fn scene(s: &mut State) {
    s.set_view(View::Board);
    let picked = s.board().and_then(|board| {
        let tracks: Vec<_> = board.tracks.iter().filter_map(|track| match track {
            BoardTrack::Track(track) if track.net > 0 => Some(track),
            _ => None,
        }).collect();
        let mut nets: Vec<i32> = tracks.iter().map(|track| track.net).collect();
        nets.sort_unstable();
        nets.dedup();
        let pairs = nets.iter().flat_map(|a| nets.iter().filter(move |b| *b > a).map(move |b| [*a, *b]));
        let best = pairs.filter_map(|[a, b]| Some((between(board, a, b).ok()?.totals().mutual_picofarad, [a, b]))).max_by(|a, b| a.0.total_cmp(&b.0))?;
        Some(best.1.map(|net| tracks.iter().find(|track| track.net == net).expect("the net has a track").uuid))
    });
    let Some(picked) = picked else { return };
    s.set_selection([picked[0]].into());
    s.set_selection(picked.into());
    s.show_crosstalk();
    if let Some((found, noise)) = s.crosstalk.job.take().and_then(|job| job.recv().ok()) {
        (s.crosstalk.found, s.crosstalk.noise) = (Some(found), noise);
    }
    s.zoom_to_selection(false);
}
