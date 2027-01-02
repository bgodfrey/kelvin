// Port of KiCad 10.0.8 eeschema/sim/simulator_frame_base.cpp: the simulator frame in Kelvin's look.

use std::borrow::Cow;

use rune::{Cursor, Drag, El, GrowthSpec, Key, KeyEvent, Phase, ScrollSpec, Tx, WheelEvent, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, SegmentedControl, TextInput, glyphs};

use super::{analysis, analysis_view, failure, guide, readout};
use crate::shell::keymap::Action;
use super::tuner::{ESeries, TunerField};
use super::plot::{self, Look, plot, trace_color};
use kelvin_engine::sim::spice_value::{PFX_NONE, SpiceValue, SpiceValueFormat};

use super::{Bottom, NOT_FOUND, Panel, Run, Simulator, TITLE, Trace, Tuner, default_cursor_format, format, format_slot, sim};
use crate::shell::{List, State, chrome, dialog_shell, icons, parts};
use crate::shell::chrome::Cut;
use crate::theme::{Colors, motion, radius, space, text as ty};

const WIDTH: f32 = 1180.0;
const HEIGHT: f32 = 720.0;
const TOOLBAR_H: f32 = 52.0;
const SIDE_W: f32 = 240.0;
pub const DOCK_W: f32 = 520.0;
const MIN_PLOT_H: f32 = 164.0;
const STACK_BELOW: f32 = 840.0;
const TABS_H: f32 = 28.0;
const STRIP_H: f32 = 32.0;
const POINT_H: f32 = ROW_H - 4.0;
const BOTTOM_H: f32 = 170.0;
const OUTPUT_SHARE: f32 = 0.32;
const VIEW_H: f32 = 32.0;
const EXPORT_H: f32 = 28.0;
const ROW_H: f32 = 24.0;

const LIBRARY_HINT: &str = if cfg!(windows) {
    "Path of the ngspice library, such as C:/Spice64/bin/ngspice.dll"
} else if cfg!(target_os = "macos") {
    "Path of the ngspice library, such as /opt/homebrew/lib/libngspice.dylib"
} else {
    "Path of the ngspice library, such as /usr/lib/x86_64-linux-gnu/libngspice.so.0"
};

fn bottom_lines(s: &State) -> &[String] {
    let Some(simulator) = s.simulator.as_ref() else { return &[] };
    let Some(run) = simulator.run.as_ref() else { return &[] };
    match simulator.bottom {
        Bottom::Console => &run.log,
        Bottom::Netlist => &run.netlist,
        Bottom::Cursors | Bottom::Measurements | Bottom::UserSignals => &[],
    }
}

fn line_key(s: &State, i: usize) -> Cow<'_, str> {
    let tab = s.simulator.as_ref().map_or(0, |simulator| simulator.bottom as usize);
    Cow::Owned(format!("sim-line-{tab}-{i}"))
}

fn line_row(s: &State, i: usize) -> El {
    let c = &s.theme.c;
    let line = bottom_lines(s).get(i).cloned().unwrap_or_default();
    row().h(ROW_H - 8.0).px(8.0).items_center().child(Cut::Tail.text(line).font(ty::FIGURE).color(c.ink_muted))
}

const SWEEP_SWATCH_W: f32 = 16.0;

fn signal_row(c: &Colors, run: &Run, chosen: &[String], selected: &[String], signal: &str) -> El {
    let at = chosen.iter().position(|name| name == signal);
    let drawn = at.is_some();
    let sweeps: Vec<usize> = run.traces.iter().enumerate().filter(|(_, trace)| trace.signal == signal).map(|(index, _)| index).collect();
    let swatch = match (at, sweeps.as_slice()) {
        (Some(_), [_, _, ..]) => row().w(SWEEP_SWATCH_W).h(10.0).children(sweeps.iter().map(|&index| el().w(SWEEP_SWATCH_W / sweeps.len() as f32).h(10.0).fill(trace_color(index)))),
        _ => el().w(10.0).h(10.0).radius(radius::FULL).fill(at.map_or(c.rule, |at| trace_color(sweeps.first().copied().unwrap_or(at)))),
    };
    let (name, menu_name) = (signal.to_owned(), signal.to_owned());
    let selected_row = selected.iter().any(|name| name == signal);
    let line = row().key(format!("sim-signal-{signal}"))
        .h(space::ROW_H)
        .px(space::ROW_PAD)
        .gap(crate::theme::step::S2H)
        .items_center()
        .radius(radius::ROW)
        .cursor(Cursor::Pointer)
        .press(c.pressed).focusable(true)
        .motion(motion::FAST)
        .role("button")
        .label(format!("{} {signal}", if drawn { "Remove" } else { "Plot" }))
        .on_press_tx(move |s: &mut State, tx| s.simulator_signal_press(&name, tx.mods()))
        .on_secondary_press(move |s: &mut State, at, _| s.simulator_signal_menu(&menu_name, [at.x, at.y]))
        .child(swatch)
        .child(Cut::Middle.text(signal.to_owned()).font(if drawn || selected_row { ty::LABEL_STRONG } else { ty::LABEL }).color(if drawn { c.ink } else { c.ink_muted }).min_w(0.0).shrink());
    chrome::row_state(line, c, if selected_row { chrome::RowState::Selected } else { chrome::RowState::Rest })
}

fn signals(s: &State, c: &Colors, w: f32, bordered: bool, rows: Option<usize>) -> El {
    let Some(simulator) = s.simulator.as_ref() else { return el() };
    let head = row().h(32.0).px(16.0).items_center().child(text("Signals").font(ty::LABEL_STRONG).color(c.ink));
    let body = match simulator.run.as_ref() {
        Some(run) if !run.signals.is_empty() => {
            let rows = run.signals.iter().map(|signal| signal_row(c, run, &simulator.chosen, &simulator.selected_signals, signal));
            let id = List::SimulationSignals;
            col().px(space::ROW_PAD).child(chrome::glide(id, chrome::hovered(s, id), space::ROW_H, run.signals.len(), rows, c))
        }
        Some(run) if !run.points.is_empty() => col().px(16.0).child(text("An operating point has no trace to plot. Its values are in the plot area and on the schematic.").font(ty::LABEL).color(c.ink_muted).wrap()),
        Some(_) => col().px(16.0).child(text("This analysis offers no signal.").font(ty::LABEL).color(c.ink_muted).wrap()),
        None => col().px(16.0).child(text("Run the simulation to list its signals.").font(ty::LABEL).color(c.ink_muted).wrap()),
    };
    let list = crate::shell::chrome::scrolled(col().min_h(0.0)).child(body);
    let list = match rows {
        Some(rows) => list.h(rows as f32 * space::ROW_H),
        None => list.grow(1.0),
    };
    col().w(w).shrink().border_sides([0.0, 0.0, 0.0, if bordered { 0.5 } else { 0.0 }], c.rule).child(head).child(list)
}

fn toolbar(s: &State, c: &Colors, compact: bool) -> El {
    let Some(simulator) = s.simulator.as_ref() else { return el() };
    let k = &simulator.kit;
    let command = TextInput::new(&simulator.command)
        .width(None)
        .label("Simulation command")
        .placeholder(if compact { "Schematic directive" } else { "Use the schematic directive or enter a command, such as .tran 1u 10m" })
        .on_edit(|s: &mut State| &mut sim(s).command)
        .on_key(|s: &mut State, ev: &KeyEvent, _: &mut Tx| {
            let enter = ev.key == Key::Enter;
            if enter {
                s.simulator_run();
            }
            enter
        })
        .build(k)
        .key("sim-command")
        .help("Leave empty to run the schematic directive")
        .grow(1.0)
        .min_w(0.0);
    let command = if simulator.expanded { command.autofocus() } else { command };
    let run = if simulator.running.is_some() {
        Button::new(if compact { "Stop" } else { "Stop simulation" }).variant(ButtonVariant::Danger).control_size(ControlSize::Regular).on_press(|s: &mut State| s.simulator_stop()).build(k).key("sim-stop")
    } else {
        Button::new(if simulator.run.as_ref().is_some_and(|run| run.stale) { "Run again" } else if compact { "Run" } else { "Run simulation" }).variant(ButtonVariant::Submit).control_size(ControlSize::Regular).on_press(|s: &mut State| s.simulator_run()).build(k).key("sim-run")
    };
    let analysis = simulator.run.as_ref().and_then(|run| {
        if run.stale {
            Some(text("Previous run").font(ty::LABEL_STRONG).color(c.ink))
        } else {
            (!compact).then(|| text(analysis::plain_name(analysis::page_of_command(&run.command))).font(ty::LABEL).color(c.ink_muted))
        }
    });
    let edit = Button::new("Edit analysis").control_size(ControlSize::Regular).on_press(|s: &mut State| s.simulator_analysis_open(false)).build(k).key("sim-analysis-edit");
    row().h(TOOLBAR_H).px(16.0).gap(12.0).items_center().border_sides([0.0, 0.0, 0.5, 0.0], c.rule).child(command).children(analysis).child(edit).child(run)
}

fn strip(height: f32) -> El {
    row().h(height).w_full().min_w(0.0).scroll_x().scroll_edge_fade(24.0)
}

fn analysis_tabs(s: &State, c: &Colors, compact: bool) -> El {
    let Some(simulator) = s.simulator.as_ref() else { return el() };
    let many = simulator.tabs.len() > 1;
    let tab = |at: usize| {
        let on = at == simulator.active;
        let name = if on { super::tabs::label(&simulator.command.text, simulator.run.as_ref(), at + 1) } else { super::tabs::label(&simulator.tabs[at].command, simulator.tabs[at].run.as_ref(), at + 1) };
        let label = text(name.clone()).font(if on { ty::LABEL_STRONG } else { ty::LABEL }).color(c.ink);
        let close = many.then(|| pill(c, &format!("tab-close-{at}"), "\u{d7}", false, move |s: &mut State| s.simulator_close_tab(at)).w(22.0).px(0.0).justify_center());
        row().key(format!("sim-tab-{at}"))
            .h(24.0)
            .pl(10.0)
            .pr(if many { 2.0 } else { 10.0 })
            .gap(2.0)
            .items_center()
            .radius(radius::ROW)
            .cursor(Cursor::Pointer)
            .hover(c.hover).press(c.pressed)
            .motion(motion::FAST)
            .role("tab")
            .label(format!("Analysis tab {name}"))
            .fill(if on { c.active } else { rune::Color::TRANSPARENT })
            .on_press_tx(move |s: &mut State, tx| {
            tx.instant();
            s.simulator_select_tab(at);
        })
            .child(label)
            .children(close)
    };
    strip(STRIP_H)
        .px(12.0)
        .gap(4.0)
        .items_center()
        .border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
        .children((0..simulator.tabs.len()).map(tab))
        .child(pill(c, "tab-new", "+", false, |s: &mut State| s.simulator_analysis_open(true)).w(24.0).px(0.0).justify_center())
        .child(spacer())
        .child(pill(c, "volts", simulator.voltages.label(), simulator.voltages.enabled, State::toggle_voltages).help(simulator.voltages.help().to_owned()))
        .child(pill(c, "workbook-open", if compact { "Open" } else { "Open workbook" }, false, |s: &mut State| s.simulator_open_workbook()))
        .child(pill(c, "workbook-save", if compact { "Save" } else { "Save workbook" }, false, |s: &mut State| s.simulator_save_workbook()))
        .child(pill(c, "workbook-save-as", "Save as\u{2026}", false, |s: &mut State| s.run(Action::SimSaveWorkbookAs)))
}

fn tabs(s: &State, c: &Colors) -> El {
    let Some(simulator) = s.simulator.as_ref() else { return el() };
    let shown = [Bottom::Console, Bottom::Netlist, Bottom::Measurements, Bottom::UserSignals, Bottom::Cursors]
        .into_iter()
        .filter(|b| match b {
            Bottom::Cursors => simulator.cursors.iter().any(Option::is_some),
            _ => true,
        });
    strip(TABS_H).px(12.0).gap(4.0).items_center().border_sides([0.5, 0.0, 0.0, 0.0], c.rule).children(shown.map(|bottom| {
        let on = simulator.bottom == bottom;
        let label = match simulator.run.as_ref() {
            Some(run) if bottom == Bottom::Console && run.notes > 0 => format!("Console ({})", run.notes),
            _ => bottom.label().to_owned(),
        };
        el().key(format!("sim-bottom-{}", bottom as usize))
            .h(space::FIELD_H)
            .px(8.0)
            .items_center()
            .radius(radius::ROW)
            .cursor(Cursor::Pointer)
            .press(c.pressed)
            .fill(if on { c.active } else { rune::Color::TRANSPARENT })
            .on_press(move |s: &mut State| s.simulator_bottom(bottom))
            .child(text(label).font(if on { ty::LABEL_STRONG } else { ty::LABEL }).color(c.ink))
    }))
}

fn point_rows(c: &Colors, points: &[(String, String)], h: f32) -> El {
    let rows = ((h / POINT_H).floor().max(1.0)) * POINT_H;
    crate::shell::chrome::scrolled(col().h(rows).min_h(0.0)).child(col().px(12.0).children(points.iter().map(|(signal, value)| {
        row().h(POINT_H).gap(12.0).items_center().child(text(signal).font(ty::FIGURE).color(c.ink).w(180.0).shrink()).child(text(value).font(ty::FIGURE).color(c.ink_muted))
    })))
}

fn unit_of(title: &str) -> &str {
    title.split_once('(').and_then(|(_, rest)| rest.split_once(')')).map_or("", |(unit, _)| unit)
}

pub(crate) struct CursorLine {
    pub(crate) label: String,
    pub(crate) value: String,
    pub(super) format: Option<(usize, String)>,
}

fn shown(value: f64, format: &str, unit: &str) -> String {
    if value.is_nan() {
        return "--".to_owned();
    }
    let mut format = SpiceValueFormat::from_string(format);
    format.update_units(unit);
    SpiceValue::new(value, PFX_NONE).to_formatted_string(&format)
}

fn quantity_label(title: &str) -> String {
    title.split(" (").next().unwrap_or(title).to_owned()
}

struct Placed<'r> {
    number: usize,
    x: f64,
    trace: &'r Trace,
}

fn placed<'r>(run: &'r Run, cursors: &[Option<f64>], signals: &[Option<String>]) -> Vec<Placed<'r>> {
    cursors
        .iter()
        .enumerate()
        .filter_map(|(index, at)| {
            let signal = signals.get(index)?.as_ref()?;
            Some(Placed { number: index + 1, x: (*at)?, trace: run.traces.iter().find(|trace| &trace.signal == signal)? })
        })
        .collect()
}

pub(crate) fn updated_formats(run: &Run, cursors: &[Option<f64>], signals: &[Option<String>], formats: &[[String; 2]]) -> Vec<[String; 2]> {
    let mut updated = formats.to_vec();
    let x_unit = unit_of(&run.titles.x);
    let y_unit = |trace: &Trace| unit_of(&run.titles.y[trace.axis.min(2)]);
    let mut update = |slot: usize, units: [&str; 2]| {
        if let Some(format) = updated.get_mut(slot) {
            for axis in 0..2 {
                let mut parsed = SpiceValueFormat::from_string(&format[axis]);
                parsed.update_units(units[axis]);
                format[axis] = parsed.to_format_string();
            }
        }
    };
    let cursors = placed(run, cursors, signals);
    for cursor in &cursors {
        update(format_slot(cursor.number), [x_unit, y_unit(cursor.trace)]);
    }
    if let (Some(first), Some(second)) = (cursors.iter().find(|c| c.number == 1), cursors.iter().find(|c| c.number == 2))
        && y_unit(first.trace) == y_unit(second.trace)
    {
        update(2, [x_unit, y_unit(first.trace)]);
    }
    updated
}

pub(crate) fn cursor_rows(run: &Run, cursors: &[Option<f64>], signals: &[Option<String>], formats: &[[String; 2]]) -> Vec<CursorLine> {
    let mut rows = Vec::new();
    let x_unit = unit_of(&run.titles.x);
    let x_label = quantity_label(&run.titles.x);
    let y_unit = |trace: &Trace| unit_of(&run.titles.y[trace.axis.min(2)]);
    let y_label = |trace: &Trace| quantity_label(&run.titles.y[trace.axis.min(2)]);
    let format_of = |slot: usize, axis: usize| formats.get(slot).map_or_else(|| default_cursor_format()[axis].clone(), |slot| slot[axis].clone());
    let line = |label: String, value: String, axis: usize, kind: String| CursorLine { label, value, format: Some((axis, kind)) };
    let cursors = placed(run, cursors, signals);
    for cursor in &cursors {
        let slot = format_slot(cursor.number);
        rows.push(line(format!("Cursor {}", cursor.number), shown(cursor.x, &format_of(slot, 0), x_unit), 0, x_label.clone()));
        let value = plot::value_at(cursor.trace, cursor.x).map_or_else(|| "outside the data".to_owned(), |y| shown(y, &format_of(slot, 1), y_unit(cursor.trace)));
        rows.push(line(format!("  {}", cursor.trace.name()), value, 1, y_label(cursor.trace)));
    }
    if let (Some(first), Some(second)) = (cursors.iter().find(|c| c.number == 1), cursors.iter().find(|c| c.number == 2))
        && y_unit(first.trace) == y_unit(second.trace)
    {
        rows.push(line("Difference".to_owned(), shown(second.x - first.x, &format_of(2, 0), x_unit), 0, x_label));
        if let (Some(a), Some(b)) = (plot::value_at(first.trace, first.x), plot::value_at(second.trace, second.x)) {
            let (one, two) = (first.trace.name(), second.trace.name());
            let signal = if one == two { format!("{two}[2 - 1]") } else { format!("{two} - {one}") };
            rows.push(line(format!("  {signal}"), shown(b - a, &format_of(2, 1), y_unit(first.trace)), 1, y_label(first.trace)));
        }
    }
    rows
}

fn cursor_table(c: &Colors, lines: Vec<CursorLine>, h: f32) -> El {
    let rows = ((h / POINT_H).floor().max(1.0)) * POINT_H;
    crate::shell::chrome::scrolled(col().h(rows).min_h(0.0)).child(col().px(12.0).children(lines.into_iter().enumerate().map(|(at, line)| {
        let CursorLine { label, value, format } = line;
        let mut shown = row().key(format!("sim-cursor-row-{at}")).h(POINT_H).gap(12.0).items_center().child(text(label).font(ty::FIGURE).color(c.ink).w(180.0).shrink()).child(text(value).font(ty::FIGURE).color(c.ink_muted));
        if let Some((axis, kind)) = format {
            shown = shown.on_secondary_press(move |s: &mut State, point, _| s.simulator_cursor_menu(axis, &kind, [point.x, point.y]));
        }
        shown
    })))
}

const FUNCTIONS: [&str; 8] = ["MAX", "MIN", "PP", "AVG", "RMS", "MAX_AT", "MIN_AT", "INTEG"];
pub const SPICE_FUNCTIONS: [&str; 33] = [
    "sqrt(x)", "sin(x)", "cos(x)", "tan(x)", "sinh(x)", "cosh(x)", "tanh(x)", "asin(x)", "acos(x)", "atan(x)", "asinh(x)", "acosh(x)", "atanh(x)", "arctan(x)", "exp(x)", "ln(x)", "log(x)", "abs(x)", "nint(x)", "int(x)", "floor(x)",
    "ceil(x)", "pow(x, y)", "pwr(x, y)", "min(x, y)", "max(x, y)", "sgn(x)", "ternary_fcn(x, y, z)", "gauss(nom, rvar, sigma)", "agauss(nom, avar, sigma)", "unif(nom, rvar)", "aunif(nom, avar)", "limit(nom, avar)",
];

fn format_form(s: &State, c: &Colors) -> El {
    let Some(simulator) = s.simulator.as_ref() else { return el() };
    let Some(form) = simulator.format_form.as_ref() else { return el() };
    let k = &simulator.kit;
    let digits = TextInput::new(&form.digits)
        .width(Some(56.0))
        .label("Significant digits")
        .on_edit(|s: &mut State| &mut sim(s).format_form.as_mut().expect("the form is open while it shows").digits)
        .on_key(|s: &mut State, ev: &KeyEvent, _: &mut Tx| {
            let enter = ev.key == Key::Enter;
            if enter {
                s.simulator_format_apply();
            }
            enter
        })
        .build(k)
        .key("sim-format-digits");
    let ranges = row().gap(space::STRIP_GAP).flex_wrap().min_w(0.0).grow(1.0).children(format::RANGES.iter().enumerate().map(|(choice, prefix)| {
        let label = format::choice_label(choice, &form.units);
        let label = if label.is_empty() { "1" } else { label.as_str() };
        let on = form.range == Some(choice);
        let meaning = match *prefix {
            "Auto" => "Automatic range", "f" => "femto", "p" => "pico", "n" => "nano", "u" => "micro",
            "m" => "milli", "K" => "kilo", "M" => "mega", "G" => "giga", "T" => "tera", "P" => "peta",
            _ => "Base unit",
        };
        pill(c, &format!("range-{choice}"), label, on, move |s: &mut State| s.simulator_format_range(choice))
            .px(8.0).checked(on).help(meaning).label(format!("{label}, {meaning}"))
    }));
    let fields = col().min_h(BOTTOM_H - 28.0).gap(8.0)
        .child(parts::field_row(text("Significant digits").font(ty::LABEL).color(c.ink_muted),
            row().items_center().gap(8.0).child(digits).child(text("1–9 digits · 0 uses 1").font(ty::LABEL).color(c.ink_muted)), false))
        .child(parts::field_row(text("Range").font(ty::LABEL).color(c.ink_muted), ranges, false))
        .child(spacer());
    let buttons = row().justify_end().items_center().pb(8.0)
        .gap(8.0)
        .child(Button::new("Cancel").control_size(ControlSize::Regular).on_press(|s: &mut State| s.simulator_format_cancel()).build(k).key("sim-format-cancel"))
        .child(Button::new("Apply format").variant(ButtonVariant::Submit).control_size(ControlSize::Regular).on_press(|s: &mut State| s.simulator_format_apply()).build(k).key("sim-format-ok"));
    crate::shell::chrome::scrolled(col().grow(1.0)
        .min_h(0.0)
        .px(12.0)
        .pt(6.0)
        .gap(6.0)
        )
        .child(text(s.simulator_format_title()).font(ty::LABEL_STRONG).color(c.ink))
        .child(fields.child(buttons))
}

fn expression_panel(s: &State, c: &Colors, h: f32) -> El {
    let Some(simulator) = s.simulator.as_ref() else { return el() };
    if simulator.format_form.is_some() && simulator.bottom == Bottom::Measurements {
        return format_form(s, c);
    }
    let k = &simulator.kit;
    let measuring = simulator.bottom == Bottom::Measurements;
    let (edit, label, placeholder) = if measuring {
        (&simulator.measure_input, "Measurement", "A measurement, such as RMS V(/out)")
    } else {
        (&simulator.signal_input, "User-defined signal", "An expression, such as V(/out) / V(/in)")
    };
    let input = TextInput::new(edit)
        .width(None)
        .label(label)
        .placeholder(placeholder)
        .on_edit(move |s: &mut State| if measuring { &mut sim(s).measure_input } else { &mut sim(s).signal_input })
        .on_key(move |s: &mut State, ev: &KeyEvent, _: &mut Tx| {
            let enter = ev.key == Key::Enter;
            if enter {
                if measuring { s.simulator_add_measurement() } else { s.simulator_add_user_signal() }
            }
            enter
        })
        .build(k)
        .key(if measuring { "sim-measure-input" } else { "sim-signal-input" })
        .grow(1.0)
        .min_w(0.0);
    let editing = !measuring && simulator.editing_signal.is_some();
    let add = Button::new(if editing { "Update" } else { "Add" })
        .variant(ButtonVariant::Submit)
        .control_size(ControlSize::Regular)
        .on_press(move |s: &mut State| if measuring { s.simulator_add_measurement() } else { s.simulator_add_user_signal() })
        .build(k)
        .key(if measuring { "sim-measure-add" } else { "sim-signal-add" });
    let help = (!measuring).then(|| pill(c, "signal-help", "Syntax help", simulator.syntax_help, |s: &mut State| s.simulator_toggle_syntax_help()));
    let chips = measuring.then(|| strip(space::FIELD_H).px(space::EDGE).gap(space::STRIP_GAP).children(FUNCTIONS.map(|function| pill(c, &format!("function-{function}"), function, false, move |s: &mut State| s.simulator_suggest_measurement(function)))));
    let completions = if measuring { Vec::new() } else { super::complete::completions(&simulator.signal_input.text, simulator.run.as_ref().map_or(&[][..], |run| run.signals.as_slice())) };
    let completion_row = (!completions.is_empty()).then(|| {
        strip(space::FIELD_H).px(space::EDGE).gap(space::STRIP_GAP).children(completions.into_iter().enumerate().map(|(at, completion)| {
            pill(c, &format!("signal-complete-{at}"), &completion.label, false, move |s: &mut State| s.simulator_complete_signal(completion.start, &completion.insert))
        }))
    });
    let mut lines: Vec<El> = Vec::new();
    if measuring {
        for (at, measurement) in simulator.measurements.iter().enumerate() {
            let result = simulator.run.as_ref().and_then(|run| run.measured.iter().find(|(expr, _, _)| *expr == measurement.expr)).map_or(if simulator.running.is_some() { "Running…" } else { "Run to measure" }, |(_, text, _)| text.as_str());
            let format = pill(c, &format!("measure-format-{at}"), "Format", false, move |s: &mut State| s.simulator_format_open(at));
            lines.push(expression_row(c, &format!("measure-{at}"), &measurement.expr, result, Some(format), move |s: &mut State| s.simulator_remove_measurement(at)).on_secondary_press(move |s: &mut State, point, _| s.simulator_measurement_menu(at, [point.x, point.y])));
        }
        for (at, (signal, fundamental)) in simulator.fourier.iter().enumerate() {
            lines.push(expression_row(c, &format!("fourier-{at}"), &format!("Fourier {signal} at {fundamental}"), "in the Output panel", None, move |s: &mut State| s.simulator_remove_fourier(at)));
        }
    } else {
        for (at, expression) in simulator.user_signals.iter().enumerate() {
            let edit = pill(c, &format!("signal-edit-{at}"), "Edit", simulator.editing_signal == Some(at), move |s: &mut State| s.simulator_edit_user_signal(at));
            lines.push(expression_row(c, &format!("signal-{at}"), expression, "", Some(edit), move |s: &mut State| s.simulator_remove_user_signal(at)));
        }
    }
    if !measuring && simulator.syntax_help {
        lines.clear();
        lines.push(row().h(ROW_H).px(12.0).items_center().child(text("SPICE functions:").font(ty::LABEL_STRONG).color(c.ink)));
        lines.extend(SPICE_FUNCTIONS.iter().map(|function| row().key(format!("sim-help-{function}")).h(ROW_H - 6.0).px(24.0).items_center().child(text((*function).to_owned()).font(ty::FIGURE).color(c.ink))));
    }
    let empty = lines.is_empty().then(|| row().h(ROW_H).px(12.0).items_center().child(text(if measuring { "A measurement shows its value here after each run." } else { "A user-defined signal is plotted with the other signals." }).font(ty::LABEL).color(c.ink_muted)));
    let used = 36.0 + if measuring || completion_row.is_some() { 26.0 } else { 0.0 };
    col().grow(1.0)
        .min_h(0.0)
        .gap(4.0)
        .child(row().h(32.0).px(12.0).pt(4.0).gap(8.0).items_center().child(input).child(add).children(help))
        .children(chips)
        .children(completion_row)
        .child(col().h((h - used).max(ROW_H)).min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(24.0).children(empty).children(lines))
}

fn expression_row(c: &Colors, key: &str, expression: &str, result: &str, extra: Option<El>, remove: impl Fn(&mut State) + 'static) -> El {
    row().key(format!("sim-{key}"))
        .h(ROW_H)
        .px(12.0)
        .gap(12.0)
        .items_center()
        .child(Cut::Middle.text(expression.to_owned()).font(ty::FIGURE).color(c.ink).min_w(0.0).grow(1.0))
        .child(text(result.to_owned()).font(ty::FIGURE).color(c.ink_muted))
        .children(extra)
        .child(pill(c, &format!("{key}-remove"), "\u{d7}", false, remove).w(24.0).px(0.0).justify_center())
}

fn bottom_body(s: &State, c: &Colors, h: f32) -> El {
    let Some(simulator) = s.simulator.as_ref() else { return el() };
    if matches!(simulator.bottom, Bottom::Measurements | Bottom::UserSignals) {
        return expression_panel(s, c, h);
    }
    if simulator.bottom == Bottom::Cursors {
        if simulator.format_form.is_some() {
            return format_form(s, c);
        }
        let rows = simulator.run.as_ref().map(|run| cursor_rows(run, &simulator.cursors, &simulator.cursor_signals, &simulator.cursor_formats)).unwrap_or_default();
        return col().grow(1.0).min_h(0.0).child(cursor_table(c, rows, h));
    }
    let lines = bottom_lines(s);
    if lines.is_empty() {
        let note = if simulator.error.is_some() { "The run stopped before ngspice printed anything." } else { "Nothing to show yet." };
        return col().grow(1.0).center().child(text(note).font(ty::LABEL).color(c.ink_muted));
    }
    let rows = col().key("sim-lines").growth(GrowthSpec::default()).virtual_rows(lines.len(), ROW_H - 8.0, line_key, line_row);
    crate::shell::chrome::scrolled(col().grow(1.0).min_h(0.0)).child(rows)
}

fn zoom_pills(c: &Colors, simulator: &Simulator) -> El {
    let zoom = |key: &str, label: &str, action: Action| pill(c, key, label, false, move |s: &mut State| s.run(action));
    row().gap(4.0)
        .items_center()
        .child(zoom("zoom-x-in", "X +", Action::ZoomInHorizontally))
        .child(zoom("zoom-x-out", "X −", Action::ZoomOutHorizontally))
        .child(zoom("zoom-y-in", "Y +", Action::ZoomInVertically))
        .child(zoom("zoom-y-out", "Y −", Action::ZoomOutVertically))
        .children((!simulator.zoom_undo.is_empty()).then(|| zoom("zoom-undo", "Undo zoom", Action::ZoomUndo)))
        .children((!simulator.zoom_redo.is_empty()).then(|| zoom("zoom-redo", "Redo zoom", Action::ZoomRedo)))
}

pub(super) fn pill(c: &Colors, key: &str, label: &str, on: bool, press: impl Fn(&mut State) + 'static) -> El {
    el().key(format!("sim-view-{key}"))
        .h(space::FIELD_H)
        .px(8.0)
        .items_center()
        .radius(radius::ROW)
        .cursor(Cursor::Pointer)
        .hover(c.hover).press(c.pressed)
        .motion(motion::FAST)
        .role("button")
        .focusable(true)
        .label(label.to_owned())
        .fill(if on { c.active } else { rune::Color::TRANSPARENT })
        .on_press(press)
        .child(text(label.to_owned()).font(if on { ty::LABEL_STRONG } else { ty::LABEL }).color(c.ink))
}

fn view_strip(simulator: &Simulator, c: &Colors, compact: bool, side: bool) -> (El, f32) {
    let look = simulator.shown_look();
    let plotted = simulator.run.as_ref().is_some_and(|run| !run.traces.is_empty());
    let splittable = simulator.run.as_ref().is_some_and(|run| plot::split_active(run, Look { split: true, ..look }));
    let action = |key: &'static str, label: &'static str, help: &'static str| {
        el().key(key)
            .h(space::FIELD_H)
            .px(8.0)
            .items_center()
            .radius(radius::ROW)
            .cursor(Cursor::Pointer)
            .hover(c.hover).press(c.pressed)
            .motion(motion::FAST)
            .role("button")
            .label(help)
            .child(text(label).font(ty::LABEL).color(c.ink))
    };
    let csv = simulator.run.as_ref().and_then(|run| run.csv.clone());
    let copy = csv.clone().map(|csv| action("sim-copy-csv", "Copy CSV", "Copy the plotted values as CSV").on_press_tx(move |_: &mut State, tx| tx.copy(csv.clone())));
    let save_csv = csv.map(|_| action("sim-save-csv", "Save CSV", "Save the plotted values as a CSV file").on_press_tx(|s: &mut State, tx| s.simulator_export_csv(tx)));
    let images = plotted.then(|| {
        row().gap(4.0)
            .child(action("sim-save-png", "Save PNG", "Save the plot as an image").on_press_tx(|s: &mut State, tx| s.simulator_export_png(tx)))
            .child(action("sim-copy-image", "Copy image", "Copy the plot image to the clipboard").on_press_tx(|s: &mut State, tx| s.simulator_export_clipboard(tx)))
            .child(action("sim-to-schematic", "To schematic", "Put the plot image in the schematic").on_press(|s: &mut State| s.simulator_export_schematic()))
    });
    let cursors = row().gap(4.0)
        .children(plotted.then(|| row().gap(4.0).children((0..simulator.cursors.len()).map(|at| pill(c, &format!("cursor-{}", at + 1), &format!("Cursor {}", at + 1), simulator.cursor == at, move |s: &mut State| s.simulator_cursor_pick(at))))))
        .children(plotted.then(|| pill(c, "cursor-add", "+ Cursor", false, |s: &mut State| s.simulator_cursor_add())))
        .children((plotted && simulator.cursors.len() > 2).then(|| pill(c, "cursor-remove", "Remove last", false, |s: &mut State| s.simulator_cursor_remove_last())))
        .children(simulator.cursors.iter().any(Option::is_some).then(|| pill(c, "cursor-clear", "Clear", false, |s: &mut State| s.simulator_cursors_clear())))
        .children((plotted && (simulator.look.view_x.is_some() || simulator.look.view_y.iter().any(Option::is_some))).then(|| pill(c, "plot-fit", "Fit", false, |s: &mut State| s.simulator_plot_fit())));
    let view = strip(VIEW_H)
        .px(12.0)
        .gap(4.0)
        .items_center()
        .child(pill(c, "side", "Signals", side, |s: &mut State| s.simulator_flip(Panel::Side)).checked(side))
        .child(pill(c, "console", if compact { "Output" } else { "Output panel" }, simulator.console, |s: &mut State| s.simulator_flip(Panel::Console)).checked(simulator.console))
        .children(plotted.then(|| pill(c, "legend", "Legend", look.legend, |s: &mut State| s.simulator_flip(Panel::Legend))))
        .children(plotted.then(|| pill(c, "dotted", if compact { "Dotted" } else { "Dotted phase and current" }, look.dotted, |s: &mut State| s.simulator_flip(Panel::Dotted))))
        .children(plotted.then(|| pill(c, "dark", "Dark plot", look.dark, |s: &mut State| s.simulator_flip(Panel::Dark))))
        .children(splittable.then(|| pill(c, "split", "Split panes", simulator.look.split, |s: &mut State| s.simulator_flip(Panel::Split)).checked(simulator.look.split)))
        .child(spacer())
        .children((plotted && !compact).then(|| zoom_pills(c, simulator)));
    let mut controls = col().child(view);
    let mut height = VIEW_H;
    if plotted || save_csv.is_some() {
        height += EXPORT_H;
        let export = strip(EXPORT_H).px(12.0).gap(4.0).items_center().children(images).children(save_csv).children(copy);
        if compact && plotted {
            height += EXPORT_H;
            controls = controls.child(export).child(strip(EXPORT_H).px(12.0).items_center().child(cursors).child(spacer()).child(zoom_pills(c, simulator)));
        } else {
            controls = controls.child(export.child(spacer()).child(cursors));
        }
    }
    (controls, height)
}

const TUNER_LINE_H: f32 = space::FIELD_H;
const TUNER_BREAK: f32 = 488.0;

fn tuner_input(c: &Colors, k: &Kit, tuner: &Tuner, field: TunerField, width: f32) -> El {
    let (edit, name, label) = match field {
        TunerField::Value => (&tuner.value_edit, "value", "Value"),
        TunerField::Min => (&tuner.min_edit, "min", "Min"),
        TunerField::Max => (&tuner.max_edit, "max", "Max"),
        TunerField::Steps => (&tuner.steps_edit, "steps", "Steps"),
    };
    let (reference, submit) = (tuner.reference.clone(), tuner.reference.clone());
    let input = TextInput::new(edit)
        .height(space::FIELD_H)
        .text_style(ty::FIGURE)
        .width(Some(width))
        .label(label)
        .on_edit(move |s: &mut State| {
            let tuner = sim(s).tuners.iter_mut().find(|tuner| tuner.reference == reference).expect("the tuner is open while it shows");
            match field {
                TunerField::Value => &mut tuner.value_edit,
                TunerField::Min => &mut tuner.min_edit,
                TunerField::Max => &mut tuner.max_edit,
                TunerField::Steps => &mut tuner.steps_edit,
            }
        })
        .on_key(move |s: &mut State, ev: &KeyEvent, _: &mut Tx| {
            let enter = ev.key == Key::Enter;
            if enter {
                s.simulator_tuner_edit(&submit, field);
            }
            enter
        })
        .build(k)
        .key(format!("sim-tuner-{name}-{}", tuner.reference));
    col().w(width).child(text(label).font(ty::LABEL).color(c.ink_muted)).child(input)
}

fn steps_arrow(c: &Colors, reference: &str, glyph: &str, delta: i32) -> El {
    let target = reference.to_owned();
    pill(c, &format!("tuner-steps-{delta}-{reference}"), glyph, false, move |s: &mut State| s.simulator_tuner_steps(&target, delta)).w(24.0).px(0.0).justify_center()
}

fn tuner_slider(c: &Colors, tuner: &Tuner, track_w: f32) -> El {
    let reference = tuner.reference.clone();
    let slide = reference.clone();
    let fill = track_w * tuner.slider_percent().clamp(0, 100) as f32 / 100.0;
    el().key(format!("sim-tuner-slider-{reference}"))
        .size(track_w, TUNER_LINE_H)
        .cursor(Cursor::Pointer)
        .help(format!("Tune {reference}"))
        .on_drag(move |s: &mut State, d: &mut Drag, _| {
            if d.phase == Phase::Up && d.cancelled() {
                return;
            }
            s.simulator_tuner_slide(&slide, ((d.x / d.w).clamp(0.0, 1.0) * 100.0).round() as i32, d.phase == Phase::Up);
        })
        .child(el().pin(Some(0.0), Some(TUNER_LINE_H / 2.0 - 2.0), Some(0.0), None).h(4.0).radius(radius::FULL).fill(c.ink.alpha(0.1)))
        .child(el().pin(Some(0.0), Some(TUNER_LINE_H / 2.0 - 2.0), None, None).w(fill).h(4.0).radius(radius::FULL).fill(c.ink_muted))
        .child(el().pin(Some(fill - 5.0), Some(TUNER_LINE_H / 2.0 - 5.0), None, None).size(10.0, 10.0).radius(radius::FULL).fill(c.ink))
}

fn tuner_card(c: &Colors, k: &Kit, tuner: &Tuner, w: f32) -> El {
    let reference = tuner.reference.clone();
    let target = reference.clone();
    let modes = SegmentedControl::new(&["Single", "Multi"], Some(usize::from(tuner.multi)))
        .fit().label("Run mode").on_pick(move |s: &mut State, at, _| s.simulator_tuner_mode(&target, at == 1))
        .build(k).key(format!("sim-mode-{reference}"));
    let segment = 44.0;
    let thumb = ESeries::ALL.iter().position(|series| Some(*series) == tuner.e_series).map(|i| {
        el().key("series-thumb").absolute(space::STRIP_GAP + i as f32 * segment, space::STRIP_GAP)
            .size(segment, space::FIELD_H).radius(radius::SEGMENT).fill(c.overlay).border(0.5, c.edge)
            .shadow(1.0, 2.0, c.shadow).motion(motion::MODERATE).a11y_hidden()
    });
    let series = row().role("group").label("E-series").h(space::ROW_H).padding(space::STRIP_GAP)
        .radius(radius::SEGMENTED).fill(c.well).children(thumb).children(ESeries::ALL.map(|series| {
            let target = reference.clone();
            let on = tuner.e_series == Some(series);
            let label = series.label();
            pill(c, &format!("tuner-{label}-{reference}"), label, on, move |s| s.simulator_tuner_series(&target, series))
                .w(segment).px(0.0).justify_center().fill(rune::Color::TRANSPARENT).checked(on).help(format!("Snap slider to {label} values"))
        }));
    let remove = reference.clone();
    let series = row().h(32.0).gap(space::BUTTON_GAP).items_center()
        .child(text("E-series").font(ty::LABEL).color(c.ink_muted)).child(series);
    let compact = w < TUNER_BREAK;
    let mut head = row().h(32.0).gap(space::BUTTON_GAP).items_center()
        .child(text(reference.clone()).font(ty::MONO_STRONG).color(c.ink).min_w(0.0).grow(1.0).truncate().help_when_truncated(reference.clone()))
        .child(modes);
    let save = (!tuner.multi).then(|| {
        let save = reference.clone();
        pill(c, &format!("tuner-save-{save}"), "Save value", false, move |s| s.simulator_tuner_save(&save)).w(92.0)
    });
    let (second, save) = if compact {
        (Some(series.child(spacer()).children(save)), None)
    } else {
        head = head.child(series);
        (None, save)
    };
    let head = head.child(chrome::icon_button(c, format!("sim-view-tuner-remove-{remove}"), &glyphs::CLOSE, space::ICON_BUTTON, false)
        .label(format!("Remove {remove}")).help("Remove tuner").on_press(move |s: &mut State| s.simulator_tuner_remove(&remove)));
    let range = row().gap(space::BUTTON_GAP).items_end().child(tuner_input(c, k, tuner, TunerField::Min, 64.0));
    let range = if tuner.multi {
        range.child(tuner_input(c, k, tuner, TunerField::Max, 64.0))
            .child(tuner_input(c, k, tuner, TunerField::Steps, 56.0))
            .child(steps_arrow(c, &reference, "+", 1).label("Increase steps"))
            .child(steps_arrow(c, &reference, "−", -1).label("Decrease steps"))
    } else {
        let fixed = 32.0 + 64.0 + 64.0 + 72.0 + 3.0 * space::BUTTON_GAP;
        let slider = (w - fixed - if compact { 0.0 } else { 92.0 + space::BUTTON_GAP }).max(0.0);
        range.child(tuner_slider(c, tuner, slider))
            .child(tuner_input(c, k, tuner, TunerField::Max, 64.0))
            .child(tuner_input(c, k, tuner, TunerField::Value, 72.0))
            .children(save)
    };
    col().key(format!("sim-tuner-{reference}")).w(w).px(space::DIALOG_PAD).py(space::ROW_PAD).child(head).children(second).child(range)
}

fn tuners(simulator: &Simulator, c: &Colors, w: f32) -> (Option<El>, f32) {
    if simulator.tuners.is_empty() {
        return (None, 0.0);
    }
    let card_h = if w < TUNER_BREAK { 120.0 } else { 88.0 };
    let height = simulator.tuners.len().min(2) as f32 * card_h;
    let cards = simulator.tuners.iter().map(|tuner| tuner_card(c, &simulator.kit, tuner, w).h(card_h));
    let list = col().h(height).border_sides([0.5, 0.0, 0.0, 0.0], c.rule)
        .scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(24.0).children(cards);
    (Some(list), height)
}

fn plot_area(s: &State, c: &Colors, w: f32, h: f32) -> El {
    let Some(simulator) = s.simulator.as_ref() else { return el() };
    if let Some(problem) = simulator.missing.as_ref() {
        return missing(s, c, problem, w, h);
    }
    if let Some(message) = simulator.error.as_ref() {
        let log = simulator.run.as_ref().map_or(&[][..], |run| run.log.as_slice());
        let netlist = simulator.run.as_ref().map_or(&[][..], |run| run.netlist.as_slice());
        let failure = failure::classify(Some(message.as_str()), log, netlist).unwrap_or_else(|| failure::generic(message));
        return failure::card(s, simulator, failure, message.clone(), w, h);
    }
    match simulator.run.as_ref() {
        Some(run) if !run.traces.is_empty() => {
            let look = simulator.shown_look();
            let axis = plot::x_axis_of(run, look);
            let (width, margins) = (w, look.margins);
            let legend = look.legend.then(|| plot::legend(c, run));
            let h = if look.legend { h - space::ROW_H } else { h };
            let chart = plot(c, run, look, &simulator.cursors, w, h).key("sim-plot").cursor(Cursor::Crosshair).on_wheel(move |s: &mut State, e: WheelEvent, tx: &mut Tx| {
                s.simulator_plot_wheel(&e, w, h);
                tx.live_only();
                true
            }).on_drag(move |s: &mut State, d: &mut Drag, _| {
                if d.phase == Phase::Up && d.cancelled() {
                    return;
                }
                s.simulator_cursor_set(axis.at_pixel(margins, width, d.x));
            });
            col().w(w).children(legend).child(chart)
        }
        Some(run) if run.traces.is_empty() && !run.points.is_empty() => col()
            .w(w)
            .h(h)
            .child(row().h(48.0).px(12.0).items_center().gap(12.0).child(text("Operating point").font(ty::BODY_STRONG).color(c.ink)).child(text(if run.stale { "Previous run. The design has changed." } else if simulator.voltages.enabled { "Wire voltages update separately." } else { "Values from the last run." }).font(ty::LABEL).color(c.ink_muted)))
            .child(point_rows(c, &run.points, h - 48.0)),
        Some(run) if run.traces.is_empty() && failure::classify(None, &run.log, &run.netlist).is_some() => {
            let failure = failure::classify(None, &run.log, &run.netlist).expect("checked by the guard");
            let copy = std::iter::once(failure.title.clone()).chain(run.problems.iter().cloned()).collect::<Vec<_>>().join("\n");
            failure::card(s, simulator, failure, copy, w, h)
        }
        Some(run) if !run.problems.is_empty() => col()
            .w(w)
            .h(h)
            .center()
            .gap(4.0)
            .px(24.0)
            .child(text("Nothing could be plotted").font(ty::BODY_STRONG).color(c.ink))
            .children(run.problems.iter().map(|problem| text(problem).font(ty::LABEL).color(c.ink_muted).wrap())),
        Some(_) => col().w(w).h(h).center().gap(4.0).child(text("No signal is plotted").font(ty::BODY_STRONG).color(c.ink)).child(text("Open Signals and choose a trace to plot.").font(ty::LABEL).color(c.ink_muted)),
        None => col().w(w).h(h).center().gap(4.0).child(text("Run the simulation").font(ty::BODY_STRONG).color(c.ink)).child(text("Press Guide to set it up step by step, or enter a command.").font(ty::LABEL).color(c.ink_muted)),
    }
}

fn missing(s: &State, c: &Colors, problem: &str, w: f32, h: f32) -> El {
    let Some(simulator) = s.simulator.as_ref() else { return el() };
    let k = &simulator.kit;
    let wrap = (w - 48.0).clamp(0.0, 560.0);
    let reason = (problem != NOT_FOUND).then(|| text(problem.to_owned()).font(ty::LABEL).color(c.error).wrap().max_w(wrap));
    let path = TextInput::new(&simulator.path_input)
        .width(None)
        .label("Path of the ngspice library")
        .placeholder(LIBRARY_HINT)
        .on_edit(|s: &mut State| &mut sim(s).path_input)
        .on_key(|s: &mut State, ev: &KeyEvent, _: &mut Tx| {
            let enter = ev.key == Key::Enter;
            if enter {
                s.simulator_use_path();
            }
            enter
        })
        .build(k)
        .key("sim-ngspice-path")
        .grow(1.0)
        .min_w(0.0);
    let apply = Button::new("Use this path").variant(ButtonVariant::Submit).control_size(ControlSize::Regular).on_press(|s: &mut State| s.simulator_use_path()).build(k).key("sim-ngspice-use");
    let again = chrome::button(&s.theme.kit, "sim-ngspice-again", "Check again", chrome::Weight::Secondary).on_press(|s: &mut State| s.simulator_check_ngspice());
    let title = row().gap(8.0).items_center().child(el().size(8.0, 8.0).radius(radius::FULL).fill(c.error)).child(text("ngspice was not found").font(ty::BODY_STRONG).color(c.ink));
    chrome::scrolled(col().w(w).h(h).min_h(0.0)).child(
        col().key("sim-missing").w(w).px(24.0).py(20.0).gap(8.0).role("status").label("ngspice was not found")
            .child(title)
            .child(text("Simulation needs the ngspice shared library. The schematic, its signals and your settings are unchanged.").font(ty::LABEL).color(c.ink_muted).wrap().max_w(wrap))
            .children(reason)
            .child(text("Install ngspice, then enter the path of its library below. Kelvin remembers the path.").font(ty::LABEL).color(c.ink).wrap().max_w(wrap))
            .child(row().gap(8.0).items_center().w(wrap).child(path).child(apply))
            .child(row().pt(4.0).child(again)),
    )
}

fn close_or_cancel_analysis(s: &mut State) {
    if s.simulator.as_ref().is_some_and(|simulator| simulator.analysis.is_some()) {
        s.simulator_analysis_cancel();
    } else {
        s.close_simulator();
    }
}

pub(super) fn header_actions(s: &State, expanded: bool) -> El {
    let c = &s.theme.c;
    let tool = |key: &str, name: &str, active: bool, action: Action| {
        pill(c, key, name, active, move |s| {
            s.simulator_expand(false);
            s.run(action);
        }).checked(active)
    };
    let (key, icon, label) = if expanded {
        ("simulator-dock", &icons::INSPECTOR, "Dock simulator")
    } else {
        ("sim-view-expand", &icons::ZOOM_FIT, "Expand simulator")
    };
    let guided = s.simulator.as_ref().is_some_and(|simulator| simulator.guide.is_some());
    row().items_center().gap(4.0)
        .child(pill(c, "guide", "Guide", guided, |s: &mut State| s.simulator_guide_toggle()).checked(guided))
        .child(tool("tune", "Tune", s.tuning(), Action::SimTune))
        .child(tool("probe", "Probe", s.probing(), Action::SimProbe))
        .children((!crate::embed::on()).then(|| chrome::icon_button(c, key.into(), icon, space::ICON_BUTTON, false).label(label).help(label)
            .on_press(move |s: &mut State| s.simulator_expand(!expanded))))
}

pub(super) fn content(s: &State, w: f32, h: f32) -> El {
    let Some(simulator) = s.simulator.as_ref() else { return el() };
    let c = &s.theme.c;
    let room = (h - TOOLBAR_H - STRIP_H).max(0.0);
    let stacked = w < STACK_BELOW;
    if simulator.guide.is_some() && simulator.analysis.is_none() && simulator.missing.is_none() {
        return col().w_full().h_full().min_h(0.0).child(guide::panel(s, c, w, h));
    }
    let top = col().w_full().h_full().min_h(0.0).child(toolbar(s, c, stacked)).child(analysis_tabs(s, c, stacked));
    if simulator.analysis.is_some() {
        return top.child(analysis_view::panel(s, c, w, room, simulator.expanded));
    }
    let side = simulator.side.unwrap_or(simulator.expanded);
    let column = side && !stacked;
    let width = w - if column { SIDE_W } else { 0.0 };
    let (controls, controls_h) = view_strip(simulator, c, width < 760.0, side);
    let (tuners, tuner_h) = tuners(simulator, c, width);
    let signals_h = if stacked && side { 32.0 + 4.0 * space::ROW_H } else { 0.0 };
    let plotted = simulator.error.is_none() && simulator.missing.is_none() && simulator.run.as_ref().is_some_and(|run| !run.traces.is_empty());
    let readout_h = if plotted { readout::READOUT_H } else { 0.0 };
    let free = room - controls_h - tuner_h - signals_h - readout_h - 2.0 * space::EDGE;
    let min_output = if simulator.format_form.is_some() { BOTTOM_H } else { 112.0 };
    let output_h = (free - MIN_PLOT_H - TABS_H).min(free * OUTPUT_SHARE).clamp(min_output, BOTTOM_H);
    let plot_h = (free - if simulator.console { output_h + TABS_H } else { 0.0 }).max(MIN_PLOT_H);
    let center = col().w(width)
        .child(controls)
        .children(tuners)
        .child(col().padding(space::EDGE).child(plot_area(s, c, width - 2.0 * space::EDGE, plot_h)))
        .children(plotted.then(|| readout::strip(simulator, c)))
        .children((stacked && side).then(|| signals(s, c, width, false, Some(4))))
        .children(simulator.console.then(|| tabs(s, c)))
        .children(simulator.console.then(|| col().h(output_h).child(bottom_body(s, c, output_h))));
    let scroll = col().w(width).h(room).min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(24.0).child(center);
    top.child(row().h(room).min_h(0.0).child(scroll).children(column.then(|| signals(s, c, SIDE_W, true, None).h_full())))
}

pub fn dock(s: &State, width: f32, room: f32) -> Option<El> {
    s.simulator.as_ref().filter(|simulator| simulator.docked())?;
    let c = &s.theme.c;
    let close = chrome::icon_button(c, "sim-view-close".into(), &glyphs::CLOSE, space::ICON_BUTTON, false)
        .label("Close simulator").help("Close simulator").on_press(close_or_cancel_analysis);
    let head = parts::header_bar(c, text(TITLE).font(ty::BODY_STRONG).color(c.ink), header_actions(s, false).child(close));
    Some(chrome::panel(c).key("simulator-dock").w(width).h(room).role("region").label(TITLE)
        .on_key(super::keys::keys).focusable(true).child(head)
        .child(col().grow(1.0).min_h(0.0).child(content(s, width, room - space::HEADER_H))))
}

pub fn view(s: &State, window: [f32; 2]) -> El {
    let width = dialog_shell::Width::Wide { ideal: WIDTH, max: WIDTH * 1.4 };
    let (w, body_max) = dialog_shell::fit(window, &width, space::HEADER_H, space::DIALOG_FOOTER_H);
    let body_h = (HEIGHT - space::HEADER_H - space::DIALOG_FOOTER_H).min(body_max);
    let analysis = s.simulator.as_ref().is_some_and(|simulator| simulator.analysis.is_some());
    let body = dialog_shell::Body::FillWithHeaderActions { content: content(s, w, body_h), actions: header_actions(s, true) };
    let spec = dialog_shell::Spec {
        key: "simulator",
        scrim: "simulator-scrim",
        content: "simulator-content",
        width,
        height_hint: Some(HEIGHT - space::HEADER_H - space::DIALOG_FOOTER_H),
        ..crate::dialogs::sheet_spec(TITLE, close_or_cancel_analysis)
    };
    let line = match s.simulator.as_ref() {
        Some(simulator) if simulator.running.is_some() => "Running the simulation\u{2026}".to_owned(),
        Some(simulator) if simulator.stopped => "The simulation was stopped.".to_owned(),
        Some(simulator) if simulator.error.is_none() => simulator.run.as_ref().map_or_else(String::new, |run| format!("{} \u{b7} {} plotted", run.command, run.traces.len())),
        _ => String::new(),
    };
    let footer = if analysis {
        dialog_shell::Footer::Actions {
            summary: Some(line).filter(|line| !line.is_empty()),
            error: false,
            extra: vec![
                dialog_shell::Action::new("sim-analysis-back", "Back", |s: &mut State, _tx| s.simulator_analysis_cancel()),
            ],
            cancel: None,
            primary: dialog_shell::Primary::Ready { key: "sim-analysis-ok".to_owned(), label: "Apply analysis".to_owned(), press: State::simulator_analysis_apply },
        }
    } else {
        dialog_shell::Footer::Actions {
            summary: Some(line).filter(|line| !line.is_empty()),
            error: false,
            extra: Vec::new(),
            cancel: None,
            primary: dialog_shell::Primary::None,
        }
    };
    if crate::embed::on() {
        return super::host::frame(s, window, footer);
    }
    dialog_shell::dialog(s, window, spec, body, footer).on_key(super::keys::keys).focusable(true)
}
