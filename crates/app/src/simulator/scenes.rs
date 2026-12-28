use super::{Panel, sim};
use crate::shell::keymap::Action;
use crate::shell::{State, View};

fn opened(s: &mut State) {
    s.set_view(View::Schematic);
    s.open_simulator();
    if s.simulator.is_some() {
        s.simulator_expand(true);
    }
}

pub fn dock(s: &mut State) {
    ac(s);
    if s.simulator.is_some() {
        s.simulator_expand(false);
    }
}

pub fn open(s: &mut State) {
    opened(s);
}

pub fn guide_dock(s: &mut State) {
    opened(s);
    if s.simulator.is_some() {
        s.simulator_expand(false);
    }
}

pub fn run(s: &mut State) {
    opened(s);
    if s.simulator.is_some() {
        s.simulator_run();
    }
}

pub fn tran(s: &mut State) {
    opened(s);
    if s.simulator.is_some() {
        sim(s).command = rune::TextEdit::new(".tran 1u 10m");
        s.simulator_run();
    }
}

pub fn power(s: &mut State) {
    opened(s);
    if s.simulator.is_some() {
        sim(s).options |= kelvin_engine::sch::netlist::spice::OPTION_SAVE_ALL_DISSIPATIONS;
        sim(s).command = rune::TextEdit::new(".tran 1u 10m");
        s.simulator_probe("V(Net-_C1-Pad1_)");
        s.simulator_probe("I(R1)");
        s.simulator_probe("P(R1)");
    }
}

pub fn split(s: &mut State) {
    power(s);
    if s.simulator.is_some() {
        s.simulator_flip(Panel::Split);
        s.simulator_cursor_set(2.0e-3);
        s.simulator_cursor_pick(1);
        s.simulator_cursor_set(6.0e-3);
        s.simulator_expand(false);
    }
}

pub fn failed_model(s: &mut State) {
    run(s);
    if s.simulator.is_some() {
        sim(s).error = Some("No simulation model definition found for symbol 'R1'.".to_owned());
    }
}

pub fn failed_ground(s: &mut State) {
    run(s);
    if let Some(run) = s.simulator.as_mut().and_then(|simulator| simulator.run.as_mut()) {
        run.traces.clear();
        run.log = vec!["Warning: singular matrix:  check node out".to_owned()];
        run.netlist = ["* kelvin", "V1 in out dc 5", "R1 in out 1k", ".op"].map(str::to_owned).to_vec();
    }
}

pub fn ac(s: &mut State) {
    opened(s);
    if s.simulator.is_some() {
        sim(s).command = rune::TextEdit::new(".ac dec 20 10 10meg");
        s.simulator_run();
    }
}

pub fn failed(s: &mut State) {
    opened(s);
    if s.simulator.is_some() {
        sim(s).command = rune::TextEdit::new(".bogus");
        s.simulator_run();
    }
}

pub fn missing(s: &mut State) {
    opened(s);
    if s.simulator.is_some() {
        let dir = s
            .engine
            .as_ref()
            .map(|engine| engine.design().dir.clone())
            .unwrap_or_default();
        let path = dir.join("no-such-ngspice.dll");
        let path = path.to_string_lossy().into_owned();
        sim(s).path = path.clone();
        sim(s).path_input = rune::TextEdit::new(&path);
        s.simulator_check_ngspice();
    }
}

pub fn probe(s: &mut State) {
    dock(s);
    if s.simulator.is_some() {
        s.run(crate::shell::keymap::Action::SimProbe);
        s.simulator_probe("V(Net-_C1-Pad1_)");
    }
}

pub fn tune(s: &mut State) {
    dock(s);
    if s.simulator.is_some() {
        s.run(crate::shell::keymap::Action::SimTune);
        s.simulator_tune("R1", None);
        s.simulator_tuner_set("R1", 14_000.0);
        s.simulator_tune("C1", None);
        s.simulator_run();
    }
}

pub fn tune_multi(s: &mut State) {
    tune(s);
    if s.simulator.is_some() {
        s.simulator_tuner_series("C1", super::tuner::ESeries::E24);
        s.simulator_tuner_mode("R1", true);
    }
}

pub fn tune_wide(s: &mut State) {
    ac(s);
    if s.simulator.is_some() {
        s.simulator_tune("R1", None);
        s.simulator_tuner_set("R1", 14_000.0);
        s.simulator_tuner_series("R1", super::tuner::ESeries::E96);
        s.simulator_run();
    }
}

pub fn dark(s: &mut State) {
    ac(s);
    if s.simulator.is_some() {
        for panel in [Panel::Dotted, Panel::Dark] {
            s.simulator_flip(panel);
        }
    }
}

pub fn focus(s: &mut State) {
    ac(s);
    if s.simulator.is_some() {
        for panel in [Panel::Side, Panel::Console] {
            s.simulator_flip(panel);
        }
    }
}

pub fn tabs(s: &mut State) {
    tran(s);
    if s.simulator.is_some() {
        s.simulator_new_tab();
        sim(s).command = rune::TextEdit::new(".ac dec 20 10 10meg");
        s.simulator_run();
        s.simulator_expand(false);
    }
}

pub fn op(s: &mut State) {
    opened(s);
    if s.simulator.is_some() {
        sim(s).command = rune::TextEdit::new(".op");
        s.simulator_run();
        s.simulator_expand(false);
    }
}

pub fn op_zoom(s: &mut State) {
    op(s);
    let Some(ids) = s.engine.as_ref().and_then(|engine| engine.design().schematic.as_ref()).map(|schematic| {
        schematic.screens[0].screen.items.iter().filter_map(|item| match item {
            kelvin_engine::sch::screen::SchItem::Symbol(symbol) if symbol.fields.iter().any(|field| field.text.text.starts_with(['R', 'C'])) => Some(symbol.uuid),
            _ => None,
        }).collect::<std::collections::HashSet<_>>()
    }) else { return };
    s.selected = std::sync::Arc::new(ids);
    s.zoom_to_selection(false);
    std::sync::Arc::make_mut(&mut s.selected).clear();
}

pub fn op_pins(s: &mut State) {
    op(s);
    let Some(ids) = s.engine.as_ref().and_then(|engine| engine.design().schematic.as_ref()).map(|schematic| {
        schematic.screens[0].screen.items.iter().filter_map(|item| match item {
            kelvin_engine::sch::screen::SchItem::Symbol(symbol) if symbol.fields.iter().any(|field| field.text.text.starts_with('V')) => Some(symbol.uuid),
            _ => None,
        }).collect::<std::collections::HashSet<_>>()
    }) else { return };
    s.selected = std::sync::Arc::new(ids);
    s.zoom_to_selection(false);
    std::sync::Arc::make_mut(&mut s.selected).clear();
    let canvas = &mut s.canvases[crate::shell::SHEET];
    let shifted = [canvas.center[0] + 260.0 / canvas.points_per_nm, canvas.center[1]];
    canvas.jump_to((shifted, canvas.points_per_nm));
    s.run(Action::ZoomOut);
    s.run(Action::ZoomOut);
}

pub fn cursors(s: &mut State) {
    ac(s);
    if s.simulator.is_some() {
        s.simulator_cursor_set(1.0e3);
        s.simulator_cursor_pick(1);
        s.simulator_cursor_set(2.0e4);
        s.simulator_cursor_add();
        s.simulator_cursor_set(5.0e3);
    }
}

pub fn cursor_format(s: &mut State) {
    cursors(s);
    if s.simulator.is_some() {
        s.simulator_format_open_cursor(1);
    }
}

pub fn measure(s: &mut State) {
    tran(s);
    if s.simulator.is_some() {
        s.simulator_bottom(super::Bottom::Measurements);
        for function in ["MAX", "RMS"] {
            s.simulator_suggest_measurement(function);
            s.simulator_add_measurement();
        }
        s.simulator_suggest_measurement("PP");
    }
}

pub fn user_signal(s: &mut State) {
    tran(s);
    add_user_signal(s);
}

pub fn user_signal_help(s: &mut State) {
    user_signal(s);
    s.simulator_toggle_syntax_help();
}

pub fn user_signal_complete(s: &mut State) {
    tran(s);
    if s.simulator.is_some() {
        s.simulator_bottom(super::Bottom::UserSignals);
        let Some(signal) = sim(s).chosen.first().cloned() else { return };
        let name = signal.split(" (").next().unwrap_or(&signal);
        let take = (name.chars().count() - 1).min(5);
        let typed: String = name.chars().take(take).collect();
        sim(s).signal_input = rune::TextEdit::new(&typed);
    }
}

pub fn user_signal_edit(s: &mut State) {
    user_signal(s);
    s.simulator_edit_user_signal(0);
}

pub fn add_user_signal(s: &mut State) {
    if s.simulator.is_some() {
        s.simulator_bottom(super::Bottom::UserSignals);
        let Some(signal) = sim(s).chosen.first().cloned() else { return };
        sim(s).signal_input = rune::TextEdit::new(format!("{signal} * 2"));
        s.simulator_add_user_signal();
    }
}

pub fn signal_menu(s: &mut State) {
    tran(s);
    open_signal_menu(s);
}

pub fn open_signal_menu(s: &mut State) {
    if s.simulator.is_some() {
        let Some(signal) = sim(s).chosen.first().cloned() else { return };
        s.simulator_signal_menu(&signal, [1150.0, 300.0]);
    }
}

pub fn format(s: &mut State) {
    measure(s);
    if s.simulator.is_some() {
        s.simulator_format_open(0);
    }
}

pub fn analysis(s: &mut State) {
    ac(s);
    if s.simulator.is_some() {
        s.simulator_analysis_open(false);
    }
}

pub fn analysis_new(s: &mut State) {
    ac(s);
    if s.simulator.is_some() {
        s.simulator_analysis_open(true);
        s.simulator_analysis_page("dc");
        s.simulator_analysis_choose("dc.source1", "V1");
        s.simulator_analysis_flip("dc.enable2");
    }
}

pub fn fixed_scale(s: &mut State) {
    ac(s);
    if s.simulator.is_some() {
        s.simulator_analysis_open(false);
        s.simulator_analysis_flip("plot.lock0");
        for (key, value) in [("plot.min0", "-60"), ("plot.max0", "10")] {
            super::sim(s).analysis.as_mut().expect("the form is open").texts.insert(key.to_owned(), rune::TextEdit::new(value));
        }
        s.simulator_analysis_flip("plot.grid");
        s.simulator_analysis_apply();
    }
}

pub fn zoom(s: &mut State) {
    ac(s);
    if s.simulator.is_some() {
        for action in [Action::ZoomInHorizontally, Action::ZoomInHorizontally, Action::ZoomInVertically, Action::ZoomUndo] {
            s.run(action);
        }
    }
}

pub fn wheel(s: &mut State) {
    ac(s);
    if s.simulator.is_some() {
        s.simulator_cursor_set(1000.0);
        for (dy, ctrl) in [(1.0, false), (1.0, false), (1.0, true)] {
            let mut event = rune::WheelEvent::new(0.0, dy).at(400.0, 200.0);
            event.mods.ctrl = ctrl;
            s.simulator_plot_wheel(&event, 800.0, 440.0);
        }
    }
}
